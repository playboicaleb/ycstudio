//! `Todos sus presets` (YC Studio's own): an installed instrument's presets recorded one after another by another process
//! ([`honeydew_mapper::bank`]), each put in the user's account as it is done, to be played where the plugin is not. What
//! became of each is kept in a list, so that a bank stopped halfway goes on where it was.

use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui;

use super::api::Api;
use super::{uploads_path, waiting, waiting_in};
use crate::app::HoneydewApp;
use crate::app::capture::Captured;
use crate::plugins::mapping::bank::{
    self, Category, Entry, FOLDER, Named, Plan, Recorded, SAMPLE, Source, Status,
};
use crate::plugins::mapping::{Open, Remote};
use crate::ui::main_menu::library::FORBIDDEN;

/// How many recorded presets may wait on this disk to be uploaded before the recording waits for them.
const WAITING: usize = 20;

/// What the user's browser, or the page in the Mac app, asks about the instruments of this Mac.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::app) enum Ask {
    /// The own window of the installed plugin `uid`, shown on the phone, or of one of a song.
    Window {
        uid: String,
        song: Option<Box<crate::song::plugin::PluginRef>>,
    },
    /// The sound of a song's plugin in the state that came before, recorded for where the Mac is not.
    Sound(Box<crate::song::plugin::PluginRef>),
    Plugins,
    /// What there is to choose of the plugin `uid`.
    Categories {
        uid: String,
    },
    Record {
        uid: String,
        pick: Pick,
    },
    /// One preset of `uid`, picked in the plugin's own window.
    One {
        uid: String,
    },
    Stop,
    /// A preset that was recorded for a friend is in their account ([`lend`]).
    Got(u64),
    /// Looks for the plugins that were just installed. Never the phone's own words.
    Scan,
}

/// Which of a bank to record.
#[derive(Clone, Debug, Default, PartialEq)]
pub(in crate::app) struct Pick {
    /// By [`Category::id`]; all of them without any.
    pub categories: Vec<String>,
    /// Only a few of each.
    pub trial: Option<usize>,
    /// The category and name of those a friend has: their account is not this Mac's to ask.
    pub had: Vec<(String, String)>,
}

impl Ask {
    pub(in crate::app) fn read(said: &serde_json::Value) -> Option<Self> {
        let uid = || said["uid"].as_str().map(str::to_owned);
        match said["do"].as_str()? {
            "plugins" => Some(Self::Plugins),
            "categories" => Some(Self::Categories { uid: uid()? }),
            "record" => {
                let categories: Vec<_> = (said["categories"].as_array().into_iter().flatten())
                    .filter_map(|c| c.as_str().map(str::to_owned))
                    .collect();
                // A page from before categories says whether it is a trial.
                let trial = categories.is_empty() && said["trial"].as_bool().unwrap_or(true);
                let had = serde_json::from_value(said["had"].clone()).unwrap_or_default();
                Some(Self::Record {
                    uid: uid()?,
                    pick: Pick {
                        categories,
                        trial: trial.then_some(super::TRIAL),
                        had,
                    },
                })
            }
            what @ ("window" | "sound") => {
                let text = |key: &str| said[key].as_str().unwrap_or_default().to_owned();
                let song = crate::song::plugin::PluginRef {
                    format: text("format"),
                    id: text("id"),
                    name: text("name"),
                    ..Default::default()
                };
                let song = (!song.id.is_empty()).then(|| Box::new(song));
                match what {
                    "sound" => song.map(Self::Sound),
                    _ => Some(Self::Window {
                        uid: text("uid"),
                        song,
                    }),
                }
            }
            "one" => Some(Self::One { uid: uid()? }),
            "stop-recording" => Some(Self::Stop),
            "got" => Some(Self::Got(said["id"].as_u64()?)),
            _ => None,
        }
    }
}

/// The instruments of this Mac.
fn instruments() -> Vec<serde_json::Value> {
    (crate::plugins::available().into_iter())
        .filter(|p| p.kind == crate::plugins::PluginKind::Instrument)
        .take(400)
        .map(|p| serde_json::json!({ "uid": p.uid, "name": p.name, "vendor": p.vendor, "format": p.format }))
        .collect()
}

/// The installed plugin `uid`, and the same one in the other formats that are here: its maker may only tell of its
/// presets in one.
struct Installed {
    opens: Vec<Open>,
    name: String,
    vendor: String,
}

