//! Copy/paste interchange for the built-in vocal effects. Imported controls use the engine's
//! normalized values. The catalog also gives the assistant their display units and menu labels.
use std::collections::BTreeMap;
use std::fmt::Write as _;

use eframe::egui;
use serde::Deserialize;

use super::voice_presets;
use crate::params::{self, ModuleSpec, ParamKind};
use crate::song::{Channel, ModuleInstance};
use crate::ui::{modules_browser::InsertAt, rack};

const KEYS: [&str; 12] = [
    "Do", "Do#", "Re", "Re#", "Mi", "Fa", "Fa#", "Sol", "Sol#", "La", "La#", "Si",
];

fn effects() -> impl Iterator<Item = &'static ModuleSpec> {
    params::modules()
        .filter(|s| {
            matches!(
                s.id,
                3 | 6 | 7 | 8 | 11 | 15 | 16 | 18 | 27 | 28 | 32 | 35 | 36 | 45
            )
        })
        .chain([&params::DE_ESSER, &params::DYNAMIC_EQ, &params::AUTOTUNE])
        .chain(&params::LEMON_MODULES)
}

fn prompt(request: &str) -> String {
    let mut text = format!(
        "Crea un preset vocal para YC Studio. Sonido deseado: {request}\nUsa también las capturas que adjunte. Devuelve solo JSON con este formato: {{\"version\":1,\"effects\":[{{\"id\":8,\"params\":{{\"1\":0.5}}}}]}}. De 1 a 24 efectos en orden. Los parámetros se identifican por índice. Usa valores normalizados entre 0 y 1. Omite los controles que deban conservar su valor inicial. Si falta la tonalidad y necesitas afinar, pregúntame primero.\n"
    );
    for spec in effects() {
        writeln!(text, "\n{} {}", spec.id, spec.display_name).unwrap();
        for (i, p) in spec.params.iter().enumerate() {
            let range = match p.kind {
                ParamKind::Toggle => "0=Off, 1=On".to_owned(),
                ParamKind::Menu { items } | ParamKind::MenuBy { items, .. } => {
                    format!(
                        "opciones en orden (valor = índice / (cantidad - 1)): {}",
                        items.join(", ")
                    )
                }
                ParamKind::Continuous { .. } => [0., 0.25, 0.5, 0.75, 1.]
                    .map(|v| format!("{v}={}", p.display_text(v)))
                    .join(", "),
            };
            writeln!(text, "{i} {} (inicial {}): {range}", p.name, p.default).unwrap();
        }
    }
    text
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Preset {
    version: u8,
    effects: Vec<Effect>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Effect {
    id: u16,
    #[serde(default)]
    params: BTreeMap<usize, f32>,
}

fn parse(input: &str) -> Result<Vec<ModuleInstance>, String> {
    if input.len() > 64 * 1024 {
        return Err("El preset supera los 64 KB.".into());
    }
    let input = input.trim();
    let json = input
        .strip_prefix("```json")
        .or_else(|| input.strip_prefix("```"))
        .and_then(|s| s.trim_end().strip_suffix("```"))
        .unwrap_or(input);
    let preset: Preset = serde_json::from_str(json).map_err(|e| format!("JSON inválido: {e}"))?;
    if preset.version != 1 || !(1..=24).contains(&preset.effects.len()) {
        return Err("Usa la versión 1 y entre 1 y 24 efectos.".into());
    }
    preset
        .effects
        .into_iter()
        .map(|fx| {
            let spec = effects()
                .find(|s| s.id == fx.id)
                .ok_or_else(|| format!("Efecto desconocido: {}.", fx.id))?;
            let mut module = ModuleInstance::new(fx.id, 0);
            for (index, value) in fx.params {
                let slot = module
                    .params
                    .get_mut(index)
                    .ok_or_else(|| format!("{} no tiene parámetro {index}.", spec.display_name))?;
                if !(0.0..=1.0).contains(&value) {
                    return Err(format!(
                        "{}: el parámetro {index} debe estar entre 0 y 1.",
                        spec.display_name
                    ));
                }
                *slot = value;
            }
            Ok(module)
        })
        .collect()
}

pub(super) struct Dialog {
    channel: i32,
    /// The song's key and scale for the presets that tune.
    key: usize,
    minor: bool,
    chain_name: String,
    request: String,
    json: String,
    feedback: String,
    preview: Vec<ModuleInstance>,
}

impl Dialog {
    pub(super) fn new(channel: i32) -> Self {
        Self {
            channel,
            key: 0,
            minor: true,
            chain_name: String::new(),
            request: String::new(),
            json: String::new(),
            feedback: String::new(),
            preview: Vec::new(),
        }
    }

    pub(super) fn show(&mut self, ctx: &egui::Context, ch: &mut Channel) -> (bool, bool) {
        if ch.id != self.channel {
            return (true, false);
        }
        let mut applied = false;
        let mut close = false;
        let response = egui::Modal::new("voice presets".into()).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 36.).clamp(120., 420.));
            egui::ScrollArea::vertical().max_height((ctx.content_rect().height() - 48.).max(80.)).show(ui, |ui| {
                ui.heading("Presets de voz");
                ui.label(format!("Pista: {}", ch.name));
                applied |= self.ready_made(ui, ch);
                ui.collapsing("Hacer uno con ChatGPT o Claude", |ui| {
                ui.label("Describe el sonido que quieres");
                ui.text_edit_singleline(&mut self.request);
                if ui.button("Copiar solicitud para ChatGPT o Claude").clicked() {
                    ctx.copy_text(prompt(&self.request));
                    self.feedback = "Pega la solicitud en tu chat. Puedes adjuntar tus capturas de BandLab.".into();
                }
                ui.label("Pega aquí el JSON de la respuesta");
                if ui.add(egui::TextEdit::multiline(&mut self.json).desired_rows(3).char_limit(65537)).changed() {
                    self.preview.clear();
                    self.feedback.clear();
                }
                if ui.button("Revisar preset").clicked() {
                    match parse(&self.json) {
                        Ok(chain) => {
                            self.preview = chain;
                            self.feedback.clear();
                        }
                        Err(error) => { self.preview.clear(); self.feedback = error; }
                    }
                }
                if !self.feedback.is_empty() {
                    ui.label(&self.feedback);
                }
                if !self.preview.is_empty() {
                    ui.label(self.preview.iter().map(ModuleInstance::title).collect::<Vec<_>>().join(" → "));
                    if ui.button("Añadir al final del rack").clicked() {
                        rack::paste(ch, &self.preview, InsertAt::End);
                        applied = true;
                        self.preview.clear();
                        self.feedback = "Añadido".into();
                    }
                }
                });
                close = ui.button("Cerrar").clicked();
            });
        });
        (close || response.should_close(), applied)
    }

    /// The ready-made ones: a tap puts one on the voice in place of the last. Returns whether the rack changed.
    fn ready_made(&mut self, ui: &mut egui::Ui, ch: &mut Channel) -> bool {
        #[cfg(desktop)]
        if let Some(root) = crate::ui::main_menu::user_dir() {
            let dir = root.join("My Racks").join("Voces YC");
            let loaded = ui.collapsing("Mis cadenas de voz", |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.chain_name).hint_text("Nombre del preset"),
                );
                let name = self.chain_name.trim();
                if ui.button("Guardar efectos de esta pista").clicked() {
                    let chain: Vec<_> = ch
                        .rack
                        .modules
                        .iter()
                        .filter(|m| {
                            params::module_spec(m.type_id)
                                .is_some_and(|e| e.role == params::Role::Effect)
                                || m.type_id == crate::song::plugin::PLUGIN_EFFECT
                        })
                        .cloned()
                        .collect();
                    self.feedback =
                        if name.is_empty() || name.contains(['/', ':', '\\']) || chain.is_empty() {
                            "Escribe un nombre válido y añade efectos a la pista.".into()
                        } else {
                            let save = || -> Result<(), String> {
                                use std::io::Write;
                                let bytes =
                                    crate::flm::write_rack(&chain).map_err(|e| format!("{e:?}"))?;
                                std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                                let path = dir.join(format!("{name}.flmrack"));
                                let mut file =
                                    std::fs::File::create_new(&path).map_err(|e| e.to_string())?;
                                file.write_all(&bytes).map_err(|e| {
                                    let _ = std::fs::remove_file(path);
                                    e.to_string()
                                })
                            };
                            save().map_or_else(|e| e, |_| "Cadena guardada".into())
                        };
                }
                ui.label(&self.feedback);
                for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                    let path = entry.path();
                    if path.extension().and_then(|e| e.to_str()) != Some("flmrack") {
                        continue;
                    }
                    let Some(label) = path.file_stem().and_then(|n| n.to_str()) else {
                        continue;
                    };
                    if ui.button(format!("Reemplazar efectos · {label}")).clicked() {
                        let read = std::fs::read(&path)
                            .ok()
                            .and_then(|b| crate::flm::read_rack(&b, &mut 0).ok());
                        if let Some(mut modules) = read {
                            ch.rack.modules.retain(|m| {
                                !params::module_spec(m.type_id)
                                    .is_some_and(|e| e.role == params::Role::Effect)
                                    && m.type_id != crate::song::plugin::PLUGIN_EFFECT
                            });
                            for m in &mut modules {
                                m.file.category = "Presets de voz".into();
                                m.file.preset_name = label.into();
                            }
                            rack::paste(ch, &modules, InsertAt::End);
                            return true;
                        }
                        self.feedback = "No se pudo leer la cadena".into();
                    }
                }
                false
            });
            if loaded.body_returned == Some(true) {
                return true;
            }
        }
        let mut changed = false;
        ui.horizontal(|ui| {
            ui.label("Tono de la canción");
            egui::ComboBox::from_id_salt("voice key")
                .selected_text(KEYS[self.key])
                .width(48.)
                .show_ui(ui, |ui| {
                    for (i, name) in KEYS.iter().enumerate() {
                        changed |= ui.selectable_value(&mut self.key, i, *name).changed();
                    }
                });
            changed |= ui
                .selectable_value(&mut self.minor, true, "Menor")
                .changed();
            changed |= ui
                .selectable_value(&mut self.minor, false, "Mayor")
                .changed();
        });
        if let Some(map) = voice_presets::artist() {
            ui.label(format!(
                "Base de Auto-Tune Artist · {:.0}% de parecido",
                map.likeness * 100.
            ));
        } else {
            ui.label("Afinación interna · Auto-Tune Artist pendiente de mapeo");
        }
        let current = voice_presets::current(ch).map(str::to_owned);
        let mut pick = current.clone().filter(|_| changed);
        for preset in &voice_presets::PRESETS {
            let on = current.as_deref() == Some(preset.name);
            let text = format!("{}\n{}", preset.name, preset.about);
            let size = egui::vec2(ui.available_width(), 44.);
            if ui
                .add(egui::Button::new(text).selected(on).min_size(size))
                .clicked()
            {
                pick = Some(preset.name.into());
            }
        }
        let none = egui::Button::new("Quitar el preset");
        if ui.add_enabled(current.is_some(), none).clicked() {
            return voice_presets::clear(ch);
        }
        match pick.and_then(|name| voice_presets::PRESETS.iter().find(|p| p.name == name)) {
            Some(preset) => voice_presets::apply(ch, preset, self.key, self.minor),
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_fenced_preset_in_order_and_keeps_unspecified_defaults() {
        let chain = parse(
            r#"```json
{"version":1,"effects":[{"id":8,"params":{"1":0.37}},{"id":45}]}
```"#,
        )
        .unwrap();
        assert_eq!(chain[0].type_id, 8);
        assert_eq!(chain[0].params[1], 0.37);
        assert_eq!(chain[1], ModuleInstance::new(45, 0));
    }

    #[test]
    fn rejects_invalid_chain_as_a_whole() {
        for effect in [
            r#"{"id":65535}"#,
            r#"{"id":8,"params":{"999":0}}"#,
            r#"{"id":8,"params":{"1":2}}"#,
        ] {
            assert!(
                parse(&format!(
                    r#"{{"version":1,"effects":[{{"id":7}},{effect}]}}"#
                ))
                .is_err()
            );
        }
    }
}
