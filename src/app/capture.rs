//! The track menu's `Grabar instrumento` (YC Studio's own, [`crate::song::capture`]): the channel's instrument, its
//! plugins with it, played key by key in the background, cut into an instrument on a worker, and kept in
//! `My SoundFonts/Grabados` of the user folder, where the SoundFont Player finds it on every device the folder's
//! sounds reach. The recording then plays notes it does not hold, and how alike they are to the instrument's own is the
//! percentage shown and kept in the file.

#[cfg(desktop)]
use std::collections::{HashMap, HashSet};
use std::path::Path;
#[cfg(desktop)]
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use eframe::egui;
use honeydew_audio::autotune::AUTOTUNE;
use honeydew_audio::mapped::MAPPED;
use honeydew_audio::multisample::{self, Note, Slots, instrument, likeness};
use honeydew_audio::sample::{SampleData, decode_with_limit};

use super::HoneydewApp;
use crate::flm::sf2d::Sf2d;
#[cfg(desktop)]
use crate::project_files::CAPTURED;
use crate::project_files::ProjectFiles;
use crate::project_files::export::{Done, Export, Exporting, Job, NO_AUDIO_RATE, Split};
use crate::render::{Remainder, Render, RenderError, RenderRange, RenderSpec};
use crate::sample_cache::{SampleCache, reader};
use crate::smf::gm;
#[cfg(desktop)]
use crate::song::freeze;
use crate::song::plugin::{PLUGIN_EFFECT, PLUGIN_INSTRUMENT};
use crate::song::{ChannelKind, ModuleInstance, Song, SynthKind, capture};
use crate::ui::main_menu::library::FORBIDDEN;
use crate::ui::save_dialog::{ExportFormat, RenderPage};
use crate::ui::views::{Nav, Overlay, SongEdit};

/// The keyboard panel's least height, in U, for a plugin opened to be played: a phone's keys are else a strip.
const PLAYED_H: f32 = 7.0;
/// How long a plugin has to load what its state names, before a render of a song that is not open.
#[cfg(desktop)]
const LOADS: std::time::Duration = std::time::Duration::from_secs(5);
/// The account puts a number after it (`createPlugin` in cloud/functions/api).
const UNTOLD: &str = "Sonido";
const NOTHING: &str = "Este instrumento no suena, no hay nada que grabar";
const FAILED: &str = "No se pudo grabar el instrumento";
pub(super) const BUSY: &str = "Ya se está grabando otro. Espera a que termine.";

/// Who a recording is for.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Whose {
    /// The user, from the track's menu or `Imitar plugin de PC`.
    Menu,
    /// The user, one preset picked in the plugin's window (`Mapear este preset`); its category, where the plugin says it.
    #[cfg(desktop)]
    Picked(Option<String>),
    /// Nobody: a plugin in use is recorded by itself ([`Auto`]).
    Itself,
    /// A friend, by the id of their request.
    #[cfg(desktop)]
    Friend(String),
}

/// What is being recorded.
#[derive(Clone, Debug)]
pub(super) struct Capture {
    name: String,
    /// What the account calls it, for a plugin that does not tell the name of its preset.
    #[cfg(desktop)]
    untold: Option<String>,
    /// The plugin (or our own instrument) recorded.
    #[cfg_attr(not(desktop), allow(dead_code))]
    source: String,
    slots: Slots,
    /// The song's, which the check plays at too.
    tempo: f64,
    asked: Whose,
    /// Of a song's file, not the open one ([`HoneydewApp::capture_of`]): when the render may start.
    #[cfg(desktop)]
    file: Option<std::time::Instant>,
    /// What it is the sound of ([`capture::key`]).
    #[cfg(desktop)]
    key: Option<String>,
    #[cfg(desktop)]
    identity: Option<String>,
    /// The recorded sound ([`capture::sound`]).
    #[cfg(desktop)]
    sound: String,
}

/// A recording under way. It renders on a worker with instances of its own, so the song plays on.
pub(super) enum Recording {
    Rendering(Capture, Box<Exporting>),
    /// The render is cut into an instrument on a worker.
    Cutting(Capture, Receiver<Option<Cut>>),
    /// `Imitar autotune` ([`super::imitate`]).
    #[cfg(desktop)]
    Fitting(Box<super::imitate::Fitting>),
}

/// The instrument cut from the render, and how it plays the notes it is checked by.
pub(super) struct Cut {
    text: String,
    files: Vec<(String, Vec<u8>)>,
    checks: SampleData,
}

/// How like its original a copy is, and what that was measured on: the numbers of two kinds do not compare. The account
/// keeps both (`cloud/schema.sql`, `plugins`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Alike {
    pub percent: u8,
    pub measured: &'static str,
}

impl Alike {
    /// This very preset against the plugin.
    pub(super) fn setting(alike: f32) -> Self {
        Self::of(alike, "setting")
    }

    /// The average with the plugin's knobs moved about.
    pub(super) fn knobs(alike: f32) -> Self {
        Self::of(alike, "knobs")
    }

    /// A recorded instrument against what was recorded.
    pub(super) fn recording(alike: f32) -> Self {
        Self::of(alike, "recording")
    }

