//! The cloud library (Biblioteca), the desktop app's start screen as on the web: sign in once, then Proyectos with
//! folders, Sonidos, Compartido and `+ Nuevo`. A song opened from it, or made new in it, saves back to the cloud by
//! itself a few seconds after each change. Requests run off the audio and UI threads.
mod api;
use super::capture::{Captured, Whose};
use super::*;
use crate::plugins::{self, PluginKind};
use api::{Api, Item, Library, Plugins, Request, SongInfo};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

/// How long after the last autosave a changed song waits before the next one.
const AUTOSAVE_SECS: f64 = 15.;

enum Reply {
    Login(Api, String),
    Resumed(Option<(Api, String)>),
    Library(String, Library),
    Plugins(Plugins),
    Open(SongInfo, String, Vec<u8>),
    Sound(String, Vec<u8>),
    Saved(SongInfo, bool),
    /// A recorded plugin is in the account.
    Uploaded(String),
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
    Plugins,
    Shared,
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
    Editor,
    Save,
    /// The installed plugin with this uid on a new track, to be recorded: for a friend's request, if any.
    Imitate(String, Option<Request>),
    /// "+ Instalar": a picked plugin file goes to the user's plugin folder.
    Install,
    /// Our own Autotune on a new track of the open song.
    Autotune,
}

/// `Imitar plugin de PC`: a plugin on a track of its own while the user looks for the sound to record.
struct Imitating {
    channel: i32,
    name: String,
    request: Option<Request>,
    /// An effect's instance id: it is imitated on a voice, not recorded.
    effect: Option<i32>,
}

/// What a frame's replies leave for the app to do.
#[derive(Default)]
struct Polled {
    sound: Option<(String, Vec<u8>)>,
    save_failed: bool,
}

#[derive(Default)]
pub(super) struct Cloud {
    /// The Biblioteca covers the editor.
    home: bool,
    /// The saved session was checked (once, at the start).
    started: bool,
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
    /// Recorded plugins to upload, one at a time.
    uploads: std::collections::VecDeque<Captured>,
    uploading: Option<Pending>,
    /// The cloud song the open project saves to.
    bound: Option<SongInfo>,
    /// The open project was made with `+ Nuevo`: its first autosave creates its cloud song.
    unsaved_new: bool,
    pending: Option<Pending>,
    /// A background save (the library stays usable meanwhile).
    saving: Option<Pending>,
    last_save: f64,
    ready: Option<(SongInfo, String, Vec<u8>)>,
    status: String,
    generation: u64,
    request_generation: u64,
    save_generation: u64,
}

/// Where the session token is kept between launches: the app's own settings folder, readable by this user only.
fn session_path() -> Option<std::path::PathBuf> {
    Some(crate::settings::mcp_token_path()?.with_file_name("cloud-session"))
}

