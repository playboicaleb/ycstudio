//! The audio of the user's songs for the library's player, made here with their real plugins: the browser has none of
//! them and plays what it has recorded or mapped (`cloud/site/projects.js`). While the library shows, the newest version
//! of each song that this was not done for renders, one after another, like an export, and its MP3 takes the place of
//! the browser's. Then the presets its plugins are in, with the effects after them, that the account has no recording of
//! are recorded key by key ([`crate::app::capture`]), so that the song's own notes play them on a phone.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::Duration;

use eframe::egui;

use super::api::{Recording, Unheard};
use crate::app::HoneydewApp;
use crate::app::capture::Whose;
use crate::app::song_audio;
use crate::plugins;
use crate::project_files::export::{Done, Exporting};
use crate::sample_cache::SampleCache;
use crate::song::Song;
use crate::song::capture;
use crate::song::freeze::{has_content, third_party};
use crate::song::plugin::PluginRef;

/// How long until it looks again for songs changed elsewhere.
const AGAIN_SECS: f64 = 600.;
/// How long the plugins have to load what their state names, before the render.
const LOAD_SECS: f64 = 5.;

/// A version to render, as the cloud has it.
pub(super) struct Found {
    of: Unheard,
    of_it: Box<Played>,
}

/// What plays in a version: its song with its samples, and the channels whose preset is to be recorded.
struct Played {
    song: Song,
    samples: SampleCache,
    presets: Vec<usize>,
}

