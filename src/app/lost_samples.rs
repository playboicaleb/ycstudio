//! The window of the samples an opened `.flp` misses: what the user's cloud library may have for each, to choose from
//! ([`crate::project_files::ProjectFiles::lost`]), or a folder of this device. What the library surely has came by
//! itself before.

#[cfg(desktop)]
use std::collections::HashMap;
#[cfg(desktop)]
use std::sync::mpsc::Receiver;

use eframe::egui;

use super::HoneydewApp;

/// How many of the library's files are listed at once.
const LISTED: usize = 200;
/// How many come at once.
#[cfg(desktop)]
const AT_ONCE: usize = 6;

#[derive(Default)]
pub(super) struct Window {
    open: bool,
    /// The missing sample whose file is looked for in the whole library, and what is typed.
    seeking: Option<(String, String)>,
    /// The account's list, asked for once for each opened song that misses samples: path → hash.
    #[cfg(desktop)]
    list: Option<Receiver<Vec<(String, String)>>>,
    #[cfg(desktop)]
    hashes: Option<HashMap<String, String>>,
    /// The files on their way, by path.
    #[cfg(desktop)]
    coming: HashMap<String, Receiver<Option<Vec<u8>>>>,
}

/// What was clicked.
enum Pick {
    File(String, String),
    Leave(String),
    Seek(String),
    Here,
    Close,
}

impl HoneydewApp {
    pub(super) fn lost_samples(&mut self, ctx: &egui::Context) {
        #[cfg(desktop)]
        self.lost_from_account(ctx);
        let ask = self.files.bring_lost(&mut self.song);
        if ask || std::mem::take(&mut self.files.lost_open) {
            self.lost.open = true;
        }
        // One thing at a time: the summary of the song first.
        if !self.lost.open || !self.nav.overlays.is_empty() {
            return;
        }
        let lost = self.files.lost();
        if lost.is_empty() {
            self.lost.open = false;
            self.lost.seeking = None;
            return;
        }
        let mut pick = None;
        let screen = ctx.content_rect();
        let width = (screen.width() - 32.0).clamp(200.0, 460.0);
        egui::Window::new("Archivos que faltan")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .fixed_size([width, (screen.height() - 120.0).clamp(120.0, 480.0)])
            .show(ctx, |ui| {
                if let Some((name, text)) = &mut self.lost.seeking {
                    ui.label(format!("Escoge el archivo para «{name}»"));
                    ui.add(egui::TextEdit::singleline(text).hint_text("Buscar en tu nube"));
                    let typed = text.to_lowercase();
                    let files = self.files.cloud_sounds_listed();
                    let found = (files.iter())
                        .filter(|f| f.to_lowercase().contains(&typed))
                        .take(LISTED);
                    egui::ScrollArea::vertical()
                        .auto_shrink([false, true])
                        .max_height(ui.available_height() - 40.0)
                        .show(ui, |ui| {
                            for file in found {
                                if ui.selectable_label(false, file).clicked() {
                                    pick = Some(Pick::File(name.clone(), file.clone()));
                                }
                            }
                        });
                    if ui.button("‹ Volver").clicked() {
                        pick = Some(Pick::Seek(String::new()));
                    }
                    return;
                }
                egui::ScrollArea::vertical()
                    .auto_shrink([false, true])
                    .max_height(ui.available_height() - 40.0)
                    .show(ui, |ui| {
                        for of in &lost {
                            ui.strong(&of.name);
                            if of.coming {
                                ui.label("Bajando de tu nube…");
                            } else {
                                if !of.like.is_empty() {
                                    ui.label("¿Es uno de estos?");
                                }
                                for file in &of.like {
                                    if ui.button(file).clicked() {
                                        pick = Some(Pick::File(of.name.clone(), file.clone()));
                                    }
                                }
                                ui.horizontal(|ui| {
                                    if ui.button("Buscar en mi nube…").clicked() {
                                        pick = Some(Pick::Seek(of.name.clone()));
                                    }
                                    if ui.button("Dejarlo así").clicked() {
                                        pick = Some(Pick::Leave(of.name.clone()));
                                    }
                                });
                            }
                            ui.separator();
                        }
                    });
                ui.horizontal(|ui| {
                    if ui.button("Buscar en este dispositivo…").clicked() {
                        pick = Some(Pick::Here);
                    }
                    if ui.button("Cerrar").clicked() {
                        pick = Some(Pick::Close);
                    }
                });
            });
        match pick {
            None => {}
            Some(Pick::File(name, file)) => {
                self.files.choose_lost(&name, Some(&file));
                self.lost.seeking = None;
            }
            Some(Pick::Leave(name)) => self.files.choose_lost(&name, None),
            Some(Pick::Seek(name)) => {
                self.lost.seeking = (!name.is_empty()).then(|| (name, String::new()));
            }
            Some(Pick::Here) => self.files.locate_here(),
            Some(Pick::Close) => self.lost.open = false,
        }
    }

    /// The desktop: the account's list for a song that misses samples, and the files it is asked for.
    #[cfg(desktop)]
    fn lost_from_account(&mut self, ctx: &egui::Context) {
        if !self.files.misses_samples() {
            (self.lost.list, self.lost.hashes) = (None, None);
            self.lost.coming.clear();
            return;
        }
        if self.lost.hashes.is_none() && self.lost.list.is_none() {
            self.lost.list = self.cloud.all_sounds(ctx);
        }
        if let Some(list) = self.lost.list.as_ref().and_then(|l| l.try_recv().ok()) {
            self.lost.list = None;
            let paths = list.iter().map(|(path, _)| path.clone()).collect();
            self.files.set_cloud_sounds(paths);
            self.lost.hashes = Some(list.into_iter().collect());
        }
        let Some(hashes) = &self.lost.hashes else {
            return;
        };
        for file in self.files.awaited() {
            if self.lost.coming.len() >= AT_ONCE || self.lost.coming.contains_key(&file) {
                continue;
            }
            let Some(hash) = hashes.get(&file).cloned() else {
                continue;
            };
            let Some(bytes) = self.cloud.sound_data(ctx, hash) else {
                return;
            };
            self.lost.coming.insert(file, bytes);
        }
        let came: Vec<_> = (self.lost.coming.iter())
            .filter_map(|(file, bytes)| Some((file.clone(), bytes.try_recv().ok()?)))
            .collect();
        for (file, bytes) in came {
            self.lost.coming.remove(&file);
            self.files.lost_came(&mut self.song, &file, bytes);
        }
    }
}