fn load_session() -> Option<String> {
    let token = std::fs::read_to_string(session_path()?).ok()?;
    Some(token.trim().to_owned()).filter(|t| !t.is_empty())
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
        self.bound = None;
        self.unsaved_new = false;
        self.ready = None;
        self.generation = self.generation.wrapping_add(1);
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
        if self.tab == Tab::Plugins {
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

    fn show_tab(&mut self, ctx: &egui::Context, tab: Tab) {
        self.tab = tab;
        self.library = None;
        self.picking = None;
        let folder = if tab == Tab::Shared { "shared" } else { "" };
        self.list(ctx, folder.into());
    }

    fn signed_in(&mut self, ctx: &egui::Context, api: Api, account: String) {
        store_session(Some(api.token()));
        self.api = Some(api);
        self.account = account;
        self.show_tab(ctx, Tab::Projects);
    }

    fn poll(&mut self, ctx: &egui::Context) -> Polled {
        let mut polled = Polled::default();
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
                Ok(Reply::Saved(..) | Reply::Uploaded(_)) => {}
                Ok(Reply::Declined) => self.list(ctx, String::new()),
                Ok(Reply::Logout) => {
                    store_session(None);
                    *self = Self {
                        home: true,
                        started: true,
                        ..Self::default()
                    };
                }
            }
        }
        if let Some(result) = take(&self.uploading) {
            self.uploading = None;
            match result {
                Ok(Reply::Uploaded(name)) => {
                    self.status = format!("«{name}» ya está en tu cuenta, en Plugins");
                    if self.tab == Tab::Plugins && self.pending.is_none() {
                        let status = self.status.clone();
                        self.list(ctx, String::new());
                        self.status = status;
                    }
                }
                Ok(_) => {}
                Err(error) => {
                    self.status = format!(
                        "No se subió un plugin grabado: {error}. Sigue en esta PC, en SoundFont Player > Grabados."
                    );
                }
            }
        }
        if self.uploading.is_none()
            && let Some(api) = self.api.clone()
            && let Some(plugin) = self.uploads.pop_front()
        {
            self.uploading = Some(spawn(ctx, move || {
                let name = plugin.name.clone();
                api.save_plugin(plugin).map(|()| Reply::Uploaded(name))
            }));
        }
        if let Some(result) = take(&self.saving) {
            self.saving = None;
            match result {
                Ok(Reply::Saved(song, explicit)) => {
                    let name = song.name.clone();
                    if self.generation == self.save_generation {
                        self.bound = Some(song);
                        self.unsaved_new = false;
                    }
                    if explicit || self.status.starts_with("No se pudo guardar") {
                        self.status = format!("Guardado en la nube: {name}");
                    }
                }
                Ok(_) => {}
                Err(error) => {
                    self.status = format!("No se pudo guardar: {error}");
                    polled.save_failed = self.generation == self.save_generation;
                }
            }
        }
        polled
    }
}

impl Cloud {
    /// Takes a recorded plugin to upload; false when nobody is signed in (it stays on this computer).
    pub(super) fn upload_captured(&mut self, plugin: Captured) -> bool {
        if self.api.is_none() {
            return false;
        }
        self.uploads.push_back(plugin);
        true
    }
}

