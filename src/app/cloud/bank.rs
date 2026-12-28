//! `Todos sus presets` (YC Studio's own): an installed instrument's presets recorded one after another by another process
//! ([`honeydew_mapper::bank`]), each put in the user's account as it is done, to be played where the plugin is not. What
//! became of each is kept in a list, so that a bank stopped halfway goes on where it was.

use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eframe::egui;

use super::api::Api;
use super::{Tab, uploads_path, waiting};
use crate::app::HoneydewApp;
use crate::app::capture::Captured;
use crate::plugins::mapping::bank::{self, Entry, FOLDER, Named, Recorded, SAMPLE, Source, Status};
use crate::plugins::mapping::{Open, Remote};
use crate::ui::main_menu::library::FORBIDDEN;

/// How many recorded presets may wait on this disk to be uploaded before the recording waits for them.
const WAITING: usize = 20;

/// How far a bank is.
#[derive(Clone, Default)]
struct Progress {
    /// How many presets it has, once that is known.
    count: usize,
    recorded: usize,
    left_out: usize,
    failed: usize,
    /// The last preset recorded.
    at: String,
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

impl HoneydewApp {
    /// Starts on the presets of the installed instrument `uid`: all of them that are not recorded yet, or at most `trial`.
    pub(in crate::app) fn record_bank(
        &mut self,
        ctx: &egui::Context,
        uid: &str,
        trial: Option<usize>,
    ) {
        let Some(api) = self
            .cloud
            .api
            .clone()
            .filter(|_| self.cloud.banking.is_none())
        else {
            return;
        };
        let started = crate::plugins::opening(uid).and_then(|(open, name, vendor)| {
            let source = Source::of(&open, &name, &vendor)?;
            let program = std::env::current_exe().map_err(|e| e.to_string())?;
            let uploads = uploads_path().ok_or("No hay dónde guardar los presets")?;
            let (tell, told) = channel();
            let progress = Arc::new(Mutex::new(Progress {
                count: source.count(),
                ..Progress::default()
            }));
            let stop = Arc::new(AtomicBool::new(false));
            let work = Work {
                program,
                open,
                name: name.clone(),
                source,
                trial,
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
        let sent = cloud.uploading.is_none() && cloud.uploads.is_empty();
        if sent && cloud.tab == Tab::Plugins && cloud.pending.is_none() {
            cloud.list(ctx, String::new());
        }
    }

    /// The same for the user's browser (`app/discord/bridge.rs`).
    pub(in crate::app) fn bank_told(&self) -> Option<serde_json::Value> {
        let banking = self.cloud.banking.as_ref()?;
        let done = banking.progress.lock().ok()?.clone();
        Some(serde_json::json!({
            "name": banking.name, "count": done.count, "recorded": done.recorded,
            "leftOut": done.left_out, "failed": done.failed, "at": done.at,
            "stopping": banking.stop.load(Ordering::Relaxed),
        }))
    }

    pub(in crate::app) fn stop_bank(&self) {
        if let Some(banking) = &self.cloud.banking {
            banking.stop.store(true, Ordering::Relaxed);
        }
    }

    pub(in crate::app) fn cloud_away(&self) -> bool {
        self.cloud.api.is_none()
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
            let mut line = format!(
                "● Presets de «{}»: {} grabados de {}",
                banking.name, done.recorded, done.count
            );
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

/// What the recording's thread has.
struct Work {
    program: PathBuf,
    open: Open,
    name: String,
    source: Source,
    trial: Option<usize>,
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
        let ended = self.record();
        self.tell(Told::Ended(ended));
    }

    fn tell(&self, told: Told) {
        let _ = self.tell.send(told);
        self.ctx.request_repaint();
    }

    fn record(&self) -> Result<(), String> {
        // Without the account's answer the bank goes on, with none asked for.
        let wanted = self.account.as_ref().map(|a| a.wanted_presets(&self.name));
        let wanted: HashSet<(String, String)> =
            wanted.and_then(Result::ok).into_iter().flatten().collect();
        let mut list = read_list(&self.list);
        let done: Vec<Entry> = list.values().cloned().collect();
        let (mut remote, _) =
            Remote::open(self.program.clone(), self.open.clone(), self.stop.clone())?;
        let mut trouble = None;
        let mut ended = |entry: Entry, recorded: Option<Recorded>| {
            let kept = match recorded {
                Some(recorded) => captured(&self.name, recorded).keep(&self.uploads).map(Some),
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
            while waiting().len() >= WAITING && !self.stopped() {
                std::thread::sleep(Duration::from_millis(500));
            }
            !self.stopped()
        };
        let asked = |p: &Named| wanted.contains(&(p.category.clone(), p.name.clone()));
        let recorded = bank::record(
            &mut remote,
            &self.source,
            &done,
            &asked,
            self.trial,
            &mut ended,
        );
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

/// A recorded preset of the plugin `source` as the account takes it.
fn captured(source: &str, recorded: Recorded) -> Captured {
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
    fn a_presets_files_have_names_any_folder_takes() {
        let recorded = Recorded {
            preset: entry("..Lead 1/2: \"Hot\"", Status::Recorded).preset,
            text: format!("<region> sample={FOLDER}/{SAMPLE}"),
            sample: vec![1],
        };
        let kept = captured("Purity", recorded);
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
                source: Source::List(list.map(|(c, n)| preset(c, n)).into()),
                trial,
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
