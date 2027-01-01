//! `Imitar autotune` (YC Studio's own), in the menu of a third-party effect's card: the channel's voice is rendered as
//! it reaches the effect and as it leaves it, and our Autotune is fitted to the second
//! ([`honeydew_audio::autotune_fit`]) on a worker. What is found is kept as a preset of our Autotune and in the user's
//! cloud library, for the phone, where the effect cannot run.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use eframe::egui;
use honeydew_audio::autotune::AUTOTUNE;
use honeydew_audio::autotune_fit::{Fit, fit};
use honeydew_audio::sample::decode_with_limit;

use super::HoneydewApp;
use super::capture::{Alike, BUSY, Captured, Recording};
use crate::plugins::cloud::{self, GENERAL};
use crate::plugins::mapping::{Lesson, Mapped, Mapping, teachable};
use crate::project_files::export::{Done, Export, Exporting, Job, NO_AUDIO_RATE, Split};
use crate::render::{Remainder, RenderError};
use crate::sample_cache::reader;
use crate::song::plugin::PLUGIN_INSTRUMENT;
use crate::song::{ModuleInstance, Song, capture};
use crate::ui::main_menu::library::FORBIDDEN;
use crate::ui::save_dialog::{ExportFormat, RenderPage};

const SILENT: &str = "Esta pista no suena. Pon una voz antes de imitar.";
const NO_VOICE: &str = "No se oye una voz cantando en esta pista. Pon una voz sola, sin beat.";
const NOT_CORRECTED: &str =
    "También pasa cuando el plugin casi no cambia la voz. Prueba con una voz desafinada.";
const FAILED_MAP: &str = "No se pudo mapear el plugin";
const FAILED: &str = "No se pudo imitar el plugin";

/// A fit under way. The song plays on: the renders have plugin instances of their own.
pub(super) struct Fitting {
    /// The plugin's name.
    pub name: String,
    /// The name the copy's preset takes ([`preset_name`]).
    kept: String,
    step: Step,
}

enum Step {
    /// The voice before the effect; then the song with the effect.
    Before(Box<Exporting>, Box<Song>),
    /// After it, with the first render.
    After(Box<Exporting>, Vec<u8>),
    /// How far the worker is, in thousandths, and what it finds.
    Search(Arc<AtomicU32>, Receiver<Option<Fit>>),
}

/// `Mapear perillas` under way.
pub(super) struct MappingOf {
    /// The plugin's name.
    pub name: String,
    /// The module as it was asked for on, its state in it.
    module: ModuleInstance,
    /// The song's modules of the plugin, by their presets' names.
    presets: Vec<(String, ModuleInstance)>,
    /// A corrector's: the name of our Autotune's preset that copies how it stands.
    copy: Option<String>,
    pub mapping: Mapping,
    /// The fiftieths last shown.
    shown: u32,
}

impl Fitting {
    /// How far it is, 0 to 1.
    pub(super) fn done(&self) -> f32 {
        match &self.step {
            Step::Before(job, _) => 0.2 * job.progress().done,
            Step::After(job, _) => 0.2 + 0.2 * job.progress().done,
            Step::Search(done, _) => 0.4 + 0.6 * done.load(Ordering::Relaxed) as f32 / 1000.0,
        }
    }
}

impl HoneydewApp {
    /// A card's `Imitar autotune`, once.
    pub(super) fn imitate_asked(&mut self) {
        let Some((source, module)) = self.files.imitate.take() else {
            return;
        };
        if self.recording.is_some() {
            self.files.flash(BUSY);
            return;
        }
        let channel = self.song.channels.iter().find(|c| c.id == source);
        let Some(name) = channel.and_then(|c| Some(c.rack.get(module)?.title().to_owned())) else {
            return;
        };
        let songs =
            [false, true].map(|through| capture::up_to(&self.song, source, module, through));
        let [Some(before), Some(after)] = songs else {
            return;
        };
        let kept = (channel.and_then(|c| c.rack.get(module)))
            .map_or_else(String::new, |m| copy_name(source, m));
        match self.voice_job(&before) {
            Ok(job) => {
                self.files
                    .flash(format!("Imitando «{name}». Puedes seguir trabajando."));
                let step = Step::Before(job, Box::new(after));
                self.recording = Some(Recording::Fitting(Box::new(Fitting { name, kept, step })));
            }
            Err(error) => self.fitting_failed(&error),
        }
    }