    /// As it was written down; an app from before `measured` was named only recordings can be told of.
    #[cfg_attr(not(desktop), allow(dead_code))]
    pub(super) fn read(
        percent: Option<u8>,
        measured: Option<&str>,
        recording: bool,
    ) -> Option<Self> {
        let measured = match measured {
            Some("setting") => "setting",
            Some("knobs") => "knobs",
            Some("recording") => "recording",
            None if recording => "recording",
            _ => return None,
        };
        percent.map(|percent| Self { percent, measured })
    }

    fn of(alike: f32, measured: &'static str) -> Self {
        let percent = (100.0 * alike).round() as u8;
        Self { percent, measured }
    }

    /// What was measured, by the account's name of it, for the user.
    #[cfg_attr(not(desktop), allow(dead_code))]
    pub(super) fn says(percent: u8, measured: Option<&str>) -> Option<String> {
        let on = match measured? {
            "setting" => "con estos ajustes",
            "knobs" => "en promedio al mover sus perillas",
            "recording" => "la grabación",
            _ => return None,
        };
        Some(format!("{percent}% igual al real ({on})"))
    }
}

/// A recorded instrument, as the cloud library takes it.
#[cfg_attr(not(desktop), allow(dead_code))]
pub(super) struct Captured {
    pub name: String,
    pub source: String,
    pub alike: Option<Alike>,
    /// Its SFZ, and its samples in a folder beside it.
    pub files: Vec<(String, Vec<u8>)>,
    /// The friend's request it answers.
    pub request: Option<String>,
    /// One of a bank's ([`super::bank`]): its category there.
    pub category: Option<String>,
    /// The recorded plugin's format and id (`PluginRef::identity`): the account keeps one plugin of each.
    pub identity: Option<String>,
    /// The app recorded it by itself: it follows its track, in place of what the track was before.
    pub itself: bool,
    /// What it is the sound of ([`capture::key`]): a song finds it by that where the plugin is not.
    pub key: Option<String>,
}

/// The notes recorded, then the ones the recording is checked by.
fn all_notes() -> (Vec<Note>, usize) {
    let mut notes = capture::notes();
    let recorded = notes.len();
    notes.extend(capture::checks());
    (notes, recorded)
}

impl HoneydewApp {
    /// `Grabar instrumento`: channel `channel`'s instrument starts recording in the background.
    pub(super) fn capture(&mut self, channel: usize, asked: Whose) {
        self.audio.samples.load(&self.song, &reader(&self.files));
        let (song, samples) = (self.song.clone(), self.audio.samples.clone());
        self.capture_of(&song, &samples, channel, asked, false);
    }

    /// Channel `channel`'s instrument of `song`, the open one or one as its `file` has it, starts recording.
    pub(super) fn capture_of(
        &mut self,
        of: &Song,
        samples: &SampleCache,
        channel: usize,
        asked: Whose,
        file: bool,
    ) {
        let quiet = asked == Whose::Itself;
        if self.recording.is_some() {
            if !quiet {
                self.files.flash(BUSY);
            }
            return;
        }
        let Some(source) = of.channels.get(channel) else {
            return;
        };
        let (notes, _) = all_notes();
        let Some(song) = capture::song(of, source.id, &notes) else {
            return;
        };
        let bad = |c: char| FORBIDDEN.contains(c) || c.is_control();
        let instrument = capture::instrument(source).map_or("", |m| m.title());
        let mut name = source.name.trim().replace(bad, "_");
        // A channel nobody named is called by its plugin.
        if name.is_empty() || name.starts_with(source.kind.label()) && !instrument.is_empty() {
            name = instrument.trim().replace(bad, "_");
        }
        let name = name.trim_start_matches('.').trim();
        let name = match name {
            "" => "Instrumento".into(),
            name => name.chars().take(80).collect::<String>().trim().to_owned(),
        };
        #[cfg(desktop)]
        #[cfg(not(desktop))]
        debug_assert!(!file, "only a computer records of a file");
        let (name, now, identity, untold) = {
            // As it is now: the song only has the state of its last save.
            let mut now = source.clone();
            if !file {
                crate::plugins::store_copy_states(source.id, &mut now.rack.modules);
            }
            let plugin = capture::instrument(&now).and_then(|m| m.file.plugin.as_deref());
            // By itself it is the preset that is recorded, whatever the track is called.
            let preset = plugin.and_then(|p| p.preset()).filter(|_| quiet);
            let identity = plugin.and_then(|p| p.identity());
            // The account numbers it: a track's name, often its song's, is no preset's.
            let untold = (quiet && preset.is_none()).then_some(UNTOLD);
            let base: String = preset.unwrap_or(name).replace(bad, "_");
            let base: String = base.chars().take(50).collect();
            let with = if quiet {
                capture::effects_name(&now)
            } else {
                String::new()
            };
            let untold = untold.map(|name| format!("{name}{with}"));
            (format!("{}{with}", base.trim()), now, identity, untold)
        };
        let source = match instrument {
            "" => "Instrumento".into(),
            name => name.to_owned(),
        };
        #[cfg(not(desktop))]
        let _ = (&now, &identity, &untold);
        let rate = match of.sample_rate {
            0 => self.audio.sample_rate().unwrap_or(NO_AUDIO_RATE),
            rate => rate,
        };
        let export = Export {
            format: ExportFormat::Wav,
            path: format!("{name}.wav").into(),
            split: Split::Off,
            send: false,
        };
        let page = RenderPage {
            remainder: Remainder::Cut,
            high_quality: true,
            ..RenderPage::default()
        };
        let what = Capture {
            slots: capture::slots(&song, rate),
            tempo: song.tempo_bpm,
            name,
            source,
            asked,
            #[cfg(desktop)]
            identity,
            #[cfg(desktop)]
            untold,
            #[cfg(desktop)]
            sound: match file {
                true => crate::plugins::from_file(|| capture::sound(&now)),
                false => capture::sound(&now),
            },
            #[cfg(desktop)]
            key: capture::key(&now),
            #[cfg(desktop)]
            file: file.then(|| std::time::Instant::now() + LOADS),
        };
        let job = || Job::new(&song, samples, export, page, rate);
        #[cfg(desktop)]
        let job = match file {
            true => crate::plugins::from_file(job),
            false => job(),
        };
        #[cfg(not(desktop))]
        let job = job();
        match job {
            Ok(job) => {
                if !quiet {
                    let name = &what.name;
                    self.files
                        .flash(format!("Grabando «{name}». Puedes seguir trabajando."));
                }
                self.recording = Some(Recording::Rendering(what, Box::new(Exporting::new(job))));
            }
            Err(error) => self.capture_failed(&what.asked, &error),
        }
    }