impl Installed {
    fn of(uid: &str) -> Result<Self, String> {
        let (open, name, vendor) = crate::plugins::opening(uid)?;
        let mut opens = vec![open];
        for other in crate::plugins::available() {
            let same = other.kind == crate::plugins::PluginKind::Instrument
                && other.uid != uid
                && crate::plugins::cloud::plain(&other.name) == crate::plugins::cloud::plain(&name);
            if same && let Ok((open, ..)) = crate::plugins::opening(&other.uid) {
                opens.push(open);
            }
        }
        Ok(Self {
            opens,
            name,
            vendor,
        })
    }

    /// Its presets, and the format they are had by.
    fn presets(&self, program: &Path, stop: &Arc<AtomicBool>) -> Result<(Open, Source), String> {
        Source::find(program, self.opens.clone(), &self.name, &self.vendor, stop)
    }
}

/// The categories of a plugin, being asked for by a thread of their own: it may have to open the plugin.
pub(super) struct Looking {
    uid: String,
    found: Receiver<Result<Vec<Category>, String>>,
    stop: Arc<AtomicBool>,
}

impl Drop for Looking {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Looking {
    fn at(uid: &str, ctx: &egui::Context) -> Result<Self, String> {
        let installed = Installed::of(uid)?;
        let program = std::env::current_exe().map_err(|e| e.to_string())?;
        let (tell, found) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let (stopped, ctx) = (stop.clone(), ctx.clone());
        std::thread::Builder::new()
            .name("categories".into())
            .spawn(move || {
                let found = installed.presets(&program, &stopped);
                let _ = tell.send(found.map(|(_, source)| source.categories()));
                ctx.request_repaint();
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            uid: uid.to_owned(),
            found,
            stop,
        })
    }
}

/// How far a bank is.
#[derive(Clone, Default)]
struct Progress {
    /// How many presets there are to record, as far as that is known.
    count: usize,
    recorded: usize,
    left_out: usize,
    failed: usize,
    /// The last preset recorded.
    at: String,
}

impl Progress {
    /// As the page takes it, of the plugin `name`.
    fn told(&self, name: &str) -> serde_json::Value {
        serde_json::json!({
            "name": name, "count": self.count, "recorded": self.recorded,
            "leftOut": self.left_out, "failed": self.failed, "at": self.at,
        })
    }
}

enum Told {
    /// A recorded preset waits in this folder to be uploaded.
    Kept(PathBuf),
    Ended(Result<(), String>),
}

/// A bank being recorded. Dropped, it is stopped.
pub(super) struct Banking {
    name: String,
    progress: Arc<Mutex<Progress>>,
    stop: Arc<AtomicBool>,
    told: Receiver<Told>,
}

impl Drop for Banking {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// How long a friend's page may take to keep a preset before it is sent again, and before the rest is given up.
const AGAIN: Duration = Duration::from_secs(20);
const GIVEN_UP: Duration = Duration::from_secs(300);

/// Presets of this Mac recorded for a friend's own account, which their page puts them in as they come. Dropped, it is
/// stopped.
pub(in crate::app) struct Lent {
    stop: Arc<AtomicBool>,
    got: Sender<u64>,
    thread: std::thread::JoinHandle<()>,
}

impl Drop for Lent {
    fn drop(&mut self) {
        self.stop();
    }
}

/// What a friend's page is sent: a recorded preset, or how far the recording is.
pub(in crate::app) enum Sent<'a> {
    Preset(u64, &'a Path),
    Told(serde_json::Value),
}

impl Lent {
    /// Starts on what `pick` takes of `uid`. `send` says whether there is somebody to send to at all.
    pub(in crate::app) fn start(
        ctx: &egui::Context,
        uid: &str,
        pick: Pick,
        send: impl FnMut(Sent) -> bool + Send + 'static,
    ) -> Result<Self, String> {
        let installed = Installed::of(uid)?;
        let (open, name) = (installed.opens[0].clone(), installed.name.clone());
        Self::of(ctx, open, name, Presets::Of(installed), pick, send)
    }