    /// A card's `Mapear perillas`, once: the plugin as it stands is the sound its knobs are turned from.
    pub(super) fn map_asked(&mut self) {
        let Some((source, module)) = self.files.map_knobs.take() else {
            return;
        };
        let mut song = self.song.clone();
        crate::plugins::store_states(&mut song);
        let channel = song.channels.iter().find(|c| c.id == source);
        let Some(module) = channel.and_then(|c| c.rack.get(module)).cloned() else {
            return;
        };
        self.start_mapping(module, Some((source, &song)));
    }

    pub(super) fn map_one_preset(&mut self, source: i32, label: &str) {
        let mut song = self.song.clone();
        song.channels.retain(|c| c.id == source);
        let Some(channel) = song.channels.first_mut() else {
            return self.files.flash("La pista ya no existe");
        };
        channel
            .rack
            .modules
            .retain(|m| m.type_id == PLUGIN_INSTRUMENT);
        if channel.rack.modules.len() != 1 {
            return self
                .files
                .flash("Selecciona una pista con un solo instrumento");
        }
        // Reject a failed live read instead of mapping the original cached state.
        if let Some(plugin) = channel.rack.modules[0].file.plugin.as_mut() {
            plugin.state = Default::default();
        }
        crate::plugins::store_copy_states(source, &mut channel.rack.modules);
        let module = channel.rack.modules[0].clone();
        let Some(plugin) = module.file.plugin.as_ref() else {
            return;
        };
        if plugin.state.is_empty() {
            return self.files.flash("No se pudo leer el preset del plugin");
        }
        let name = super::map_presets::file_name(label);
        if name.eq_ignore_ascii_case(GENERAL)
            || cloud::for_module(&module)
                .iter()
                .any(|(_, n)| n.eq_ignore_ascii_case(&name))
        {
            return self
                .files
                .flash("Ese nombre ya existe. Elige otro para el preset.");
        }
        channel.name = name;
        self.start_mapping(module, Some((source, &song)));
    }