    /// What is being recorded and how far it is, 0 to 1.
    #[cfg(desktop)]
    pub(super) fn capturing(&self) -> Option<(&str, f32)> {
        match self.recording.as_ref()? {
            Recording::Rendering(what, job) => Some((&what.name, job.progress().done)),
            Recording::Cutting(what, _) => Some((&what.name, 1.0)),
            Recording::Fitting(fitting) => Some((&fitting.name, fitting.done())),
        }
    }

    fn capture_failed(&mut self, asked: &Whose, error: &RenderError) {
        self.recording = None;
        let line = match error {
            RenderError::Silent => NOTHING,
            _ => FAILED,
        };
        if *asked != Whose::Itself {
            self.files.message = Some(vec![line.into()]);
        }
    }

    /// Each frame: the recording under way goes on, and one that ended is kept and measured against the original.
    pub(super) fn capture_frame(&mut self, ctx: &egui::Context) {
        let cut = match &mut self.recording {
            None => return,
            #[cfg(desktop)]
            Some(Recording::Fitting(_)) => return self.fitting_frame(ctx),
            Some(Recording::Rendering(what, job)) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
                #[cfg(desktop)]
                let done = match what.file {
                    Some(from) if std::time::Instant::now() < from => return,
                    Some(_) => crate::plugins::from_file(|| job.poll(ctx)),
                    None => job.poll(ctx),
                };
                #[cfg(not(desktop))]
                let done = job.poll(ctx);
                let what = what.clone();
                return match done {
                    None => {}
                    Some(Done::File(wav)) => {
                        let (sent, cut) = channel();
                        let slots = what.slots;
                        let work = move || {
                            let _ = sent.send(cut_render(slots, &wav));
                        };
                        // The web has no threads.
                        #[cfg(not(target_arch = "wasm32"))]
                        std::thread::spawn(work);
                        #[cfg(target_arch = "wasm32")]
                        work();
                        self.recording = Some(Recording::Cutting(what, cut));
                    }
                    Some(Done::Failed(error)) => self.capture_failed(&what.asked, &error),
                    Some(_) => self.capture_failed(&what.asked, &RenderError::Stopped),
                };
            }
            Some(Recording::Cutting(what, cut)) => match cut.try_recv() {
                Err(TryRecvError::Empty) => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(100));
                    return;
                }
                cut => (what.clone(), cut.ok().flatten()),
            },
        };
        self.recording = None;
        match cut {
            (what, Some(cut)) => self.captured(what, cut),
            (what, None) => self.capture_failed(&what.asked, &RenderError::Silent),
        }
    }

    fn captured(&mut self, what: Capture, cut: Cut) {
        #[cfg(desktop)]
        if what.asked == Whose::Itself
            && let Some(path) = self.same_copy(&what, &cut)
        {
            self.note_recorded(&what.sound, &path);
            if let (Some(key), Some(name)) = (what.key, path.file_stem()) {
                let name = name.to_string_lossy().into_owned();
                self.cloud
                    .same_recording(what.source, what.identity, name, key);
            }
            return;
        }
        let kept = (self.files).keep_captured(&what.source, &what.name, &cut.files, |folder| {
            cut.text.replace(FOLDER, folder)
        });
        let Some(path) = kept else { return };
        let alike = self.captured_likeness(&path, &what, &cut);
        let alike = alike.map(Alike::recording);
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        let mut lines = vec![format!("«{name}» quedó grabado")];
        if let Some(Alike { percent, .. }) = alike {
            self.files.note_likeness(&path, percent);
            lines.push(format!("La grabación se parece {percent}% al original"));
        }
        #[cfg(desktop)]
        {
            self.note_recorded(&what.sound, &path);
            let itself = what.asked == Whose::Itself;
            let category = match &what.asked {
                Whose::Picked(category) => category.clone(),
                _ => None,
            };
            // Here each recording has a name of its own; in the account the track's newest takes the place of the last,
            // and so does a preset's in its category.
            let name: std::borrow::Cow<'_, str> = if itself || category.is_some() {
                what.name.into()
            } else {
                name.clone()
            };
            let samples = (cut.files.into_iter()).map(|(file, b)| (format!("{name}/{file}"), b));
            let text = cut.text.replace(FOLDER, &name).into_bytes();
            let files = std::iter::once((format!("{name}.sfz"), text)).chain(samples);
            let uploads = self.cloud.upload_captured(Captured {
                // The files go on by the track's name, by which a beat finds them.
                name: what.untold.unwrap_or_else(|| name.clone().into_owned()),
                source: what.source,
                alike,
                files: files.collect(),
                request: match &what.asked {
                    Whose::Friend(request) => Some(request.clone()),
                    _ => None,
                },
                category,
                identity: what.identity,
                itself,
                key: what.key,
            });
            lines.push(match uploads {
                true => "Se está subiendo a tu cuenta, en Plugins".into(),
                false => "Inicia sesión en la Biblioteca para tenerlo en el celular".into(),
            });
        }
        #[cfg(not(desktop))]
        lines.push("Está en SoundFont Player > Grabados".into());
        match what.asked {
            Whose::Itself => self.files.flash(lines.swap_remove(0)),
            _ => self.files.message = Some(lines),
        }
    }

    /// The recorded instrument the library's page opened the editor with, once it is here: on a channel of its own.
    pub(super) fn use_cloud_plugin(&mut self, tick: u64) {
        let Some(path) = self.files.take_use_plugin() else {
            return;
        };
        let preset = path.extension().is_some_and(|e| e == "flmpst");
        if let Some((id, at)) = self.plugin_into.take()
            && let Some(channel) = self.song.channels.iter().position(|c| c.id == id)
        {
            return self.plugin_at(&path, channel, at, tick);
        }
        let added = match preset {
            true => add_preset(&mut self.song, &self.files, &path),
            false => add_player(&mut self.song, &self.files, &path),
        };
        let Some(channel) = added else { return };
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        self.song.channels[channel].name = name.into_owned();
        // Its card says which preset it is, as the library names it (`<plugin>/<preset>/<file>`).
        let folder = path.parent().and_then(Path::file_name);
        let module = self.song.channels[channel].rack.modules.last_mut();
        if let (true, Some(folder), Some(module)) = (preset, folder, module) {
            module.file.preset_name = folder.to_string_lossy().into_owned();
        }
        self.selected_channel = channel;
        self.song_edited(SongEdit::Final, tick);
        // The plugin itself is what was opened: its knobs and presets, over the keyboard.
        self.navigate(Nav::Open(Overlay::Rack(channel)));
        let keys = &mut self.settings.preferred_kbd_size;
        *keys = keys.max(PLAYED_H);
    }

    /// The preset at `path` in the rack of `channel`, at `at`.
    fn plugin_at(
        &mut self,
        path: &Path,
        channel: usize,
        at: crate::ui::modules_browser::InsertAt,
        tick: u64,
    ) {
        let Some(mut module) = module_of(&self.files, path) else {
            return self.files.flash("No se pudo abrir ese preset".to_owned());
        };
        // The song may only name its map, which `link_maps` would give it a second later.
        crate::plugins::maps::complete(&mut module);
        let rack = &mut self.song.channels[channel].rack;
        let id = crate::ui::modules_browser::add_module(rack, module.type_id, at);
        if let Some(added) = rack.get_mut(id) {
            added.load_preset(module);
        }
        self.selected_channel = channel;
        self.song_edited(SongEdit::Final, tick);
        self.navigate(Nav::Open(Overlay::Rack(channel)));
    }

    /// The channels of an `.flp` that play a stand-in for a plugin the user has recorded play that copy.
    pub(super) fn use_copies(&mut self, tick: u64) {
        while let Some(swap) = self.files.take_copy(&self.song) {
            if crate::project_files::is_knob_path(&swap.path) {
                self.use_knobs(swap, tick);
                continue;
            }
            let Some(data) = player_data(&self.files, &swap.path) else {
                continue;
            };
            let channel = &mut self.song.channels[swap.channel];
            if channel.kind == ChannelKind::Drums {
                channel.lanes = swap.before.lanes;
                channel.drum_kit = None;
            }
            let module = gm::instrument(&mut channel.rack, SynthKind::SoundFontPlayer);
            match swap.state {
                // The plugin itself, which plays where it is installed, and the copy in it anywhere else.
                Some(plugin) => {
                    *module = ModuleInstance::new(PLUGIN_INSTRUMENT, module.instance_id);
                    module.file.plugin = Some(Box::new(plugin));
                    channel.kind = swap.before.kind;
                }
                None => {
                    self.files.name_module(module, &swap.path);
                    channel.kind = ChannelKind::Synth(SynthKind::SoundFontPlayer);
                }
            }
            module.file.custom_data = Some(data);
            let (name, plugin) = (&channel.name, &swap.plugin);
            (self.files).flash(format!("{name}: suena con tu copia de {plugin}"));
            self.song_edited(SongEdit::Final, tick);
        }
    }

    /// A stand-in's channel takes the mapped plugin's knobs at `swap.path`; any other preset (an effect's) is left.
    fn use_knobs(&mut self, swap: crate::project_files::Swap, tick: u64) {
        let preset = (self.files.read_user_file(&swap.path).ok())
            .and_then(|bytes| crate::flm::read_preset(&bytes, None).ok())
            .filter(|p| p.type_id == MAPPED || crate::plugins::maps::instrument(p));
        let Some(preset) = preset else {
            return;
        };
        let channel = &mut self.song.channels[swap.channel];
        if channel.kind == ChannelKind::Drums {
            channel.lanes = swap.before.lanes;
            channel.drum_kit = None;
        }
        channel.kind = ChannelKind::Instrument;
        channel.file.names = Default::default();
        gm::instrument(&mut channel.rack, SynthKind::SoundFontPlayer).load_preset(preset);
        let (name, plugin) = (&channel.name, &swap.plugin);
        (self.files).flash(format!("{name}: suena con tu copia de {plugin}"));
        self.song_edited(SongEdit::Final, tick);
    }

    /// How alike the instrument at `path` plays the check notes to how the original did.
    // ponytail: four notes rendered on the UI thread, some tenths of a second; a worker if it is ever felt.
    fn captured_likeness(&self, path: &Path, what: &Capture, cut: &Cut) -> Option<f32> {
        let mut song = Song {
            tempo_bpm: what.tempo,
            ..Song::default()
        };
        let index = add_player(&mut song, &self.files, path)?;
        let id = song.channels[index].id;
        let song = capture::song(&song, id, &capture::checks())?;
        let mut samples = SampleCache::default();
        samples.load(&song, &reader(&self.files));
        let spec = RenderSpec {
            range: RenderRange::Full,
            remainder: Remainder::Cut,
            normalize: false,
            high_quality: true,
            rate: what.slots.rate,
            solo: None,
            master_effects: true,
        };
        let mut stream = Render::new(&song, &samples, spec).ok()?.finish().ok()?;
        let mut played = [Vec::new(), Vec::new()];
        while !stream.done() {
            if let Some(block) = stream.step() {
                for (side, block) in played.iter_mut().zip(block) {
                    side.extend_from_slice(block);
                }
            }
        }
        let checks = &cut.checks;
        let right = checks.right.as_ref().unwrap_or(&checks.left);
        // The original starts late by its own latency, which the recording lost.
        let start = |l: &[f32]| l.iter().position(|x| x.abs() > 2e-4).unwrap_or(0);
        let (a, b) = (start(&checks.left), start(&played[0]));
        Some(likeness(
            [&checks.left[a..], &right[a..]],
            [&played[0][b..], &played[1][b..]],
            what.slots.rate,
        ))
    }
}

