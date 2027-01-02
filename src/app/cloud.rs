//! The cloud library (Biblioteca), the desktop app's start screen as on the web: sign in once, then Proyectos with
//! folders, Sonidos, Compartido and `+ Nuevo`. A song opened from it, or made new in it, saves back to the cloud by
//! itself a few seconds after each change. Requests run off the audio and UI threads.
mod api;
pub(super) mod bank;
mod hear;
pub(super) use bank::Ask;
mod pane;
mod room;
use super::capture::{Alike, Captured, Whose};
use super::*;
use crate::plugins::{self, PluginKind};
use api::{Api, Item, Library, Plugins, Request, SongInfo};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

/// How long after the last autosave a changed song waits before the next one.
const AUTOSAVE_SECS: f64 = 15.;
/// How long after a recorded plugin did not go up it is tried again.
const RETRY_SECS: f64 = 60.;
/// How often the cloud is asked whether it is back.
const AWAY_SECS: f64 = 60.;
/// How long quitting waits for the open song to reach the cloud. What does not get there goes at the next start.
const EXIT_WAIT: std::time::Duration = std::time::Duration::from_secs(12);

enum Reply {
    Login(Api, String),
    Resumed(Option<(Api, String)>),
    Library(String, Library),
    Plugins(Plugins),
    Open(SongInfo, String, Vec<u8>),
    Sound(String, Vec<u8>),
    Saved(SongInfo, bool),
    /// A recorded plugin is in the account.
    /// One of a bank's presets is told of only by how many are left.
    Uploaded(String, bool),
    /// A friend's request was answered with a no.
    Declined,
    Logout,
}
type Pending = Receiver<Result<Reply, String>>;

#[derive(Clone, Copy, Default, PartialEq)]
enum Tab {
    #[default]
    Projects,
    Sounds,
    Beats,
    Plugins,
    Shared,
    /// Where what somebody shares waits for a yes.
    Requests,
}

impl Tab {
    /// The library's own page shows it (`pane.rs`).
    fn is_page(self) -> bool {
        matches!(self, Self::Beats | Self::Requests)
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Sort {
    #[default]
    Recent,
    Name,
}

enum Action {
    Open,
    New,
    /// "Canción desde un beat": a new song with a picked audio file as a clip at bar 1.
    Beat,
    /// A new song made of a beat of the Beats section, by this name: `Importar al Studio`.
    #[cfg_attr(not(target_os = "macos"), expect(dead_code))]
    FromBeats(String, Vec<u8>),
    /// A new song with the recorded preset at this path, by its name.
    #[cfg_attr(not(target_os = "macos"), expect(dead_code))]
    FromPlugin(String, PathBuf),
    /// Leaves the open song without saving it, for what waits ([`Cloud::leaving`]).
    Discard,
    /// Saves the open song as a new one of the cloud, then does what waits.
    Copy,
    Editor,
    /// The save that failed is tried again.
    Retry,
    /// The installed plugin with this uid on a new track, to be recorded: for a friend's request, if any.
    Imitate(String, Option<Request>),
    /// The installed effect with this uid on a new track, to be mapped once it is as the user likes it.
    ImitateEffect(String),
    /// The presets of the installed instrument with this uid recorded: the categories the user picks, where the page is.
    Bank(String),
    /// "+ Instalar": a picked plugin file goes to the user's plugin folder.
    Install,
}

/// How many presets a trial of a bank records.
pub(super) const TRIAL: usize = 30;
/// The room of a bank's button beside its instrument.
const BANK_BUTTONS: f32 = 150.;

/// The open song on its way out: what it lacks goes to the cloud, its version is made, and the library is left with no
/// song open. Until then it is still here, to go back to.
#[derive(Clone, Copy, Default)]
struct Closing {
    /// Left by the user: its changes become a version. One that an earlier run closed on does not, and the library asks.
    version: bool,
    /// It no longer sounds.
    hushed: bool,
}

/// `Imitar plugin de PC`: a plugin on a track of its own while the user looks for the sound to record.
struct Imitating {
    channel: i32,
    plugin: String,
    name: String,
    request: Option<Request>,
    /// The plugin's state says the name of the preset it is in.
    says: bool,
    /// The last preset that was mapped here.
    last: String,
}

/// What a frame's replies leave for the app to do.
#[derive(Default)]
struct Polled {
    sound: Option<(String, Vec<u8>)>,
    save_failed: bool,
    /// A save the user asked for is done.
    saved: bool,
    /// Any save is done.
    kept: bool,
    /// A recorded plugin that is in the account now.
    uploaded: Option<String>,
}

#[derive(Default)]
pub(super) struct Cloud {
    /// The Biblioteca covers the editor.
    pub(super) home: bool,
    /// The saved session was checked (once, at the start).
    started: bool,
    /// Asked, in this run, for the songs that the cloud and the user's Drive lack of each other.
    caught_up: bool,
    username: String,
    password: String,
    account: String,
    api: Option<Api>,
    tab: Tab,
    sort: Sort,
    folder: String,
    library: Option<Library>,
    new_folder: Option<String>,
    plugins: Option<Plugins>,
    /// The installed plugins are listed to pick one, by this search.
    picking: Option<String>,
    imitating: Option<Imitating>,
    /// An instrument's presets being recorded.
    banking: Option<bank::Banking>,
    /// The categories a page waits for.
    looking: Option<bank::Looking>,
    /// What became of the last bank, while the account does not have all of it.
    sent: Option<serde_json::Value>,
    /// Recorded plugins to upload, one at a time: the folders they wait in ([`Captured::keep`]).
    uploads: std::collections::VecDeque<PathBuf>,
    uploading: Option<Pending>,
    /// When what did not go up is tried again.
    retry: Option<f64>,
    /// The cloud song the open project saves to.
    bound: Option<SongInfo>,
    /// The open project was made with `+ Nuevo`: its first autosave creates its cloud song.
    unsaved_new: bool,
    pending: Option<Pending>,
    /// A background save (the library stays usable meanwhile).
    saving: Option<Pending>,
    last_save: f64,
    /// The last save failed.
    failed: bool,
    /// The cloud's copy of the open song has clips: one without any never replaces it.
    had_clips: bool,
    /// What the library does once no song is open: `Open`, `New`, `Beat`, `Imitate`.
    leaving: Option<Action>,
    closing: Option<Closing>,
    /// The room of the open song, with the others who have it open.
    room: Option<room::Room>,
    /// Somebody else has been in the open song since this app opened it: the cloud's copy may be one of theirs.
    lived: bool,
    /// The version on its way, answered with the id of its song.
    versioning: Option<Receiver<String>>,
    /// The songs' audio, made here for the library's player.
    hearing: hear::Hearing,
    /// The cloud is away, so the library is the user's Drive, which the page cannot show here.
    page_away: bool,
    /// When to look whether it is back.
    away_until: f64,
    /// The cloud song the files know ([`HoneydewApp::keep_cloud_song`]): its id and date, or empty for a new one.
    known: Option<(String, i64)>,
    /// The window's title as shown.
    title: String,
    ready: Option<(SongInfo, String, Vec<u8>)>,
    status: String,
    /// How many shared things wait for a yes, and the answer to that on its way.
    asked: usize,
    asking: Option<Receiver<usize>>,
    /// Where the page of Beats or Solicitudes goes in this frame.
    page_at: Option<egui::Rect>,
    /// The song asked for last ([`Cloud::open_song`]).
    opening: String,
    pane: pane::Pane,
    /// `.ycbeat` files of the page for the open song.
    pub(super) beats: Vec<Vec<u8>>,
    /// One for the cloud song with this id, once it is open.
    beat_into: Option<(String, Vec<u8>)>,
    /// The voice preset for the cloud song with this id, once it is open.
    #[cfg_attr(not(target_os = "macos"), expect(dead_code))]
    voice_into: Option<(String, String)>,
    /// The recorded preset for the cloud song with this id, once it is open.
    preset_into: Option<(String, PathBuf)>,
    generation: u64,
    request_generation: u64,
    save_generation: u64,
}

/// Where the session token is kept between launches: the app's own settings folder, readable by this user only. The
/// tests have a folder of their own, or the app would send what they make to the account of whoever runs them.
fn session_path() -> Option<std::path::PathBuf> {
    #[cfg(test)]
    return Some(
        std::env::temp_dir()
            .join(format!("yc-cloud-{}", std::process::id()))
            .join("cloud-session"),
    );
    #[cfg(not(test))]
    Some(crate::settings::mcp_token_path()?.with_file_name("cloud-session"))
}

fn load_session() -> Option<String> {
    let token = std::fs::read_to_string(session_path()?).ok()?;
    // A user who came in with their Drive alone has no token in the first line ([`Api::kept`]).
    Some(token).filter(|t| !t.trim().is_empty())
}

fn store_session(token: Option<&str>) {
    let Some(path) = session_path() else { return };
    let Some(token) = token else {
        let _ = std::fs::remove_file(path);
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if std::fs::write(&path, token).is_ok() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
        }
    }
}

/// The status of a song on its way, and the page's.
const OPENING: &str = "Abriendo…";

fn has_clips(song: &Song) -> bool {
    let mut lanes = song.channels.iter().flat_map(|c| &c.lanes);
    lanes.any(|lane| !lane.clips.is_empty())
}

/// Where recorded plugins wait to be uploaded, a folder each.
fn uploads_path() -> Option<PathBuf> {
    Some(session_path()?.with_file_name("plugin-uploads"))
}

/// Where the sounds of opened songs stay, so that they come once ([`api::KEPT`] of them at most).
fn sounds_path() -> Option<PathBuf> {
    Some(session_path()?.with_file_name("song-sounds"))
}

/// What is said while a song opens: how many of its sounds are here.
fn opening() -> String {
    let [got, all] = [0, 1].map(|i| api::OPENING[i].load(std::sync::atomic::Ordering::Relaxed));
    match all {
        0 => OPENING.into(),
        _ => format!("{OPENING} {got} de {all}"),
    }
}

/// The folders that wait there, the oldest first.
fn waiting() -> Vec<PathBuf> {
    uploads_path().map_or_else(Vec::new, |dir| waiting_in(&dir))
}

fn waiting_in(dir: &Path) -> Vec<PathBuf> {
    let list = std::fs::read_dir(dir).ok();
    let mut list: Vec<_> = (list.into_iter().flatten().flatten())
        .map(|entry| entry.path())
        .filter(|path| path.join(ABOUT).is_file())
        .collect();
    list.sort();
    list
}

/// Beside a waiting plugin's files, written last: what it is, and its files' names in order.
const ABOUT: &str = "about.json";

impl Captured {
    /// Writes the plugin to a new folder of `dir`.
    fn keep(self, dir: &Path) -> std::io::Result<PathBuf> {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        let folder = dir.join(format!("{:020}", now.unwrap_or_default().as_nanos()));
        std::fs::create_dir_all(&folder)?;
        let mut names = Vec::new();
        for (i, (name, bytes)) in self.files.into_iter().enumerate() {
            std::fs::write(folder.join(i.to_string()), bytes)?;
            names.push(name);
        }
        let Self {
            name,
            source,
            alike,
            request,
            category,
            identity,
            itself,
            key,
            ..
        } = self;
        let (percent, measured) = (alike.map(|a| a.percent), alike.map(|a| a.measured));
        let about = (
            name, source, percent, request, names, category, measured, identity, itself, key,
        );
        std::fs::write(folder.join(ABOUT), serde_json::to_vec(&about)?)?;
        Ok(folder)
    }