    pub(super) fn start_mapping(&mut self, module: ModuleInstance, context: Option<(i32, &Song)>) {
        let Some(plugin) = module.file.plugin.as_deref() else {
            return;
        };
        let name = plugin.name.clone();
        if self.mappings.iter().any(|of| {
            of.module
                .file
                .plugin
                .as_deref()
                .is_some_and(|p| p.same_identity(plugin))
        }) {
            self.files.flash(format!("«{name}» ya se está mapeando"));
            return;
        }
        let instrument = module.type_id == PLUGIN_INSTRUMENT;
        // Every sound the song makes with it becomes a preset, named as its track.
        let mut presets: Vec<(String, ModuleInstance)> = Vec::new();
        let mut lesson = Lesson::default();
        for channel in context.into_iter().flat_map(|(_, song)| &song.channels) {
            let of = |m: &&ModuleInstance| {
                m.type_id == module.type_id
                    && (m.file.plugin.as_ref()).is_some_and(|p| p.uid() == plugin.uid())
            };
            for theirs in channel.rack.modules.iter().filter(of) {
                let name = match channel.name.trim() {
                    "" => "Preset",
                    name => name,
                };
                let taken = |n: &str| n == GENERAL || presets.iter().any(|p| p.0 == n);
                let name = crate::token_map::free(name, |n| taken(n));
                presets.push((name, theirs.clone()));
                lesson.keys.push(capture::keys(channel));
            }
        }
        let copy = context
            .filter(|_| !instrument)
            .map(|(source, _)| copy_name(source, &module));
        // The copy there is learns these presets, from the sound it was mapped at.
        let general = (cloud::for_module(&module).first())
            .filter(|(_, preset)| instrument && preset == GENERAL)
            .and_then(|(uid, _)| match cloud::get(uid)?.kind {
                cloud::Kind::Preset(general) => Some(general),
                _ => None,
            })
            .filter(|general| {
                (general.file.custom_data.as_deref()).is_some_and(|d| teachable(d).is_some())
            });
        let from = general.as_deref().unwrap_or(&module);
        let said = match general.is_some() {
            true => {
                format!("Entrenando tu copia de «{name}» con esta canción. Deja la app abierta.")
            }
            false => format!("Mapeando «{name}» solo. Deja la app abierta."),
        };
        lesson.known = (general.as_ref()).and_then(|g| g.file.custom_data.clone());
        let mapping = (from.file.plugin.as_deref())
            .ok_or_else(|| FAILED_MAP.to_owned())
            .and_then(crate::plugins::elsewhere)
            .and_then(|mut open| {
                for (_, theirs) in presets.iter().filter(|_| instrument) {
                    let theirs = theirs.file.plugin.as_deref().ok_or(FAILED_MAP)?;
                    open.presets.push(crate::plugins::elsewhere(theirs)?.state);
                }
                Mapping::new(&name, open, lesson)
            });
        let module = general.as_deref().cloned().unwrap_or(module);
        match mapping {
            Ok(mapping) => {
                self.files.flash(said);
                self.mappings.push(MappingOf {
                    name,
                    module,
                    presets,
                    copy,
                    mapping,
                    shown: 0,
                });
            }
            Err(error) => self.files.message = Some(vec![FAILED_MAP.into(), error]),
        }
    }

    /// Each frame: how far every map under way is, and one that ended takes its place among the user's plugins.
    pub(super) fn mapping_frame(&mut self, ctx: &egui::Context) {
        if self.mappings.is_empty() {
            return;
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(200));
        let mut ended = None;
        let mut moved = false;
        for (i, of) in self.mappings.iter_mut().enumerate() {
            if let Some(mapped) = of.mapping.done() {
                ended = Some((i, mapped));
                break;
            }
            let now = (of.mapping.progress().1 * 50.0) as u32;
            moved |= now != of.shown;
            of.shown = now;
        }
        if moved {
            let line = |of: &MappingOf| {
                let (what, at) = of.mapping.progress();
                format!("«{}» {:.0}% ({what})", of.name, 100.0 * at)
            };
            let lines: Vec<String> = self.mappings.iter().map(line).collect();
            self.files.flash(format!("Mapeando {}", lines.join(" · ")));
        }
        let Some((i, mapped)) = ended else { return };
        let of = self.mappings.remove(i);
        match mapped {
            Ok(mapped) => self.mapped(of, mapped),
            Err(why) => {
                let title = format!("{FAILED_MAP} «{}»", of.name);
                self.files.message = Some(vec![title, why]);
            }
        }
    }