impl HoneydewApp {
    /// About each second, the song's plugins that do not have their maps yet get them.
    pub(super) fn link_maps(&mut self, ctx: &egui::Context, tick: u64) {
        let now = ctx.input(|i| i.time);
        if now - self.maps_looked < 1.0 {
            return;
        }
        self.maps_looked = now;
        let mapped = crate::plugins::maps::link(&mut self.song);
        if self.link_copies() || mapped {
            crate::plugins::copied(&self.song);
            // No undo step and nothing to save: nothing the user did. Just looking at a song where its plugins are not
            // made a version of it, with what stands in for them.
            self.history.sync(&self.song);
            self.rebuild_as(tick, crate::audio_link::Handover::Quiet);
        }
    }

    /// The song's instrument plugins that do not run here and have no map play the user's recorded copy or Knobs of
    /// them. The plugin and its state stay in the song. Whether any got one.
    fn link_copies(&mut self) -> bool {
        use crate::plugins::State;
        let mut linked = false;
        for channel in &mut self.song.channels {
            let exact = self.files.recording_of(channel);
            for module in &mut channel.rack.modules {
                if module.type_id != PLUGIN_INSTRUMENT {
                    continue;
                }
                let state = crate::plugins::state(channel.id, module.instance_id);
                let runs = matches!(state, Some(State::Live(_)));
                // One that may still start is waited for.
                if runs || (cfg!(desktop) && !matches!(state, Some(State::Missing(_)))) {
                    continue;
                }
                let Some(reference) = module.file.plugin.as_deref() else {
                    continue;
                };
                let plugin = reference.name.clone();
                // The recording of this very preset takes the place of whatever else was put there.
                if let Some(path) = exact.clone() {
                    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
                    let held = module.file.custom_data.as_deref().unwrap_or_default();
                    let data = player_data(&self.files, &path);
                    if data.as_deref() == Some(held)
                        || song_copy_of(held, &stem)
                        || self.files.fetch(&path)
                    {
                        continue;
                    }
                    if data.is_some() {
                        module.file.custom_data = data;
                        linked = true;
                    }
                    continue;
                }
                if module.file.custom_data.is_some() {
                    continue;
                }
                let names = [module.file.preset_name.as_str(), channel.name.as_str()];
                let Some(path) = self.files.copy_of(&plugin, names) else {
                    continue;
                };
                let data = match crate::project_files::is_knob_path(&path) {
                    false => player_data(&self.files, &path),
                    true => (self.files.read_user_file(&path).ok()).and_then(|bytes| {
                        // Any other preset is a map, which `maps::link` gives.
                        let preset = crate::flm::read_preset(&bytes, None).ok()?;
                        let knobs = crate::audio_engine::generators::KNOBS;
                        (preset.type_id == MAPPED).then(|| [knobs, &bytes].concat())
                    }),
                };
                if data.is_some() {
                    module.file.custom_data = data;
                    let name = &channel.name;
                    (self.files).flash(format!("{name}: suena con tu copia de {plugin}"));
                    linked = true;
                }
            }
        }
        linked
    }

