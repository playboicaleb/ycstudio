//! `Compartir mi Mac`: each friend of the user's has a room of their own with this Mac, where they see its plugins and
//! open their windows, and nothing else ([`allowed`]). Taking a friend off ends their room: its key is no longer known.

use super::bridge::{Bridge, room_key};
use super::{Ask, Bot, load_secret, store_secret};
use eframe::egui;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

const FRIENDS: &str = "mac-friends";
/// How a friend's key ends: their page tells it from the one of their own Mac (`FRIENDS` in cloud/site/yc-lib.js).
const MARK: &str = "f00d";
/// Each is a connection that is always there.
const MOST: usize = 12;

#[derive(Clone, Serialize, Deserialize)]
struct Known {
    name: String,
    key: String,
}

struct Friend {
    known: Known,
    bridge: Bridge,
}

#[derive(Default)]
pub(super) struct Friends {
    /// Whether the ones kept were read.
    read: bool,
    list: Vec<Friend>,
    pub(super) open: bool,
    typed: String,
    failed: Option<&'static str>,
}

/// What a friend may ask of this Mac.
pub(super) fn allowed(ask: &Ask) -> bool {
    matches!(ask, Ask::Plugins | Ask::Window { .. } | Ask::Sound(_))
}

impl Friends {
    pub(super) fn resume(&mut self, ctx: &egui::Context, bot: &Arc<Bot>) {
        // A test never answers for whoever runs it.
        if cfg!(test) || std::mem::replace(&mut self.read, true) {
            return;
        }
        let kept = load_secret(FRIENDS).and_then(|t| serde_json::from_str::<Vec<Known>>(&t).ok());
        self.list = (kept.unwrap_or_default().into_iter().take(MOST))
            .map(|known| Friend {
                bridge: Bridge::friend(ctx, bot, &known.key),
                known,
            })
            .collect();
    }

    pub(super) fn bridges(&self) -> impl Iterator<Item = &Bridge> {
        self.list.iter().map(|f| &f.bridge)
    }

    pub(super) fn stop(&mut self) {
        self.list.clear();
    }

    fn keep(&self) -> bool {
        let known: Vec<_> = self.list.iter().map(|f| &f.known).collect();
        serde_json::to_string(&known).is_ok_and(|t| store_secret(FRIENDS, &t).is_ok())
    }

    fn add(&mut self, ctx: &egui::Context, bot: &Arc<Bot>) {
        let Some(mut key) = room_key() else {
            return;
        };
        key.replace_range(key.len() - MARK.len().., MARK);
        let bridge = Bridge::friend(ctx, bot, &key);
        bridge.offer(ctx, &key);
        let name = self.typed.trim().to_owned();
        self.list.push(Friend {
            known: Known { name, key },
            bridge,
        });
        self.typed.clear();
        self.failed = (!self.keep()).then_some("No se pudo guardar en esta Mac.");
    }

    pub(super) fn sheet(&mut self, ui: &mut egui::Ui, bot: &Arc<Bot>) {
        ui.label("Quien agregues aquí puede abrir las ventanas de tus plugins desde su YC Studio mientras esta Mac esté prendida. No puede usar el navegador, descargar, instalar ni ver tus archivos.");
        ui.add_space(8.);
        let mut off = None;
        for (i, friend) in self.list.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.label(&friend.known.name);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Quitar").clicked() {
                        off = Some(i);
                    }
                    if ui.button("Código").clicked() {
                        friend.bridge.offer(ui.ctx(), &friend.known.key);
                    }
                    if friend.bridge.stage.used() {
                        ui.label("Usando un plugin");
                    }
                });
            });
            match friend.bridge.code() {
                Some(Ok(code)) => {
                    ui.label(egui::RichText::new(code).monospace().size(26.));
                    ui.label("Pásale este código. Lo escribe en YC Studio, en Plugins, + Agregar, De mi Mac. Sirve una vez, por 10 minutos.");
                }
                Some(Err(message)) => {
                    ui.label(message);
                }
                None => {}
            }
        }
        if let Some(i) = off {
            self.list.remove(i);
            self.failed = (!self.keep()).then_some("No se pudo guardar en esta Mac.");
        }
        ui.add_space(8.);
        if self.list.len() < MOST {
            ui.horizontal(|ui| {
                let field = egui::TextEdit::singleline(&mut self.typed)
                    .hint_text("Nombre de tu amigo")
                    .desired_width(200.);
                ui.add(field);
                let named = !self.typed.trim().is_empty();
                if ui
                    .add_enabled(named, egui::Button::new("Agregar"))
                    .clicked()
                {
                    self.add(ui.ctx(), bot);
                }
            });
        }
        if let Some(why) = self.failed {
            ui.label(why);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_friend_opens_plugins_and_nothing_else() {
        let may = |ask| Ask::read(&ask).is_some_and(|ask| allowed(&ask));
        assert!(may(json!({ "do": "plugins" })));
        assert!(may(json!({ "do": "window", "uid": "vst3:1" })));
        for order in [
            "categories",
            "record",
            "one",
            "stop-recording",
            "start",
            "join",
        ] {
            let ask = json!({ "do": order, "uid": "vst3:1", "categories": ["a"], "room": "1" });
            assert!(!may(ask), "{order}");
        }
    }
}