    /// The plugin with its map, on this computer and in the user's account: as it was mapped, [`GENERAL`], and as the
    /// song uses it, each a preset of the one plugin.
    fn mapped(&mut self, of: MappingOf, mapped: Mapped) {
        let percent = (100.0 * mapped.likeness).round() as u8;
        let instrument = of.module.type_id == PLUGIN_INSTRUMENT;
        // An effect's is told as the share of what the plugin does, so that one kind compares with another: an equalizer's
        // counts what the untouched voice already has of it.
        let share = 1.0 - (1.0 - mapped.likeness) / (1.0 - mapped.untouched).max(1e-3);
        let share = share.clamp(0.0, 1.0);
        // A map this far off is a fault, not a copy: what is there stays.
        if percent < 25 {
            let title = format!("{FAILED_MAP} «{}»", of.name);
            let why = format!("Salió con solo {percent}% de parecido, así que no se guardó.");
            self.files.message = Some(vec![title, why]);
            return;
        }
        let previous = cloud::for_module(&of.module)
            .into_iter()
            .filter(|(_, n)| n == GENERAL)
            .filter_map(|(uid, _)| cloud::get(uid))
            .filter_map(|p| match p.kind {
                cloud::Kind::Preset(m)
                    if m.file.plugin.as_ref()?.uid() == of.module.file.plugin.as_ref()?.uid() =>
                {
                    crate::plugins::maps::likeness(&m)
                }
                _ => None,
            })
            .max_by(f32::total_cmp);
        let keep_best = previous.is_some_and(|v| v > mapped.likeness);
        let presets_alike: Vec<_> = (of.presets.iter().map(|p| p.0.clone()))
            .zip(mapped.presets.iter().copied())
            .collect();
        // Each preset is kept with its own number, or none. An instrument's general one has none: moving 1 to 4 knobs, as
        // the map is checked, says nothing of its presets, which move a hundred (2026-12-27: Twin 2, 82% and 31%).
        let general = (!instrument).then(|| Alike::knobs(share));
        let learned = (mapped.presets.iter().copied())
            .map(|p| p.map(|(_, now)| Alike::setting(now)))
            .chain(std::iter::repeat(None));
        let presets = std::iter::once((GENERAL.to_owned(), of.module, general)).chain(
            (of.presets.into_iter().zip(learned)).map(|((name, m), alike)| (name, m, alike)),
        );
        let mut names = Vec::new();
        let mut uploads = false;
        for (name, mut module, alike) in presets {
            if keep_best && name == GENERAL {
                continue;
            }
            module.file.custom_data = Some(mapped.data.clone());
            module.file.preset_name.clone_from(&name);
            match self.keep_preset(&of.name, &name, alike, &module) {
                Some(sent) => uploads = sent,
                None => {
                    self.files.message = Some(vec![FAILED_MAP.into()]);
                    return;
                }
            }
            // Our Autotune where the corrector stands.
            if name == GENERAL
                && let Some(copy) = &of.copy
                && let Some(map) = crate::plugins::maps::corrector(&module)
            {
                let mut ours = ModuleInstance::new(AUTOTUNE, 0);
                let values = module.params.get(1..).unwrap_or_default();
                ours.params = map.params(values).to_vec();
                // How it stands was not measured by itself.
                self.keep_preset("Skatotune", copy, None, &ours);
                names.push(copy.clone());
            }
            names.push(name);
        }
        self.maps_looked = f64::NEG_INFINITY;
        if keep_best {
            self.files.message = Some(vec![format!(
                "«{}» conservó el mapa anterior: salió mejor en la prueba que este.",
                of.name
            )]);
            return;
        }
        let done = match mapped.trained {
            true => "aprendió de esta canción",
            false => "quedó mapeado",
        };
        let mut lines = vec![
            format!("«{}» {done}", of.name),
            match instrument {
                true => format!(
                    "{} perillas. {percent}% igual al real moviendo de 1 a 4 a la vez",
                    mapped.knobs
                ),
                false => format!(
                    "{} perillas. Hace el {:.0}% de lo que hace el real, en ajustes que no había medido",
                    mapped.knobs,
                    100.0 * share
                ),
            },
        ];
        if instrument {
            lines.push("Un preset mueve muchas más, así que puede parecerse bastante menos".into());
        }
        // What keeps it from 100 is then not all the map's.
        if instrument && mapped.itself < 0.97 {
            lines.push(format!(
                "Su máximo es {:.0}%: el plugin nunca suena igual dos veces",
                100.0 * mapped.itself
            ));
        }
        for (name, alike) in presets_alike {
            lines.push(match alike {
                Some((_, now)) => format!("{name}: {:.0}% igual al real", 100.0 * now),
                None => format!("{name}: no sonó, así que toca con las perillas"),
            });
        }
        if mapped.presets.is_empty() {
            lines.push(format!("Presets: {}", names.join(", ")));
        }
        lines.extend(mapped.notes);
        lines.push(match uploads {
            true => "Se está subiendo a tu cuenta, en Plugins".into(),
            false => "Inicia sesión en la Biblioteca para tenerlo en el celular".into(),
        });
        self.files.message = Some(lines);
    }