    /// The recorded copies added from the plugin lists ([`crate::plugins::cloud`]) get their sound once it is here.
    pub(super) fn use_picked(&mut self, tick: u64) {
        while let Some((channel, instance, path)) =
            crate::plugins::cloud::take_ready(|p| !self.files.fetch(p))
        {
            let data = player_data(&self.files, &path);
            let module = (self.song.channels.iter_mut())
                .find(|c| c.id == channel)
                .and_then(|c| c.rack.get_mut(instance));
            let (Some(module), Some(data)) = (module, data) else {
                continue;
            };
            module.file.custom_data = Some(data);
            self.files.name_module(module, &path);
            // What was looked for before it was here is looked for again.
            self.audio.samples.forget_missing();
            self.song_edited(SongEdit::Final, tick);
        }
    }
}

/// Whether the data `held` is the Mac's cut of the recording called `stem`, with what the song plays of it
/// ([`HoneydewApp::song_copy`]): `<stem> <hash>` in [`OF_SONGS`].
fn song_copy_of(held: &[u8], stem: &str) -> bool {
    Sf2d::stem(held).is_some_and(|name| {
        (name
            .strip_prefix(stem)
            .and_then(|rest| rest.strip_prefix(' ')))
        .is_some_and(|hash| hash.len() == 8 && hash.chars().all(|c| c.is_ascii_hexdigit()))
    })
}

