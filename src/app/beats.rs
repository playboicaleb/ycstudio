//! The library's "Beats" in the editor: ready-made drums and melodies, tried over the song and put in it.
//!
//! The pages, their editing and the sheet that opens over the editor are the web page's (`cloud/site/beats.js`). The
//! channel rack's `Beats` button hands it what the song plays from the bar shown on ([`export`]), so that it can also be
//! kept as a beat. A pick comes back as a dropped file, `*.ycbeat` ([`EXT`]): a ZIP of `beat.json` ([`Beat`]) and the
//! samples it plays, which go to `My Samples/Beats`.
//!
//! A beat being tried is in the song, on a channel of its own, so it plays with the rest in time: each try starts from
//! the song as it was before the first (`Trial`), `keep` makes the last one an undo step and `cancel` takes it out.
//!
//! To keep a part of the song, the page asks for the bars it wants (`export`), has the studio play what is picked of
//! them (`listen`, `hush`: [`Listen`], which leaves the song itself alone), and asks once more with its sound.

use std::path::Path;

use eframe::egui;
use honeydew_audio::device::AudioCommand;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Handover, HoneydewApp, SongEdit};
use crate::flm::chunk::{ContentPath, ContentRoot};
use crate::project_files::{ProjectFiles, SAMPLES_FOLDER};
use crate::song::{
    Channel, ChannelKind, Clip, DrumKit, Event, Lane, LaneKind, PPQ, SamplerSlot, Song, SynthKind,
};
use crate::ui::clips::end_tick;
use crate::ui::step_seq::edit;

/// The dropped file's extension.
const EXT: &str = "ycbeat";
/// Steps in a beat of the song: a beat's grid is 16 to a 4/4 bar.
const STEP: f64 = PPQ as f64 / 4.0;
const STEPS: f64 = 16.0;
/// The bars the page is first told of.
const BARS: u32 = 4;
/// The most bars of the song kept as one beat (`cloud/functions/api`, `cleanBeat`).
const MAX_KEPT: u32 = 32;
/// The most a beat may hold, whatever its file says.
const MAX_BARS: u32 = 64;
const MAX_HITS: usize = 4096;
const MAX_BYTES: u64 = 64 << 20;

/// The song before a beat was tried on it.
pub(super) struct Trial {
    before: Box<Song>,
    selected: usize,
}

/// What is picked of a song: channels by their id, each whole or some of its pads.
type Picks = Vec<(i32, Option<Vec<u8>>)>;

/// The studio plays some bars of the song over and over, only what is picked of them. The song stays as it is: only
/// the engine is given another ([`HoneydewApp::rebuild_as`]).
pub(super) struct Listen {
    picks: Picks,
    pub(super) span: (u32, u32),
    /// Where the song was, to go back to.
    back: u64,
}

impl Listen {
    pub(super) fn song(&self, song: &Song) -> Song {
        let mut song = picked(song, &self.picks);
        song.play_loop = Some(self.span);
        song
    }
}

/// `song` with only what is picked of its notes, hits and audio.
fn picked(song: &Song, picks: &Picks) -> Song {
    let mut song = song.clone();
    for ch in &mut song.channels {
        let pads = picks.iter().find(|(id, _)| *id == ch.id).map(|(_, p)| p);
        for lane in &mut ch.lanes {
            match pads {
                _ if lane.kind == LaneKind::Automation => {}
                None => lane.clips.clear(),
                Some(None) => {}
                Some(Some(pads)) => {
                    for clip in &mut lane.clips {
                        (clip.events).retain(
                            |e| !matches!(e, Event::Drum { pad, .. } if !pads.contains(pad)),
                        );
                    }
                }
            }
        }
    }
    song
}