    fn of(
        ctx: &egui::Context,
        open: Open,
        name: String,
        presets: Presets,
        pick: Pick,
        mut send: impl FnMut(Sent) -> bool + Send + 'static,
    ) -> Result<Self, String> {
        static NUMBER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("yc-lent-{}-{number}", std::process::id()));
        let program = std::env::current_exe().map_err(|e| e.to_string())?;
        let (tell, told) = channel();
        let (got, gets) = channel();
        let progress = Arc::new(Mutex::new(Progress::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let work = Work {
            program,
            open,
            name: name.clone(),
            presets,
            pick,
            account: None,
            list: dir.join("list.jsonl"),
            uploads: dir.join("presets"),
            progress: progress.clone(),
            stop: stop.clone(),
            tell,
            ctx: ctx.clone(),
        };
        std::thread::Builder::new()
            .name("lent bank".into())
            .spawn(move || work.run())
            .map_err(|e| e.to_string())?;
        let stopped = stop.clone();
        let thread = std::thread::spawn(move || {
            let now = |sending: Option<usize>| {
                let mut now = progress.lock().map(|p| p.told(&name)).unwrap_or_default();
                now["stopping"] = stopped.load(Ordering::Relaxed).into();
                if let Some(left) = sending {
                    now["sending"] = left.into();
                }
                now
            };
            let mut lend = Lending::default();
            let why = lend.run(&told, &gets, &mut send, &now, &stopped);
            stopped.store(true, Ordering::Relaxed);
            let mut last = serde_json::json!({ "recording": null });
            if let Some(why) = why {
                last["refused"] = why.into();
            }
            send(Sent::Told(last));
            // The recorder writes in it until it has stopped.
            while told.recv().is_ok() {}
            let _ = std::fs::remove_dir_all(&dir);
        });
        Ok(Self { stop, got, thread })
    }

    pub(in crate::app) fn got(&self, id: u64) {
        let _ = self.got.send(id);
    }

    pub(in crate::app) fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    pub(in crate::app) fn ended(&self) -> bool {
        self.thread.is_finished()
    }
}

/// The presets recorded for a friend that are not in their account yet, the first one on its way.
#[derive(Default)]
struct Lending {
    left: std::collections::VecDeque<(u64, PathBuf)>,
    count: u64,
    /// When the first was sent for the first time, and the last time.
    sent: Option<(Instant, Instant)>,
}

impl Lending {
    /// Until all of it is there; why not, if so.
    fn run(
        &mut self,
        told: &Receiver<Told>,
        gets: &Receiver<u64>,
        send: &mut dyn FnMut(Sent) -> bool,
        now: &dyn Fn(Option<usize>) -> serde_json::Value,
        stop: &AtomicBool,
    ) -> Option<String> {
        let (mut ended, mut said) = (None, None);
        loop {
            while ended.is_none() {
                match told.try_recv() {
                    Ok(Told::Kept(folder)) => {
                        self.count += 1;
                        self.left.push_back((self.count, folder));
                    }
                    Ok(Told::Ended(how)) => ended = Some(how.err()),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => ended = Some(Some("Se interrumpió".into())),
                }
            }
            while let Ok(id) = gets.try_recv() {
                if self.left.front().is_some_and(|(first, _)| *first == id) {
                    let _ = std::fs::remove_dir_all(self.left.pop_front().unwrap().1);
                    self.sent = None;
                }
            }
            if let (Some(why), true) = (&ended, self.left.is_empty()) {
                return why.clone();
            }
            let telling = now(ended.is_some().then_some(self.left.len()));
            let late = self.sent.is_some_and(|(_, last)| last.elapsed() > AGAIN);
            if (said.as_ref() != Some(&telling) || late)
                && !send(Sent::Told(serde_json::json!({ "recording": telling })))
            {
                return Some("Se perdió la conexión".into());
            }
            said = Some(telling);
            if let Some((id, folder)) = self.left.front()
                && (self.sent.is_none() || late)
            {
                let first = self.sent.map_or_else(Instant::now, |(first, _)| first);
                if first.elapsed() > GIVEN_UP || !send(Sent::Preset(*id, folder)) {
                    stop.store(true, Ordering::Relaxed);
                    return Some("Se perdió la conexión".into());
                }
                self.sent = Some((first, Instant::now()));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

/// A preset that waits in `folder` as a friend's page takes it: what it is, and its files one after another.
pub(in crate::app) fn packed(id: u64, folder: &Path) -> Option<(serde_json::Value, Vec<u8>)> {
    let about = std::fs::read(folder.join(super::ABOUT)).ok()?;
    let about: serde_json::Value = serde_json::from_slice(&about).ok()?;
    let (mut all, mut files) = (Vec::new(), Vec::new());
    for (i, name) in about[4].as_array()?.iter().enumerate() {
        let bytes = std::fs::read(folder.join(i.to_string())).ok()?;
        files.push(serde_json::json!([name, bytes.len()]));
        all.extend(bytes);
    }
    let what = serde_json::json!({
        "id": id, "name": about[0], "source": about[1], "category": about[5], "identity": about[7], "files": files,
    });
    Some((what, all))
}

/// The plugins of this Mac that a browser may open.
pub(in crate::app) fn listed() -> serde_json::Value {
    serde_json::json!({ "plugins": instruments() })
}

impl HoneydewApp {
    /// Answers what a page asks about this Mac's instruments.
    pub(in crate::app) fn bank_asked(
        &mut self,
        ctx: &egui::Context,
        ask: Ask,
    ) -> Option<serde_json::Value> {
        let refused = |why: String| serde_json::json!({ "refused": why });
        match ask {
            Ask::Plugins => Some(listed()),
            Ask::Categories { uid } => {
                if (self.cloud.looking.as_ref()).is_none_or(|l| l.uid != uid) {
                    match Looking::at(&uid, ctx) {
                        Ok(looking) => self.cloud.looking = Some(looking),
                        Err(why) => return Some(refused(why)),
                    }
                }
                let found = match self.cloud.looking.as_ref()?.found.try_recv() {
                    Ok(found) => found,
                    // The page asks again.
                    Err(TryRecvError::Empty) => {
                        return Some(serde_json::json!({ "looking": uid }));
                    }
                    Err(TryRecvError::Disconnected) => Err("Se interrumpió".into()),
                };
                self.cloud.looking = None;
                Some(match found {
                    Ok(list) => serde_json::json!({ "uid": uid, "categories": list }),
                    Err(why) => refused(why),
                })
            }
            Ask::One { uid } => {
                self.imitate(ctx, &uid, None);
                None
            }
            // The bridge's own (`app/discord/stage.rs`).
            Ask::Sound(_) | Ask::Window { .. } | Ask::Got(_) | Ask::Scan => None,
            Ask::Stop => {
                self.stop_bank();
                None
            }
            Ask::Record { .. } if self.cloud.api.is_none() => Some(refused(
                "YC Studio en la Mac no ha entrado a tu cuenta.".into(),
            )),
            Ask::Record { .. } if self.cloud.banking.is_some() => {
                Some(refused("La Mac ya está grabando un plugin.".into()))
            }
            Ask::Record { uid, pick } => {
                self.record_bank(ctx, &uid, pick);
                // Why it did not start goes to who asked, not to a window nobody is at.
                self.cloud.banking.is_none().then(|| {
                    let lines = self.files.message.take().unwrap_or_default();
                    refused(lines.join(". "))
                })
            }
        }
    }

    /// Starts on the presets of the installed instrument `uid` that `pick` takes and are not in the account yet.
    pub(in crate::app) fn record_bank(&mut self, ctx: &egui::Context, uid: &str, pick: Pick) {
        let Some(api) = self
            .cloud
            .api
            .clone()
            .filter(|_| self.cloud.banking.is_none())
        else {
            return;
        };
        let started = Installed::of(uid).and_then(|installed| {
            let name = installed.name.clone();
            let program = std::env::current_exe().map_err(|e| e.to_string())?;
            let uploads = uploads_path().ok_or("No hay dónde guardar los presets")?;
            let (tell, told) = channel();
            let progress = Arc::new(Mutex::new(Progress::default()));
            let stop = Arc::new(AtomicBool::new(false));
            let work = Work {
                program,
                open: installed.opens[0].clone(),
                name: name.clone(),
                presets: Presets::Of(installed),
                pick,
                account: Some(api),
                list: list_path(&uploads, uid),
                uploads,
                progress: progress.clone(),
                stop: stop.clone(),
                tell,
                ctx: ctx.clone(),
            };
            std::thread::Builder::new()
                .name("bank".into())
                .spawn(move || work.run())
                .map_err(|e| e.to_string())?;
            Ok(Banking {
                name,
                progress,
                stop,
                told,
            })
        });
        match started {
            Ok(banking) => self.cloud.banking = Some(banking),
            Err(why) => {
                self.files.message = Some(vec!["No se pueden grabar sus presets".into(), why]);
            }
        }
    }

    /// Each frame: what was recorded goes to be uploaded, and a bank that ended says what became of it.
    pub(super) fn bank_frame(&mut self, ctx: &egui::Context) {
        if !self.cloud.sending() {
            self.cloud.sent = None;
        }
        let Some(banking) = self.cloud.banking.take() else {
            return;
        };
        ctx.request_repaint_after(Duration::from_millis(500));
        let ended = loop {
            match banking.told.try_recv() {
                Ok(Told::Kept(folder)) => self.cloud.upload_kept(folder),
                Ok(Told::Ended(ended)) => break ended,
                Err(TryRecvError::Empty) => {
                    self.cloud.banking = Some(banking);
                    return;
                }
                Err(TryRecvError::Disconnected) => break Err("Se interrumpió".into()),
            }
        };
        let done = banking
            .progress
            .lock()
            .map(|p| p.clone())
            .unwrap_or_default();
        let mut lines = vec![
            format!("Presets de «{}»", banking.name),
            format!(
                "Grabados: {}. Ya están en tu cuenta o subiendo",
                done.recorded
            ),
        ];
        if done.left_out > 0 {
            lines.push(format!(
                "Quedaron fuera (frases y drums): {}",
                done.left_out
            ));
        }
        if done.failed > 0 {
            lines.push(format!(
                "No se pudieron grabar: {}. Se intentan otra vez la próxima",
                done.failed
            ));
        }
        lines.extend(ended.err());
        self.files.message = Some(lines);
        // Its last upload lists them when it ends after the bank.
        let cloud = &mut self.cloud;
        if cloud.sending() {
            cloud.sent = Some(done.told(&banking.name));
        } else {
            cloud.list_plugins(ctx);
        }
    }

    /// The same for the user's browser (`app/discord/bridge.rs`).
    pub(in crate::app) fn bank_told(&self) -> Option<serde_json::Value> {
        let Some(banking) = &self.cloud.banking else {
            // Recorded, but the account does not have them all yet.
            let mut told = (self.cloud.sent.clone()).filter(|_| self.cloud.sending())?;
            let left = self.cloud.uploads.len() + usize::from(self.cloud.uploading.is_some());
            told["sending"] = left.into();
            return Some(told);
        };
        let mut told = banking.progress.lock().ok()?.told(&banking.name);
        told["stopping"] = banking.stop.load(Ordering::Relaxed).into();
        Some(told)
    }

    pub(in crate::app) fn stop_bank(&self) {
        if let Some(banking) = &self.cloud.banking {
            banking.stop.store(true, Ordering::Relaxed);
        }
    }

    /// How far the bank under way is, and `Detener`.
    pub(super) fn bank_ui(&self, ui: &mut egui::Ui) {
        let Some(banking) = &self.cloud.banking else {
            return;
        };
        let done = banking
            .progress
            .lock()
            .map(|p| p.clone())
            .unwrap_or_default();
        ui.horizontal(|ui| {
            let stopping = banking.stop.load(Ordering::Relaxed);
            let button = egui::Button::new(if stopping { "Deteniendo…" } else { "Detener" });
            if ui.add_enabled(!stopping, button).clicked() {
                banking.stop.store(true, Ordering::Relaxed);
            }
            let mut line = format!("Presets de «{}»: {} grabados", banking.name, done.recorded);
            if done.count > 0 {
                line += &format!(" de {}", done.count);
            }
            if done.left_out > 0 {
                line += &format!(" · {} fuera", done.left_out);
            }
            if !done.at.is_empty() {
                line += &format!(" · {}", done.at);
            }
            ui.add(egui::Label::new(line).truncate());
        });
    }
}

/// Where what became of the presets of plugin `uid` is kept, a line each; a preset's last one counts.
fn list_path(uploads: &Path, uid: &str) -> PathBuf {
    let name = uid.replace(|c: char| !c.is_ascii_alphanumeric(), "_");
    uploads
        .with_file_name("plugin-presets")
        .join(format!("{name}.jsonl"))
}

fn read_list(path: &Path) -> HashMap<Named, Entry> {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    (text.lines())
        .filter_map(|line| serde_json::from_str::<Entry>(line).ok())
        .map(|entry| (entry.preset.clone(), entry))
        .collect()
}

fn note(path: &Path, entry: &Entry) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    writeln!(file, "{}", serde_json::to_string(entry)?)
}

/// The presets to record: still to be found, or had by a format.
enum Presets {
    Of(Installed),
    #[cfg(test)]
    Are(Vec<(Named, honeydew_mapper::remote::Load)>),
}

/// What the recording's thread has.
struct Work {
    program: PathBuf,
    /// The plugin, as what is recorded is said to be of.
    open: Open,
    name: String,
    presets: Presets,
    pick: Pick,
    account: Option<Api>,
    list: PathBuf,
    uploads: PathBuf,
    progress: Arc<Mutex<Progress>>,
    stop: Arc<AtomicBool>,
    tell: Sender<Told>,
    ctx: egui::Context,
}

impl Work {
    fn run(self) {
        let found = match &self.presets {
            Presets::Of(installed) => installed.presets(&self.program, &self.stop),
            #[cfg(test)]
            Presets::Are(list) => Ok((self.open.clone(), Source::List(list.clone()))),
        };
        let ended = found.and_then(|(open, source)| self.record(open, &source));
        self.tell(Told::Ended(ended));
    }

    fn tell(&self, told: Told) {
        let _ = self.tell.send(told);
        self.ctx.request_repaint();
    }

    fn record(&self, by: Open, source: &Source) -> Result<(), String> {
        // Without the account's answer the bank goes on, with none asked for.
        let wanted = self.account.as_ref().map(|a| a.wanted_presets(&self.name));
        let wanted: HashSet<(String, String)> =
            wanted.and_then(Result::ok).into_iter().flatten().collect();
        let mut list = read_list(&self.list);
        // What the account has is what is not recorded again: this Mac's list alone would leave out what was deleted
        // there since. Without its answer, the list.
        let identity = format!("{} {}", self.open.format, self.open.id);
        let has = (self.account.as_ref())
            .and_then(|a| a.presets_of(&self.name, &identity).ok())
            .map(|has| {
                has.into_iter()
                    .chain(
                        on_their_way()
                            .into_iter()
                            .map(|(c, n)| (cleaned_category(&c), cleaned(&n))),
                    )
                    .collect::<HashSet<_>>()
            })
            .or_else(|| {
                let had = self.pick.had.iter();
                (!self.pick.had.is_empty()).then(|| {
                    had.map(|(c, n)| (cleaned_category(c), cleaned(n)))
                        .collect()
                })
            });
        let had = |p: &Named| has.as_ref().is_some_and(|has| has.contains(&key(p)));
        let done: Vec<Entry> = (list.values())
            .filter(|e| has.is_none() || e.status != Status::Recorded)
            .cloned()
            .collect();
        let (mut remote, _) = Remote::open(self.program.clone(), by, self.stop.clone())?;
        let mut trouble = None;
        let mut ended = |entry: Entry, recorded: Option<Recorded>| {
            let kept = match recorded {
                Some(recorded) => captured(&self.name, &self.open, recorded)
                    .keep(&self.uploads)
                    .map(Some),
                None => Ok(None),
            };
            let kept = kept.and_then(|kept| note(&self.list, &entry).map(|()| kept));
            match kept {
                Ok(Some(folder)) => self.tell(Told::Kept(folder)),
                Ok(None) => {}
                Err(why) => {
                    trouble = Some(format!("No se pudo guardar en el disco: {why}"));
                    return false;
                }
            }
            if let Ok(mut progress) = self.progress.lock() {
                match entry.status {
                    Status::Recorded => {
                        progress.recorded += 1;
                        progress.at.clone_from(&entry.preset.name);
                    }
                    Status::LeftOut => progress.left_out += 1,
                    Status::Failed => progress.failed += 1,
                }
            }
            list.insert(entry.preset.clone(), entry);
            while waiting_in(&self.uploads).len() >= WAITING && !self.stopped() {
                std::thread::sleep(Duration::from_millis(500));
            }
            !self.stopped()
        };
        let asked = |p: &Named| wanted.contains(&key(p));
        let count = |count| {
            if let Ok(mut progress) = self.progress.lock() {
                progress.count = count;
            }
        };
        let plan = Plan {
            categories: self.pick.categories.iter().cloned().collect(),
            trial: self.pick.trial,
            wanted: Some(&asked),
            had: Some(&had),
            count: Some(&count),
        };
        let recorded = bank::record(&mut remote, source, &done, &plan, &mut ended);
        if let Some(account) = &self.account {
            // All of them each time: the account may have missed the last.
            let left_out: Vec<_> = (list.into_values())
                .filter(|e| e.status == Status::LeftOut)
                .map(|e| [e.preset.category, e.preset.name, e.reason])
                .collect();
            if let Err(why) = account.left_out(&self.name, &left_out) {
                eprintln!("bank: {}: the presets left out: {why}", self.name);
            }
        }
        match trouble {
            Some(why) => Err(why),
            None => recorded,
        }
    }

    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
}

/// A name as the account keeps it (`cleanName` of `cloud/functions/api/[[path]].js`).
fn cleaned(name: &str) -> String {
    let bad = |c: char| c.is_ascii_control() || c == '/' || c == '\\';
    let name: String = name.chars().filter(|c| !bad(*c)).collect();
    name.trim().chars().take(100).collect()
}

/// `preset` as the account tells of it: its category (`cleanCategory`) and its name.
fn key(preset: &Named) -> (String, String) {
    (cleaned_category(&preset.category), cleaned(&preset.name))
}

fn cleaned_category(category: &str) -> String {
    let parts: Vec<String> = (category.split(['/', '\\']))
        .filter(|part| !part.trim().is_empty())
        .map(cleaned)
        .collect();
    parts.join("/")
}

/// The category and name of the recorded presets that wait on this disk to be uploaded.
fn on_their_way() -> Vec<(String, String)> {
    let about = |folder: PathBuf| {
        let about = std::fs::read(folder.join(super::ABOUT)).ok()?;
        let about: serde_json::Value = serde_json::from_slice(&about).ok()?;
        let text = |i: usize| about[i].as_str().map(str::to_owned);
        Some((text(5)?, text(0)?))
    };
    waiting().into_iter().filter_map(about).collect()
}

/// A recorded preset of the plugin `source` as the account takes it.
fn captured(source: &str, open: &Open, recorded: Recorded) -> Captured {
    let Recorded {
        preset,
        text,
        sample,
    } = recorded;
    let bad = |c: char| FORBIDDEN.contains(c) || c.is_control();
    let file = preset.name.replace(bad, "_");
    let file: String = file
        .trim_start_matches('.')
        .trim()
        .chars()
        .take(80)
        .collect();
    let file = match file.trim() {
        "" => "Preset",
        file => file,
    };
    Captured {
        files: vec![
            (
                format!("{file}.sfz"),
                text.replace(FOLDER, file).into_bytes(),
            ),
            (format!("{file}/{SAMPLE}"), sample),
        ],
        name: preset.name,
        source: source.to_owned(),
        alike: None,
        request: None,
        category: Some(preset.category),
        identity: Some(format!("{} {}", open.format, open.id)),
        itself: false,
        key: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, status: Status) -> Entry {
        Entry {
            preset: Named {
                category: "Pads".into(),
                number: 3,
                name: name.into(),
            },
            status,
            reason: String::new(),
        }
    }

    #[test]
    fn the_list_goes_on_with_each_presets_last_line() {
        let dir = std::env::temp_dir().join(format!("yc-bank-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let list = list_path(&dir.join("plugin-uploads"), "vst2:4C 58/43");
        assert_eq!(list, dir.join("plugin-presets/vst2_4C_58_43.jsonl"));
        assert!(read_list(&list).is_empty());
        for (name, status) in [
            ("Air", Status::Failed),
            ("Warm", Status::LeftOut),
            ("Air", Status::Recorded),
        ] {
            note(&list, &entry(name, status)).unwrap();
        }
        let read = read_list(&list);
        assert_eq!(read.len(), 2);
        let air = entry("Air", Status::Recorded);
        assert_eq!(read[&air.preset], air);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_friends_presets_are_sent_one_by_one_until_they_are_kept() {
        let dir = std::env::temp_dir().join(format!("yc-lending-{}", std::process::id()));
        let keep = |name: &str| {
            let open = Open {
                format: "vst2".into(),
                path: PathBuf::new(),
                id: "1".into(),
                state: Vec::new(),
                presets: Vec::new(),
            };
            let recorded = Recorded {
                preset: entry(name, Status::Recorded).preset,
                text: "sfz".into(),
                sample: vec![1, 2],
            };
            captured("Purity", &open, recorded).keep(&dir).unwrap()
        };
        let (tell, told) = channel();
        for name in ["Air", "Warm"] {
            tell.send(Told::Kept(keep(name))).unwrap();
        }
        tell.send(Told::Ended(Ok(()))).unwrap();
        let (got, gets) = channel();
        let (mut names, mut left) = (Vec::new(), Vec::new());
        let mut send = |sent: Sent| {
            match sent {
                Sent::Preset(id, folder) => {
                    let (what, bytes) = packed(id, folder).unwrap();
                    assert_eq!(bytes, b"sfz\x01\x02");
                    assert_eq!(what["files"][0][1], 3);
                    assert_eq!(what["category"], "Pads");
                    assert_eq!(what["identity"], "vst2 1");
                    names.push(what["name"].as_str().unwrap().to_owned());
                    // One that comes late, of another, changes nothing.
                    got.send(id + 7).unwrap();
                    got.send(id).unwrap();
                }
                Sent::Told(told) => left.push(told["recording"]["sending"].as_u64()),
            }
            true
        };
        let now = |sending: Option<usize>| serde_json::json!({ "sending": sending });
        let stop = AtomicBool::new(false);
        let why = Lending::default().run(&told, &gets, &mut send, &now, &stop);
        assert_eq!(why, None);
        assert_eq!(names, ["Air", "Warm"]);
        assert_eq!(left, [Some(2), Some(1)]);
        assert_eq!(waiting_in(&dir), Vec::<PathBuf>::new());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_preset_is_known_by_the_name_the_account_gave_it() {
        let mut preset = entry("Lead 1/2 ", Status::Recorded).preset;
        preset.category = "Synth/ Lead\\Hot/".into();
        let kept = ("Synth/Lead/Hot".to_owned(), "Lead 12".to_owned());
        assert_eq!(key(&preset), kept);
    }

    #[test]
    fn a_page_asks_for_categories_or_as_before_them() {
        let record = |said: serde_json::Value| match Ask::read(&said) {
            Some(Ask::Record { uid, pick }) => Some((uid, pick.categories, pick.trial)),
            _ => None,
        };
        let json = |text: &str| serde_json::from_str::<serde_json::Value>(text).unwrap();
        let some = json(r#"{"do":"record","uid":"vst2:1","categories":["Piano","Strings"]}"#);
        let list = vec!["Piano".to_owned(), "Strings".to_owned()];
        assert_eq!(record(some), Some(("vst2:1".into(), list, None)));
        let all = json(r#"{"do":"record","uid":"vst3:1","trial":false}"#);
        assert_eq!(record(all), Some(("vst3:1".into(), Vec::new(), None)));
        let few = json(r#"{"do":"record","uid":"vst3:1"}"#);
        let few = record(few).unwrap();
        assert_eq!(few.2, Some(super::super::TRIAL));
        assert_eq!(record(json(r#"{"do":"record"}"#)), None, "of nothing");
        let one = json(r#"{"do":"one","uid":"vst2:1"}"#);
        assert_eq!(
            Ask::read(&one),
            Some(Ask::One {
                uid: "vst2:1".into()
            })
        );
        assert_eq!(Ask::read(&json(r#"{"do":"start"}"#)), None);
    }

    #[test]
    fn a_presets_files_have_names_any_folder_takes() {
        let recorded = Recorded {
            preset: entry("..Lead 1/2: \"Hot\"", Status::Recorded).preset,
            text: format!("<region> sample={FOLDER}/{SAMPLE}"),
            sample: vec![1],
        };
        let kept = captured("Purity", &Open::default(), recorded);
        assert_eq!(kept.name, "..Lead 1/2: \"Hot\"");
        let (sfz, text) = &kept.files[0];
        let folder = sfz.strip_suffix(".sfz").unwrap();
        assert!(
            !folder.starts_with('.') && !folder.contains(['/', ':', '"']),
            "{folder}"
        );
        assert_eq!(kept.files[1].0, format!("{folder}/{SAMPLE}"));
        assert_eq!(
            text,
            format!("<region> sample={folder}/{SAMPLE}").as_bytes()
        );
    }

    /// A real synth's presets, by the process of `crates/mapper`'s `ycbank`: `YC_BANK=<ycbank> YC_SYNTH=<a VST2 whose
    /// presets are MIDI programs>`.
    #[test]
    #[ignore = "needs a synth"]
    fn a_synths_presets_are_recorded_and_a_stopped_bank_goes_on() {
        let var = |name| PathBuf::from(std::env::var_os(name).expect(name));
        let dir = std::env::temp_dir().join(format!("yc-bank-synth-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let uploads = dir.join("plugin-uploads");
        let (program, path) = (var("YC_BANK"), var("YC_SYNTH"));
        let lib = honeydew_mapper::child::load(&path, os_host::Format::Vst2).unwrap();
        let open = Open {
            format: "vst2".into(),
            path,
            id: lib.plugins()[0].id.clone(),
            ..Open::default()
        };
        let preset = |category: &str, number: usize| {
            let name = format!("Preset {number}");
            let category = category.to_owned();
            let load = honeydew_mapper::remote::Load::Midi([0, 0, number as u8]);
            (
                Named {
                    category,
                    number,
                    name,
                },
                load,
            )
        };
        let go = |trial| {
            let list = [
                ("Bass", 0),
                ("Drums", 1),
                ("Bass", 2),
                ("Keys", 3),
                ("Keys", 4),
            ];
            let (tell, told) = channel();
            let progress = Arc::new(Mutex::new(Progress::default()));
            let work = Work {
                program: program.clone(),
                open: open.clone(),
                name: "Synth".into(),
                presets: Presets::Are(list.map(|(c, n)| preset(c, n)).into()),
                pick: Pick {
                    trial,
                    ..Pick::default()
                },
                account: None,
                list: list_path(&uploads, "synth"),
                uploads: uploads.clone(),
                progress: progress.clone(),
                stop: Arc::default(),
                tell,
                ctx: egui::Context::default(),
            };
            work.run();
            let told: Vec<_> = told.try_iter().collect();
            assert!(matches!(told.last(), Some(Told::Ended(Ok(())))));
            let done = progress.lock().unwrap().clone();
            (told.len() - 1, done.recorded, done.left_out, done.failed)
        };
        // Of both categories.
        assert_eq!(go(Some(2)), (2, 2, 1, 0));
        let list = read_list(&list_path(&uploads, "synth"));
        let of = |status| list.values().filter(move |e| e.status == status);
        let mut recorded: Vec<_> = of(Status::Recorded).map(|e| e.preset.number).collect();
        recorded.sort_unstable();
        assert_eq!(recorded, [0, 3]);
        assert_eq!(of(Status::LeftOut).next().unwrap().reason, "drums");
        assert_eq!(go(None), (2, 2, 0, 0));
        assert_eq!(go(None), (0, 0, 0, 0));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