/// What a SoundFont Player that plays the recorded instrument at `path` holds.
fn player_data(files: &ProjectFiles, path: &Path) -> Option<Vec<u8>> {
    let sf2d = Sf2d {
        path: files.shorthand(path)?,
        patch: 0,
    };
    sf2d.write(None).ok()
}

/// The module that the library's preset at `path` is: a plugin's preset, or a recorded instrument in the player.
fn module_of(files: &ProjectFiles, path: &Path) -> Option<ModuleInstance> {
    if path.extension().is_some_and(|e| e == "flmpst") {
        let mut module = crate::flm::read_preset(&files.read_user_file(path).ok()?, None).ok()?;
        let folder = path.parent()?.file_name()?;
        module.file.preset_name = folder.to_string_lossy().into_owned();
        return Some(module);
    }
    let mut module = ModuleInstance::new(SynthKind::SoundFontPlayer.type_id(), 0);
    module.file.custom_data = Some(player_data(files, path)?);
    files.name_module(&mut module, path);
    Some(module)
}

/// Adds a SoundFont Player channel that plays the recorded instrument at `path` to `song`.
fn add_player(song: &mut Song, files: &ProjectFiles, path: &Path) -> Option<usize> {
    let data = player_data(files, path)?;
    let kind = ChannelKind::Synth(SynthKind::SoundFontPlayer);
    let index = song.insert_channel(song.channels.len(), kind)?;
    let module = song.channels[index].rack.modules.first_mut()?;
    module.file.custom_data = Some(data);
    files.name_module(module, path);
    Some(index)
}

/// Adds a channel with the module of the preset at `path` in its rack to `song`: an Autotune's, for a voice, is an Audio
/// Clip channel; a mapped plugin's an instrument channel.
fn add_preset(song: &mut Song, files: &ProjectFiles, path: &Path) -> Option<usize> {
    let bytes = files.read_user_file(path).ok()?;
    let preset = crate::flm::read_preset(&bytes, None).ok()?;
    let type_id = preset.type_id;
    let kind = match type_id {
        AUTOTUNE => ChannelKind::AudioClip,
        PLUGIN_EFFECT => ChannelKind::AudioClip,
        MAPPED | PLUGIN_INSTRUMENT => ChannelKind::Instrument,
        _ => return None,
    };
    let index = song.insert_channel(song.channels.len(), kind)?;
    let rack = &mut song.channels[index].rack;
    rack.add(type_id);
    rack.modules.last_mut()?.load_preset(preset);
    Some(index)
}

/// Stands for the samples' folder in [`Cut::text`] until it is known.
const FOLDER: &str = "\u{1}folder";

fn cut_render(slots: Slots, wav: &[u8]) -> Option<Cut> {
    let audio = decode_with_limit(wav, usize::MAX).ok()?;
    let right = audio.right.clone().unwrap_or_else(|| audio.left.clone());
    let (notes, recorded) = all_notes();
    let checks = ((recorded as f64 * slots.length).round() as usize).min(audio.left.len());
    let (l, r) = (&audio.left[..checks], &right[..checks]);
    let zones = multisample::cut([l, r], &notes[..recorded], slots);
    if zones.is_empty() {
        return None;
    }
    let (text, files) = instrument(FOLDER, &zones, slots.rate);
    Some(Cut {
        text,
        files,
        checks: SampleData {
            left: audio.left[checks..].into(),
            right: Some(right[checks..].into()),
            ..audio
        },
    })
}