#[derive(Deserialize)]
struct Beat {
    #[serde(default)]
    layers: Vec<Beat>,
    /// `new` (a song made of it), `try`, `keep` or `cancel`; or of the song's own bars, `export`, `listen` or `hush`.
    mode: String,
    #[serde(default)]
    picks: Option<Picks>,
    /// `export` with the racks, samples and rendered audio too.
    #[serde(default)]
    sound: bool,
    /// Comes back with the answer to an `export`.
    #[serde(default)]
    reply: u32,
    #[serde(default)]
    name: String,
    /// The song takes this tempo.
    tempo: Option<f64>,
    #[serde(default)]
    swing: f64,
    /// The bars it is made of, the bar it starts at (from 0) and for how many it goes on (0: to the song's end).
    #[serde(default)]
    bars: u32,
    #[serde(default)]
    at: u32,
    #[serde(default)]
    len: u32,
    /// The song's other drums stop where it plays.
    #[serde(default)]
    replace: bool,
    #[serde(default)]
    rows: Vec<Row>,
    /// A melody: its notes ([step, steps long, key, velocity]) and the sample that plays them, at `root`.
    #[serde(default)]
    notes: Vec<[f64; 4]>,
    #[serde(default)]
    expression: Vec<(u8, bool)>,
    file: Option<String>,
    root: Option<u8>,
    snapshot: Option<String>,
}

#[derive(Deserialize)]
struct Row {
    name: String,
    /// Its sample in the ZIP, else the built-in one-shot it plays.
    file: Option<String>,
    #[serde(default)]
    builtin: String,
    level: Option<f32>,
    /// Semitones, within ±12.
    #[serde(default)]
    tone: f32,
    /// [step, how far past it in steps (a roll's hits), velocity].
    #[serde(default)]
    hits: Vec<[f64; 3]>,
}

/// A per-hit Pitch of `semitones` (`honeydew_audio`'s `hit_pitch`, the other way).
fn pitch(semitones: f32) -> u16 {
    if semitones == 0.0 {
        return Event::DEFAULT_PITCH;
    }
    ((semitones.clamp(-12.0, 12.0) / 12.0 + 1.0) / 2.0 * 65535.0) as u16
}

fn semitones(pitch: u16) -> f32 {
    ((2.0 * f32::from(pitch) / 65535.0 - 1.0) * 12.0).round()
}

fn velocity(v: f64) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// The sample `file` of the beat, as the song names it, once [`keep_samples`] has written it.
fn sample(file: &str) -> Option<ContentPath> {
    let name = Path::new(file).file_name()?.to_str()?;
    Some(ContentPath::Shorthand {
        root: ContentRoot::User,
        relative: format!("{SAMPLES_FOLDER}/Beats/{name}"),
    })
}

fn keep_samples(files: &mut ProjectFiles, entries: &[crate::zip::Entry]) {
    let Some(dir) = files
        .user_dir()
        .map(|u| u.join(SAMPLES_FOLDER).join("Beats"))
    else {
        return;
    };
    for entry in entries {
        let name = Path::new(&entry.path).file_name();
        if let Some(name) = name.filter(|_| crate::project_files::is_audio(Path::new(&entry.path)))
            && let Err(err) = files.write_user_file(&dir.join(name), entry.data.to_vec())
        {
            eprintln!("beat sample {}: {err}", entry.path);
        }
    }
}

/// Stops the song's drums over `[from, to)`: what a clip plays before and after stays.
fn clear_drums(song: &mut Song, from: u32, to: u32) {
    let drums = |l: &&mut Lane| l.kind == LaneKind::Drums;
    for lane in (song.channels.iter_mut())
        .flat_map(|c| &mut c.lanes)
        .filter(drums)
    {
        let clips = std::mem::take(&mut lane.clips);
        let mut next = lane.last_clip_id;
        for clip in clips {
            let end = end_tick(&clip);
            if clip.start_tick >= to || end <= f64::from(from) {
                lane.clips.push(clip);
                continue;
            }
            if end > f64::from(to) {
                let mut after = Clip {
                    start_tick: to,
                    visible_len_beats: (end - f64::from(to)) / f64::from(PPQ),
                    ..clip.clone()
                };
                let gone = f64::from(to - clip.start_tick) / f64::from(PPQ);
                after.offset_beats = (clip.offset_beats + gone).rem_euclid(clip.loop_len_beats);
                next += 1;
                after.id = next;
                lane.clips.push(after);
            }
            if clip.start_tick < from {
                let visible_len_beats = f64::from(from - clip.start_tick) / f64::from(PPQ);
                lane.clips.push(Clip {
                    visible_len_beats,
                    ..clip
                });
            }
        }
        lane.last_clip_id = next;
        lane.clips.sort_by_key(|c| c.start_tick);
    }
}

