//! The track menu's `Grabar instrumento` (YC Studio's own, [`crate::song::capture`]): the channel's instrument, its
//! plugins with it, played key by key behind the export's busy screen, cut into an instrument on a worker, and kept in
//! `My SoundFonts/Grabados` of the user folder, where the SoundFont Player finds it on every device the folder's
//! sounds reach. The recording then plays notes it does not hold, and how alike they are to the instrument's own is the
//! percentage shown and kept in the file.

use std::sync::mpsc::{Receiver, TryRecvError, channel};

use eframe::egui;
use honeydew_audio::multisample::{self, Note, Slots, instrument, likeness};
use honeydew_audio::sample::{SampleData, decode_with_limit};

use super::HoneydewApp;
use super::freeze::Freezing;
use crate::flm::sf2d::Sf2d;
use crate::project_files::ProjectFiles;
use crate::project_files::export::{Export, Exporting, Job, NO_AUDIO_RATE, Split};
use crate::render::{Remainder, Render, RenderError, RenderRange, RenderSpec};
use crate::sample_cache::{SampleCache, reader};
use crate::song::{ChannelKind, Song, SynthKind, capture};
use crate::ui::main_menu::library::FORBIDDEN;
use crate::ui::save_dialog::{ExportFormat, RenderPage};
use crate::ui::views::{Nav, Overlay, SongEdit};

const CUTTING: &str = "Armando el instrumento...";
const NOTHING: &str = "Este instrumento no suena, no hay nada que grabar";
const FAILED: &str = "No se pudo grabar el instrumento";

/// What is being recorded.
#[derive(Clone, Debug)]
pub(super) struct Capture {
    name: String,
    slots: Slots,
}

/// The instrument cut from the render, and how it plays the notes it is checked by.
pub(super) struct Cut {
    name: String,
    text: String,
    files: Vec<(String, Vec<u8>)>,
    checks: SampleData,
    slots: Slots,
}

/// The notes recorded, then the ones the recording is checked by.
fn all_notes() -> (Vec<Note>, usize) {
    let mut notes = capture::notes();
    let recorded = notes.len();
    notes.extend(capture::checks());
    (notes, recorded)
}