/// How often the song's plugins are looked at, s.
#[cfg(desktop)]
const LOOK_EVERY: f64 = 20.0;
/// The sounds already recorded, a line each: the sound, a tab and the copy's SFZ, from [`CAPTURED`]. So the next launch
/// does not record them again, and a song that plays one carries its copy.
#[cfg(desktop)]
const RECORDED: &str = "ya-grabados.txt";
/// The folder in [`CAPTURED`] of the SFZs songs carry: a copy's samples that the song plays ([`multisample::only`]).
#[cfg(desktop)]
const OF_SONGS: &str = "Canciones";

/// `Grabar mientras uso`: a third-party instrument that has notes, and whose knobs were still between two looks, is
/// recorded once for each sound of it.
#[cfg(desktop)]
#[derive(Default)]
pub(super) struct Auto {
    looked: f64,
    /// Each channel's sound at the last look, by its id.
    seen: HashMap<i32, String>,
    /// The sounds this run tried to record: one that fails is not tried again until the next.
    tried: HashSet<String>,
    /// What each channel's copy was last cut for, by its id: its sound, its copy's file and its notes.
    linked: HashMap<i32, Linked>,
}

#[cfg(desktop)]
type Linked = (String, String, Option<Vec<(u8, u8)>>);

#[cfg(desktop)]
impl HoneydewApp {
    fn recorded_list(&self) -> Option<PathBuf> {
        Some(self.files.soundfonts_dir()?.join(CAPTURED).join(RECORDED))
    }

    /// Notes that `sound` is the copy at `path`.
    fn note_recorded(&mut self, sound: &str, path: &Path) {
        let Some(list) = self.recorded_list() else {
            return;
        };
        let Some(copy) = (list.parent()).and_then(|dir| path.strip_prefix(dir).ok()) else {
            return;
        };
        let mut text = self.files.read_user_file(&list).unwrap_or_default();
        text.extend(format!("{sound}\t{}\n", copy.to_string_lossy()).bytes());
        let _ = self.files.write_user_file(&list, text);
        // The next one, and this one's place in the song, right away.
        self.auto_capture.looked = f64::NEG_INFINITY;
    }

    pub(super) fn auto_capture(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        let due = now - self.auto_capture.looked >= LOOK_EVERY;
        if !due || self.recording.is_some() {
            return;
        }
        self.auto_capture.looked = now;
        self.carry_maps();
        self.name_by_plugin();
        let Some(list) = self.recorded_list() else {
            return;
        };
        let text = self.files.read_user_file(&list).unwrap_or_default();
        let text = String::from_utf8_lossy(&text);
        // The last line of a sound is its newest copy.
        let recorded: HashMap<&str, &str> =
            text.lines().filter_map(|l| l.split_once('\t')).collect();
        let mut seen = HashMap::new();
        let (mut next, mut copies) = (None, Vec::new());
        for (index, channel) in self.song.channels.iter().enumerate() {
            let theirs = capture::instrument(channel).filter(|m| freeze::third_party(m));
            let plugin = theirs.and_then(|m| m.file.plugin.as_deref());
            let runs = plugin.is_some_and(crate::plugins::installed);
            if !runs || !freeze::has_content(channel) || !capture::records(&self.song, index) {
                continue;
            }
            let sound = capture::sound(channel);
            let still = self.auto_capture.seen.get(&channel.id) == Some(&sound);
            // A preset that the library has is not recorded once more, unless it is this track's from before.
            // A map is no recording: many presets may have their knobs at the same place.
            let preset = plugin.and_then(|p| p.preset());
            let name = preset.as_deref().unwrap_or(&channel.name);
            let with = capture::effects_name(channel);
            let had = plugin.is_some_and(|p| {
                crate::plugins::cloud::recorded(&p.name, &format!("{name}{with}"))
                    && !recorded.values().any(|copy| {
                        let stem = Path::new(copy).file_stem().unwrap_or_default();
                        *stem == *format!("{}{with}", name.trim())
                    })
            });
            let copy = (recorded.get(sound.as_str())).filter(|copy| {
                let path = list.parent().map(|dir| dir.join(copy));
                path.is_some_and(|path| self.files.user_file_exists(&path))
            });
            match copy {
                Some(copy) => copies.push((index, sound.clone(), (*copy).to_owned())),
                // One a look: the others take their turn at the next ones.
                None if still
                    && !had
                    && next.is_none()
                    && !self.auto_capture.tried.contains(&sound) =>
                {
                    next = Some((index, sound.clone()));
                }
                None => {}
            }
            seen.insert(channel.id, sound);
        }
        self.auto_capture.seen = seen;
        for (index, sound, copy) in copies {
            self.link_copy(index, sound, copy);
        }
        if let Some((index, sound)) = next.filter(|_| self.settings.record_plugins) {
            self.auto_capture.tried.insert(sound);
            self.capture(index, Whose::Itself);
        }
    }