/// Puts `beat` in `song` on a channel of its own, and returns the channel; `None` once the song takes no more.
fn insert(song: &mut Song, beat: &Beat, files: &ProjectFiles) -> Option<usize> {
    if let Some(bpm) = beat.tempo {
        song.tempo_bpm = bpm.clamp(40.0, 240.0);
    }
    let sig = song.time_sig;
    let bar = sig.bar_beats() * PPQ;
    let start = beat.at.min(9_999) * bar;
    let ends = (song.channels.iter())
        .flat_map(|c| &c.lanes)
        .flat_map(|l| &l.clips)
        .map(end_tick);
    let end = ends.fold(0.0, f64::max);
    let content = beat.bars.clamp(1, MAX_BARS);
    let bars = match beat.len {
        0 => ((end - f64::from(start)) / f64::from(bar)).ceil().max(0.0) as u32,
        len => len,
    };
    let bars = bars
        .clamp(1, 9_999)
        .max(if beat.len == 0 { content } else { 1 });
    let loop_beats = f64::from(content) * STEPS / 4.0;
    if beat.replace {
        clear_drums(song, start, start + bars * bar);
    }
    let melody = !beat.notes.is_empty();
    let kind = match melody {
        true => ChannelKind::Synth(SynthKind::MiniSynth),
        false => ChannelKind::Drums,
    };
    // In another's place its rows come first, above those left empty.
    let place = song.channels.iter().position(|c| c.kind == kind);
    let at = place.filter(|_| beat.replace && !melody);
    let index = song.insert_channel(at.unwrap_or(song.channels.len()), kind)?;
    let name = song.free_name(if beat.name.is_empty() {
        "Beat"
    } else {
        &beat.name
    });
    let last = f64::from(content) * STEPS;
    let mut events = Vec::new();
    if melody {
        for (i, &[step, len, key, vel]) in beat.notes.iter().take(MAX_HITS).enumerate() {
            let (pan, slide) = beat
                .expression
                .get(i)
                .copied()
                .unwrap_or((Event::DEFAULT_PAN, false));
            if (0.0..last).contains(&step) {
                events.push(Event::Note {
                    pos: (step * STEP).round() as u32,
                    len_beats: (len.clamp(0.000001, 1024.0) / 4.0),
                    key: key.clamp(0.0, 127.0) as u8,
                    velocity: velocity(vel),
                    pan,
                    slide,
                });
            }
        }
        if let Some(path) = beat.file.as_deref().and_then(sample) {
            let ContentPath::Shorthand { relative, .. } = &path else {
                return None;
            };
            let at = files.user_dir()?.join(relative);
            let root = beat.root.unwrap_or(60);
            crate::project_files::load_sample(song, index, &path, &at, root, files);
        }
    } else {
        let mut kit = DrumKit::default();
        for (pad, row) in beat.rows.iter().take(16).enumerate() {
            let mut slot = SamplerSlot::default();
            match row.file.as_deref().and_then(sample) {
                Some(path) => {
                    let ContentPath::Shorthand { relative, .. } = &path else {
                        return None;
                    };
                    let named = Path::new(relative).with_extension("");
                    slot.name = named.file_name()?.to_string_lossy().into_owned();
                    slot.folder = format!("{SAMPLES_FOLDER}/Beats");
                    slot.file.provenance = named.to_string_lossy().into_owned();
                    slot.file.path = Some(path);
                }
                None => {
                    slot.name = format!("Synth {}", row.builtin);
                    slot.folder = format!("Built-in/{}", row.builtin);
                }
            }
            slot.file.custom_pad_name = row.name.clone();
            // An open hat stops at the closed one.
            slot.cut_group = u8::from(matches!(&*row.builtin, "Closed Hat" | "Open Hat"));
            if let Some(level) = row.level {
                slot.params[0] = level.clamp(0.0, 1.0);
            }
            kit.insert_slot(pad, slot);
            for &[step, past, vel] in row.hits.iter().take(MAX_HITS) {
                if !(0.0..last).contains(&(step + past)) {
                    continue;
                }
                let on = edit::swung((step.floor() * STEP) as u32, sig, beat.swing);
                events.push(Event::Drum {
                    pos: on + (past.max(0.0) * STEP).round() as u32,
                    len_beats: 0.25,
                    pad: pad as u8,
                    velocity: velocity(vel),
                    pan: Event::DEFAULT_PAN,
                    value: pitch(row.tone),
                    repeat: 0,
                });
            }
        }
        song.channels[index].drum_kit = Some(kit);
    }
    // Swing or a roll can put the last hit on the loop's end, where nothing plays.
    let over = (loop_beats * f64::from(PPQ)) as u32;
    events.retain(|e| e.pos() < over);
    events.sort_by_key(Event::pos);
    let channel = &mut song.channels[index];
    channel.name = name;
    let lane = &mut channel.lanes[0];
    lane.swing = beat.swing.clamp(0.0, 1.0);
    let clip = lane.add_clip(start, loop_beats);
    clip.visible_len_beats = f64::from(bars * sig.bar_beats());
    clip.events = events;
    Some(index)
}

