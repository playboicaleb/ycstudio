//! The audio of the user's songs for the library's player, made here with their real plugins: the browser has none of
//! them and plays what it has recorded or mapped (`cloud/site/projects.js`). While the library shows, the newest version
//! of each song that this was not done for renders, one after another, like an export, and its MP3 takes the place of
//! the browser's.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::Duration;

use eframe::egui;

use super::api::Unheard;
use crate::app::HoneydewApp;
use crate::app::song_audio;
use crate::plugins;
use crate::project_files::export::{Done, Exporting};
use crate::sample_cache::SampleCache;
use crate::song::Song;
use crate::song::freeze::third_party;
use crate::song::plugin::PluginRef;

/// How long until it looks again for songs changed elsewhere.
const AGAIN_SECS: f64 = 600.;
/// How long the plugins have to load what their state names, before the render.
const LOAD_SECS: f64 = 5.;

/// A version to render, as the cloud has it.
pub(super) struct Found {
    of: Unheard,
    song: Box<Song>,
    samples: SampleCache,
}

#[derive(Default)]
enum Stage {
    #[default]
    Idle,
    Fetching(Receiver<Option<Found>>),
    Rendering {
        of: Unheard,
        job: Box<Exporting>,
        /// When it may start.
        from: f64,
    },
    Sending(Unheard, Receiver<bool>),
}

#[derive(Default)]
pub(super) struct Hearing {
    stage: Stage,
    /// When to look for the next one.
    at: f64,
    /// Versions not to try: one that failed, or that the app was closed (or brought down by a plugin) in the middle of.
    not: BTreeSet<String>,
    read: bool,
}

impl Hearing {
    /// A version was just made: it is looked for at once.
    pub(super) fn soon(&mut self) {
        self.at = 0.;
    }

    /// The version under way is written down until it is done, so that a plugin that closes the app does it once.
    fn mark(version: Option<&str>) {
        let Some(path) = marker() else { return };
        let _ = match version {
            Some(version) => std::fs::write(path, version),
            None => std::fs::remove_file(path),
        };
    }

    /// The library is left: what renders stops, and is done again another time.
    fn stop(&mut self) {
        if let Stage::Rendering { .. } = self.stage {
            Self::mark(None);
        }
        if !matches!(self.stage, Stage::Sending(..)) {
            self.stage = Stage::Idle;
            self.at = 0.;
        }
    }
}

fn marker() -> Option<PathBuf> {
    Some(super::session_path()?.with_file_name("cloud-hearing"))
}

/// The plugins of `song` that only play where they are installed.
fn plugins_of(song: &Song) -> Vec<&PluginRef> {
    (song.channels.iter().flat_map(|c| &c.rack.modules))
        .filter(|m| third_party(m))
        .filter_map(|m| m.file.plugin.as_deref())
        .collect()
}