    fn voice_job(&mut self, song: &Song) -> Result<Box<Exporting>, RenderError> {
        self.audio.samples.load(song, &reader(&self.files));
        let rate = match song.sample_rate {
            0 => self.audio.sample_rate().unwrap_or(NO_AUDIO_RATE),
            rate => rate,
        };
        let export = Export {
            format: ExportFormat::Wav,
            path: "voz.wav".into(),
            split: Split::Off,
            send: false,
        };
        let page = RenderPage {
            remainder: Remainder::Cut,
            high_quality: true,
            ..RenderPage::default()
        };
        let job = Job::new(song, &self.audio.samples, export, page, rate)?;
        Ok(Box::new(Exporting::new(job)))
    }

    fn fitting_failed(&mut self, error: &RenderError) {
        self.recording = None;
        let line = match error {
            RenderError::Silent => SILENT,
            _ => FAILED,
        };
        self.files.message = Some(vec![line.into()]);
    }

    /// Each frame of a fit: the renders one after the other, then the worker's search.
    pub(super) fn fitting_frame(&mut self, ctx: &egui::Context) {
        let Some(Recording::Fitting(mut fitting)) = self.recording.take() else {
            return;
        };
        ctx.request_repaint_after(std::time::Duration::from_millis(100));
        let rendered = match &mut fitting.step {
            Step::Before(job, _) | Step::After(job, _) => match job.poll(ctx) {
                None => {
                    self.recording = Some(Recording::Fitting(fitting));
                    return;
                }
                Some(Done::File(wav)) => wav,
                Some(Done::Failed(error)) => return self.fitting_failed(&error),
                Some(_) => return self.fitting_failed(&RenderError::Stopped),
            },
            Step::Search(_, found) => match found.try_recv() {
                Err(TryRecvError::Empty) => {
                    self.recording = Some(Recording::Fitting(fitting));
                    return;
                }
                Ok(Some(found)) => return self.fitted(&fitting.kept, &found),
                Ok(None) => {
                    self.files.message = Some(vec![NO_VOICE.into(), NOT_CORRECTED.into()]);
                    return;
                }
                Err(TryRecvError::Disconnected) => {
                    return self.fitting_failed(&RenderError::Stopped);
                }
            },
        };
        let step = match fitting.step {
            Step::Before(_, song) => match self.voice_job(&song) {
                Ok(job) => Step::After(job, rendered),
                Err(error) => return self.fitting_failed(&error),
            },
            Step::After(_, before) => {
                let (sent, found) = channel();
                let done = Arc::new(AtomicU32::new(0));
                let told = done.clone();
                let context = ctx.clone();
                std::thread::spawn(move || {
                    let _ = sent.send(search(&before, &rendered, &told));
                    context.request_repaint();
                });
                Step::Search(done, found)
            }
            search => search,
        };
        self.recording = Some(Recording::Fitting(Box::new(Fitting { step, ..*fitting })));
    }