fn preview(
    song: &Song,
    samples: &crate::sample_cache::SampleCache,
    index: usize,
) -> Option<Vec<u8>> {
    use crate::render::{Remainder, Render, RenderRange, RenderSpec};
    let spec = RenderSpec {
        range: RenderRange::Selection,
        remainder: Remainder::Wrap,
        normalize: false,
        high_quality: true,
        rate: 44100,
        solo: Some(index),
        master_effects: false,
    };
    let mut stream = Render::new(song, samples, spec).ok()?.finish().ok()?;
    let mut audio = [Vec::new(), Vec::new()];
    while !stream.done() {
        if let Some(block) = stream.step() {
            for (side, samples) in audio.iter_mut().zip(block) {
                side.extend_from_slice(samples);
            }
        }
    }
    Some(honeydew_audio::wav_writer::float32_wav(44100, &audio))
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn render_beat(json: &str, rack: &[u8]) -> Option<Vec<u8>> {
    let beat: Beat = serde_json::from_str(json).ok()?;
    if !(1..=MAX_KEPT).contains(&beat.bars)
        || beat.notes.is_empty()
        || rack.len() > MAX_BYTES as usize
    {
        return None;
    }
    let files = ProjectFiles::default();
    let mut song = Song::default();
    let index = insert(&mut song, &beat, &files)?;
    let entry = crate::zip::Entry {
        path: "rack-preview".into(),
        data: rack.to_vec(),
    };
    restore(&mut song, index, &beat, &[entry])?;
    let read = crate::sample_cache::reader(&files);
    for m in &mut song.channels[index].rack.modules {
        if crate::song::plugin::is_plugin(m.type_id) && !crate::plugins::maps::has(m) {
            return None;
        }
        crate::panels::cstm::load_dw_program(m, &read);
    }
    song.play_loop = Some((0, beat.bars * 4 * PPQ));
    let mut cache = crate::sample_cache::SampleCache::default();
    cache.load(&song, &read);
    preview(&song, &cache, index)
}

fn snapshot(ch: &Channel, from: u32, to: u32) -> Option<Vec<u8>> {
    let mut part = Song::default();
    let mut track = ch.clone();
    track.output_bus = -1;
    track.file.sends.clear();
    crate::plugins::store_copy_states(ch.id, &mut track.rack.modules);
    for m in &mut track.rack.modules {
        crate::plugins::maps::complete(m);
    }
    track.lanes.retain(|l| l.kind != LaneKind::Audio);
    for lane in &mut track.lanes {
        if lane.kind != LaneKind::Automation {
            lane.clips.clear();
            continue;
        }
        lane.clips.retain_mut(|c| {
            let end = end_tick(c).min(f64::from(to));
            let first = c.start_tick.max(from);
            if end <= f64::from(first) {
                return false;
            }
            c.offset_beats += f64::from(first - c.start_tick) / f64::from(PPQ);
            c.visible_len_beats = (end - f64::from(first)) / f64::from(PPQ);
            c.start_tick = first - from;
            true
        });
    }
    part.channels.push(track);
    crate::flm::write(&part).ok()
}

fn restore(
    song: &mut Song,
    index: usize,
    beat: &Beat,
    entries: &[crate::zip::Entry],
) -> Option<()> {
    let Some(path) = &beat.snapshot else {
        return Some(());
    };
    let entry = entries
        .iter()
        .find(|e| e.path == *path && path.starts_with("rack-"))?;
    let mut saved = crate::flm::read(&entry.data).ok()?;
    if saved.channels.len() != 2 {
        return None;
    }
    let track = saved.channels.pop()?;
    let ch = &mut song.channels[index];
    if !matches!(
        track.kind,
        ChannelKind::Instrument | ChannelKind::Rack | ChannelKind::Synth(_) | ChannelKind::Drums
    ) || (track.kind == ChannelKind::Drums) != (ch.kind == ChannelKind::Drums)
    {
        return None;
    }
    ch.kind = track.kind;
    ch.rack = track.rack;
    ch.params = track.params;
    ch.params.0[3] = 0.0;
    ch.file.preset_name = track.file.preset_name;
    let start = ch.lanes.first()?.clips.first()?.start_tick;
    for mut lane in track
        .lanes
        .into_iter()
        .filter(|l| l.kind == LaneKind::Automation)
    {
        for clip in &mut lane.clips {
            clip.start_tick = clip.start_tick.checked_add(start)?;
        }
        ch.lanes.push(lane);
    }
    Some(())
}

/// A channel that is one drum: a sample always played at the same key, as each sound of an FL Studio song is.
fn one_shot(ch: &Channel) -> Option<u8> {
    let mut keys = (ch.lanes.iter())
        .filter(|l| l.kind == LaneKind::Notes)
        .flat_map(|l| &l.clips)
        .flat_map(|c| &c.events)
        .filter_map(|e| match e {
            Event::Note { key, .. } => Some(*key),
            _ => None,
        });
    let first = keys.next()?;
    let sampler = ch.kind == ChannelKind::Synth(SynthKind::DwSampler);
    (sampler && keys.all(|k| k == first)).then_some(first)
}

/// What the song plays in the `bars` bars from `bar` on, channel by channel, for the page to keep as a beat; with
/// `sound`, also the samples in it, each channel's rack and what it sounds like (path in the user folder, bytes).
pub(super) fn export(
    song: &Song,
    files: &ProjectFiles,
    (bar, bars): (u32, u32),
    sound: bool,
) -> (Value, Vec<(String, Vec<u8>)>) {
    let bar = bar.min(9_999);
    let bars = bars.clamp(1, MAX_KEPT);
    let from = bar * song.time_sig.bar_beats() * PPQ;
    let span = (
        u64::from(from),
        u64::from(from) + (f64::from(bars) * STEPS * STEP) as u64,
    );
    let mut samples: Vec<(String, Vec<u8>)> = Vec::new();
    let mut keep = |path: Option<&ContentPath>| -> Option<String> {
        let ContentPath::Shorthand {
            root: ContentRoot::User,
            relative,
        } = path?
        else {
            return None;
        };
        if sound && !samples.iter().any(|(p, _)| p == relative) {
            let bytes = files
                .read_user_file(&files.user_dir()?.join(relative))
                .ok()?;
            samples.push((relative.clone(), bytes));
        }
        Some(relative.clone())
    };
    let mut channels = Vec::new();
    let mut sources = Vec::new();
    for index in song.playlist() {
        let ch: &Channel = &song.channels[index];
        let played = |kind: LaneKind| {
            (ch.lanes.iter())
                .filter(move |l| l.kind == kind)
                .flat_map(|l| &l.clips)
                .filter(|c| !c.muted && c.loop_ticks().is_some())
                .flat_map(move |c| c.plays_to_draw(span.0, span.1, 1.0))
                .map(move |(tick, e)| ((tick - span.0) as f64 / STEP, *e))
        };
        if let Some(kit) = &ch.drum_kit {
            let swing = (ch.lanes.iter()).find(|l| l.kind == LaneKind::Drums);
            let hits: Vec<_> = played(LaneKind::Drums).collect();
            let rows: Vec<Value> = (kit.slots.iter().enumerate())
                .filter_map(|(pad, slot)| {
                    let mine = hits.iter().filter_map(|(at, e)| match *e {
                        Event::Drum {
                            pad: p,
                            velocity,
                            value,
                            ..
                        } if usize::from(p) == pad => {
                            Some((*at, f64::from(velocity) / 255.0, semitones(value)))
                        }
                        _ => None,
                    });
                    let mine: Vec<_> = mine.collect();
                    let tone = mine.first()?.2;
                    let builtin = slot.folder.strip_prefix("Built-in/");
                    Some(json!({
                        "pad": pad,
                        "name": slot.display_name(),
                        "sample": slot.name,
                        "file": keep(slot.file.path.as_ref()),
                        "builtin": builtin,
                        "level": slot.params[0],
                        "tone": tone,
                        "hits": mine.iter().map(|h| [h.0, h.1]).collect::<Vec<_>>(),
                    }))
                })
                .collect();
            if !rows.is_empty() {
                let swing = swing.map_or(0.0, |l| l.swing);
                sources.push(index);
                channels
                    .push(json!({ "id": ch.id, "name": ch.name, "swing": swing, "rows": rows }));
            }
            continue;
        }
        let notes: Vec<[f64; 4]> = played(LaneKind::Notes)
            .filter_map(|(at, e)| match e {
                Event::Note {
                    len_beats,
                    key,
                    velocity,
                    ..
                } => Some([
                    at,
                    len_beats * 4.0,
                    f64::from(key),
                    f64::from(velocity) / 255.0,
                ]),
                _ => None,
            })
            .collect();
        if !notes.is_empty() {
            sources.push(index);
            let expression: Vec<_> = played(LaneKind::Notes)
                .filter_map(|(_, e)| match e {
                    Event::Note { pan, slide, .. } => Some((pan, slide)),
                    _ => None,
                })
                .collect();
            channels.push(json!({
                "id": ch.id,
                "name": ch.name,
                "notes": notes,
                "expression": expression,
                "hit": one_shot(ch),
            }));
        }
    }
    if sound {
        let mut selected = song.clone();
        selected.play_loop = Some((from, span.1 as u32));
        let mut cache = crate::sample_cache::SampleCache::default();
        cache.load(&selected, &crate::sample_cache::reader(files));
        for (item, index) in channels.iter_mut().zip(sources) {
            let ch = &song.channels[index];
            if let Some(bytes) = snapshot(ch, from, span.1 as u32) {
                let path = format!("channel-{index}.flm");
                item["snapshot"] = json!(path);
                item["instrument"] = json!(
                    ch.rack
                        .modules
                        .first()
                        .map(|m| m.title())
                        .unwrap_or(&ch.name)
                );
                samples.push((path, bytes));
                if let Some(bytes) = preview(&selected, &cache, index) {
                    let path = format!("preview-{index}.wav");
                    item["preview"] = json!(path);
                    samples.push((path, bytes));
                }
            }
        }
    }
    // Whether drums play from there on, which a beat put there would add to or replace.
    let drums = (song.channels.iter())
        .flat_map(|c| &c.lanes)
        .filter(|l| l.kind == LaneKind::Drums)
        .flat_map(|l| &l.clips)
        .any(|c| !c.events.is_empty() && end_tick(c) > f64::from(from));
    let state = json!({
        "bpm": song.tempo_bpm,
        "bar": bar,
        "bars": bars,
        "total": (crate::render::song_length_beats(song) / f64::from(song.time_sig.bar_beats())) as u32,
        "drums": drums,
        "channels": channels,
    });
    (state, samples)
}

impl HoneydewApp {
    /// Each frame: the beats dropped on the editor, and the channel rack's `Beats` button.
    pub(super) fn beats(&mut self, ctx: &egui::Context, tick: u64) {
        if std::mem::take(&mut self.slots.channel_rack.beats) {
            // From the bar the playhead is in.
            let bar = tick / u64::from(self.song.time_sig.bar_beats() * PPQ);
            let bar = u32::try_from(bar).unwrap_or(0);
            let (state, _) = export(&self.song, &self.files, (bar, BARS), false);
            self.tell_beats(&state, &[]);
        }
        let ours = |f: &&egui::DroppedFile| {
            Path::new(&f.name)
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case(EXT))
        };
        let dropped: Vec<_> = ctx.input(|i| {
            let files = i.raw.dropped_files.iter().filter(ours);
            files.filter_map(|f| f.bytes.clone()).collect()
        });
        #[cfg(desktop)]
        let dropped = (dropped.into_iter().map(|b| b.to_vec())).chain(self.cloud.beats.drain(..));
        #[cfg(desktop)]
        let dropped: Vec<_> = dropped.collect();
        for bytes in dropped {
            let read = crate::zip::read(&bytes, MAX_BYTES).map_err(|e| e.to_string());
            let beat = read.and_then(|entries| {
                let json = entries.iter().find(|e| e.path == "beat.json");
                let json = json.ok_or("no beat.json")?;
                let beat = serde_json::from_slice::<Beat>(&json.data).map_err(|e| e.to_string())?;
                Ok((beat, entries))
            });
            match beat {
                Ok((beat, entries)) => self.take_beat(&beat, &entries, tick),
                Err(err) => self.files.flash(format!("No se pudo leer el beat: {err}")),
            }
            ctx.request_repaint();
        }
    }

    /// Hands the page what the song plays.
    fn tell_beats(&mut self, state: &Value, samples: &[(String, Vec<u8>)]) {
        #[cfg(not(target_os = "macos"))]
        crate::project_files::cloud_beats(&state.to_string(), samples);
        #[cfg(target_os = "macos")]
        if let Err(why) = self.cloud.beats_over(&state.to_string(), samples) {
            self.files.flash(why);
        }
    }

    /// Plays what is picked of the bars, from the first when they are others or nothing played.
    fn listen(&mut self, beat: &Beat, tick: u64) {
        let bar = self.song.time_sig.bar_beats() * PPQ;
        let from = beat.at.min(9_999) * bar;
        let to = from + beat.bars.clamp(1, MAX_KEPT) * bar;
        let was = self.listen.take();
        let moved = was.as_ref().is_none_or(|l| l.span != (from, to));
        self.listen = Some(Listen {
            picks: beat.picks.clone().unwrap_or_default(),
            span: (from, to),
            back: was.map_or(tick, |l| l.back),
        });
        let start = moved || !self.main_screen.playing;
        let at = if start { u64::from(from) } else { tick };
        self.rebuild_as(at, Handover::Edit);
        if start {
            self.audio.send(AudioCommand::Seek(at));
            self.main_screen.playing = true;
            self.audio.send(AudioCommand::Play);
        }
    }

    fn hush(&mut self) {
        let Some(listen) = self.listen.take() else {
            return;
        };
        if self.main_screen.playing {
            self.main_screen.playing = false;
            self.audio.send(AudioCommand::Stop);
        }
        self.rebuild_as(listen.back, Handover::Edit);
        self.audio.send(AudioCommand::Seek(listen.back));
    }

    fn take_beat(&mut self, beat: &Beat, entries: &[crate::zip::Entry], tick: u64) {
        match beat.mode.as_str() {
            "export" => {
                let span = (beat.at, beat.bars);
                let song = beat.picks.as_ref().map(|p| picked(&self.song, p));
                let song = song.as_ref().unwrap_or(&self.song);
                let (mut state, samples) = export(song, &self.files, span, beat.sound);
                state["reply"] = json!(beat.reply);
                return self.tell_beats(&state, &samples);
            }
            "listen" => return self.listen(beat, tick),
            "hush" => return self.hush(),
            _ => self.hush(),
        }
        match beat.mode.as_str() {
            "cancel" => {
                if let Some(trial) = self.trial.take() {
                    self.song = *trial.before;
                    self.selected_channel = trial.selected;
                    self.stop_beat();
                    self.song_edited(SongEdit::Final, tick);
                }
                return;
            }
            "keep" => {
                if self.trial.take().is_some() {
                    self.stop_beat();
                    self.song_edited(SongEdit::Final, tick);
                }
                return;
            }
            _ => {}
        }
        keep_samples(&mut self.files, entries);
        let trying = beat.mode == "try";
        let (before, selected) = match self.trial.take() {
            Some(trial) => (trial.before, trial.selected),
            None => (Box::new(self.song.clone()), self.selected_channel),
        };
        let mut song = (*before).clone();
        let Some(channel) = insert(&mut song, beat, &self.files) else {
            self.trial = trying.then_some(Trial { before, selected });
            return self.files.flash("La canción ya no acepta más canales");
        };
        if beat.layers.len() > 63 {
            return self.files.flash("Demasiados canales");
        }
        for part in &beat.layers {
            if part.replace
                || !part.layers.is_empty()
                || insert(&mut song, part, &self.files).is_none()
            {
                return self.files.flash("No se pudo insertar el beat completo");
            }
        }
        let mut missing = std::collections::BTreeSet::new();
        let indices = std::iter::once(channel)
            .chain(song.channels.len() - beat.layers.len()..song.channels.len());
        for (idx, part) in indices.zip(std::iter::once(beat).chain(&beat.layers)) {
            if restore(&mut song, idx, part, entries).is_none() {
                self.trial = trying.then_some(Trial { before, selected });
                return self.files.flash("No se pudo recuperar el rack del beat");
            }
            for m in &song.channels[idx].rack.modules {
                if let Some(p) = m.file.plugin.as_deref()
                    && !crate::plugins::installed(p)
                    && !crate::plugins::maps::has(m)
                    && crate::song::plugin::is_plugin(m.type_id)
                {
                    missing.insert(p.name.clone());
                }
            }
        }
        if !missing.is_empty() {
            self.files.message = Some(vec![format!(
                "Faltan plugins: {}",
                missing.into_iter().collect::<Vec<_>>().join(", ")
            )]);
        }
        let read = crate::sample_cache::reader(&self.files);
        for idx in std::iter::once(channel)
            .chain(song.channels.len() - beat.layers.len()..song.channels.len())
        {
            for module in &mut song.channels[idx].rack.modules {
                crate::panels::cstm::load_dw_program(module, &read);
            }
        }
        drop(read);
        self.song = song;
        self.selected_channel = channel;
        if !trying {
            self.song_edited(SongEdit::Final, tick);
            self.nav.view = crate::ui::views::View::ChannelRack;
            return;
        }
        self.trial = Some(Trial { before, selected });
        self.song_edited(SongEdit::Audition, tick);
        // It is heard from its first bar.
        if !self.main_screen.playing {
            let bar = self.song.time_sig.bar_beats() * PPQ;
            let at = u64::from(beat.at.min(9_999) * bar);
            self.audio.send(AudioCommand::Seek(at));
            self.main_screen.play_start = at;
            self.main_screen.playing = true;
            self.audio.send(AudioCommand::Play);
        }
    }

    fn stop_beat(&mut self) {
        if self.main_screen.playing {
            self.main_screen.playing = false;
            self.audio.send(AudioCommand::Stop);
            self.audio
                .send(AudioCommand::Seek(self.main_screen.play_start));
        }
    }
}

#[cfg(test)]
mod snapshot_tests {
    use super::*;

    #[test]
    fn restores_mixer_and_keeps_new_notes() {
        let mut song = Song::default();
        song.add_channel(ChannelKind::Synth(SynthKind::MiniSynth));
        let ch = &mut song.channels[1];
        ch.params.0[0] = 0.42;
        let bytes = snapshot(ch, 0, 8 * PPQ).unwrap();
        ch.params.0[0] = 0.9;
        ch.lanes[0].add_clip(0, 8.0);
        let beat: Beat =
            serde_json::from_value(json!({"mode":"new","snapshot":"rack-test.flm"})).unwrap();
        let entries = [crate::zip::Entry {
            path: "rack-test.flm".into(),
            data: bytes,
        }];
        assert!(restore(&mut song, 1, &beat, &[]).is_none());
        restore(&mut song, 1, &beat, &entries).unwrap();
        assert!((song.channels[1].params.0[0] - 0.42).abs() < 0.001);
        assert_eq!(song.channels[1].lanes[0].clips.len(), 1);
    }
}