impl HoneydewApp {
    /// The Biblioteca, shown first at every launch.
    pub(super) fn cloud_ui(&mut self, ctx: &egui::Context) {
        if !self.cloud.started {
            self.cloud.started = true;
            self.cloud.home = true;
            if let Some(token) = load_session() {
                self.cloud
                    .start(ctx, move || Api::resume(token).map(Reply::Resumed));
            }
        }
        let polled = self.cloud.poll(ctx);
        if let Some((name, data)) = polled.sound {
            self.files.import_cloud_sound(name, data);
        }
        if polled.save_failed {
            // Still unsaved: the next autosave tries again.
            self.files.song_changed();
        }
        self.cloud_autosave(ctx);
        self.auto_capture(ctx);
        if !self.cloud.home {
            self.imitating_ui(ctx);
            if matches!(self.nav.overlays.last(), Some(Overlay::MainMenu(_))) {
                egui::Area::new("cloud library button".into())
                    .anchor(egui::Align2::RIGHT_TOP, [-8., 8.])
                    .order(egui::Order::Foreground)
                    .show(ctx, |ui| {
                        if ui.button("‹ Biblioteca").clicked() {
                            self.cloud.home = true;
                            let folder = self.cloud.folder.clone();
                            self.cloud.list(ctx, folder);
                        }
                    });
            }
            return;
        }
        let screen = ctx.content_rect();
        let mut action = None;
        egui::Area::new("cloud library".into())
            .fixed_pos(screen.min)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                ui.set_min_size(screen.size());
                ui.set_max_size(screen.size());
                egui::Frame::new()
                    .fill(ui.visuals().panel_fill)
                    .inner_margin(16.)
                    .show(ui, |ui| {
                        ui.set_min_size(screen.size() - egui::vec2(32., 32.));
                        ui.set_max_size(screen.size() - egui::vec2(32., 32.));
                        action = self.library_ui(ui, ctx);
                    });
            });
        match action {
            Some(Action::Open) => self.open_ready(ctx),
            Some(Action::New) => {
                if let Some(song) = self.files.replace(Replace::New) {
                    self.song = song;
                    self.song_replaced(ctx);
                    self.cloud.unsaved_new = true;
                } else {
                    self.cloud.status =
                        "Guarda o descarta los cambios del proyecto abierto primero".into();
                }
                self.cloud.home = false;
            }
            Some(Action::Beat) => self.song_from_beat(ctx),
            Some(Action::Editor) => self.cloud.home = false,
            Some(Action::Save) => self.cloud_save(ctx, true),
            Some(Action::Autotune) => {
                self.cloud.home = false;
                self.use_autotune(0);
            }
            Some(Action::Install) => self.install_plugin(),
            Some(Action::Imitate(uid, request)) => self.imitate(ctx, &uid, request),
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
            ui.label("¿No tienes cuenta? Créala en ycstudio.pages.dev");
        });
    }

    fn library_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) -> Option<Action> {
        let mut action = None;
        let busy = self.cloud.pending.is_some();
        ui.horizontal(|ui| {
            ui.heading("YC Studio");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Ir al editor ›").clicked() {
                    action = Some(Action::Editor);
                }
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
        if !self.cloud.status.is_empty() {
            ui.label(&self.cloud.status);
        }
        let Some(api) = self.cloud.api.clone() else {
            if busy {
                ui.spinner();
            } else {
                self.login_ui(ui, ctx);
            }
            return action;
        };
        if let Some((song, ..)) = &self.cloud.ready {
            ui.add_space(16.);
            ui.label(format!("Abrir «{}»", song.name));
            ui.label("El proyecto abierto tiene cambios sin guardar.");
            ui.horizontal(|ui| {
                if ui.button("Abrir de todas formas").clicked() {
                    action = Some(Action::Open);
                }
                if ui.button("Cancelar").clicked() {
                    self.cloud.ready = None;
                }
            });
            return action;
        }
        self.toolbar_ui(ui, ctx, busy, &mut action);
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
        if let Some(song) = self.cloud.bound.clone() {
            ui.horizontal(|ui| {
                ui.label(format!("Abierto: «{}»", song.name));
                let idle = self.cloud.saving.is_none();
                if song.access != "read"
                    && ui
                        .add_enabled(idle, egui::Button::new("Guardar ahora"))
                        .clicked()
                {
                    action = Some(Action::Save);
                }
            });
        }
        ui.separator();
        if self.cloud.tab == Tab::Plugins {
            return self.plugins_ui(ui, ctx, busy).or(action);
        }
        if busy && self.cloud.library.is_none() {
            ui.spinner();
            return action;
        }
        let picked = self.rows_ui(ui);
        if busy {
            return action;
        }
        match picked {
            Some(Picked::Folder(folder)) => self.cloud.list(ctx, folder),
            Some(Picked::Song(id)) => {
                self.cloud.start(ctx, move || {
                    api.open(&id)
                        .map(|(song, name, data)| Reply::Open(song, name, data))
                });
                self.cloud.status = "Abriendo…".into();
            }
            Some(Picked::Sound(name, hash)) => {
                self.cloud.start(ctx, move || {
                    api.sound(&hash).map(|data| Reply::Sound(name, data))
                });
                self.cloud.status = "Descargando…".into();
            }
            None => {}
        }
        // A downloaded song opens at once unless that would drop unsaved changes.
        if self.cloud.ready.is_some() && !self.files.modified() {
            action = Some(Action::Open);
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
                (Tab::Plugins, "Plugins"),
                (Tab::Shared, "Compartido"),
            ] {
                if ui.selectable_label(self.cloud.tab == tab, label).clicked() && !busy {
                    self.cloud.show_tab(ctx, tab);
                }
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
                let (instruments, effects): (Vec<_>, Vec<_>) =
                    (list.into_iter()).partition(|p| p.kind == PluginKind::Instrument);
                for (title, list) in [
                    ("Instrumentos", instruments),
                    ("Efectos (por ahora solo se imitan los autotunes)", effects),
                ] {
                    if !list.is_empty() {
                        ui.strong(title);
                    }
                    for p in list {
                        let text = format!("{}    {} · {}", p.name, p.vendor, p.format);
                        let size = egui::vec2(ui.available_width(), 32.);
                        if ui.add(egui::Button::new(text).min_size(size)).clicked() {
                            action = Some(Action::Imitate(p.uid, None));
                        }
                    }
                }
            });
            if close || action.is_some() {
                self.cloud.picking = None;
            }
            return action;
        }
        ui.horizontal(|ui| {
            if ui.button("Imitar plugin de PC").clicked() {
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
            ui.label(format!("● Grabando «{name}» {:.0}%", 100. * done));
        }
        let Some(list) = &self.cloud.plugins else {
            if busy {
                ui.spinner();
            }
            return action;
        };
        let mut declined = None;
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.set_width(ui.available_width());
            for asked in list.requests.iter().filter(|r| r.received == 1) {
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
            ui.horizontal(|ui| {
                ui.label("Autotune    De la app");
                if ui.button("Usar en esta canción").clicked() {
                    action = Some(Action::Autotune);
                }
            });
            if list.plugins.is_empty() {
                ui.label("Aquí salen los plugins que grabes. Suenan en el celular sin el plugin.");
            }
            for p in &list.plugins {
                let owner = match p.owner == self.cloud.account {
                    true => String::new(),
                    false => format!("  ·  @{}", p.owner),
                };
                let percent = p.percent.map_or(String::new(), |p| format!("  ·  {p}%"));
                ui.label(format!("🎹  {}    {}{percent}{owner}", p.name, p.source));
            }
        });
        if let Some(id) = declined
            && let Some(api) = self.cloud.api.clone()
        {
            self.cloud
                .start(ctx, move || api.decline(&id).map(|()| Reply::Declined));
        }
        action
    }

    /// Puts plugin `uid` on a track of its own with its window open, for the user to find the sound to record.
    fn imitate(&mut self, ctx: &egui::Context, uid: &str, request: Option<Request>) {
        self.cloud.home = false;
        let mut song = self.song.clone();
        let at = song.channels.len();
        let effect =
            (plugins::available().iter()).any(|p| p.uid == uid && p.kind == PluginKind::Effect);
        let kind = match effect {
            true => ChannelKind::AudioClip,
            false => ChannelKind::Instrument,
        };
        let Some(index) = song.insert_channel(at, kind) else {
            return self.files.flash("Esta canción ya no acepta más pistas");
        };
        let channel = &mut song.channels[index];
        let id = channel.id;
        let end = channel.rack.modules.len();
        let module = match plugins::add(&mut channel.rack, id, uid, end) {
            Ok(module) => module,
            Err(why) => return self.files.flash(why),
        };
        let title = (channel.rack.get(module))
            .map_or("Plugin", |m| m.title())
            .to_owned();
        channel.name = title.clone();
        self.song = song;
        self.selected_channel = index;
        self.song_edited(SongEdit::Final, 0);
        let _ = plugins::show_editor(id, module, true);
        self.cloud.imitating = Some(Imitating {
            channel: id,
            name: title,
            request,
            effect: effect.then_some(module),
        });
        ctx.request_repaint();
    }

    /// The strip over the editor while a plugin is being imitated: its name, `Grabar` and `Cancelar`.
    fn imitating_ui(&mut self, ctx: &egui::Context) {
        let recording = self.capturing().map(|(name, done)| (name.to_owned(), done));
        let mut answer = None;
        egui::Area::new("imitar plugin".into())
            .anchor(egui::Align2::CENTER_TOP, [0., 8.])
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                if let Some(at) = &mut self.cloud.imitating {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        if let Some(asked) = &at.request {
                            ui.label(format!("@{}: “{}”", asked.username, asked.note));
                        }
                        let voice = at.effect.is_some();
                        ui.label(match voice {
                            true => {
                                "Pon una voz sola en esta pista, ajusta el plugin y toca Imitar."
                            }
                            false => "Pon el sonido que quieras en el plugin y toca Grabar.",
                        });
                        ui.horizontal(|ui| {
                            if !voice {
                                let name = egui::TextEdit::singleline(&mut at.name);
                                ui.add(name.desired_width(180.));
                            }
                            if ui
                                .button(if voice { "Imitar" } else { "● Grabar" })
                                .clicked()
                            {
                                answer = Some(true);
                            }
                            if ui.button("Cancelar").clicked() {
                                answer = Some(false);
                            }
                        });
                    });
                } else if let Some((name, done)) = recording {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.label(format!("● Grabando «{name}» {:.0}%", 100. * done));
                    });
                }
            });
        let Some(record) = answer else { return };
        if record && self.recording.is_some() {
            return self
                .files
                .flash("Ya se está grabando otro. Espera a que termine.");
        }
        let sings = |at: &Imitating| {
            (self.song.channels.iter())
                .any(|c| c.id == at.channel && crate::song::freeze::has_content(c))
        };
        let empty = |at: &Imitating| at.effect.is_some() && !sings(at);
        if record && self.cloud.imitating.as_ref().is_some_and(empty) {
            return self.files.flash("Pon primero una voz en esta pista");
        }
        let Some(at) = self.cloud.imitating.take() else {
            return;
        };
        let found = self.song.channels.iter().position(|c| c.id == at.channel);
        let Some(index) = found else { return };
        if !record {
            return self.delete_channel(index, 0);
        }
        if let Some(module) = at.effect {
            self.files.imitate = Some((at.channel, module));
            return;
        }
        if !at.name.trim().is_empty() {
            self.song.channels[index].name = at.name.trim().into();
            self.song_edited(SongEdit::Param, 0);
        }
        let whose = at.request.map_or(Whose::Menu, |r| Whose::Friend(r.id));
        self.capture(index, whose);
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
        match self.files.open_cloud(name, bytes) {
            Some((song, complete)) => {
                self.song = song;
                self.song_replaced(ctx);
                // Only a song that opened whole saves back: a failed or partial open never overwrites the cloud's.
                if complete {
                    self.cloud.bound = Some(meta);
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

    /// Saves the open song back to its cloud song a while after a change, like the web's autosave.
    fn cloud_autosave(&mut self, ctx: &egui::Context) {
        let cloud = &self.cloud;
        let writable = cloud.bound.as_ref().is_some_and(|s| s.access != "read");
        if cloud.api.is_none()
            || cloud.saving.is_some()
            || !(writable || cloud.unsaved_new)
            || !self.files.modified()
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
        // A song without clips is never saved, so a blank editor cannot overwrite a cloud song.
        let (bytes, sounds) = match self.files.cloud_snapshot(&self.song) {
            Ok(snapshot) => snapshot,
            Err(e) => {
                if explicit {
                    self.cloud.status = e;
                }
                return;
            }
        };
        let folder = if self.cloud.tab == Tab::Projects {
            self.cloud.folder.clone()
        } else {
            String::new()
        };
        let title = self.song.title.trim().to_owned();
        let name = if title.is_empty() {
            "Nueva canción".into()
        } else {
            title
        };
        self.files.saved();
        self.cloud.save_generation = self.cloud.generation;
        self.cloud.saving = Some(spawn(ctx, move || {
            api.save(target, folder, name, bytes, sounds)
                .map(|song| Reply::Saved(song, explicit))
        }));
    }
}

enum Picked {
    Folder(String),
    Song(String),
    Sound(String, String),
}
