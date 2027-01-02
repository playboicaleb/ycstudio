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
//! A rack kept with a beat names its samples by their path in the user's folder, so they go with it (`samples`): in
//! another song, or a friend's, that path has nothing. One kept before they did plays its sound cut from the audio of
//! it (`cut`).
//!
//! To keep a part of the song, the page asks for the bars it wants (`export`), has the studio play what is picked of
//! them (`listen`, `hush`: [`Listen`], which leaves the song itself alone), and asks once more with its sound.

use std::path::Path;

use eframe::egui;
use honeydew_audio::device::AudioCommand;
use honeydew_audio::mapped::MAPPED;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Handover, HoneydewApp, SongEdit};
use crate::flm::chunk::{ContentPath, ContentRoot};
use crate::flm::sf2d::Sf2d;
use crate::project_files::{ProjectFiles, SAMPLES_FOLDER};
use crate::song::plugin::PLUGIN_INSTRUMENT;
use crate::song::{
    Channel, ChannelKind, Clip, DrumKit, Event, Lane, LaneKind, ModuleInstance, PPQ, SamplerSlot,
    Song, SynthKind,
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
/// The sounds one kit takes from a beat.
const PADS: usize = 16;
const MAX_HITS: usize = 4096;
const MAX_BYTES: u64 = 128 << 20;
/// The most that the samples of one rack may take to be kept with it.
const MAX_SAMPLES: usize = 48 << 20;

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
    /// All of the song, a channel's rack being another (its id): a voice preset is tried.
    rack: Option<(i32, crate::song::Rack)>,
}