/// The channels of `song` whose plugin plays a preset that is not among the account's recordings `has`, each preset once.
fn unrecorded(song: &Song, has: &[Recording]) -> Vec<usize> {
    use crate::plugins::cloud::one;
    let mut keys = BTreeSet::new();
    let missing = |&index: &usize| {
        let channel = &song.channels[index];
        let plugin = capture::instrument(channel).and_then(|m| m.file.plugin.as_deref());
        let (Some(plugin), Some(key)) = (plugin, capture::key(channel)) else {
            return false;
        };
        let name = (plugin.preset()).map(|p| format!("{p}{}", capture::effects_name(channel)));
        let known = |r: &Recording| {
            let states = r.states.as_deref().unwrap_or_default();
            let named = || (name.as_deref()).is_some_and(|n| r.name.trim().eq_ignore_ascii_case(n));
            states.split(' ').any(|s| s == key) || one(&r.source, &plugin.name) && named()
        };
        has_content(channel)
            && capture::records(song, index)
            && !has.iter().any(known)
            && keys.insert(key)
    };
    (1..song.channels.len()).filter(missing).collect()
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
        of_it: Box<Played>,
    },
    Sending(Unheard, Box<Played>, Receiver<bool>),
    /// The presets are recorded, one after another.
    Presets(Unheard, Box<Played>),
    /// The account is told that all of the version is done.
    Telling(Receiver<()>),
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
        if !matches!(self.stage, Stage::Sending(..) | Stage::Telling(_)) {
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
    /// A version is being made elsewhere, by the user's phone: it is looked for in `secs`.
    pub(in crate::app) fn hear_soon(&mut self, ctx: &egui::Context, secs: f64) {
        let hearing = &mut self.cloud.hearing;
        hearing.at = hearing.at.min(ctx.input(|i| i.time) + secs);
        ctx.request_repaint_after(Duration::from_secs_f64(secs));
    }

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
        let waits = cloud.closing.is_some() || cloud.saving.is_some();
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
                    // Without the list nothing is recorded twice: another time.
                    let has = api.recordings();
                    let has = has.inspect_err(|err| eprintln!("hear: {err}")).ok()?;
                    let presets = unrecorded(&song, &has);
                    Some(Found {
                        of: next.of,
                        of_it: Box::new(Played {
                            song,
                            samples,
                            presets,
                        }),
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
            Stage::Rendering {
                of,
                mut job,
                from,
                of_it,
            } => {
                ctx.request_repaint_after(Duration::from_millis(200));
                let done = match now < from {
                    true => None,
                    false => plugins::from_file(|| job.poll(ctx)),
                };
                let Some(done) = done else {
                    hearing.stage = Stage::Rendering {
                        of,
                        job,
                        from,
                        of_it,
                    };
                    return;
                };
                drop(job);
                Hearing::mark(None);
                match done {
                    Done::File(mp3) => self.send_heard(ctx, of, of_it, mp3),
                    other => {
                        if let Done::Failed(error) = other {
                            eprintln!("hear: {}: {error:?}", of.name);
                        }
                        self.unheard(ctx, of)
                    }
                }
            }
            Stage::Sending(of, of_it, sent) => match sent.try_recv() {
                Ok(true) => {
                    self.cloud.page_heard(&of.id, None);
                    self.cloud.hearing.stage = Stage::Presets(of, of_it);
                    ctx.request_repaint();
                }
                Err(TryRecvError::Empty) => hearing.stage = Stage::Sending(of, of_it, sent),
                Ok(false) | Err(TryRecvError::Disconnected) => self.unheard(ctx, of),
            },
            Stage::Presets(of, mut of_it) => {
                ctx.request_repaint_after(Duration::from_millis(200));
                // One at a time, and not beside one of the user's.
                if self.recording.is_none() {
                    Hearing::mark(None);
                    if !self.settings.record_plugins && !of_it.presets.is_empty() {
                        return self.unheard(ctx, of);
                    }
                    let Some(index) = of_it.presets.pop() else {
                        return self.tell_heard(ctx, of);
                    };
                    Hearing::mark(Some(&of.version));
                    let Played { song, samples, .. } = &*of_it;
                    self.capture_of(song, samples, index, Whose::Itself, true);
                }
                self.cloud.hearing.stage = Stage::Presets(of, of_it);
            }
            Stage::Telling(told) => match told.try_recv() {
                Err(TryRecvError::Empty) => hearing.stage = Stage::Telling(told),
                _ => ctx.request_repaint(),
            },
        }
    }

    /// Starts on `found`: one without plugins needs it only when the browser has not done it.
    fn render_heard(&mut self, ctx: &egui::Context, found: Found) {
        let Found { of, of_it } = found;
        let plugins = plugins_of(&of_it.song);
        if let Some(p) = plugins.iter().find(|p| !plugins::installed(p)) {
            eprintln!("hear: {}: no {}", of.name, p.name);
            return self.unheard(ctx, of);
        }
        if plugins.is_empty() && of.audio.is_some() {
            return self.tell_heard(ctx, of);
        }
        if of.heard {
            self.cloud.hearing.stage = Stage::Presets(of, of_it);
            return ctx.request_repaint();
        }
        let wait = if plugins.is_empty() { 0. } else { LOAD_SECS };
        Hearing::mark(Some(&of.version));
        match plugins::from_file(|| song_audio::job(&of_it.song, &of_it.samples)) {
            Ok(job) => {
                self.cloud.page_heard(&of.id, Some(&of.version));
                self.cloud.hearing.stage = Stage::Rendering {
                    of,
                    job: Box::new(Exporting::new(job)),
                    from: ctx.input(|i| i.time) + wait,
                    of_it,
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

    fn send_heard(&mut self, ctx: &egui::Context, of: Unheard, of_it: Box<Played>, mp3: Vec<u8>) {
        let (id, version) = (of.id.clone(), of.version.clone());
        let sent = self.cloud.ask(ctx, move |api| {
            api.heard(&id, &version, Some(mp3))
                .inspect_err(|err| eprintln!("hear: {err}"))
                .is_ok()
        });
        if let Some(sent) = sent {
            self.cloud.hearing.stage = Stage::Sending(of, of_it, sent);
        }
    }

    /// Nothing is left to do for the version `of`.
    fn tell_heard(&mut self, ctx: &egui::Context, of: Unheard) {
        // Not again in this run, whether the account hears it or not.
        self.cloud.hearing.not.insert(of.version.clone());
        let told = self.cloud.ask(ctx, move |api| {
            if let Err(err) = api.heard(&of.id, &of.version, None) {
                eprintln!("hear: {err}");
            }
        });
        if let Some(told) = told {
            self.cloud.hearing.stage = Stage::Telling(told);
        }
    }

    /// `of` stays as the browser plays it, until the next start of the app.
    fn unheard(&mut self, ctx: &egui::Context, of: Unheard) {
        self.cloud.page_heard(&of.id, None);
        self.cloud.hearing.not.insert(of.version);
        ctx.request_repaint();
    }
}