    /// Keeps what was found as a preset of our Autotune, `kept` ([`preset_name`]), and sends it to the account.
    fn fitted(&mut self, kept: &str, found: &Fit) {
        let bad = |c: char| FORBIDDEN.contains(c) || c.is_control();
        let name = kept.replace(bad, "_");
        let name = match name.trim_start_matches('.').trim() {
            "" => "Autotune",
            name => name,
        };
        let mut module = ModuleInstance::new(AUTOTUNE, 0);
        module.params = found.params.to_vec();
        let (Ok(bytes), Some(dir)) = (
            crate::flm::write_preset(&module),
            self.files.captured_presets(),
        ) else {
            self.files.message = Some(vec![FAILED.into()]);
            return;
        };
        let file = |name: &str| format!("{name}.flmpst");
        let name = crate::token_map::free(name, |n| self.files.taken(&dir.join(file(n))));
        if let Err(err) = self
            .files
            .write_user_file(&dir.join(file(&name)), bytes.clone())
        {
            self.files.message = Some(vec![FAILED.into(), err.to_string()]);
            return;
        }
        let alike = Alike::setting(found.share);
        let percent = alike.percent;
        let uploads = self.cloud.upload_captured(Captured {
            name: name.clone(),
            // Listed as a preset of our autotune, by its engine's name.
            source: "Skatotune".into(),
            alike: Some(alike),
            files: vec![(file(&name), bytes)],
            request: None,
            category: None,
            // Its file says it.
            identity: None,
            itself: false,
            key: None,
        });
        self.files.message = Some(vec![
            format!("«{name}» quedó imitado"),
            format!("Hace el {percent}% de lo que hace el real, con esta voz y estos ajustes"),
            match uploads {
                true => "Se está subiendo a tu cuenta, en Plugins".into(),
                false => "Inicia sesión en la Biblioteca para tenerlo en el celular".into(),
            },
        ]);
    }
}

/// [`preset_name`] of the running plugin of `module`, on the channel with id `channel`.
fn copy_name(channel: i32, module: &ModuleInstance) -> String {
    let plugin = module.file.plugin.as_deref();
    let settings: Vec<(&str, String)> = (plugin.iter())
        .flat_map(|p| p.params.iter().enumerate())
        .filter_map(|(i, param)| {
            let value = *module.params.get(1 + i)?;
            let text = crate::plugins::param_text(channel, module.instance_id, 1 + i, value)?;
            Some((param.name.as_str(), text))
        })
        .collect();
    preset_name(module.title(), plugin.map_or("", |p| &p.vendor), &settings)
}

/// The name of the preset that copies `plugin`: whose copy it is, and the settings it had, so that it is told apart
/// from any other preset.
fn preset_name(plugin: &str, vendor: &str, settings: &[(&str, String)]) -> String {
    let mut name = format!("Copia de mi {plugin}");
    if vendor.contains("Antares") {
        name.push_str(" de Antares");
    }
    let had: Vec<String> = (["key", "scale", "retune", "humanize"].iter())
        .filter_map(|wanted| {
            let (param, text) =
                (settings.iter()).find(|(param, _)| param.to_lowercase().starts_with(wanted))?;
            Some(format!("{param} {}", text.trim()))
        })
        .collect();
    if !had.is_empty() {
        name = format!("{name} ({})", had.join(", "));
    }
    name
}

fn search(before: &[u8], after: &[u8], done: &AtomicU32) -> Option<Fit> {
    let read = |wav| decode_with_limit(wav, usize::MAX).ok();
    let (before, after) = (read(before)?, read(after)?);
    let sides = |x: &honeydew_audio::sample::SampleData| {
        [
            x.left.clone(),
            x.right.clone().unwrap_or_else(|| x.left.clone()),
        ]
    };
    let (dry, wet) = (sides(&before), sides(&after));
    fit(
        [&dry[0], &dry[1]],
        [&wet[0], &wet[1]],
        before.sample_rate,
        &mut |p| done.store((1000.0 * p) as u32, Ordering::Relaxed),
    )
}

#[cfg(test)]
mod tests {
    use super::preset_name;

    #[test]
    fn the_copy_preset_says_whose_it_is_and_what_it_had() {
        let had = [
            ("Retune Speed", "20 ms".to_owned()),
            ("Mix", "100 %".to_owned()),
            ("Key", "A".to_owned()),
        ];
        assert_eq!(
            preset_name("Auto-Tune Artist", "Antares", &had),
            "Copia de mi Auto-Tune Artist de Antares (Key A, Retune Speed 20 ms)"
        );
        assert_eq!(preset_name("Tuner", "", &[]), "Copia de mi Tuner");
    }
}