    /// The name of the plugin [`Self::keep`] wrote to `folder`.
    fn name(folder: &Path) -> Option<String> {
        let about = std::fs::read(folder.join(ABOUT)).ok()?;
        let about: serde_json::Value = serde_json::from_slice(&about).ok()?;
        about[0].as_str().map(str::to_owned)
    }

    /// The plugin [`Self::keep`] wrote to `folder`.
    fn kept(folder: &Path) -> std::io::Result<Self> {
        let about = std::fs::read(folder.join(ABOUT))?;
        let mut about: Vec<serde_json::Value> = serde_json::from_slice(&about)?;
        // An app from before banks wrote no category, and one from before 2026-12-28 not what the percent is of.
        about.resize(about.len().max(8), serde_json::Value::Null);
        // Nor whose plugin it is, before 2026-12-31.
        about.resize(about.len().max(9), false.into());
        // Nor what it is the sound of, before 2027-01-01.
        about.resize(10, serde_json::Value::Null);
        type About = (
            String,
            String,
            Option<u8>,
            Option<String>,
            Vec<String>,
            Option<String>,
            Option<String>,
            Option<String>,
            bool,
            Option<String>,
        );
        let (name, source, percent, request, names, category, measured, identity, itself, key): About =
            serde_json::from_value(about.into())?;
        let recording = names.iter().any(|n| n.ends_with(".sfz"));
        let alike = Alike::read(percent, measured.as_deref(), recording);
        let files = (names.into_iter().enumerate())
            .map(|(i, name)| Ok((name, std::fs::read(folder.join(i.to_string()))?)))
            .collect::<std::io::Result<_>>()?;
        Ok(Self {
            name,
            source,
            alike,
            files,
            request,
            category,
            identity,
            itself,
            key,
        })
    }
}

fn spawn<E: std::fmt::Display>(
    ctx: &egui::Context,
    job: impl FnOnce() -> Result<Reply, E> + Send + 'static,
) -> Pending {
    let (tx, rx) = channel();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let _ = tx.send(job().map_err(|e| e.to_string()));
        ctx.request_repaint();
    });
    rx
}

fn take(rx: &Option<Pending>) -> Option<Result<Reply, String>> {
    match rx.as_ref()?.try_recv() {
        Ok(result) => Some(result),
        Err(TryRecvError::Empty) => None,
        Err(_) => Some(Err("La operación se interrumpió".into())),
    }
}

/// A row's date, from the API's milliseconds since 1970 (UTC).
fn when(updated: i64) -> String {
    if updated <= 0 {
        return String::new();
    }
    let (y, m, d) = civil(updated.div_euclid(86_400_000));
    format!("{d:02}/{m:02}/{y}")
}

/// A new song's name, as the web gives it: `Sin título 31 dic 4:15 p. m.`, in local time.
fn untitled() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |t| t.as_secs() as i64);
    // Without the system's offset, UTC.
    #[cfg(unix)]
    let now = {
        let time = now as libc::time_t;
        // SAFETY: both point to values of this frame, and all zeros is a valid `tm`.
        let mut local: libc::tm = unsafe { std::mem::zeroed() };
        let done = unsafe { libc::localtime_r(&time, &mut local) };
        now + if done.is_null() { 0 } else { local.tm_gmtoff }
    };
    untitled_at(now)
}

fn untitled_at(seconds: i64) -> String {
    const MONTHS: [&str; 12] = [
        "ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sept", "oct", "nov", "dic",
    ];
    let (_, m, d) = civil(seconds.div_euclid(86_400));
    let minutes = seconds.rem_euclid(86_400) / 60;
    let (hour, half) = (minutes / 60, if minutes < 720 { "a" } else { "p" });
    format!(
        "Sin título {d} {} {}:{:02} {half}. m.",
        MONTHS[m as usize - 1],
        (hour + 11) % 12 + 1,
        minutes % 60
    )
}

/// Days since 1970-01-01 to (year, month, day): Howard Hinnant's `civil_from_days`.
fn civil(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

impl Cloud {
    pub fn detached(&mut self) {
        // Another song took its place inside the editor: that is leaving it too.
        if let Some(song) = self.bound.take()
            && self.saving.is_none()
        {
            self.keep_version(song);
        }
        (self.failed, self.had_clips) = (false, false);
        self.bound = None;
        self.unsaved_new = false;
        self.ready = None;
        self.generation = self.generation.wrapping_add(1);
    }

    /// What changed in `song` since its last version becomes one, in the background.
    fn keep_version(&self, song: SongInfo) {
        let Some(api) = self.api.clone() else { return };
        if song.access == "read" || song.drive.is_some() {
            return;
        }
        std::thread::spawn(move || {
            if let Err(err) = api.keep_version(&song.id) {
                eprintln!("version: {err}");
            }
        });
    }

    /// A song of the cloud, or one that is to be.
    fn has_song(&self) -> bool {
        self.bound.is_some() || self.unsaved_new
    }

    /// Back in the song that is open, or still closing.
    fn back_to_song(&mut self) {
        (self.home, self.closing, self.versioning) = (false, None, None);
        // Left already, for the others: it goes in again.
        self.room = None;
    }

    fn start<E: std::fmt::Display>(
        &mut self,
        ctx: &egui::Context,
        job: impl FnOnce() -> Result<Reply, E> + Send + 'static,
    ) {
        self.pending = Some(spawn(ctx, job));
        self.request_generation = self.generation;
        self.status = "Conectando…".into();
    }

    fn list(&mut self, ctx: &egui::Context, folder: String) {
        let Some(api) = self.api.clone() else { return };
        self.asking = self.ask(ctx, |api| api.asked().unwrap_or_default());
        if self.on_page() {
            return;
        }
        if self.tab == Tab::Plugins {
            self.list_page();
            let installed: Vec<_> = (plugins::available().into_iter())
                .filter(|p| p.kind == PluginKind::Instrument)
                .map(|p| (p.name, p.vendor))
                .collect();
            return self.start(ctx, move || api.plugins(&installed).map(Reply::Plugins));
        }
        let sounds = self.tab == Tab::Sounds;
        self.start(ctx, move || {
            let list = if sounds {
                api.sounds(&folder)
            } else {
                api.library(&folder)
            };
            list.map(|list| Reply::Library(folder, list))
        });
    }

    /// Whether the library's own page shows what the tab has, all of it.
    fn on_page(&self) -> bool {
        self.tab.is_page() || self.tab != Tab::Plugins && self.whole_page()
    }

    /// Opens the cloud song `id` in the editor.
    fn open_song(&mut self, ctx: &egui::Context, id: String) {
        let Some(api) = self.api.clone() else { return };
        // Pressed again while it comes: starting over each time, it would never be here.
        let on_its_way = self.pending.is_some() && self.status.starts_with(OPENING);
        if on_its_way && self.opening == id {
            return;
        }
        self.opening.clone_from(&id);
        self.start(ctx, move || {
            api.open(&id)
                .map(|(song, name, data)| Reply::Open(song, name, data))
        });
        self.status = OPENING.into();
        ctx.request_repaint();
    }

    fn show_tab(&mut self, ctx: &egui::Context, tab: Tab) {
        self.tab = tab;
        self.library = None;
        self.picking = None;
        let folder = if tab == Tab::Shared { "shared" } else { "" };
        self.list(ctx, folder.into());
    }

    fn signed_in(&mut self, ctx: &egui::Context, api: Api, account: String) {
        store_session(Some(&api.kept()));
        // Those an earlier run closed on, or could not send.
        self.uploads = waiting().into();
        self.api = Some(api);
        self.account = account;
        self.show_tab(ctx, Tab::Projects);
    }

    fn poll(&mut self, ctx: &egui::Context) -> Polled {
        let mut polled = Polled::default();
        if self.pending.is_some() && self.status.starts_with(OPENING) {
            self.status = opening();
            ctx.request_repaint_after_secs(0.3);
        }
        if let Some(asked) = self.asking.as_ref().and_then(|a| a.try_recv().ok()) {
            (self.asked, self.asking) = (asked, None);
        }
        if let Some(result) = take(&self.pending) {
            self.pending = None;
            self.status.clear();
            match result {
                Err(error) => self.status = error,
                Ok(Reply::Login(api, account)) | Ok(Reply::Resumed(Some((api, account)))) => {
                    self.signed_in(ctx, api, account)
                }
                Ok(Reply::Resumed(None)) => store_session(None),
                Ok(Reply::Library(folder, list)) => {
                    self.folder = folder;
                    if !list.drive
                        && !std::mem::replace(&mut self.caught_up, true)
                        && let Some(api) = self.api.clone()
                    {
                        std::thread::spawn(move || api.catch_up());
                    }
                    if !list.drive
                        && self.page_away
                        && self.api.as_ref().is_some_and(|api| !api.drive_only())
                    {
                        // The cloud is back: a page of its own again, as the old one shows the Drive.
                        self.page_away = false;
                        self.pane = pane::Pane::default();
                    }
                    self.library = Some(list);
                }
                Ok(Reply::Plugins(plugins)) => self.plugins = Some(plugins),
                Ok(Reply::Open(song, name, data)) if self.generation == self.request_generation => {
                    self.ready = Some((song, name, data));
                }
                Ok(Reply::Open(..)) => {
                    self.status = "Se cambió el proyecto durante la descarga".into()
                }
                Ok(Reply::Sound(name, data)) => {
                    self.status = format!("«{name}» se añadió a tus sonidos");
                    polled.sound = Some((name, data));
                }
                Ok(Reply::Saved(..) | Reply::Uploaded(..)) => {}
                Ok(Reply::Declined) => self.list(ctx, String::new()),
                Ok(Reply::Logout) => {
                    store_session(None);
                    *self = Self {
                        home: true,
                        started: true,
                        bound: self.bound.take(),
                        unsaved_new: self.unsaved_new,
                        had_clips: self.had_clips,
                        known: self.known.take(),
                        closing: self.closing.take(),
                        ..Self::default()
                    };
                }
            }
        }
        if let Some(result) = take(&self.uploading) {
            self.uploading = None;
            match result {
                Ok(Reply::Uploaded(name, bank)) => {
                    self.status = format!("«{name}» ya está en tu cuenta, en Plugins");
                    polled.uploaded = (!bank).then_some(name);
                    // Listing the plugins reads all of their rows in the cloud: once for a bank, at its end.
                    let last = !bank || (self.uploads.is_empty() && self.banking.is_none());
                    if last {
                        self.list_plugins(ctx);
                    }
                }
                Ok(_) => {}
                Err(error) => {
                    self.status = format!(
                        "No se subió un plugin grabado: {error}. Se intentará otra vez en un minuto."
                    );
                    self.retry = Some(ctx.input(|i| i.time) + RETRY_SECS);
                }
            }
        }
        let now = ctx.input(|i| i.time);
        if self.uploading.is_none()
            && self.uploads.is_empty()
            && let Some(at) = self.retry
        {
            if now >= at {
                self.retry = None;
                self.uploads = waiting().into();
            } else {
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(at - now));
            }
        }
        if self.uploading.is_none()
            && let Some(api) = self.api.clone()
            && let Some(folder) = self.uploads.pop_front()
        {
            self.uploading = Some(spawn(ctx, move || {
                let plugin = Captured::kept(&folder).map_err(|e| e.to_string())?;
                let (name, bank) = (plugin.name.clone(), plugin.category.is_some());
                api.save_plugin(plugin).map_err(|e| e.to_string())?;
                let _ = std::fs::remove_dir_all(&folder);
                Ok::<_, String>(Reply::Uploaded(name, bank))
            }));
        }
        if let Some(result) = take(&self.saving) {
            self.saving = None;
            match result {
                Ok(Reply::Saved(song, explicit)) => {
                    let (name, in_drive) = (song.name.clone(), song.drive.is_some());
                    self.failed = false;
                    if self.generation == self.save_generation {
                        self.bound = Some(song);
                        self.unsaved_new = false;
                    } else {
                        // Another song took its place while it was being saved.
                        self.keep_version(song);
                    }
                    polled.saved = explicit;
                    polled.kept = true;
                    if explicit || self.status.starts_with("No se pudo guardar") {
                        let at = if in_drive { "tu Drive" } else { "la nube" };
                        self.status = format!("Guardado en {at}: {name}");
                    }
                }
                Ok(_) => {}
                Err(error) => {
                    self.status = format!("No se pudo guardar: {error}");
                    self.failed = true;
                    polled.save_failed = self.generation == self.save_generation;
                }
            }
        }
        polled
    }
}