    /// A track still called by the plugin it had before another took its place is called by the one it has: its name is
    /// the recording's too.
    pub(super) fn name_by_plugin(&mut self) {
        use crate::plugins::cloud::{is_plugin_name, plain};
        let mut renamed = false;
        for channel in &mut self.song.channels {
            let Some(module) = capture::instrument(channel).filter(|m| freeze::third_party(m))
            else {
                continue;
            };
            let title = module.title().trim().to_owned();
            let own = plain(&title);
            if !own.is_empty()
                && !plain(&channel.name).starts_with(&own)
                && is_plugin_name(&channel.name)
            {
                channel.name = title;
                renamed = true;
            }
        }
        if renamed {
            // No undo step: nothing the user did.
            self.files.song_changed();
            self.history.sync(&self.song);
        }
    }

    /// The copy there already is of what was just recorded: one of the same plugin that plays it as well as it played
    /// its own original. A plugin may tell its state differently each time, with the same preset.
    // Eight points are some 2 dB a band: how far a moving pad is from itself; another preset is several times that.
    // ponytail: on the UI thread like `captured_likeness`, so only the newest few; a worker if a plugin has many.
    fn same_copy(&self, what: &Capture, cut: &Cut) -> Option<PathBuf> {
        const LOOKED_AT: usize = 5;
        let list = self.recorded_list()?;
        let text = self.files.read_user_file(&list).ok()?;
        let text = String::from_utf8_lossy(&text);
        let mut seen = HashSet::new();
        let copies = (text.lines().rev())
            .filter_map(|line| Some(line.split_once('\t')?.1))
            .filter(|copy| Path::new(copy).parent() == Some(Path::new(&what.source)))
            .filter(|copy| seen.insert(*copy));
        for copy in copies.take(LOOKED_AT) {
            let path = list.parent()?.join(copy);
            let noted = (self.files.read_user_file(&path).ok())
                .and_then(|text| ProjectFiles::captured_likeness(&text));
            if let Some(noted) = noted.filter(|n| *n >= 70)
                && let Some(now) = self.captured_likeness(&path, what, cut)
                && now * 100.0 >= f32::from(noted) - 8.0
            {
                return Some(path);
            }
        }
        None
    }

    /// The effects that run here and whose plugin the user has mapped carry their map: it is what plays, with these very
    /// settings, in the browser and for friends.
    pub(super) fn carry_maps(&mut self) {
        let modules = (self.song.channels.iter_mut()).flat_map(|c| &mut c.rack.modules);
        let mut carried = false;
        for module in modules {
            if module.type_id == crate::song::plugin::PLUGIN_EFFECT
                && module.file.custom_data.is_none()
                && freeze::third_party(module)
            {
                carried |= crate::plugins::maps::complete(module);
            }
        }
        if carried {
            // No undo step: nothing the user did.
            self.files.song_changed();
            self.history.sync(&self.song);
        }
    }

    /// Channel `index`'s plugin carries what the song plays of its recorded `copy`, which plays wherever the plugin is
    /// not installed.
    fn link_copy(&mut self, index: usize, sound: String, copy: String) {
        let channel = &self.song.channels[index];
        let id = channel.id;
        let linked = (sound, copy, capture::played(channel));
        let has = capture::instrument(channel).is_some_and(|m| {
            use crate::plugins::maps;
            m.file.custom_data.is_some() && !maps::has(m) && !maps::shares(m)
        });
        if has && self.auto_capture.linked.get(&id) == Some(&linked) {
            return;
        }
        let Some(data) = self.song_copy(&linked.1, linked.2.as_deref().unwrap_or_default()) else {
            return;
        };
        self.auto_capture.linked.insert(id, linked);
        let modules = &mut self.song.channels[index].rack.modules;
        if let Some(module) = modules.iter_mut().find(|m| freeze::third_party(m))
            && module.file.custom_data.as_ref() != Some(&data)
        {
            module.file.custom_data = Some(data);
            // No undo step: nothing the user did.
            self.files.song_changed();
            self.history.sync(&self.song);
        }
    }

    /// The SFZ of the samples of `copy` that `notes` play, kept in [`OF_SONGS`] by what is in it, as a player's data.
    fn song_copy(&mut self, copy: &str, notes: &[(u8, u8)]) -> Option<Vec<u8>> {
        use sha2::{Digest, Sha256};
        let dir = self.files.soundfonts_dir()?.join(CAPTURED);
        let text = self.files.read_user_file(&dir.join(copy)).ok()?;
        let parts: Vec<_> = (Path::new(copy).parent()?.iter())
            .map(|p| p.to_string_lossy())
            .collect();
        let from = (parts.iter()).fold("../".to_owned(), |from, part| format!("{from}{part}/"));
        let text = multisample::only(&String::from_utf8_lossy(&text), notes, &from);
        let name = Path::new(copy).file_stem()?.to_string_lossy();
        let hash = format!("{:x}", Sha256::digest(&text));
        let path = dir
            .join(OF_SONGS)
            .join(format!("{name} {}.sfz", &hash[..8]));
        if !self.files.user_file_exists(&path) {
            self.files.write_user_file(&path, text.into_bytes()).ok()?;
        }
        player_data(&self.files, &path)
    }
}
