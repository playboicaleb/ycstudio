//! Account and cloud songs from the desktop Songs menu. Requests run off the audio and UI threads.
mod api;
use super::*;
use api::{Api, Library, SongInfo};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

enum Reply {
    Login(Api, Library),
    Library(String, Library),
    Open(SongInfo, String, Vec<u8>),
    Saved(SongInfo),
    Logout,
}
type Pending = Receiver<Result<Reply, String>>;

#[derive(Default)]
pub(super) struct Cloud {
    visible: bool,
    username: String,
    password: String,
    api: Option<Api>,
    folder: String,
    library: Option<Library>,
    bound: Option<SongInfo>,
    pending: Option<Pending>,
    ready: Option<(SongInfo, String, Vec<u8>)>,
    status: String,
    generation: u64,
    request_generation: u64,
}

impl Cloud {
    pub fn detached(&mut self) {
        self.bound = None;
        self.ready = None;
        self.generation = self.generation.wrapping_add(1);
    }

    fn start<E: std::fmt::Display>(
        &mut self,
        ctx: &egui::Context,
        job: impl FnOnce() -> Result<Reply, E> + Send + 'static,
    ) {
        let (tx, rx) = channel();
        self.pending = Some(rx);
        self.request_generation = self.generation;
        self.status = "Conectando…".into();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(job().map_err(|e| e.to_string()));
            ctx.request_repaint();
        });
    }

    fn list(&mut self, ctx: &egui::Context, api: Api, folder: String) {
        self.start(ctx, move || {
            api.library(&folder)
                .map(|list| Reply::Library(folder, list))
        });
    }

    fn poll(&mut self) {
        let Some(rx) = &self.pending else { return };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(_) => Err("La operación se interrumpió".into()),
        };
        self.pending = None;
        self.status.clear();
        match result {
            Err(error) => self.status = error,
            Ok(Reply::Login(api, list)) => {
                self.api = Some(api);
                self.library = Some(list);
            }
            Ok(Reply::Library(folder, list)) => {
                self.folder = folder;
                self.library = Some(list);
            }
            Ok(Reply::Open(song, name, data)) if self.generation == self.request_generation => {
                self.ready = Some((song, name, data));
            }
            Ok(Reply::Saved(song)) => {
                self.status = format!("Guardado: {}", song.name);
                if self.generation == self.request_generation {
                    self.bound = Some(song);
                }
            }
            Ok(Reply::Logout) => *self = Self::default(),
            Ok(Reply::Open(..)) => self.status = "Se cambió el proyecto durante la descarga".into(),
        }
    }
}

impl HoneydewApp {
    pub(super) fn cloud_ui(&mut self, ctx: &egui::Context) {
        self.cloud.poll();
        if matches!(
            self.nav.overlays.last(),
            Some(Overlay::MainMenu(views::MenuTab::Songs))
        ) {
            egui::Area::new("cloud library button".into())
                .anchor(egui::Align2::RIGHT_TOP, [-8., 8.])
                .order(egui::Order::Foreground)
                .show(ctx, |ui| {
                    if ui.button("☁ Nube").clicked() {
                        self.cloud.visible = true;
                    }
                });
        }
        if !self.cloud.visible {
            return;
        }
        let mut visible = true;
        let mut open = false;
        let mut save = None;
        let cloud = &mut self.cloud;
        egui::Window::new("Biblioteca en la nube")
            .open(&mut visible)
            .show(ctx, |ui| {
                ui.label(&cloud.status);
                ui.add_enabled_ui(cloud.pending.is_none(), |ui| {
                    let Some(api) = cloud.api.clone() else {
                        ui.label("Usuario");
                        ui.text_edit_singleline(&mut cloud.username);
                        ui.label("Contraseña");
                        ui.add(egui::TextEdit::singleline(&mut cloud.password).password(true));
                        if ui.button("Iniciar sesión").clicked() {
                            let user = cloud.username.clone();
                            let password = std::mem::take(&mut cloud.password);
                            cloud.start(ctx, move || {
                                let api = Api::login(user, password)?;
                                api.library("").map(|list| Reply::Login(api, list))
                            });
                        }
                        return;
                    };
                    if let Some((song, ..)) = &cloud.ready {
                        ui.label(format!("Abrir «{}» en el editor", song.name));
                        if self.files.modified() {
                            ui.label("El proyecto abierto tiene cambios sin guardar.");
                        }
                        open = ui.button("Reemplazar el proyecto abierto").clicked();
                        if ui.button("Cancelar").clicked() {
                            cloud.ready = None;
                        }
                        return;
                    }
                    let mut folder = None;
                    ui.horizontal(|ui| {
                        if ui.button("Mis canciones").clicked() {
                            folder = Some(String::new());
                        }
                        if ui.button("Compartidas").clicked() {
                            folder = Some("shared".into());
                        }
                        if ui.button("Actualizar").clicked() {
                            folder = Some(cloud.folder.clone());
                        }
                    });
                    let mut selected = None;
                    if let Some(list) = &cloud.library {
                        egui::ScrollArea::vertical()
                            .max_height(240.)
                            .show(ui, |ui| {
                                for entry in &list.folders {
                                    if ui.button(format!("▸ {}", entry.name)).clicked() {
                                        folder = Some(entry.id.clone());
                                    }
                                }
                                for entry in &list.songs {
                                    if ui.button(&entry.name).clicked() {
                                        selected = Some(entry.id.clone());
                                    }
                                }
                            });
                    }
                    if let Some(folder) = folder {
                        cloud.list(ctx, api, folder);
                        return;
                    }
                    if let Some(id) = selected {
                        cloud.bound = None;
                        cloud.start(ctx, move || {
                            api.open(&id)
                                .map(|(song, name, data)| Reply::Open(song, name, data))
                        });
                        return;
                    }
                    if let Some(song) = &cloud.bound
                        && song.access != "read"
                        && ui
                            .button(format!("Guardar cambios en «{}»", song.name))
                            .clicked()
                    {
                        save = Some(Some(song.clone()));
                    }
                    if ui.button("Guardar como canción nueva").clicked() {
                        save = Some(None);
                    }
                    if ui.button("Cerrar sesión").clicked() {
                        cloud.start(ctx, move || api.logout().map(|()| Reply::Logout));
                    }
                });
            });
        cloud.visible = visible;
        if open && let Some((meta, name, bytes)) = cloud.ready.take() {
            cloud.bound = None;
            if let Some((song, complete)) = self.files.open_cloud(name, bytes) {
                self.song = song;
                self.song_replaced(ctx);
                if complete {
                    self.cloud.bound = Some(meta);
                }
                self.cloud.visible = false;
            } else {
                self.cloud.status = "No se pudo abrir el proyecto".into();
            }
        }
        if let Some(target) = save {
            let cloud = &mut self.cloud;
            match self.files.cloud_snapshot(&self.song) {
                Err(e) => cloud.status = e,
                Ok((bytes, sounds)) => {
                    let api = cloud.api.clone().expect("signed in");
                    let folder = cloud.folder.clone();
                    let title = self.song.title.clone();
                    let name = if title.trim().is_empty() {
                        "Nueva canción".into()
                    } else {
                        title
                    };
                    cloud.start(ctx, move || {
                        api.save(target, folder, name, bytes, sounds)
                            .map(Reply::Saved)
                    });
                }
            }
        }
    }
}