impl Cloud {
    /// The status is nothing that the library's page does not say, or that the user has to read.
    fn status_is_quiet(&self) -> bool {
        let quiet = ["Abriendo…", "Conectando…", "Guardado en "];
        self.status.is_empty() || quiet.iter().any(|q| self.status.starts_with(q))
    }

    /// Whether the open song saves to the cloud by itself.
    fn saves(&self) -> bool {
        let writable = self.bound.as_ref().is_some_and(|s| s.access != "read");
        self.api.is_some() && (writable || self.unsaved_new)
    }

    /// Takes a recorded plugin to upload, on disk until it is there; false when nobody is signed in (it goes once
    /// somebody is).
    pub(super) fn upload_captured(&mut self, plugin: Captured) -> bool {
        match uploads_path().map(|dir| plugin.keep(&dir)) {
            Some(Ok(folder)) if self.api.is_some() => self.uploads.push_back(folder),
            Some(Err(err)) => self.status = format!("No se subió un plugin grabado: {err}"),
            _ => {}
        }
        self.api.is_some()
    }

    /// The account's recording `name` of the plugin `source` is the sound of `key` too.
    pub(super) fn same_recording(
        &self,
        source: String,
        identity: Option<String>,
        name: String,
        key: String,
    ) {
        let Some(api) = self.api.clone() else { return };
        std::thread::spawn(move || {
            if let Err(err) = api.same_recording(&source, identity.as_deref(), &name, &key) {
                eprintln!("plugins: {name}: {err}");
            }
        });
    }

    /// Whether recorded plugins are still on their way to the account.
    fn sending(&self) -> bool {
        self.uploading.is_some() || !self.uploads.is_empty()
    }

    /// The account has more plugins than were listed: they are listed again where they show.
    fn list_plugins(&mut self, ctx: &egui::Context) {
        self.page_plugins();
        if self.tab == Tab::Plugins && self.pending.is_none() {
            let status = self.status.clone();
            self.list(ctx, String::new());
            self.status = status;
        }
    }

    /// Uploads what waits in `folder` ([`Captured::keep`]) in its turn.
    /// Who is signed in.
    pub(super) fn account(&self) -> &str {
        &self.account
    }

    fn upload_kept(&mut self, folder: PathBuf) {
        if !self.uploads.contains(&folder) {
            self.uploads.push_back(folder);
        }
    }

    /// The account's answer to `job`, off this thread; `None` when nobody is signed in.
    fn ask<T: Send + 'static>(
        &self,
        ctx: &egui::Context,
        job: impl FnOnce(Api) -> T + Send + 'static,
    ) -> Option<Receiver<T>> {
        let api = self.api.clone()?;
        let (sent, answer) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = sent.send(job(api));
            ctx.request_repaint();
        });
        Some(answer)
    }

    /// Every sound the user can use: its path in the library, and its hash.
    pub(super) fn all_sounds(
        &self,
        ctx: &egui::Context,
    ) -> Option<Receiver<Vec<(String, String)>>> {
        self.ask(ctx, |api| {
            api.all_sounds().unwrap_or_else(|err| {
                eprintln!("cloud: the sounds: {err}");
                Vec::new()
            })
        })
    }

    /// The sound of `hash`; `None` in it when it could not be had.
    pub(super) fn sound_data(
        &self,
        ctx: &egui::Context,
        hash: String,
    ) -> Option<Receiver<Option<Vec<u8>>>> {
        self.ask(ctx, move |api| api.sound(&hash).ok())
    }

    /// Takes the preset `name` of the mapped `plugin` out of the account, in the background.
    pub(super) fn delete_captured(&mut self, plugin: &str, name: &str) {
        let Some(api) = self.api.clone() else { return };
        let (plugin, name) = (plugin.to_owned(), name.to_owned());
        std::thread::spawn(move || {
            if let Err(err) = api.delete_plugin(&plugin, &name) {
                eprintln!("cloud: {plugin}, {name}: {err}");
            }
        });
    }
}