impl Listen {
    pub(super) fn song(&self, song: &Song) -> Song {
        let mut song = match &self.rack {
            None => picked(song, &self.picks),
            Some((id, rack)) => {
                let mut song = song.clone();
                if let Some(ch) = song.channels.iter_mut().find(|c| c.id == *id) {
                    ch.rack.clone_from(rack);
                }
                song
            }
        };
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
    /// `new` (a song made of it), `add` (its rows are more sounds for the drums), `try`, `keep` or `cancel`; or of the song's own bars, `export`, `listen` or `hush`.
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
    /// The samples of `snapshot`: their path in the user's folder, and their file in the ZIP.
    #[serde(default)]
    samples: std::collections::BTreeMap<String, String>,
    /// The audio of it at `bpm`, for a `snapshot` whose samples are nowhere.
    cut: Option<String>,
    bpm: Option<f64>,
    /// For the song that the page is opening: it waits for it.
    #[serde(default)]
    into: bool,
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

/// The user files that the rack of `ch` plays and `read` does not give.
fn lacks(ch: &Channel, read: &dyn Fn(&ContentPath) -> Option<Vec<u8>>) -> Vec<String> {
    let mut song = Song::default();
    let mut ch = ch.clone();
    // A kit's own samples are its rows'.
    ch.drum_kit = None;
    ch.lanes.clear();
    song.channels.push(ch);
    let out = std::cell::RefCell::new(Vec::new());
    crate::sample_cache::SampleCache::default().load(&song, &|path: &ContentPath| {
        let bytes = read(path);
        if let ContentPath::Shorthand {
            root: ContentRoot::User,
            relative,
        } = path
            && bytes.is_none()
            && !out.borrow().contains(relative)
        {
            out.borrow_mut().push(relative.clone());
        }
        bytes
    });
    out.into_inner()
}

/// The user files that the saved rack `rack` plays, by their path: what its beat must have in `samples`.
#[cfg(any(target_arch = "wasm32", test))]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen::prelude::wasm_bindgen)]
pub fn beat_files(rack: &[u8]) -> Vec<String> {
    let channel = crate::flm::read(rack)
        .ok()
        .and_then(|mut s| s.channels.pop());
    channel.map_or_else(Vec::new, |ch| lacks(&ch, &|_| None))
}

/// Writes the samples of `beat`'s rack where nothing else is, and returns where each went. One that is already at its
/// own path stays there.
fn place_samples(
    files: &mut ProjectFiles,
    beat: &Beat,
    entries: &[crate::zip::Entry],
) -> std::collections::BTreeMap<String, String> {
    let mut out = std::collections::BTreeMap::new();
    let (Some(user), Some(rack)) = (files.user_dir().map(Path::to_owned), &beat.snapshot) else {
        return out;
    };
    let key: String = (rack.chars().filter(char::is_ascii_hexdigit))
        .rev()
        .take(10)
        .collect();
    for (path, entry) in &beat.samples {
        let Some(entry) = entries.iter().find(|e| e.path == *entry) else {
            continue;
        };
        if !ProjectFiles::stays_inside(Path::new(path)) {
            continue;
        }
        let same = |at: &Path| files.read_user_file(at).is_ok_and(|b| b == entry.data);
        if same(&user.join(path)) {
            continue;
        }
        // Its whole path under a folder of the rack's: an SFZ finds its samples beside it.
        let to = format!("{SAMPLES_FOLDER}/Beats/{key}/{path}");
        if !same(&user.join(&to))
            && let Err(err) = files.write_user_file(&user.join(&to), entry.data.clone())
        {
            eprintln!("beat sample {path}: {err}");
            continue;
        }
        out.insert(path.clone(), to);
    }
    out
}

/// The sound of `beat`'s track, cut from the audio of it: its note that sounds alone the longest, and that note's key.
fn cut_sound(beat: &Beat, wav: &[u8]) -> Option<(Vec<u8>, u8)> {
    let sound = honeydew_audio::sample::decode(wav).ok()?;
    let rate = f64::from(sound.sample_rate);
    let step = 60.0 / beat.bpm.filter(|b| (40.0..=240.0).contains(b))? / 4.0 * rate;
    let end = f64::from(beat.bars.clamp(1, MAX_KEPT)) * STEPS;
    let mut notes: Vec<_> = beat.notes.iter().filter(|n| n[0] < end).collect();
    notes.sort_by(|a, b| a[0].total_cmp(&b[0]));
    let alone = |i: usize| {
        let next = notes.get(i + 1).map_or(end, |n| n[0]);
        let before = i.checked_sub(1).map(|i| notes[i][0]);
        (before != Some(notes[i][0])).then_some((next - notes[i][0], i))
    };
    let (long, i) = (0..notes.len())
        .filter_map(alone)
        .max_by(|a, b| a.0.total_cmp(&b.0).then(b.1.cmp(&a.1)))?;
    let from = (notes[i][0] * step) as usize;
    let len = (long * step).min(rate * 8.0) as usize;
    let part = |side: &[f32]| {
        let mut part: Vec<f32> = side.iter().skip(from).take(len).copied().collect();
        // No click where the next note was.
        let fade = part.len().min((rate * 0.01) as usize);
        let at = part.len() - fade;
        for (i, s) in part[at..].iter_mut().enumerate() {
            *s *= 1.0 - (i + 1) as f32 / fade as f32;
        }
        part
    };
    let left = part(&sound.left);
    let right = sound
        .right
        .as_ref()
        .map_or_else(|| left.clone(), |r| part(r));
    let loudest = left.iter().chain(&right).fold(0f32, |m, s| m.max(s.abs()));
    (loudest > 0.001).then(|| {
        let wav = honeydew_audio::wav_writer::float32_wav(sound.sample_rate, &[left, right]);
        (wav, notes[i][2].clamp(0.0, 127.0) as u8)
    })
}

/// The saved rack of `beat` lacks a sample that is nowhere: channel `index` of `song` plays the sound cut from the
/// beat's audio. Whether it does; otherwise the rack goes on.
fn play_cut(
    song: &mut Song,
    index: usize,
    beat: &Beat,
    entries: &[crate::zip::Entry],
    files: &mut ProjectFiles,
) -> bool {
    let Some(audio) = (beat.cut.as_ref()).and_then(|p| entries.iter().find(|e| e.path == *p))
    else {
        return false;
    };
    let Some(user) = files.user_dir().map(Path::to_owned) else {
        return false;
    };
    let rack = (entries.iter()).find(|e| Some(&e.path) == beat.snapshot.as_ref());
    let channel = rack
        .and_then(|e| crate::flm::read(&e.data).ok())
        .and_then(|mut s| s.channels.pop());
    let short = channel.is_some_and(|ch| {
        lacks(&ch, &crate::sample_cache::reader(files))
            .iter()
            .any(|path| !beat.samples.contains_key(path))
    });
    if !short {
        return false;
    }
    let Some((wav, root)) = cut_sound(beat, &audio.data) else {
        return false;
    };
    let name: String = (song.channels[index].name.chars())
        .map(|c| {
            if "/\\:*?\"<>|".contains(c) || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    let tag = honeydew_audio::sample::decode(&wav).map_or(0, |s| s.left.len());
    let Some(path) = sample(&format!("{} ({tag}).wav", name.trim_matches(['.', ' ']))) else {
        return false;
    };
    let ContentPath::Shorthand { relative, .. } = &path else {
        return false;
    };
    let at = user.join(relative);
    if files.write_user_file(&at, wav).is_err() {
        return false;
    }
    crate::project_files::load_sample(song, index, &path, &at, root, files);
    true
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

/// The pad that plays `row`.
fn slot(row: &Row) -> Option<SamplerSlot> {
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
    Some(slot)
}

/// Puts the sounds of `rows` in the song's last drums with a pad free, or in new ones; what the others play stays.
/// Returns the channel of the last.
fn add_sounds(song: &mut Song, rows: &[Row]) -> Option<usize> {
    let mut last = None;
    for row in rows {
        let slot = slot(row)?;
        let free = |kit: &DrumKit| kit.slots.len() < PADS;
        let place = (song.channels.iter()).rposition(|c| c.drum_kit.as_ref().is_some_and(free));
        let index = match place {
            Some(index) => index,
            None => {
                let index = song.insert_channel(song.channels.len(), ChannelKind::Drums)?;
                song.channels[index].drum_kit = Some(DrumKit::default());
                index
            }
        };
        let kit = song.channels[index].drum_kit.as_mut()?;
        kit.insert_slot(kit.slots.len(), slot);
        last = Some(index);
    }
    last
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
        for (pad, row) in beat.rows.iter().take(PADS).enumerate() {
            let slot = slot(row)?;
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

/// The beat of `json` with the saved rack `rack`, as a WAV; `None` when a plugin of the rack does not run on the web.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn render_beat(json: &str, rack: &[u8]) -> Option<Vec<u8>> {
    render_rack(json, rack, None)
}

/// [`render_beat`] of a rack kept with its samples: `paths`, where it has each, and `files`.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn render_beat_sampled(
    json: &str,
    rack: &[u8],
    paths: Vec<String>,
    files: Vec<web_sys::js_sys::Uint8Array>,
) -> Option<Vec<u8>> {
    let files = files.iter().map(|f| f.to_vec());
    let samples: Vec<_> = (paths.into_iter().zip(files))
        .map(|(path, data)| crate::zip::Entry { path, data })
        .collect();
    render_sampled(json, rack, None, &samples)
}

/// [`render_beat`] with something else in the place of an instrument plugin that does not run here: the user's copy of
/// it, whose files are `paths` and `files` (its SFZ or preset first), or with none a sound of ours like its name.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn render_beat_with(
    json: &str,
    rack: &[u8],
    paths: Vec<String>,
    files: Vec<web_sys::js_sys::Uint8Array>,
) -> Option<Vec<u8>> {
    let files = files.iter().map(|f| f.to_vec());
    let copy: Vec<_> = (paths.into_iter().zip(files))
        .map(|(path, data)| crate::zip::Entry { path, data })
        .collect();
    render_rack(json, rack, Some(&copy))
}

/// What to look a saved rack's plugin up by: the plugin's name (empty where it does not say), then the names its
/// preset may have, the likeliest first.
#[cfg(any(target_arch = "wasm32", test))]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen::prelude::wasm_bindgen)]
pub fn beat_plugin(rack: &[u8]) -> Vec<String> {
    let channel = crate::flm::read(rack)
        .ok()
        .and_then(|mut s| s.channels.pop());
    let Some(channel) = channel else {
        return Vec::new();
    };
    let Some(module) = (channel.rack.modules.iter())
        .find(|m| m.type_id == PLUGIN_INSTRUMENT || m.type_id == MAPPED)
    else {
        return Vec::new();
    };
    // The Knobs do not say which plugin their preset is of.
    let plugin = match module.type_id {
        MAPPED => "",
        _ => module.title(),
    };
    // A copy in the plugin's module says which recording it is.
    let copy = (module.file.custom_data.as_deref())
        .and_then(Sf2d::read)
        .and_then(|sf2d| match sf2d.path {
            ContentPath::Shorthand { relative, .. } | ContentPath::Plain(relative) => {
                Some(Path::new(&relative).file_stem()?.to_str()?.to_owned())
            }
        });
    let names = [
        copy,
        Some(module.file.preset_name.clone()),
        Some(channel.file.preset_name.clone()),
        Some(channel.name.clone()),
    ];
    std::iter::once(plugin.to_owned())
        .chain(
            names
                .into_iter()
                .flatten()
                .filter(|n| !n.is_empty() && n != "Default"),
        )
        .collect()
}

/// Whether `module` is a plugin that has nothing to play on the web.
fn unplayable(module: &ModuleInstance) -> bool {
    crate::song::plugin::is_plugin(module.type_id) && !crate::plugins::maps::has(module)
}

/// [`render_beat`] (`copy` is `None`) and `render_beat_with`.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
fn render_rack(json: &str, rack: &[u8], copy: Option<&[crate::zip::Entry]>) -> Option<Vec<u8>> {
    render_sampled(json, rack, copy, &[])
}

/// [`render_rack`] with the rack's own samples, each by the path that it has for it.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
fn render_sampled(
    json: &str,
    rack: &[u8],
    copy: Option<&[crate::zip::Entry]>,
    samples: &[crate::zip::Entry],
) -> Option<Vec<u8>> {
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
    let restored = restore(&mut song, index, &beat, &[entry], &Default::default());
    let modules = &song.channels[index].rack.modules;
    match copy {
        None if restored.is_none() || modules.iter().any(unplayable) => return None,
        None => {}
        Some(copy) => {
            let missing = (modules.iter())
                .find(|m| m.type_id == PLUGIN_INSTRUMENT && unplayable(m))
                .map(|m| m.title().to_owned());
            // An effect that does not run here lets the sound through.
            if missing.is_some() || restored.is_none() {
                let ch = &mut song.channels[index];
                if !copy.is_empty() {
                    put_copy(ch, copy)?;
                } else {
                    let name = ch.name.clone();
                    let names = [name.as_str(), missing.as_deref().unwrap_or_default()];
                    crate::smf::gm::stand_in(&mut song, index, &names, files.factory);
                }
            }
        }
    }
    let read = copy_reader(&files, copy.unwrap_or(samples));
    for m in &mut song.channels[index].rack.modules {
        crate::panels::cstm::load_dw_program(m, &read);
    }
    song.play_loop = Some((0, beat.bars * 4 * PPQ));
    let mut cache = crate::sample_cache::SampleCache::default();
    cache.load(&song, &read);
    preview(&song, &cache, index)
}

/// Reads the files of `copy`, then the user's.
fn copy_reader<'a>(
    files: &'a ProjectFiles,
    copy: &'a [crate::zip::Entry],
) -> impl Fn(&ContentPath) -> Option<Vec<u8>> + 'a {
    let library = crate::sample_cache::reader(files);
    move |path| {
        if let ContentPath::Shorthand {
            root: ContentRoot::User,
            relative,
        } = path
            && let Some(name) = relative.strip_prefix(COPY_FOLDER)
        {
            return Some(copy.iter().find(|e| e.path == name)?.data.clone());
        }
        // A rack's own sample goes by its path in the folder of who kept it.
        if let ContentPath::Shorthand {
            root: ContentRoot::User,
            relative,
        } = path
            && let Some(entry) = copy.iter().find(|e| e.path == *relative)
        {
            return Some(entry.data.clone());
        }
        library(path)
    }
}

/// The voice `wav` through the effect whose preset file is the first of `presets`, for the library's page to try it.
/// The others are presets of the same plugin, for one that says that its map is in another ([`mapped_preset`]).
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn render_effect(presets: Vec<web_sys::js_sys::Uint8Array>, wav: &[u8]) -> Option<Vec<u8>> {
    let presets: Vec<_> = presets.iter().map(|p| p.to_vec()).collect();
    through_effect(&presets, wav)
}

/// The voice `wav` through a voice preset, `modules` as [`voice_presets::encode`] makes them, tuned to `key`. `maps`:
/// the presets of its plugins that hold their maps.
///
/// [`voice_presets::encode`]: crate::ui::views::rack::voice_presets::encode
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn render_voice(
    modules: Vec<String>,
    maps: Vec<web_sys::js_sys::Uint8Array>,
    wav: &[u8],
    key: usize,
    minor: bool,
) -> Option<Vec<u8>> {
    let maps: Vec<_> = maps.iter().map(|p| p.to_vec()).collect();
    through_voice(&modules, &maps, wav, (key, minor))
}

/// The ready-made voice presets a new one may start from, in JSON.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn voice_starts() -> String {
    crate::ui::views::rack::voice_presets::starts().to_string()
}

#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
fn through_voice(
    modules: &[String],
    maps: &[Vec<u8>],
    wav: &[u8],
    key: (usize, bool),
) -> Option<Vec<u8>> {
    use crate::ui::views::rack::voice_presets;
    use base64::prelude::{BASE64_STANDARD, Engine as _};
    let files = modules.iter().map(|m| BASE64_STANDARD.decode(m).ok());
    let one = |own: Vec<u8>| {
        // One whose map is not at hand is left out.
        let files: Vec<_> = std::iter::once(own).chain(maps.iter().cloned()).collect();
        mapped_preset(&files)
    };
    let chain: Vec<_> = files.flatten().filter_map(one).collect();
    let mut channel = Channel::new("Voz".into(), ChannelKind::AudioClip, 0.0);
    voice_presets::apply(&mut channel, chain, "", key);
    through_rack(channel.rack, wav)
}

/// The module of the preset file that is the first of `presets`, with its plugin's map from another of them when it only
/// says that it has one.
fn mapped_preset(presets: &[Vec<u8>]) -> Option<ModuleInstance> {
    use crate::plugins::maps;
    let read = |bytes: &Vec<u8>| crate::flm::read_preset(bytes, None).ok();
    let mut preset = read(presets.first()?)?;
    if maps::shares(&preset) {
        let of = |m: &ModuleInstance| {
            let plugin = m.file.plugin.as_deref();
            maps::has(m)
                && plugin.is_some_and(|p| {
                    (preset.file.plugin.as_deref()).is_some_and(|own| own.same_identity(p))
                })
        };
        let whole = presets[1..].iter().filter_map(read).find(of)?;
        preset.file.custom_data = whole.file.custom_data;
    }
    Some(preset)
}

#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
fn through_effect(presets: &[Vec<u8>], wav: &[u8]) -> Option<Vec<u8>> {
    let preset = mapped_preset(presets)?;
    let mut rack = crate::song::Rack::default();
    rack.add(preset.type_id);
    rack.modules.last_mut()?.load_preset(preset);
    through_rack(rack, wav)
}

fn through_rack(rack: crate::song::Rack, wav: &[u8]) -> Option<Vec<u8>> {
    const BPM: f64 = 120.0;
    let voice = honeydew_audio::sample::decode(wav).ok()?;
    let beats = voice.left.len() as f64 / f64::from(voice.sample_rate) * BPM / 60.0;
    let mut song = Song {
        tempo_bpm: BPM,
        ..Song::default()
    };
    let index = song.insert_channel(1, ChannelKind::AudioClip)?;
    let mut slot = SamplerSlot::default();
    slot.file.path = Some(ContentPath::Shorthand {
        root: ContentRoot::User,
        relative: format!("{COPY_FOLDER}voice.wav"),
    });
    let channel = &mut song.channels[index];
    let clip = channel.lanes[0].add_clip(0, beats);
    clip.visible_len_beats = beats;
    clip.file.source_len_beats = beats;
    clip.file.sample = Some(Box::new(slot));
    channel.rack = rack;
    song.play_loop = Some((0, (beats * f64::from(PPQ)).ceil() as u32));
    let files = ProjectFiles::default();
    let voice = [crate::zip::Entry {
        path: "voice.wav".into(),
        data: wav.to_vec(),
    }];
    let mut cache = crate::sample_cache::SampleCache::default();
    cache.load(&song, &copy_reader(&files, &voice));
    preview(&song, &cache, index)
}

/// The audio file `bytes` as a WAV: not every iPhone's browser reads the OGG of the recorded instruments.
#[cfg_attr(target_arch = "wasm32", wasm_bindgen::prelude::wasm_bindgen)]
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub fn audio_to_wav(bytes: &[u8]) -> Option<Vec<u8>> {
    let sound = honeydew_audio::sample::decode(bytes).ok()?;
    let right = sound.right.as_ref().unwrap_or(&sound.left);
    let sides = [sound.left.to_vec(), right.to_vec()];
    Some(honeydew_audio::wav_writer::float32_wav(
        sound.sample_rate,
        &sides,
    ))
}

/// Where the files of a plugin's copy are while [`render_rack`] plays it.
const COPY_FOLDER: &str = "Beat copy/";

/// `ch` plays the copy of a plugin whose files are `copy`, in the place of its instrument; its effects stay.
fn put_copy(ch: &mut Channel, copy: &[crate::zip::Entry]) -> Option<()> {
    use crate::song::SynthKind::SoundFontPlayer;
    let main = copy.first()?;
    if main.path.to_ascii_lowercase().ends_with(".flmpst") {
        let presets: Vec<_> = copy.iter().map(|e| e.data.clone()).collect();
        let preset = mapped_preset(&presets)?;
        if preset.type_id != MAPPED && !crate::plugins::maps::instrument(&preset) {
            return None;
        }
        ch.kind = ChannelKind::Instrument;
        crate::smf::gm::instrument(&mut ch.rack, SoundFontPlayer).load_preset(preset);
        return Some(());
    }
    let sf2d = Sf2d {
        path: ContentPath::Shorthand {
            root: ContentRoot::User,
            relative: format!("{COPY_FOLDER}{}", main.path),
        },
        patch: 0,
    };
    let data = sf2d.write(None).ok()?;
    ch.kind = ChannelKind::Synth(SoundFontPlayer);
    let module = crate::smf::gm::instrument(&mut ch.rack, SoundFontPlayer);
    module.file.custom_data = Some(data);
    Some(())
}

/// Files by their path.
type Files = Vec<(String, Vec<u8>)>;

/// The track `ch` alone, with what its automation does in `[from, to)`, as a song file; and the user files its rack
/// plays, by the path that it has for them (`None`: more than a beat may take).
fn snapshot(
    ch: &Channel,
    (from, to): (u32, u32),
    files: &ProjectFiles,
) -> Option<(Vec<u8>, Option<Files>)> {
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
    // A kit's own samples go with its rows.
    let kit = track.drum_kit.take();
    part.channels.push(track);
    let (samples, _) = files.user_files_of(&mut part);
    let size: usize = samples.values().map(Vec::len).sum();
    let samples = (size <= MAX_SAMPLES).then(|| samples.into_iter().collect());
    part.channels.last_mut()?.drum_kit = kit;
    Some((crate::flm::write(&part).ok()?, samples))
}

fn restore(
    song: &mut Song,
    index: usize,
    beat: &Beat,
    entries: &[crate::zip::Entry],
    placed: &std::collections::BTreeMap<String, String>,
) -> Option<()> {
    let Some(path) = &beat.snapshot else {
        return Some(());
    };
    let entry = entries
        .iter()
        .find(|e| e.path == *path && path.starts_with("rack-"))?;
    let mut saved = crate::flm::read(&entry.data).ok()?;
    crate::project_files::relink(&mut saved, &|path| {
        let ContentPath::Shorthand {
            root: ContentRoot::User,
            relative,
        } = path
        else {
            return None;
        };
        Some(ContentPath::Shorthand {
            root: ContentRoot::User,
            relative: placed.get(&relative.replace('\\', "/"))?.clone(),
        })
    });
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
            if let Some((bytes, used)) = snapshot(ch, (from, span.1 as u32), files) {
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
                if let Some(used) = &used {
                    item["samples"] = json!(used.iter().map(|(path, _)| path).collect::<Vec<_>>());
                }
                for (path, bytes) in used.into_iter().flatten() {
                    if !samples.iter().any(|(p, _)| *p == path) {
                        samples.push((path, bytes));
                    }
                }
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
        let dropped = dropped.into_iter().map(|b| b.to_vec());
        #[cfg(desktop)]
        let dropped = dropped.chain(self.cloud.beats.drain(..));
        let dropped: Vec<Vec<u8>> = dropped.collect();
        let held = match self.files.song_here() {
            true => std::mem::take(&mut self.beats_held),
            false => Vec::new(),
        };
        for bytes in held.into_iter().chain(dropped) {
            let read = crate::zip::read(&bytes, MAX_BYTES).map_err(|e| e.to_string());
            let beat = read.and_then(|entries| {
                let json = entries.iter().find(|e| e.path == "beat.json");
                let json = json.ok_or("no beat.json")?;
                let beat = serde_json::from_slice::<Beat>(&json.data).map_err(|e| e.to_string())?;
                Ok((beat, entries))
            });
            match beat {
                Ok((beat, _)) if beat.into && !self.files.song_here() => {
                    self.beats_held.push(bytes);
                }
                Ok((beat, entries)) => {
                    let done = self.take_beat(&beat, &entries, tick);
                    if let Err(why) = &done {
                        self.files.flash(why.clone());
                    }
                    if beat.reply != 0 && beat.mode != "export" {
                        let state = json!({ "reply": beat.reply, "failed": done.err() });
                        self.tell_beats(&state, &[]);
                    }
                }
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
        let picks = beat.picks.clone().unwrap_or_default();
        self.hear(picks, (beat.at, beat.bars), None, tick);
    }

    /// Plays the song from its bar `at` on, for `bars`: what `picks` says of it, or all with another rack.
    pub(super) fn hear(
        &mut self,
        picks: Picks,
        (at, bars): (u32, u32),
        rack: Option<(i32, crate::song::Rack)>,
        tick: u64,
    ) {
        let bar = self.song.time_sig.bar_beats() * PPQ;
        let from = at.min(9_999) * bar;
        let to = from + bars.clamp(1, MAX_KEPT) * bar;
        let was = self.listen.take();
        let moved = was.as_ref().is_none_or(|l| l.span != (from, to));
        self.listen = Some(Listen {
            picks,
            span: (from, to),
            back: was.map_or(tick, |l| l.back),
            rack,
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

    pub(super) fn hush(&mut self) {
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

    fn take_beat(
        &mut self,
        beat: &Beat,
        entries: &[crate::zip::Entry],
        tick: u64,
    ) -> Result<(), String> {
        match beat.mode.as_str() {
            "export" => {
                let span = (beat.at, beat.bars);
                let song = beat.picks.as_ref().map(|p| picked(&self.song, p));
                let song = song.as_ref().unwrap_or(&self.song);
                let (mut state, samples) = export(song, &self.files, span, beat.sound);
                state["reply"] = json!(beat.reply);
                self.tell_beats(&state, &samples);
                return Ok(());
            }
            "listen" => {
                self.listen(beat, tick);
                return Ok(());
            }
            "hush" => {
                self.hush();
                return Ok(());
            }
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
                return Ok(());
            }
            "keep" => {
                if self.trial.take().is_some() {
                    self.stop_beat();
                    self.song_edited(SongEdit::Final, tick);
                }
                return Ok(());
            }
            _ => {}
        }
        keep_samples(&mut self.files, entries);
        if beat.mode == "add" {
            let mut song = self.song.clone();
            let channel = add_sounds(&mut song, &beat.rows);
            self.selected_channel = channel.ok_or("La canción ya no acepta más canales")?;
            self.song = song;
            self.song_edited(SongEdit::Final, tick);
            self.nav.view = crate::ui::views::View::ChannelRack;
            return Ok(());
        }
        let trying = beat.mode == "try";
        let (before, selected) = match self.trial.take() {
            Some(trial) => (trial.before, trial.selected),
            None => (Box::new(self.song.clone()), self.selected_channel),
        };
        let mut song = (*before).clone();
        let Some(channel) = insert(&mut song, beat, &self.files) else {
            self.trial = trying.then_some(Trial { before, selected });
            return Err("La canción ya no acepta más canales".into());
        };
        if beat.layers.len() > 63 {
            return Err("Demasiados canales".into());
        }
        for part in &beat.layers {
            if part.replace
                || !part.layers.is_empty()
                || insert(&mut song, part, &self.files).is_none()
            {
                return Err("La canción no tiene lugar para todo el beat".into());
            }
        }
        let mut missing = std::collections::BTreeSet::new();
        let indices = std::iter::once(channel)
            .chain(song.channels.len() - beat.layers.len()..song.channels.len());
        for (idx, part) in indices.zip(std::iter::once(beat).chain(&beat.layers)) {
            if play_cut(&mut song, idx, part, entries, &mut self.files) {
                continue;
            }
            let placed = place_samples(&mut self.files, part, entries);
            if restore(&mut song, idx, part, entries, &placed).is_none() {
                self.trial = trying.then_some(Trial { before, selected });
                return Err("No se pudo recuperar el rack del beat".into());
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
            return Ok(());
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
        Ok(())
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

    fn memory() -> ProjectFiles {
        ProjectFiles::with_provider(Box::new(crate::project_files::mem::MemFiles::default()))
    }

    fn wav(hz: f32, secs: f32) -> Vec<u8> {
        let tone: Vec<f32> = (0..(44100.0 * secs) as usize)
            .map(|i| (i as f32 / 44100.0 * hz * std::f32::consts::TAU).sin() * 0.5)
            .collect();
        honeydew_audio::wav_writer::float32_wav(44100, &[tone.clone(), tone])
    }

    fn loudest(wav: &[u8]) -> f32 {
        let sound = honeydew_audio::sample::decode(wav).unwrap();
        sound.left.iter().fold(0f32, |m, s| m.max(s.abs()))
    }

    /// A sampler's rack as a song that has its sample keeps it, and the files that go with it.
    fn sampler() -> (Vec<u8>, Vec<(String, Vec<u8>)>) {
        let mut files = memory();
        let path = ContentPath::Shorthand {
            root: ContentRoot::User,
            relative: "Unzipped songs/mar/Conga.wav".into(),
        };
        let at = (files.user_dir().unwrap()).join("Unzipped songs/mar/Conga.wav");
        files.write_user_file(&at, wav(220.0, 0.5)).unwrap();
        let mut song = Song::default();
        song.add_channel(ChannelKind::Synth(SynthKind::MiniSynth));
        crate::project_files::load_sample(&mut song, 1, &path, &at, 60, &files);
        let (rack, samples) = snapshot(&song.channels[1], (0, 4 * PPQ), &files).unwrap();
        (rack, samples.unwrap())
    }

    /// In another's song, or another user's, a sampler of a beat still has its sample.
    #[test]
    fn the_samples_of_a_rack_go_with_it() {
        let (rack, samples) = sampler();
        assert_eq!(samples.len(), 1);
        assert_eq!(beat_files(&rack), ["Unzipped songs/mar/Conga.wav"]);
        let json = r#"{"mode":"new","snapshot":"rack-preview","tempo":120,"bars":1,"notes":[[0,4,60,0.8]]}"#;
        assert!(render_rack(json, &rack, None).is_none(), "nothing to play");
        let entry = |path: &str, data: &[u8]| crate::zip::Entry {
            path: path.into(),
            data: data.to_vec(),
        };
        let own = [entry(&samples[0].0, &samples[0].1)];
        assert!(loudest(&render_sampled(json, &rack, None, &own).unwrap()) > 0.05);

        // In a song that has none of it.
        let mut files = memory();
        let beat: Beat = serde_json::from_value(json!({
            "mode": "new", "name": "Conga", "bars": 1, "len": 1, "bpm": 120,
            "notes": [[0, 4, 60, 0.8]], "snapshot": "rack-abc123.flm",
            "samples": { "Unzipped songs/mar/Conga.wav": "samples/1" },
        }))
        .unwrap();
        let entries = [
            entry("rack-abc123.flm", &rack),
            entry("samples/1", &samples[0].1),
        ];
        let mut song = Song::default();
        let index = insert(&mut song, &beat, &files).unwrap();
        let placed = place_samples(&mut files, &beat, &entries);
        restore(&mut song, index, &beat, &entries, &placed).unwrap();
        let read = crate::sample_cache::reader(&files);
        assert!(lacks(&song.channels[index], &read).is_empty());
        // Where the song has it already, it is not written again.
        let at = files
            .user_dir()
            .unwrap()
            .join("Unzipped songs/mar/Conga.wav");
        drop(read);
        files.write_user_file(&at, samples[0].1.clone()).unwrap();
        assert!(place_samples(&mut files, &beat, &entries).is_empty());
    }

    /// A beat kept before its samples were plays them cut from its audio, on the same key.
    #[test]
    fn a_beat_without_its_samples_plays_its_audio() {
        let (rack, samples) = sampler();
        let json = r#"{"mode":"new","snapshot":"rack-preview","tempo":120,"bars":1,"notes":[[0,1,62,0.8],[4,4,62,0.8]]}"#;
        let own = [crate::zip::Entry {
            path: samples[0].0.clone(),
            data: samples[0].1.clone(),
        }];
        let audio = render_sampled(json, &rack, None, &own).unwrap();
        let entry = |path: &str, data: &[u8]| crate::zip::Entry {
            path: path.into(),
            data: data.to_vec(),
        };
        let entries = [entry("rack-abc123.flm", &rack), entry("cut.wav", &audio)];
        let beat: Beat = serde_json::from_value(json!({
            "mode": "new", "name": "Conga", "bars": 1, "len": 1, "bpm": 120,
            "notes": [[0, 1, 62, 0.8], [4, 4, 62, 0.8]], "snapshot": "rack-abc123.flm", "cut": "cut.wav",
        }))
        .unwrap();
        let mut files = memory();
        let mut song = Song {
            tempo_bpm: 120.0,
            ..Song::default()
        };
        let index = insert(&mut song, &beat, &files).unwrap();
        assert!(play_cut(&mut song, index, &beat, &entries, &mut files));
        song.play_loop = Some((0, 4 * PPQ));
        let mut cache = crate::sample_cache::SampleCache::default();
        let read = crate::sample_cache::reader(&files);
        crate::panels::cstm::load_dw_program(&mut song.channels[index].rack.modules[0], &read);
        cache.load(&song, &read);
        assert!(loudest(&preview(&song, &cache, index).unwrap()) > 0.05);
    }

    /// A beat whose plugin does not run here is never silent: it plays the user's copy, else a sound of ours.
    #[test]
    fn a_missing_plugin_plays_its_copy_or_a_stand_in() {
        let mut song = Song::default();
        song.add_channel(ChannelKind::Instrument);
        let ch = &mut song.channels[1];
        ch.name = "Warm Pad".into();
        ch.rack.modules.clear();
        ch.rack.add(PLUGIN_INSTRUMENT);
        let plugin = crate::song::plugin::PluginRef {
            format: "vst3".into(),
            name: "Purity".into(),
            ..Default::default()
        };
        ch.rack.modules[0].file.plugin = Some(Box::new(plugin));
        let rack = snapshot(ch, (0, 4 * PPQ), &ProjectFiles::default())
            .unwrap()
            .0;
        assert_eq!(beat_plugin(&rack), ["Purity", "Warm Pad"]);
        let beat = r#"{"mode":"new","snapshot":"rack-preview","tempo":120,"bars":1,"notes":[[0,8,60,0.8]]}"#;
        assert!(render_rack(beat, &rack, None).is_none());
        let loudest = |wav: Vec<u8>| {
            let sound = honeydew_audio::sample::decode(&wav).unwrap();
            sound.left.iter().fold(0f32, |m, s| m.max(s.abs()))
        };
        assert!(loudest(render_rack(beat, &rack, Some(&[])).unwrap()) > 0.01);
        let tone: Vec<f32> = (0..44100).map(|i| (i as f32 * 0.05).sin() * 0.5).collect();
        let files = |keys: &str| {
            let sfz = format!("<region> sample=Pad/C3.wav pitch_keycenter=60 {keys}");
            let wav = honeydew_audio::wav_writer::float32_wav(44100, &[tone.clone(), tone.clone()]);
            [("Pad.sfz", sfz.into_bytes()), ("Pad/C3.wav", wav)].map(|(path, data)| {
                crate::zip::Entry {
                    path: path.into(),
                    data,
                }
            })
        };
        let copy = files("lokey=0 hikey=127");
        assert!(loudest(render_rack(beat, &rack, Some(&copy)).unwrap()) > 0.01);
        // It is the copy that plays: with no key for the note there is no sound, which is no audio.
        let copy = files("lokey=0 hikey=1");
        assert!(render_rack(beat, &rack, Some(&copy)).is_none());
    }

    /// A voice tried on the library's page keeps its length and goes through the effect.
    #[test]
    fn a_voice_goes_through_an_effect() {
        let voice: Vec<f32> = (0..88200).map(|i| (i as f32 * 0.03).sin() * 0.3).collect();
        let wav = honeydew_audio::wav_writer::float32_wav(44100, &[voice.clone(), voice.clone()]);
        let through = |type_id: u16, set: Option<(usize, f32)>| {
            let mut module = ModuleInstance::new(type_id, 1);
            if let Some((at, value)) = set {
                module.params[at] = value;
            }
            let preset = crate::flm::write_preset(&module).unwrap();
            let out = through_effect(&[preset], &wav).unwrap();
            honeydew_audio::sample::decode(&out).unwrap().left
        };
        let tuned = through(honeydew_audio::autotune::AUTOTUNE, None);
        assert!((tuned.len() as i64 - 88200).abs() < 64, "{}", tuned.len());
        let loudest = tuned.iter().fold(0f32, |m, s| m.max(s.abs()));
        assert!(loudest > 0.05 && loudest < 1.0, "{loudest}");
        let moved = tuned.iter().zip(&voice).any(|(a, b)| (a - b).abs() > 0.05);
        assert!(moved, "it sounds as it came");
    }

    /// The bank's recordings may be one file for all their notes: each region plays its own part of it.
    #[test]
    fn a_copy_in_one_file_plays_each_note_from_its_place() {
        let rate = 44100;
        let mut all = vec![0f32; 2 * rate];
        for (i, s) in all[rate..].iter_mut().enumerate() {
            *s = (i as f32 * 0.05).sin() * 0.5;
        }
        let sfz = "<region> sample=Pad/all.wav lokey=0 hikey=59 pitch_keycenter=48 offset=0 end=44099\n\
                   <region> sample=Pad/all.wav lokey=60 hikey=127 pitch_keycenter=60 offset=44100 end=88199";
        let copy = [
            ("Pad.sfz", sfz.as_bytes().to_vec()),
            (
                "Pad/all.wav",
                honeydew_audio::wav_writer::float32_wav(44100, &[all.clone(), all]),
            ),
        ]
        .map(|(path, data)| crate::zip::Entry {
            path: path.into(),
            data,
        });
        let plays = |key: u8| {
            let beat = format!(
                r#"{{"mode":"new","snapshot":"rack-preview","tempo":120,"bars":1,"notes":[[0,4,{key},0.8]]}}"#
            );
            render_rack(&beat, &[], Some(&copy)).is_some()
        };
        assert!(!plays(48), "the first part is silent");
        assert!(plays(60));
    }

    #[test]
    fn restores_mixer_and_keeps_new_notes() {
        let mut song = Song::default();
        song.add_channel(ChannelKind::Synth(SynthKind::MiniSynth));
        let ch = &mut song.channels[1];
        ch.params.0[0] = 0.42;
        let bytes = snapshot(ch, (0, 8 * PPQ), &ProjectFiles::default())
            .unwrap()
            .0;
        ch.params.0[0] = 0.9;
        ch.lanes[0].add_clip(0, 8.0);
        let beat: Beat =
            serde_json::from_value(json!({"mode":"new","snapshot":"rack-test.flm"})).unwrap();
        let entries = [crate::zip::Entry {
            path: "rack-test.flm".into(),
            data: bytes,
        }];
        assert!(restore(&mut song, 1, &beat, &[], &Default::default()).is_none());
        restore(&mut song, 1, &beat, &entries, &Default::default()).unwrap();
        assert!((song.channels[1].params.0[0] - 0.42).abs() < 0.001);
        assert_eq!(song.channels[1].lanes[0].clips.len(), 1);
    }
}
