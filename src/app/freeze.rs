//! The track menu's freeze (YC Studio's own, [`crate::song::freeze`]): the channel renders behind the export's busy
//! screen ([`super::export`]) with its plugins, to an Ogg Vorbis file in `My Recordings/Freeze`, which decodes and
//! becomes the clip of the frozen channel, at bar 1. One undo step. The song's cloud save sends the file along as any
//! user file it plays, so the phone hears it.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError};

use eframe::egui;

use super::{HoneydewApp, SongEdit};
use crate::project_files::export::{Export, Exporting, Job, NO_AUDIO_RATE, Split};
use crate::render::RenderError;
use crate::sample_cache;
use crate::song::freeze::{self, Frozen};
use crate::ui::main_menu::library::FORBIDDEN;
use crate::ui::save_dialog::{ExportFormat, RenderPage};
use crate::ui::views::sample_picker::{Decoded, drop_clip, drop_decode};
use crate::ui::views::{Nav, Overlay, preset_picker};

/// The busy screen while the render decodes.
const LOADING: &str = "Congelando...";
/// A channel with no audible frame.
const NOTHING: &str = "Esta pista no suena, no hay nada que congelar";
const FAILED: &str = "No se pudo congelar la pista";

/// A freeze or an instrument recording under way.
pub(super) enum Freezing {
    /// Its render is the app's export.
    Rendering(Frozen),
    /// Its file decodes on the worker.
    Loading(Frozen, Receiver<Vec<(PathBuf, Decoded)>>),
    /// The notes of an instrument recording ([`super::capture`]) are the app's export.
    Capturing(super::capture::Capture),
    /// They are cut on the worker.
    Cutting(super::capture::Cutting),
}

impl HoneydewApp {
    /// `Congelar`: the channel (a frozen one's source) starts rendering, at the song's or the engine's rate.
    pub(super) fn freeze(&mut self, channel: usize) {
        if self.export.is_some() || self.freezing.is_some() {
            return;
        }
        let Some(source) = freeze::source_of(&self.song, channel) else {
            return;
        };
        let Some((song, frozen)) = freeze::render_song(&self.song, source) else {
            return;
        };
        let samples = &mut self.audio.samples;
        samples.load(&self.song, &sample_cache::reader(&self.files));
        let rate = match self.song.sample_rate {
            0 => self.audio.sample_rate().unwrap_or(NO_AUDIO_RATE),
            rate => rate,
        };
        let name = |name: &str| -> String {
            let bad = |c: char| FORBIDDEN.contains(c) || c.is_control();
            name.trim().replace(bad, "_")
        };
        let from = song.channels.iter().find(|c| c.id == source);
        let from = from.map_or("", |c| c.name.as_str());
        let file = match name(&self.song.title) {
            title if title.is_empty() => format!("{}.ogg", name(from)),
            title => format!("{title} - {}.ogg", name(from)),
        };
        let export = Export {
            format: ExportFormat::Ogg,
            path: file.into(),
            split: Split::Off,
            send: false,
        };
        let page = RenderPage {
            high_quality: true,
            ..RenderPage::default()
        };
        match Job::new(&song, &self.audio.samples, export, page, rate) {
            Ok(job) => {
                self.navigate(Nav::Open(Overlay::Busy { title: job.title() }));
                self.export = Some(Exporting::new(job));
                self.freezing = Some(Freezing::Rendering(frozen));
            }
            Err(error) => self.freeze_failed(&error),
        }
    }

    pub(super) fn freeze_failed(&mut self, error: &RenderError) {
        self.freezing = None;
        let line = match error {
            RenderError::Silent => NOTHING,
            _ => FAILED,
        };
        self.files.message = Some(vec![line.into()]);
    }

    /// The render of `frozen` is over: its file is kept and decodes.
    pub(super) fn freeze_rendered(&mut self, frozen: Frozen, export: &Export, bytes: Vec<u8>) {
        // A failed write shows its message.
        if let Some(path) = self.files.keep_frozen(&export.path, bytes) {
            let decoding = drop_decode(&self.song, vec![path], &self.files);
            self.freezing = Some(Freezing::Loading(frozen, decoding));
            let title = LOADING.into();
            self.navigate(Nav::Open(Overlay::Busy { title }));
        }
    }

    /// After the screens, each frame: a frozen file that decoded becomes its channel's clip, in place of the freeze the
    /// channel had.
    pub(super) fn freeze_landed(&mut self, ctx: &egui::Context, tick: u64) {
        let Some(Freezing::Loading(frozen, decoding)) = &self.freezing else {
            return;
        };
        ctx.request_repaint();
        let frozen = *frozen;
        let picks = match decoding.try_recv() {
            Err(TryRecvError::Empty) => return,
            done => done.unwrap_or_default(),
        };
        self.freezing = None;
        let screen = |o: &Overlay| matches!(o, Overlay::Busy { title } if title == LOADING);
        self.nav.overlays.retain(|o| !screen(o));
        let Some((path, decoded)) = picks.into_iter().next() else {
            return self.freeze_failed(&RenderError::Stopped);
        };
        let mut song = self.song.clone();
        freeze::unfreeze(&mut song, frozen.source);
        let Some(at) = freeze::freeze(&mut song, frozen) else {
            return self.navigate(Nav::Open(preset_picker::channel_limit_message()));
        };
        let beats = (song.tempo_bpm, song.time_sig.bar_beats());
        let lane = &mut song.channels[at].lanes[0];
        let samples = &mut self.audio.samples;
        if drop_clip(lane, 0, &path, decoded, &self.files, samples, beats).is_none() {
            return self.freeze_failed(&RenderError::Stopped);
        }
        self.song = song;
        self.selected_channel = at;
        self.song_edited(SongEdit::Final, tick);
    }

    /// `Descongelar`: one undo step. The file stays in the user's folder, as an undo plays it again.
    pub(super) fn unfreeze(&mut self, channel: usize, tick: u64) {
        let Some(source) = freeze::source_of(&self.song, channel) else {
            return;
        };
        if freeze::unfreeze(&mut self.song, source) {
            let at = self.song.channels.iter().position(|c| c.id == source);
            self.selected_channel = at.unwrap_or(0);
            self.song_edited(SongEdit::Final, tick);
        }
    }
}