impl HoneydewApp {
    /// The Biblioteca, shown first at every launch.
    pub(super) fn cloud_ui(&mut self, ctx: &egui::Context) {
        let starts = !self.cloud.started;
        if starts {
            self.cloud.started = true;
            self.cloud.home = true;
            if let Some(token) = load_session() {
                self.cloud
                    .start(ctx, move || Api::resume(token).map(Reply::Resumed));
            }
        }
        // The song the last run left with changes the cloud does not have, once the start has opened it.
        if self.cloud.known.is_none()
            && let Some(kept) = &self.files.cloud_song
        {
            self.cloud.bound = serde_json::from_str(kept).ok();
            self.cloud.unsaved_new = kept.is_empty();
            self.cloud.had_clips = self.cloud.bound.is_some() && has_clips(&self.song);
        }
        // What the last run closed on goes to the cloud, and the library starts with nothing open.
        if starts && self.files.modified() {
            self.cloud.closing = Some(Closing::default());
        }
        let polled = self.cloud.poll(ctx);
        if let Some((name, data)) = polled.sound {
            self.files.import_cloud_sound(name, data);
        }
        if polled.save_failed {
            // Still unsaved: the next autosave tries again.
            self.files.song_changed();
        }
        if let Some(name) = polled.uploaded {
            self.files
                .flash(format!("«{name}» está listo en tu celular, en Plugins"));
        }
        if polled.kept {
            self.room_saved();
        }
        if polled.saved {
            self.files.flash("Guardado en la nube");
        }
        if std::mem::take(&mut self.files.cloud_save) {
            self.cloud_save(ctx, true);
        }
        if self.cloud.ready.is_some() && self.cloud.leaving.is_none() {
            self.cloud.leaving = Some(Action::Open);
        }
        if self.cloud.imitating.is_some() {
            // Of a workbench, nothing is kept.
            self.files.saved();
        }
        self.look_for_cloud(ctx);
        self.room_frame(ctx);
        self.close_song(ctx);
        self.cloud_leave(ctx);
        self.cloud_autosave(ctx);
        self.hear_frame(ctx);
        self.keep_cloud_song();
        self.show_saved(ctx);
        self.auto_capture(ctx);
        self.bank_frame(ctx);
        if self.cloud.home && self.cloud.imitating.is_some() {
            return self.workbench_ui(ctx);
        }
        if !self.cloud.home {
            self.recording_ui(ctx);
            self.studio_options(ctx);
            return;
        }
        let screen = ctx.content_rect();
        let mut action = None;
        // The page is the whole library: nothing of the app's around it.
        let margin = if self.only_page() { 0. } else { 16. };
        egui::Area::new("cloud library".into())
            .fixed_pos(screen.min)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                ui.set_min_size(screen.size());
                ui.set_max_size(screen.size());
                egui::Frame::new()
                    .fill(ui.visuals().panel_fill)
                    .inner_margin(margin)
                    .show(ui, |ui| {
                        let room = screen.size() - egui::Vec2::splat(2. * margin);
                        ui.set_min_size(room);
                        ui.set_max_size(room);
                        action = self.library_ui(ui, ctx);
                    });
            });
        match action {
            Some(
                next @ (Action::Open
                | Action::New
                | Action::Beat
                | Action::FromBeats(..)
                | Action::FromPlugin(..)),
            ) => {
                self.cloud.leaving = Some(next);
                self.cloud_leave(ctx);
            }
            Some(Action::Discard) => {
                self.files.saved();
                self.cloud.failed = false;
                self.cloud.status.clear();
            }
            Some(Action::Copy) => self.keep_as_new(),
            Some(Action::Editor) => {
                // A blank song begun in the editor is saved as one made with `+ Nuevo`.
                self.cloud.unsaved_new |= self.cloud.bound.is_none()
                    && self.files.song_file().is_none()
                    && !self.files.modified();
                self.cloud.back_to_song();
            }
            Some(Action::Retry) => {
                self.cloud.failed = false;
                self.cloud.status.clear();
            }
            Some(Action::Install) => self.install_plugin(),
            Some(Action::Imitate(uid, request)) => self.imitate(ctx, &uid, request),
            Some(Action::Bank(uid)) => {
                if !self.cloud.pick_categories(&uid) {
                    self.record_bank(ctx, &uid, bank::Pick::default());
                }
            }
            Some(Action::ImitateEffect(uid)) => self.imitate_effect(ctx, &uid),
            None => {}
        }
    }

    fn login_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.add_space(24.);
        ui.vertical_centered(|ui| {
            ui.set_max_width(320.);
            ui.heading("Inicia sesión");
            ui.label("Usuario");
            ui.text_edit_singleline(&mut self.cloud.username);
            ui.label("Contraseña");
            let pass = ui.add(egui::TextEdit::singleline(&mut self.cloud.password).password(true));
            let enter = pass.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if ui.button("Entrar").clicked() || enter {
                let user = self.cloud.username.trim().to_owned();
                let password = std::mem::take(&mut self.cloud.password);
                self.cloud.start(ctx, move || {
                    Api::login(user.clone(), password).map(|api| Reply::Login(api, user))
                });
            }
            ui.add_space(8.);
            if ui.button("Entrar con mi Google Drive").clicked() {
                let page = ctx.clone();
                self.cloud.start(ctx, move || {
                    Api::by_drive(load_session(), |url| {
                        page.open_url(egui::OpenUrl::new_tab(url));
                        page.request_repaint();
                    })
                    .map(|(api, name)| Reply::Login(api, name))
                });
                self.cloud.status = "Sigue en tu navegador y vuelve aquí…".into();
            }
            ui.label("Si la nube falla, entra con el Drive que conectaste: abres las canciones que estén ahí y haces nuevas.");
            ui.add_space(8.);
            ui.label("¿No tienes cuenta? Créala en ycstudio.pages.dev");
        });
    }

    fn library_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) -> Option<Action> {
        let mut action = None;
        let busy = self.cloud.pending.is_some();
        let whole = self.cloud.whole_page();
        // The page has its own.
        if !whole {
            ui.horizontal(|ui| {
                ui.heading(option_env!("YC_PREVIEW").unwrap_or("YC Studio"));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Ir al editor ›").clicked() {
                        action = Some(Action::Editor);
                    }
                    #[cfg(any(target_os = "macos", target_os = "linux"))]
                    self.discord.button(ui);
                    if let Some(api) = self.cloud.api.clone() {
                        if ui
                            .add_enabled(!busy, egui::Button::new("Cerrar sesión"))
                            .clicked()
                        {
                            self.cloud
                                .start(ctx, move || api.logout().map(|()| Reply::Logout));
                        }
                        ui.label(format!("@{}", self.cloud.account));
                    }
                });
            });
            ui.separator();
        }
        let quiet = self.cloud.status.is_empty() || whole && self.cloud.status_is_quiet();
        if !quiet {
            ui.horizontal(|ui| {
                if whole && ui.button("×").clicked() {
                    self.cloud.status.clear();
                }
                ui.label(&self.cloud.status);
            });
        }
        for job in &self.mappings {
            let (stage, progress) = job.mapping.progress();
            ui.label(format!("{} · {stage}", job.name));
            ui.add(egui::ProgressBar::new(progress).show_percentage());
        }
        if option_env!("YC_PREVIEW").is_some() {
            ui.heading("Pruebas locales");
            ui.label("Rack · Ir al editor › cuadrícula › cambia entre 1, 2, 4 y 8 compases.");
            ui.label("Efectos · Elige Auto-Tune Artist o Pro-Q 4. El mapeo arranca aquí mismo.");
            for module in plugins::cloud::presets(plugins::maps::has) {
                let score = plugins::maps::corrector(&module)
                    .map(|m| m.likeness)
                    .or_else(|| plugins::maps::equalizer(&module).map(|m| m.likeness))
                    .or_else(|| plugins::maps::leveler(&module).map(|m| m.likeness));
                if let Some(score) = score {
                    ui.label(format!(
                        "{} · Mapeado · {:.0}% en la prueba del mapa",
                        module.title(),
                        100. * score
                    ));
                }
            }
            return self.plugins_ui(ui, ctx, busy).or(action);
        }
        let Some(api) = self.cloud.api.clone() else {
            if busy {
                ui.spinner();
                if ui.button("Cancelar").clicked() {
                    self.cloud.pending = None;
                    self.cloud.status.clear();
                }
            } else {
                self.login_ui(ui, ctx);
            }
            return action;
        };
        if let Some(closing) = self.cloud.closing
            && (self.cloud.failed || !closing.version || !whole)
        {
            ui.add_space(16.);
            let title = self.song.title.trim();
            let title = if title.is_empty() {
                "Sin título"
            } else {
                title
            };
            if !self.cloud.failed {
                ui.label(format!("Guardando «{title}»…"));
                ui.spinner();
                return action;
            }
            ui.label(format!("No se pudo guardar «{title}»."));
            ui.horizontal(|ui| {
                if ui.button("Intentar otra vez").clicked() {
                    action = Some(Action::Retry);
                }
                // Such as when it changed in the cloud meanwhile: nothing is lost.
                if ui.button("Guardar como nueva y seguir").clicked() {
                    action = Some(Action::Copy);
                }
                if ui.button("Seguir sin guardar").clicked() {
                    action = Some(Action::Discard);
                }
                if ui.button("Volver al studio").clicked() {
                    (self.cloud.leaving, self.cloud.ready) = (None, None);
                    self.cloud.back_to_song();
                }
            });
            return action;
        }
        if !self.cloud.whole_page() {
            self.toolbar_ui(ui, ctx, busy, &mut action);
        }
        if let Some(name) = &mut self.cloud.new_folder {
            let mut done = None;
            ui.horizontal(|ui| {
                ui.label("Nombre de la carpeta");
                ui.text_edit_singleline(name);
                if ui.button("Crear").clicked() && !name.trim().is_empty() {
                    done = Some(Some(name.trim().to_owned()));
                }
                if ui.button("Cancelar").clicked() {
                    done = Some(None);
                }
            });
            if let Some(created) = done {
                self.cloud.new_folder = None;
                if let Some(name) = created {
                    let folder = self.cloud.folder.clone();
                    let api = api.clone();
                    self.cloud.start(ctx, move || {
                        api.create_folder(&name, &folder)?;
                        api.library(&folder)
                            .map(|list| Reply::Library(folder, list))
                    });
                    return action;
                }
            }
        }
        if !whole {
            ui.separator();
        }
        if self.cloud.tab == Tab::Plugins {
            return self.plugins_ui(ui, ctx, busy).or(action);
        }
        if self.cloud.on_page() {
            self.cloud.page_ui(ui);
            return action;
        }
        if busy && self.cloud.library.is_none() {
            ui.spinner();
            return action;
        }
        if self.cloud.library.as_ref().is_some_and(|l| l.drive) {
            ui.label("La nube no responde: estás en tu Google Drive. Lo que hagas se guarda ahí y pasa a tu cuenta cuando vuelva. Los sonidos, beats y plugins de tu cuenta vuelven con ella.");
            if api.drive_only() && ui.button("Entrar con mi usuario").clicked() {
                self.cloud.start(ctx, || Ok::<_, String>(Reply::Logout));
                return action;
            }
        }
        let picked = self.rows_ui(ui);
        if busy {
            return action;
        }
        match picked {
            Some(Picked::Folder(folder)) => self.cloud.list(ctx, folder),
            Some(Picked::Song(id)) => self.cloud.open_song(ctx, id),
            Some(Picked::Sound(name, hash)) => {
                self.cloud.start(ctx, move || {
                    api.sound(&hash).map(|data| Reply::Sound(name, data))
                });
                self.cloud.status = "Descargando…".into();
            }
            None => {}
        }
        action
    }

    fn toolbar_ui(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        busy: bool,
        action: &mut Option<Action>,
    ) {
        ui.horizontal(|ui| {
            for (tab, label) in [
                (Tab::Projects, "Proyectos"),
                (Tab::Sounds, "Sonidos"),
                (Tab::Beats, "Beats"),
                (Tab::Plugins, "Plugins"),
                (Tab::Shared, "Compartido"),
            ] {
                if ui.selectable_label(self.cloud.tab == tab, label).clicked() && !busy {
                    self.cloud.show_tab(ctx, tab);
                }
            }
            let asked = match self.cloud.asked {
                0 => "Solicitudes".to_owned(),
                n => format!("Solicitudes ({n})"),
            };
            let on = self.cloud.tab == Tab::Requests;
            if ui.selectable_label(on, asked).clicked() && !busy {
                self.cloud.show_tab(ctx, Tab::Requests);
            }
            if self.cloud.tab.is_page() {
                return;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_enabled_ui(!busy, |ui| {
                    if self.cloud.tab == Tab::Projects {
                        ui.menu_button("+ Nuevo", |ui| {
                            if ui.button("Canción nueva").clicked() {
                                *action = Some(Action::New);
                                ui.close();
                            }
                            if ui.button("Canción desde un beat").clicked() {
                                *action = Some(Action::Beat);
                                ui.close();
                            }
                            if ui.button("Carpeta nueva").clicked() {
                                self.cloud.new_folder = Some(String::new());
                                ui.close();
                            }
                        });
                    }
                    if ui.button("⟳").on_hover_text("Actualizar").clicked() {
                        if self.cloud.tab == Tab::Plugins {
                            plugins::rescan_folders(&self.settings.plugin_folders, false);
                        }
                        let folder = self.cloud.folder.clone();
                        self.cloud.list(ctx, folder);
                    }
                    egui::ComboBox::from_id_salt("cloud sort")
                        .selected_text(match self.cloud.sort {
                            Sort::Recent => "Recientes",
                            Sort::Name => "Nombre",
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.cloud.sort, Sort::Recent, "Recientes");
                            ui.selectable_value(&mut self.cloud.sort, Sort::Name, "Nombre");
                        });
                });
            });
        });
    }

    /// The open folder's path, folders, songs and sounds; what was clicked.
    fn rows_ui<'a>(&'a self, ui: &mut egui::Ui) -> Option<Picked> {
        let list = self.cloud.library.as_ref()?;
        let mut picked = None;
        if !self.cloud.folder.is_empty() && self.cloud.folder != "shared" {
            ui.horizontal(|ui| {
                let top = if self.cloud.tab == Tab::Shared {
                    "shared"
                } else {
                    ""
                };
                if ui.button("‹").clicked() {
                    let up = list.path.iter().rev().nth(1).map(|f| f.id.clone());
                    picked = Some(Picked::Folder(up.unwrap_or_else(|| top.into())));
                }
                for folder in &list.path {
                    if ui.link(&folder.name).clicked() {
                        picked = Some(Picked::Folder(folder.id.clone()));
                    }
                    ui.label("›");
                }
            });
        }
        let sorted = |items: &'a [Item]| -> Vec<&'a Item> {
            let mut items: Vec<&Item> = items.iter().collect();
            match self.cloud.sort {
                Sort::Recent => items.sort_by_key(|b| std::cmp::Reverse(b.updated)),
                Sort::Name => items.sort_by_key(|a| a.name.to_lowercase()),
            }
            items
        };
        let (folders, songs, sounds) = (
            sorted(&list.folders),
            sorted(&list.songs),
            sorted(&list.sounds),
        );
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.set_width(ui.available_width());
            if folders.is_empty() && songs.is_empty() && sounds.is_empty() {
                ui.label("Aquí no hay nada todavía.");
            }
            let row = |ui: &mut egui::Ui, icon: &str, item: &Item| {
                let owner = (item.owner.as_deref())
                    .filter(|o| *o != self.cloud.account)
                    .map(|o| format!("  ·  @{o}"))
                    .unwrap_or_default();
                let text = format!("{icon}  {}{owner}    {}", item.name, when(item.updated));
                let button =
                    egui::Button::new(text).min_size(egui::vec2(ui.available_width(), 32.));
                ui.add(button).clicked()
            };
            for item in folders {
                if row(ui, "📁", item) {
                    picked = Some(Picked::Folder(item.id.clone()));
                }
            }
            for item in songs {
                if row(ui, "🎵", item) {
                    picked = Some(Picked::Song(item.id.clone()));
                }
            }
            for item in sounds {
                if row(ui, "🔊", item)
                    && let Some(hash) = &item.hash
                {
                    picked = Some(Picked::Sound(item.name.clone(), hash.clone()));
                }
            }
        });
        picked
    }

    /// The Plugins tab: `Imitar plugin de PC`, what friends ask for, and the instruments recorded so far.
    fn plugins_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, busy: bool) -> Option<Action> {
        let mut action = None;
        self.bank_ui(ui);
        let free = self.cloud.banking.is_none() && self.cloud.api.is_some();
        if let Some(search) = &mut self.cloud.picking {
            let mut close = false;
            ui.horizontal(|ui| {
                close = ui.button("‹").clicked();
                ui.label("¿Cuál quieres imitar?");
                let hint = egui::TextEdit::singleline(search).hint_text("Buscar");
                ui.add(hint);
            });
            let wanted = search.trim().to_lowercase();
            let list: Vec<_> = (plugins::available().into_iter())
                .filter(|p| {
                    format!("{} {}", p.name, p.vendor)
                        .to_lowercase()
                        .contains(&wanted)
                })
                .collect();
            egui::ScrollArea::vertical().show(ui, |ui| {
                if list.is_empty() {
                    ui.label(match plugins::scanning() {
                        true => "Buscando los plugins de esta PC…",
                        false => "No hay plugins con ese nombre.",
                    });
                }
                for p in list {
                    let effect = match p.kind {
                        PluginKind::Instrument => "",
                        PluginKind::Effect => " · Mapear efecto",
                    };
                    let text = format!("{}    {} · {}{effect}", p.name, p.vendor, p.format);
                    let instrument = p.kind == PluginKind::Instrument;
                    ui.horizontal(|ui| {
                        let banks = if instrument { BANK_BUTTONS } else { 0. };
                        let size = egui::vec2(ui.available_width() - banks, 32.);
                        let button = egui::Button::new(text).truncate();
                        if ui.add_sized(size, button).clicked() {
                            action = Some(match instrument {
                                true => Action::Imitate(p.uid.clone(), None),
                                false => Action::ImitateEffect(p.uid.clone()),
                            });
                        }
                        if !instrument {
                            return;
                        }
                        // By categories where the page is, which lists them.
                        let picks = self.cloud.in_page();
                        let label = if picks {
                            "Escoger categorías"
                        } else {
                            "Todos sus presets"
                        };
                        let button = egui::Button::new(label).min_size(egui::vec2(0., 32.));
                        let hint = "Graba sus presets uno tras otro y los sube a tu cuenta";
                        if ui.add_enabled(free, button).on_hover_text(hint).clicked() {
                            action = Some(Action::Bank(p.uid.clone()));
                        }
                    });
                }
            });
            if close || action.is_some() {
                self.cloud.picking = None;
            }
            return action;
        }
        ui.horizontal(|ui| {
            if ui.button("Mapear o grabar plugin").clicked() {
                self.cloud.picking = Some(String::new());
            }
            if ui
                .button("+ Instalar")
                .on_hover_text("Un VST3, VST o CLAP que descargaste, o su instalador")
                .clicked()
            {
                action = Some(Action::Install);
            }
            if ui
                .checkbox(&mut self.settings.record_plugins, "Grabar mientras uso")
                .on_hover_text(
                    "Un plugin que usas en una canción se graba solo, sin parar la música",
                )
                .changed()
            {
                self.settings_unflushed = true;
            }
        });
        if let Some((name, done)) = self.capturing() {
            ui.label(format!("Grabando «{name}» {:.0}%", 100. * done));
        }
        // Looked at only while something is on its way.
        let sending = self.cloud.sending();
        let waiting = if sending { waiting() } else { Vec::new() };
        let mut declined = None;
        if self.cloud.in_page() {
            // The page is over the rest of the window: what only the Mac knows goes above it.
            (action, declined) = self.asked_ui(ui, busy, &waiting, action);
            self.cloud.page_ui(ui);
        } else if let Some(list) = &self.cloud.plugins {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.set_width(ui.available_width());
                (action, declined) = self.asked_ui(ui, busy, &waiting, action.take());
                self.recorded_ui(ui, list, waiting.is_empty());
            });
        } else if busy {
            ui.spinner();
        }
        if let Some(id) = declined
            && let Some(api) = self.cloud.api.clone()
        {
            self.cloud
                .start(ctx, move || api.decline(&id).map(|()| Reply::Declined));
        }
        action
    }

    /// What friends ask for, and the recordings on their way: `action`, or the one picked, and a request said no to.
    fn asked_ui(
        &self,
        ui: &mut egui::Ui,
        busy: bool,
        waiting: &[PathBuf],
        mut action: Option<Action>,
    ) -> (Option<Action>, Option<String>) {
        let mut declined = None;
        for asked in (self.cloud.plugins.iter())
            .flat_map(|list| &list.requests)
            .filter(|r| r.received == 1)
        {
            ui.horizontal(|ui| {
                ui.label(format!("@{} pide {}", asked.username, asked.plugin));
                let installed = (plugins::available().into_iter())
                    .find(|p| p.kind == PluginKind::Instrument && p.name == asked.plugin);
                let record = egui::Button::new("Grabar y pasárselo");
                if ui.add_enabled(installed.is_some(), record).clicked()
                    && let Some(plugin) = installed
                {
                    action = Some(Action::Imitate(plugin.uid, Some(asked.clone())));
                }
                if ui.add_enabled(!busy, egui::Button::new("No")).clicked() {
                    declined = Some(asked.id.clone());
                }
            });
            if !asked.note.is_empty() {
                ui.label(format!("“{}”", asked.note));
            }
            ui.separator();
        }
        for folder in waiting {
            if let Some(name) = Captured::name(folder) {
                ui.label(format!("🎹  {name}    Subiendo a tu cuenta…"));
            }
        }
        (action, declined)
    }

    /// The plugins recorded so far, where the library's own page cannot show them.
    fn recorded_ui(&self, ui: &mut egui::Ui, list: &Plugins, idle: bool) {
        if list.plugins.is_empty() && idle {
            ui.label("Aquí salen los plugins que grabes. Suenan en el celular sin el plugin.");
        }
        // A plugin's presets go under it.
        let mut plugins: Vec<_> = list.plugins.iter().collect();
        // A copy of the user's own plugin is listed as one, though it is a preset where it plays.
        let shown = |p: &api::Plugin| match p.name.strip_prefix("Copia de mi ") {
            Some(what) if p.source == "Skatotune" => format!("{} - Copia de {what}", p.source),
            _ => p.source.clone(),
        };
        plugins.sort_by_key(|p| shown(p).to_lowercase());
        let mut last = None;
        for p in plugins {
            let source = shown(p).to_lowercase();
            if last.as_ref() != Some(&source) {
                ui.strong(format!("🎹  {}", shown(p)));
                last = Some(source);
            }
            let owner = match p.owner == self.cloud.account {
                true => String::new(),
                false => format!("  ·  @{}", p.owner),
            };
            let percent = (p.percent)
                .and_then(|percent| Alike::says(percent, p.measured.as_deref()))
                .map_or(String::new(), |says| format!("  ·  {says}"));
            ui.label(format!(
                "        {}{percent}{owner}  ·  Listo en el celular",
                p.name
            ));
        }
    }

    /// Maps plugin `uid` on a workbench of its own, once no song is open: none of the user's has it on a track.
    fn imitate(&mut self, ctx: &egui::Context, uid: &str, request: Option<Request>) {
        self.cloud.home = true;
        self.cloud.leaving = Some(Action::Imitate(uid.to_owned(), request));
        self.cloud_leave(ctx);
    }

    /// Puts plugin `uid` on a track of the workbench with its window open, for the user to find the sound to record.
    fn set_workbench(&mut self, ctx: &egui::Context, uid: &str, request: Option<Request>) {
        if let Some((channel, name)) = self.plugin_track(ctx, uid, ChannelKind::Instrument) {
            self.cloud.imitating = Some(Imitating {
                channel,
                plugin: name.clone(),
                // One that only the user can name has no name until then.
                name: request.as_ref().map(|_| name).unwrap_or_default(),
                request,
                says: plugins::opening(uid)
                    .is_ok_and(|(open, ..)| plugins::mapping::bank::says_preset(&open.id)),
                last: String::new(),
            });
        }
    }

    fn imitate_effect(&mut self, ctx: &egui::Context, uid: &str) {
        match plugins::mapping_module(uid) {
            Ok(module) => self.start_mapping(module, None),
            Err(why) => self.files.message = Some(vec!["No se pudo abrir el efecto".into(), why]),
        }
        ctx.request_repaint();
    }

    /// A new track of `kind` named after plugin `uid`, which is on it with its window open: the track's id and name.
    fn plugin_track(
        &mut self,
        ctx: &egui::Context,
        uid: &str,
        kind: ChannelKind,
    ) -> Option<(i32, String)> {
        let mut song = self.song.clone();
        let at = song.channels.len();
        let Some(index) = song.insert_channel(at, kind) else {
            self.files.flash("Esta canción ya no acepta más pistas");
            return None;
        };
        let channel = &mut song.channels[index];
        let id = channel.id;
        let end = channel.rack.modules.len();
        let module = match plugins::add(&mut channel.rack, id, uid, end) {
            Ok(module) => module,
            Err(why) => {
                // Told where the user is: the library stays open.
                self.files.message = Some(vec!["No se pudo abrir ese plugin".into(), why]);
                return None;
            }
        };
        let title = (channel.rack.modules.iter())
            .find(|m| m.instance_id == module)
            .map_or("Plugin", |m| m.title())
            .to_owned();
        channel.name = title.clone();
        self.song = song;
        self.selected_channel = index;
        self.song_edited(SongEdit::Final, 0);
        let _ = plugins::show_editor(id, module, true);
        ctx.request_repaint();
        Some((id, title))
    }

    /// Over the song: what is being recorded of it, and what goes to the account.
    fn recording_ui(&self, ctx: &egui::Context) {
        let line = match self.capturing() {
            Some((name, done)) => format!("Grabando «{name}» {:.0}%", 100. * done),
            None if self.cloud.uploading.is_some() => {
                "Subiendo a tu cuenta el plugin grabado…".into()
            }
            None => return,
        };
        egui::Area::new("imitar plugin".into())
            .anchor(egui::Align2::CENTER_TOP, [0., 8.])
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    // The area is as wide as what it last showed, which may be nothing: a line stays one.
                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                    ui.label(line);
                });
            });
    }

    /// The workbench where a plugin is mapped: a screen of its own, over all but the piano to play it with.
    fn workbench_ui(&mut self, ctx: &egui::Context) {
        let recording = self.capturing().map(|(name, done)| (name.to_owned(), done));
        let mut answer = None;
        let mut picked = None;
        let screen = ctx.content_rect();
        let piano = match self.main_screen.panel_hidden {
            true => 0.,
            false => self.main_screen.panel.unwrap_or(0.),
        };
        let screen = screen.with_max_y((screen.bottom() - piano).max(screen.top() + 200.));
        egui::Area::new("mapear plugin".into())
            .fixed_pos(screen.min)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                let Some(at) = &mut self.cloud.imitating else {
                    return;
                };
                let frame = egui::Frame::new()
                    .fill(ui.visuals().panel_fill)
                    .inner_margin(16.);
                frame.show(ui, |ui| {
                    ui.set_min_size(screen.size() - egui::vec2(32., 32.));
                    ui.set_max_size(screen.size() - egui::vec2(32., 32.));
                    ui.horizontal(|ui| {
                        if ui.button("‹ Plugins").clicked() {
                            answer = Some(false);
                        }
                        ui.heading(format!("Mapear {}", at.plugin));
                    });
                    ui.separator();
                    ui.add_space(8.);
                    if let Some(asked) = &at.request {
                        ui.label(format!("@{}: “{}”", asked.username, asked.note));
                    }
                    ui.label(if at.says && at.request.is_none() {
                        "Elige el preset en el plugin y toca Mapear. El nombre se pone solo."
                    } else {
                        "Elige el preset en el plugin y escribe su nombre aquí."
                    });
                    ui.add_space(8.);
                    if at.request.is_some() {
                        ui.horizontal(|ui| {
                            ui.add(egui::TextEdit::singleline(&mut at.name).desired_width(220.));
                            if ui.button("Grabar").clicked() {
                                answer = Some(true);
                            }
                            if ui.button("Cancelar").clicked() {
                                answer = Some(false);
                            }
                        });
                        return;
                    }
                    let free = recording.is_none() && (at.says || !at.name.trim().is_empty());
                    ui.horizontal(|ui| {
                        let hint = if at.says {
                            "Otro nombre, si quieres"
                        } else {
                            "Nombre del preset"
                        };
                        ui.add(
                            egui::TextEdit::singleline(&mut at.name)
                                .hint_text(hint)
                                .desired_width(220.),
                        );
                        let button = egui::Button::new("Mapear este preset");
                        if ui.add_enabled(free, button).clicked() {
                            picked = Some(true);
                        }
                        if ui.button("Listo").clicked() {
                            answer = Some(false);
                        }
                    });
                    let named = recording.is_none() && !at.name.trim().is_empty();
                    let knobs = ui
                        .add_enabled(named, egui::Button::new("Mapear sus perillas").small())
                        .on_hover_text(
                            "Copia el sonido con perillas que se mueven, en vez de grabarlo",
                        );
                    if knobs.clicked() {
                        picked = Some(false);
                    }
                    ui.add_space(8.);
                    if let Some((name, done)) = &recording {
                        ui.label(format!("Mapeando «{name}» {:.0}%", 100. * done));
                    } else if !at.last.is_empty() {
                        ui.label(format!(
                            "«{}» ya está mapeado. Puedes elegir otro.",
                            at.last
                        ));
                    }
                });
            });
        match (picked, &self.cloud.imitating) {
            (Some(true), _) => return self.map_picked(),
            (Some(false), Some(at)) => {
                let (channel, name) = (at.channel, at.name.clone());
                return self.map_one_preset(channel, &name);
            }
            _ => {}
        }
        let Some(record) = answer else { return };
        if record && self.recording.is_some() {
            return self
                .files
                .flash("Ya se está grabando otro. Espera a que termine.");
        }
        let Some(at) = self.cloud.imitating.take() else {
            return;
        };
        let found = self.song.channels.iter().position(|c| c.id == at.channel);
        if let Some(index) = found.filter(|_| record) {
            if !at.name.trim().is_empty() {
                self.song.channels[index].name = at.name.trim().into();
                self.song_edited(SongEdit::Param, 0);
            }
            let whose = at.request.map_or(Whose::Menu, |r| Whose::Friend(r.id));
            self.capture(index, whose);
        }
        // Back to where the plugin was picked, with nothing left of the workbench. What is being recorded goes on.
        self.blank(ctx);
    }

    /// `Mapear este preset`: the preset the plugin's window is in is recorded as one of a bank is, and another can be
    /// picked after it.
    fn map_picked(&mut self) {
        let Some(at) = &self.cloud.imitating else {
            return;
        };
        let (id, typed) = (at.channel, at.name.trim().to_owned());
        let Some(index) = self.song.channels.iter().position(|c| c.id == id) else {
            self.cloud.imitating = None;
            return self.files.flash("La pista ya no existe");
        };
        // What its window shows now, which the song may not have yet.
        let channel = &mut self.song.channels[index];
        plugins::store_copy_states(id, &mut channel.rack.modules);
        let (said, category) = (channel.rack.modules.iter())
            .filter_map(|m| m.file.plugin.as_deref())
            .find_map(|p| {
                let told = plugins::mapping::bank::preset_in(&p.id, &p.state);
                told.or_else(|| Some((p.preset()?, None)))
            })
            .map_or((None, None), |(name, category)| (Some(name), category));
        let name = match typed.is_empty() {
            true => said.unwrap_or_default(),
            false => typed,
        };
        if name.is_empty() {
            return self.files.flash("Escribe el nombre del preset");
        }
        channel.name = name.clone();
        self.song_edited(SongEdit::Param, 0);
        self.capture(index, Whose::Picked(category));
        if let Some(at) = &mut self.cloud.imitating {
            at.name.clear();
            at.last = name;
        }
    }

    /// "+ Instalar": copies the picked plugin to the user's plugin folder and looks for it; an installer opens with the
    /// system's.
    fn install_plugin(&mut self) {
        let dialog = rfd::FileDialog::new().set_title("Elige el plugin");
        // A bundle is a folder to a Mac that does not know its format yet.
        #[cfg(target_os = "macos")]
        let picked = dialog.pick_file_or_folder();
        #[cfg(not(target_os = "macos"))]
        let picked = dialog.pick_file();
        let Some(path) = picked else { return };
        #[cfg(target_os = "macos")]
        if (path.extension())
            .is_some_and(|e| e.eq_ignore_ascii_case("pkg") || e.eq_ignore_ascii_case("dmg"))
        {
            self.cloud.status = match std::process::Command::new("open").arg(&path).spawn() {
                Ok(_) => "Sigue el instalador y al terminar toca Actualizar".into(),
                Err(err) => err.to_string(),
            };
            return;
        }
        self.cloud.status = match plugins::scan::install(&path, &plugins::scan::home) {
            Ok(names) => {
                plugins::rescan_folders(&self.settings.plugin_folders, false);
                format!("Instalado: {}", names.join(", "))
            }
            Err(err) => err,
        };
    }

    /// A new song holding a picked beat on a new audio track at bar 1, saved to the cloud by the autosave.
    fn song_from_beat(&mut self, ctx: &egui::Context) {
        let exts = ["wav", "flac", "mp3", "ogg", "m4a", "aif", "aiff"];
        let Some(path) = rfd::FileDialog::new()
            .set_title("Elige el beat")
            .add_filter("Audio", &exts)
            .pick_file()
        else {
            return;
        };
        let Some(song) = self.files.replace(Replace::New) else {
            self.cloud.status = "Guarda o descarta los cambios del proyecto abierto primero".into();
            self.cloud.home = false;
            return;
        };
        self.song = song;
        if let Some(stem) = path.file_stem() {
            self.song.title = stem.to_string_lossy().into_owned();
        }
        self.song_replaced(ctx);
        self.cloud.unsaved_new = true;
        self.cloud.home = false;
        let file = egui::DroppedFile {
            path: Some(path),
            ..Default::default()
        };
        // Kept in My Samples, then placed as a dropped file is: a new audio channel, its clip at the playhead (bar 1).
        if let Some(kept) = self.files.keep_dropped(&file) {
            crate::ui::file_drag::send(ctx, vec![kept]);
        }
    }

    fn open_ready(&mut self, ctx: &egui::Context) {
        let Some((meta, name, bytes)) = self.cloud.ready.take() else {
            return;
        };
        self.cloud.detached();
        // Made in the library: nothing was saved in it yet.
        let opened = match bytes.is_empty() {
            true => self.files.replace(Replace::New).map(|mut song| {
                song.title = meta.name.clone();
                (song, true)
            }),
            false => self.files.open_cloud(name, bytes),
        };
        match opened {
            Some((song, complete)) => {
                self.song = song;
                self.song_replaced(ctx);
                if let Some((id, path)) = self.cloud.preset_into.take()
                    && id == meta.id
                {
                    self.files.use_plugin(path);
                }
                if let Some((id, beat)) = self.cloud.beat_into.take()
                    && id == meta.id
                {
                    self.cloud.beats.push(beat);
                }
                #[cfg(target_os = "macos")]
                if let Some((id, voice)) = self.cloud.voice_into.take()
                    && id == meta.id
                {
                    crate::app::panels::voice(voice);
                }
                // Only a song that opened whole saves back: a failed or partial open never overwrites the cloud's.
                if complete {
                    self.cloud.bound = Some(meta);
                    self.cloud.lived = false;
                    self.cloud.had_clips = has_clips(&self.song);
                } else {
                    self.cloud.status =
                        "La canción no se abrió completa: no se guardará sola en la nube".into();
                }
                self.cloud.home = false;
                self.cloud.last_save = ctx.input(|i| i.time);
            }
            None => self.cloud.status = "No se pudo abrir el proyecto".into(),
        }
    }

    /// Does what waits ([`Cloud::leaving`]) once no song is open: one that is closes first ([`Self::close_song`]).
    fn cloud_leave(&mut self, ctx: &egui::Context) {
        if self.cloud.leaving.is_none() {
            return;
        }
        if self.cloud.closing.is_none() && (self.cloud.has_song() || self.files.modified()) {
            self.cloud.closing = Some(Closing {
                version: true,
                ..Closing::default()
            });
        }
        if self.cloud.closing.is_some() {
            return ctx.request_repaint();
        }
        match self.cloud.leaving.take() {
            Some(Action::Open) => self.open_ready(ctx),
            Some(Action::New) => {
                if let Some(song) = self.files.replace(Replace::New) {
                    self.song = song;
                    self.song_replaced(ctx);
                    self.cloud.unsaved_new = true;
                }
                self.cloud.home = false;
            }
            Some(Action::Beat) => self.song_from_beat(ctx),
            Some(Action::Imitate(uid, request)) => self.set_workbench(ctx, &uid, request),
            Some(Action::FromBeats(name, beat)) => {
                if let Some(song) = self.files.replace(Replace::New) {
                    self.song = song;
                    self.song.title = name;
                    self.song_replaced(ctx);
                    self.cloud.unsaved_new = true;
                    self.cloud.beats.push(beat);
                }
                self.cloud.home = false;
            }
            Some(Action::FromPlugin(name, path)) => {
                if let Some(song) = self.files.replace(Replace::New) {
                    self.song = song;
                    self.song.title = name;
                    self.song_replaced(ctx);
                    self.cloud.unsaved_new = true;
                    self.files.use_plugin(path);
                }
                self.cloud.home = false;
            }
            _ => {}
        }
    }

    /// The open song saves as a new one of the cloud from now on.
    fn keep_as_new(&mut self) {
        if self.cloud.bound.take().is_some() {
            self.song.title = format!("{} (copia)", self.song.title.trim());
        }
        (self.cloud.unsaved_new, self.cloud.failed) = (true, false);
    }

    /// The list of the studio's `⋯`: how the song's save goes and who else is here, then the way out, Discord, `Exportar`
    /// and `Ajustes`. A tap anywhere else closes it.
    fn studio_options(&mut self, ctx: &egui::Context) {
        let open = egui::Id::new(crate::ui::main_screen::STUDIO_OPTIONS);
        let id = egui::Id::new("studio options list");
        // Shown from the frame after the tap that opened it, so that tap does not close it.
        let was = egui::Id::new("studio options shown");
        if !ctx.data(|d| d.get_temp(open).unwrap_or(false)) {
            ctx.data_mut(|d| d.remove::<bool>(was));
            return;
        }
        let (mut leave, mut export, mut settings) = (false, false, false);
        let mut done = false;
        let screen = ctx.content_rect();
        let list = egui::Area::new(id)
            .anchor(egui::Align2::RIGHT_TOP, [-12., 64.])
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style())
                    .inner_margin(12.)
                    .show(ui, |ui| {
                        ui.set_width(200_f32.min(screen.width() - 48.));
                        ui.spacing_mut().item_spacing.y = 8.;
                        let state = self.save_state();
                        if !state.is_empty() {
                            ui.label(state);
                        }
                        let others = self.others_here();
                        if !others.is_empty() {
                            ui.label("Contigo en esta canción:");
                            for (name, color) in others {
                                ui.colored_label(color, format!("● {name}"));
                            }
                        }
                        ui.with_layout(
                            egui::Layout::top_down_justified(egui::Align::Center),
                            |ui| {
                                leave = ui.button("‹ Salir").clicked();
                                export = ui.button("Exportar").clicked();
                                settings = ui.button("Ajustes").clicked();
                                #[cfg(any(target_os = "macos", target_os = "linux"))]
                                {
                                    done = self.discord.button(ui);
                                }
                            },
                        );
                    });
            })
            .response;
        let shown =
            ctx.data_mut(|d| std::mem::replace(d.get_temp_mut_or_default::<bool>(was), true));
        // Any tap ends it: on a button, which did its work, or beside the list; words on the list do nothing.
        let (tapped, at) = ctx.input(|i| (i.pointer.any_click(), i.pointer.interact_pos()));
        let beside = at.is_some_and(|p| !list.rect.contains(p));
        let escape = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        done |= leave || export || settings;
        if done || shown && (tapped && beside || escape) {
            ctx.data_mut(|d| {
                d.remove::<bool>(open);
                d.remove::<bool>(was);
            });
        }
        if leave {
            self.leave_studio(ctx);
        } else if export {
            self.open_export();
        } else if settings {
            self.open_settings();
        }
    }

    /// `‹ Salir`: the library at once, with the song closing behind it.
    fn leave_studio(&mut self, ctx: &egui::Context) {
        self.cloud.home = true;
        self.cloud.tab = Tab::Projects;
        self.cloud.closing = Some(Closing {
            version: true,
            ..Closing::default()
        });
        if let Some(song) = self.cloud.bound.as_ref().filter(|s| s.drive.is_none()) {
            let id = song.id.clone();
            self.cloud.show_project(&id);
        }
        let folder = self.cloud.folder.clone();
        self.cloud.list(ctx, folder);
        ctx.request_repaint();
    }

    /// Each frame while the open song closes: it stops, its last changes go to the cloud, they become a version, and
    /// it is gone. One that cannot be saved stays, and the library asks.
    fn close_song(&mut self, ctx: &egui::Context) {
        let Some(closing) = &mut self.cloud.closing else {
            return;
        };
        let (version, hushed) = (
            closing.version,
            std::mem::replace(&mut closing.hushed, true),
        );
        if !hushed {
            self.hush();
            self.main_screen.playing = false;
            self.audio.send(AudioCommand::Stop);
            self.stop_notes();
            self.audio.send(AudioCommand::ResetSound);
            // A take under way ends in the next frame, and is saved.
            return ctx.request_repaint();
        }
        if self.recorder.is_some() {
            return ctx.request_repaint();
        }
        // Signed out, it waits here.
        if self.cloud.api.is_none() || self.cloud.saving.is_some() {
            return;
        }
        if let Some(made) = &self.cloud.versioning {
            if matches!(made.try_recv(), Err(TryRecvError::Empty)) {
                return;
            }
            return self.song_closed(ctx);
        }
        let Some(stays) = self.leave_room(ctx) else {
            return;
        };
        if self.files.modified() {
            if self.cloud.failed {
                return;
            }
            if !self.cloud.saves() {
                // Of this Mac, or only shared to read: the user's own copy goes to the cloud, and nothing is asked.
                self.keep_as_new();
            }
            return self.cloud_save(ctx, false);
        }
        // The last one to leave makes the version.
        let song = (self.cloud.bound.as_ref())
            .filter(|s| version && !stays && s.access != "read" && s.drive.is_none());
        if let Some(id) = song.map(|s| s.id.clone()) {
            self.cloud.versioning = self.cloud.ask(ctx, move |api| {
                if let Err(err) = api.keep_version(&id) {
                    eprintln!("version: {err}");
                }
                id
            });
            return;
        }
        self.song_closed(ctx);
    }

    /// The song that was closing is in the cloud: nothing is open any more.
    fn song_closed(&mut self, ctx: &egui::Context) {
        (self.cloud.closing, self.cloud.versioning) = (None, None);
        // Out of the room before the editor has another song, or the others would get it.
        self.cloud.room = None;
        let left = self.cloud.bound.take();
        // The one that comes next may be here already, or on its way.
        let ready = self.cloud.ready.take();
        let opening = self.cloud.pending.is_some() && self.cloud.status.starts_with(OPENING);
        self.blank(ctx);
        self.cloud.ready = ready;
        if opening {
            self.cloud.request_generation = self.cloud.generation;
        }
        if self.cloud.status_is_quiet() && !opening {
            self.cloud.status.clear();
        }
        if let Some(song) = left.filter(|s| s.drive.is_none()) {
            self.cloud.page_left(&song.id);
        }
        self.cloud.hearing.soon();
        ctx.request_repaint();
    }

    /// The editor holds nothing of anybody's.
    fn blank(&mut self, ctx: &egui::Context) {
        self.files.saved();
        if let Some(song) = self.files.replace(Replace::New) {
            self.song = song;
            self.song_replaced(ctx);
        }
    }

    /// While the cloud is away the library is the Drive's: the cloud is asked for again now and then.
    fn look_for_cloud(&mut self, ctx: &egui::Context) {
        if !self.cloud.page_away || !self.cloud.home || self.cloud.pending.is_some() {
            return;
        }
        let now = ctx.input(|i| i.time);
        if now < self.cloud.away_until {
            let left = self.cloud.away_until - now;
            return ctx.request_repaint_after(std::time::Duration::from_secs_f64(left));
        }
        self.cloud.away_until = now + AWAY_SECS;
        if self.cloud.tab == Tab::Projects {
            let folder = self.cloud.folder.clone();
            self.cloud.list(ctx, folder);
        }
    }

    /// Whether the library's page is all there is to see.
    fn only_page(&self) -> bool {
        let cloud = &self.cloud;
        cloud.whole_page()
            && cloud.tab != Tab::Plugins
            && cloud.status_is_quiet()
            && self.mappings.is_empty()
            && !cloud.closing.is_some_and(|c| cloud.failed || !c.version)
    }

    /// Whether the studio is out of sight, and nothing typed or played is for it.
    pub(super) fn covered(&self) -> bool {
        self.cloud.home && self.cloud.imitating.is_none() && self.nav.overlays.is_empty()
    }

    /// Whether a plugin is on the workbench: it has to sound, though nothing of the studio was touched.
    pub(super) fn on_workbench(&self) -> bool {
        self.cloud.imitating.is_some()
    }

    /// The app quits with a song open: that is leaving it. What the cloud does not take in time goes at the next start.
    pub(super) fn close_at_exit(&mut self) {
        if self.cloud.imitating.is_some() {
            return self.files.saved();
        }
        let until = std::time::Instant::now() + EXIT_WAIT;
        let left = || until.saturating_duration_since(std::time::Instant::now());
        // The one under way first, then what changed since.
        for _ in 0..2 {
            if let Some(saving) = self.cloud.saving.take() {
                let Ok(Ok(Reply::Saved(song, _))) = saving.recv_timeout(left()) else {
                    return self.files.song_changed();
                };
                if self.cloud.generation == self.cloud.save_generation {
                    self.cloud.bound = Some(song);
                    self.cloud.unsaved_new = false;
                }
            }
            if self.files.modified() && self.cloud.saves() && !self.others_save() {
                self.cloud_save(&egui::Context::default(), false);
            }
        }
        if self.cloud.saving.is_some() {
            return self.files.song_changed();
        }
        let alone = (self.cloud.room.take()).is_none_or(|room| room.status().here.len() < 2);
        let song = (self.cloud.bound.as_ref())
            .filter(|s| alone && s.access != "read" && s.drive.is_none())
            .map(|s| s.id.clone());
        if self.files.modified() {
            return;
        }
        if let Some(id) = song
            && let Some(api) = self.cloud.api.clone()
        {
            let (sent, made) = channel();
            std::thread::spawn(move || sent.send(api.keep_version(&id).is_ok()));
            let _ = made.recv_timeout(left());
        }
    }

    /// Tells the files which cloud song is open, for the next start to go on with it.
    fn keep_cloud_song(&mut self) {
        let cloud = &self.cloud;
        let known = match &cloud.bound {
            Some(song) => Some((song.id.clone(), song.updated)),
            None => cloud.unsaved_new.then(Default::default),
        };
        if known != self.cloud.known {
            let song = match &self.cloud.bound {
                Some(song) => serde_json::to_string(song).ok(),
                None => known.is_some().then(String::new),
            };
            self.files.set_cloud_song(song);
            self.cloud.known = known;
        }
    }

    /// Whether the open song is in the cloud, in words.
    fn save_state(&self) -> &'static str {
        let cloud = &self.cloud;
        match self.files.modified() {
            _ if cloud.saving.is_some() => "Guardando…",
            true if self.others_save() => "Guardado en la nube",
            true if cloud.saves() && cloud.failed => "No se pudo guardar",
            true if cloud.saves() => "Por guardar…",
            true => "Cambios sin guardar",
            false if cloud.bound.as_ref().is_some_and(|s| s.drive.is_some()) => {
                "Guardado en tu Drive"
            }
            false if cloud.bound.is_some() => "Guardado en la nube",
            false => "",
        }
    }

    /// The window's title: the song and whether it is saved.
    fn show_saved(&mut self, ctx: &egui::Context) {
        let mut title = String::from("YC Studio");
        // In the library no song is open, but for one that is closing.
        let shows = !self.cloud.home || self.cloud.closing.is_some();
        for part in [self.song.title.trim(), self.save_state()] {
            if !shows {
                break;
            }
            if !part.is_empty() {
                title = format!("{title} · {part}");
            }
        }
        for (name, _) in self.others_here() {
            title += &format!(" · {name}");
        }
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        if self.discord.live() {
            title += " · En vivo";
        }
        if title != self.cloud.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.cloud.title = title;
        }
    }

    fn cloud_autosave(&mut self, ctx: &egui::Context) {
        let cloud = &self.cloud;
        if cloud.saving.is_some() || !cloud.saves() || !self.files.modified() || self.others_save()
        {
            return;
        }
        let waited = ctx.input(|i| i.time) - cloud.last_save;
        if waited < AUTOSAVE_SECS {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(AUTOSAVE_SECS - waited));
            return;
        }
        self.cloud_save(ctx, false);
    }

    fn cloud_save(&mut self, ctx: &egui::Context, explicit: bool) {
        self.cloud.last_save = ctx.input(|i| i.time);
        let Some(api) = self.cloud.api.clone() else {
            return;
        };
        let target = self.cloud.bound.clone();
        if self.cloud.saving.is_some() || target.as_ref().is_some_and(|s| s.access == "read") {
            return;
        }
        // A song without clips never replaces one with them, so a blank editor cannot overwrite a cloud song.
        let clips = has_clips(&self.song);
        if !clips && self.cloud.had_clips && target.is_some() {
            self.cloud.failed = true;
            self.cloud.status =
                "La canción quedó vacía: no reemplaza a la que está en la nube".into();
            return;
        }
        let (bytes, sounds) = match self.files.cloud_snapshot(&self.song) {
            Ok(snapshot) => snapshot,
            Err(e) => {
                self.cloud.failed = true;
                self.cloud.status = format!("No se pudo guardar: {e}");
                return;
            }
        };
        let folder = if self.cloud.tab == Tab::Projects {
            self.cloud.folder.clone()
        } else {
            String::new()
        };
        let title = self.song.title.trim().to_owned();
        let name = if title.is_empty() { untitled() } else { title };
        self.files.saved();
        self.cloud.had_clips = clips;
        self.cloud.save_generation = self.cloud.generation;
        let lived = self.lived();
        self.cloud.saving = Some(spawn(ctx, move || {
            api.save(target, folder, name, bytes, sounds, lived.as_deref())
                .map(|song| Reply::Saved(song, explicit))
        }));
    }
}