impl HoneydewApp {
    pub(super) fn capture(&mut self, channel: usize) {
        if self.export.is_some() || self.freezing.is_some() {
            return;
        }
        let Some(source) = self.song.channels.get(channel) else {
            return;
        };
        let (notes, _) = all_notes();
        let Some(song) = capture::song(&self.song, source.id, &notes) else {
            return;
        };
        let bad = |c: char| FORBIDDEN.contains(c) || c.is_control();
        let name = source.name.trim().replace(bad, "_");
        let name = if name.is_empty() {
            "Instrumento".into()
        } else {
            name
        };
        self.audio.samples.load(&self.song, &reader(&self.files));
        let rate = match self.song.sample_rate {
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
        let slots = capture::slots(&song, rate);
        match Job::new(&song, &self.audio.samples, export, page, rate) {
            Ok(job) => {
                self.navigate(Nav::Open(Overlay::Busy { title: job.title() }));
                self.export = Some(Exporting::new(job));
                self.freezing = Some(Freezing::Capturing(Capture { name, slots }));
            }
            Err(error) => self.capture_failed(&error),
        }
    }

    pub(super) fn capture_failed(&mut self, error: &RenderError) {
        self.freezing = None;
        let line = match error {
            RenderError::Silent => NOTHING,
            _ => FAILED,
        };
        self.files.message = Some(vec![line.into()]);
    }

    /// The render of `what` is over: a worker cuts it (the web, which has none, at once).
    pub(super) fn capture_rendered(&mut self, what: Capture, bytes: Vec<u8>) {
        let (done, cut) = channel();
        let work = move || {
            let _ = done.send(cut_render(what, &bytes));
        };
        #[cfg(not(target_arch = "wasm32"))]
        std::thread::spawn(work);
        #[cfg(target_arch = "wasm32")]
        work();
        self.freezing = Some(Freezing::Cutting(cut));
        let title = CUTTING.into();
        self.navigate(Nav::Open(Overlay::Busy { title }));
    }

    /// After the screens, each frame: an instrument that was cut is kept, and measured against the original.
    pub(super) fn capture_landed(&mut self, ctx: &egui::Context) {
        let Some(Freezing::Cutting(cut)) = &self.freezing else {
            return;
        };
        ctx.request_repaint();
        let cut = match cut.try_recv() {
            Err(TryRecvError::Empty) => return,
            cut => cut.ok().flatten(),
        };
        self.freezing = None;
        let screen = |o: &Overlay| matches!(o, Overlay::Busy { title } if title == CUTTING);
        self.nav.overlays.retain(|o| !screen(o));
        let Some(cut) = cut else {
            return self.capture_failed(&RenderError::Silent);
        };
        let kept = self.files.keep_captured(&cut.name, &cut.files, |folder| {
            cut.text.replace(FOLDER, folder)
        });
        let Some(path) = kept else { return };
        let alike = self.captured_likeness(&path, &cut);
        let shown = path.file_stem().unwrap_or_default().to_string_lossy();
        let mut lines = vec![format!("\"{shown}\" quedó grabado")];
        if let Some(alike) = alike {
            let percent = (100.0 * alike).round();
            self.files.note_likeness(&path, percent as u8);
            lines.push(format!("Se parece {percent}% al original"));
        }
        lines.push("Está en SoundFont Player > Grabados".into());
        self.files.message = Some(lines);
    }

    /// The recorded instrument the library's page opened the editor with, once it is here: on a channel of its own.
    pub(super) fn use_cloud_plugin(&mut self, tick: u64) {
        let Some(path) = self.files.take_use_plugin() else {
            return;
        };
        let Some(channel) = add_player(&mut self.song, &self.files, &path) else {
            return;
        };
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        self.song.channels[channel].name = name.into_owned();
        self.selected_channel = channel;
        self.song_edited(SongEdit::Final, tick);
    }

    /// How alike the instrument at `path` plays the check notes to how the original did.
    // ponytail: four notes rendered on the UI thread, some tenths of a second; a worker if it is ever felt.
    fn captured_likeness(&self, path: &std::path::Path, cut: &Cut) -> Option<f32> {
        let mut song = Song {
            tempo_bpm: self.song.tempo_bpm,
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
            rate: cut.slots.rate,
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
            cut.slots.rate,
        ))
    }
}

/// Adds a SoundFont Player channel that plays the recorded instrument at `path` to `song`.
fn add_player(song: &mut Song, files: &ProjectFiles, path: &std::path::Path) -> Option<usize> {
    let sf2d = Sf2d {
        path: files.shorthand(path)?,
        patch: 0,
    };
    let data = sf2d.write(None).ok()?;
    let kind = ChannelKind::Synth(SynthKind::SoundFontPlayer);
    let index = song.insert_channel(song.channels.len(), kind)?;
    let module = song.channels[index].rack.modules.first_mut()?;
    module.file.custom_data = Some(data);
    files.name_module(module, path);
    Some(index)
}

/// Stands for the samples' folder in [`Cut::text`] until it is known.
const FOLDER: &str = "\u{1}folder";

fn cut_render(what: Capture, wav: &[u8]) -> Option<Cut> {
    let audio = decode_with_limit(wav, usize::MAX).ok()?;
    let right = audio.right.clone().unwrap_or_else(|| audio.left.clone());
    let (notes, recorded) = all_notes();
    let checks = ((recorded as f64 * what.slots.length).round() as usize).min(audio.left.len());
    let (l, r) = (&audio.left[..checks], &right[..checks]);
    let zones = multisample::cut([l, r], &notes[..recorded], what.slots);
    if zones.is_empty() {
        return None;
    }
    let (text, files) = instrument(FOLDER, &zones, what.slots.rate);
    Some(Cut {
        name: what.name,
        text,
        files,
        checks: SampleData {
            left: audio.left[checks..].into(),
            right: Some(right[checks..].into()),
            ..audio
        },
        slots: what.slots,
    })
}

/// A cut under way.
pub(super) type Cutting = Receiver<Option<Cut>>;