impl HoneydewApp {
    /// Each frame, after the version of the song just left.
    pub(super) fn hear_frame(&mut self, ctx: &egui::Context) {
        let cloud = &mut self.cloud;
        // The Mac's own list stays empty while the library's page shows it all.
        let away = !cloud.whole_page() && cloud.library.as_ref().is_none_or(|l| l.drive);
        let hearing = &mut cloud.hearing;
        let busy = cloud.banking.is_some() || cloud.imitating.is_some() || self.export.is_some();
        if !cloud.home || cloud.api.is_none() || away || busy {
            return hearing.stop();
        }
        // Until the plugins are known, every one of them seems to be missing.
        let waits = cloud.version_due || cloud.versioning.is_some() || cloud.saving.is_some();
        if waits || plugins::scanning() {
            return;
        }
        if !std::mem::replace(&mut hearing.read, true)
            && let Some(version) = marker().and_then(|m| std::fs::read_to_string(m).ok())
        {
            hearing.not.insert(version);
        }
        let now = ctx.input(|i| i.time);
        match std::mem::take(&mut hearing.stage) {
            Stage::Idle if now < hearing.at => {
                ctx.request_repaint_after(Duration::from_secs_f64(hearing.at - now));
            }
            Stage::Idle => {
                let not = hearing.not.clone();
                let found = cloud.ask(ctx, move |api| {
                    let next = api.next_unheard(&not);
                    let next = next.inspect_err(|err| eprintln!("hear: {err}")).ok()??;
                    let ready = song_audio::prepare(&next.project, &next.files);
                    let (song, samples) =
                        (ready.inspect_err(|err| eprintln!("hear: {err}"))).ok()?;
                    Some(Found {
                        of: next.of,
                        song: Box::new(song),
                        samples,
                    })
                });
                if let Some(found) = found {
                    cloud.hearing.stage = Stage::Fetching(found);
                }
            }
            Stage::Fetching(answer) => match answer.try_recv() {
                Ok(Some(found)) => self.render_heard(ctx, found),
                Err(TryRecvError::Empty) => hearing.stage = Stage::Fetching(answer),
                Ok(None) | Err(TryRecvError::Disconnected) => hearing.at = now + AGAIN_SECS,
            },
            Stage::Rendering { of, mut job, from } => {
                ctx.request_repaint_after(Duration::from_millis(200));
                let done = match now < from {
                    true => None,
                    false => plugins::from_file(|| job.poll(ctx)),
                };
                let Some(done) = done else {
                    hearing.stage = Stage::Rendering { of, job, from };
                    return;
                };
                drop(job);
                Hearing::mark(None);
                match done {
                    Done::File(mp3) => self.send_heard(ctx, of, Some(mp3)),
                    other => {
                        if let Done::Failed(error) = other {
                            eprintln!("hear: {}: {error:?}", of.name);
                        }
                        self.unheard(ctx, of)
                    }
                }
            }
            Stage::Sending(of, sent) => match sent.try_recv() {
                Ok(true) => {
                    self.cloud.page_heard(&of.id, None);
                    ctx.request_repaint();
                }
                Err(TryRecvError::Empty) => hearing.stage = Stage::Sending(of, sent),
                Ok(false) | Err(TryRecvError::Disconnected) => self.unheard(ctx, of),
            },
        }
    }

    /// Starts on `found`: one without plugins needs it only when the browser has not done it.
    fn render_heard(&mut self, ctx: &egui::Context, found: Found) {
        let Found { of, song, samples } = found;
        let plugins = plugins_of(&song);
        if let Some(p) = plugins.iter().find(|p| !plugins::installed(p)) {
            eprintln!("hear: {}: no {}", of.name, p.name);
            return self.unheard(ctx, of);
        }
        if plugins.is_empty() && of.audio.is_some() {
            return self.send_heard(ctx, of, None);
        }
        let wait = if plugins.is_empty() { 0. } else { LOAD_SECS };
        Hearing::mark(Some(&of.version));
        match plugins::from_file(|| song_audio::job(&song, &samples)) {
            Ok(job) => {
                self.cloud.page_heard(&of.id, Some(&of.version));
                self.cloud.hearing.stage = Stage::Rendering {
                    of,
                    job: Box::new(Exporting::new(job)),
                    from: ctx.input(|i| i.time) + wait,
                };
                ctx.request_repaint();
            }
            Err(error) => {
                Hearing::mark(None);
                eprintln!("hear: {}: {error:?}", of.name);
                self.unheard(ctx, of);
            }
        }
    }

    fn send_heard(&mut self, ctx: &egui::Context, of: Unheard, mp3: Option<Vec<u8>>) {
        let (id, version) = (of.id.clone(), of.version.clone());
        let sent = self.cloud.ask(ctx, move |api| {
            api.heard(&id, &version, mp3)
                .inspect_err(|err| eprintln!("hear: {err}"))
                .is_ok()
        });
        if let Some(sent) = sent {
            self.cloud.hearing.stage = Stage::Sending(of, sent);
        }
    }

    /// `of` stays as the browser plays it, until the next start of the app.
    fn unheard(&mut self, ctx: &egui::Context, of: Unheard) {
        self.cloud.page_heard(&of.id, None);
        self.cloud.hearing.not.insert(of.version);
        ctx.request_repaint();
    }
}