enum Picked {
    Folder(String),
    Song(String),
    Sound(String, String),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_song_is_named_by_its_time() {
        assert_eq!(untitled_at(0), "Sin título 1 ene 12:00 a. m.");
        assert_eq!(untitled_at(1_798_733_700), "Sin título 31 dic 4:15 p. m.");
    }

    #[test]
    fn a_recorded_plugin_waits_on_disk_until_it_is_uploaded() {
        let dir = std::env::temp_dir().join(format!("yc-uploads-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let files = vec![
            ("Pad.sfz".to_owned(), b"sfz".to_vec()),
            ("Pad/C4.wav".to_owned(), vec![0, 255]),
        ];
        let plugin = Captured {
            name: "Pad".into(),
            source: "Synth".into(),
            alike: Some(Alike::knobs(0.94)),
            files: files.clone(),
            request: None,
            category: Some("Pads".into()),
            identity: Some("vst3 AB".into()),
            itself: true,
            key: Some("ab".into()),
        };
        let folder = plugin.keep(&dir).unwrap();
        let kept = Captured::kept(&folder).unwrap();
        assert_eq!(
            (kept.name.as_str(), kept.alike),
            ("Pad", Some(Alike::knobs(0.94)))
        );
        assert_eq!((kept.source.as_str(), kept.request), ("Synth", None));
        assert_eq!(kept.files, files);
        assert_eq!(kept.category.as_deref(), Some("Pads"));
        assert_eq!(
            (kept.identity.as_deref(), kept.itself),
            (Some("vst3 AB"), true)
        );
        // As the app before banks wrote it.
        let about = r#"["Pad","Synth",94,null,["Pad.sfz","Pad/C4.wav"]]"#;
        std::fs::write(folder.join(ABOUT), about).unwrap();
        let kept = Captured::kept(&folder).unwrap();
        assert_eq!((kept.files, kept.category), (files, None));
        assert_eq!((kept.identity, kept.itself), (None, false));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

/// The library of a server of its own, for the app's tests.
#[cfg(test)]
pub(super) mod trial {
    use super::*;

    impl HoneydewApp {
        pub fn trial_enter(&mut self, ctx: &egui::Context, name: &str) {
            let api = Api::login(name.into(), "12345678".into()).unwrap();
            (self.cloud.started, self.cloud.home) = (true, false);
            self.cloud.signed_in(ctx, api, name.into());
            self.cloud.home = false;
        }
        /// The library's part of a frame, once somebody is in it.
        pub fn trial_frame(&mut self, ctx: &egui::Context) {
            if self.cloud.api.is_some() {
                self.cloud_ui(ctx);
            }
        }
        pub fn trial_new(&mut self) {
            self.cloud.unsaved_new = true;
        }
        pub fn trial_leave(&mut self, ctx: &egui::Context) {
            self.leave_studio(ctx);
        }
        pub fn trial_open(&mut self, ctx: &egui::Context, id: &str) {
            self.cloud.open_song(ctx, id.into());
        }
        pub fn trial_map(&mut self, ctx: &egui::Context, uid: &str) {
            self.imitate(ctx, uid, None);
        }
        /// What is open, and whether anything is still on its way.
        pub fn trial_state(&self) -> (Option<String>, bool, bool) {
            let c = &self.cloud;
            let busy = c.closing.is_some() || c.pending.is_some() || c.saving.is_some();
            let open = c.bound.as_ref().map(|s| s.name.clone());
            (open, c.home, busy || c.leaving.is_some())
        }
    }
}
