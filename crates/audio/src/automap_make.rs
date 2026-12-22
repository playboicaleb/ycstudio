//! Measures a [`Map`] of an instrument plugin with nobody's help: which of its knobs are heard, what each does along its
//! whole turn, where that takes a recording of its own, and, on knobs and notes it was not measured at, how alike the
//! map and the plugin sound.
//!
//! The plugin is reached through a function that plays one note ([`Ask`]), so [`make`] runs on a worker while the
//! plugin's own calls stay on the app's thread.

use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::ProcessContext;
use crate::automap::{
    BANDS, Decoded, HELD, HOP, KNOB_KEYS, Knob, Levels, MOMENTS, Map, Mapped, Point, Position,
    RATE, SHIFT, STEP_DB, Source, VELOCITY, edge, pack,
};
use crate::autotune_fit::apart;
pub use crate::autotune_map::Listed;
use crate::eqmap::Feed;
use crate::instrument::Instrument;
use crate::multisample::{find_loop, likeness};
use crate::slicer::fft;

/// How the plugin is brought back to how it was found, before a take.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Clean {
    /// The knobs moved before are put back.
    #[default]
    Knobs,
    /// Its whole state is loaded again.
    State,
    /// Another instance, in a process of its own.
    Instance,
}

/// What this plugin needs for a take to say only what its knobs do. [`make`] finds it out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manner {
    /// It is stopped and started before each note. Some then swallow the note.
    pub restart: bool,
    /// Every knob is set again, not only those moved: some do not stand where they say until they are set.
    pub all: bool,
    /// A short note goes before each take: some only take a knob's place up with the note after it.
    pub warm: bool,
    /// How many times longer than usual its notes are ([`Map::pace`]).
    pub pace: usize,
}

impl Default for Manner {
    fn default() -> Self {
        Self {
            restart: true,
            all: false,
            warm: false,
            pace: 1,
        }
    }
}

impl Manner {
    fn hold(self) -> usize {
        HELD * HOP * self.pace
    }
    fn length(self) -> usize {
        MOMENTS * HOP * self.pace
    }
    /// The anchor's recordings are longer, for held notes.
    fn long(self) -> (usize, usize) {
        let rate = RATE as usize;
        (
            (self.hold() + rate / 2).max(3 * rate),
            (self.length() + rate).max(5 * rate),
        )
    }
    fn ask(self, moved: Vec<(usize, f64)>, key: u8) -> Ask {
        Ask {
            state: 0,
            feed: Feed::Voice,
            clean: Clean::Knobs,
            manner: self,
            moved,
            key,
            velocity: VELOCITY,
            hold: self.hold(),
            length: self.length(),
        }
    }
}

/// Why there is no take.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fail {
    /// These knobs end the plugin: the rest goes on without them.
    Skip,
    /// The plugin is gone for good, or its map is no longer wanted.
    Stop,
}

/// A note to play on the plugin as it was found, but for `moved` (a knob's index, its value).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ask {
    /// Which state of the plugin the knobs are moved from: 0 is the anchor's, then the presets'.
    #[serde(default)]
    pub state: usize,
    pub clean: Clean,
    pub manner: Manner,
    pub moved: Vec<(usize, f64)>,
    pub key: u8,
    pub velocity: u8,
    /// What an effect is fed instead of a note.
    pub feed: Feed,
    /// Frames held, and in all.
    pub hold: usize,
    pub length: usize,
}

pub type Audio = [Vec<f32>; 2];

/// What [`make`] is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Which knobs are heard.
    Listening,
    /// What each does.
    Measuring,
    /// The sounds beside the first.
    Beside,
    /// The presets it is given.
    Presets,
    /// Where it is the least alike, listened to again.
    Practicing,
    /// How alike it is.
    Checking,
}

/// How alike the check notes were: the map's, the anchor's with no knob moved, and the plugin's own a second time.
#[derive(Clone, Debug, Default)]
pub struct Report {
    pub map: Vec<f32>,
    pub untouched: Vec<f32>,
    pub itself: Vec<f32>,
    /// The check notes: which knobs were moved, to where, and the key.
    pub notes: Vec<String>,
    /// How many knobs are heard, of how many.
    pub heard: (usize, usize),
    /// How alike each preset was with the knobs alone, and is with its recordings, on the key it is played on the most;
    /// `None` where it could not be learned.
    pub presets: Vec<Option<(f32, f32)>>,
}

/// A state of the plugin worth playing as it is: a preset, a song's.
#[derive(Clone, Debug, Default)]
pub struct Preset {
    /// Every param's value in it, as they are listed.
    pub values: Vec<f32>,
    /// The keys it is played on, the most played first; empty where that is not known.
    pub keys: Vec<u8>,
}

pub fn mean(x: &[f32]) -> f32 {
    x.iter().sum::<f32>() / x.len().max(1) as f32
}

/// The keys the anchor is recorded on. Each one where most is played: a recording a single key off lost 20% on an FM
/// synth.
fn anchor_keys() -> impl Iterator<Item = u8> {
    (30..36)
        .step_by(3)
        .chain(36..=84)
        .chain((87..=96).step_by(3))
}
/// The keys a knob's own recordings are on, and how many positions have them at most.
fn spare_keys(step: usize) -> impl Iterator<Item = u8> {
    (42..=78).step_by(step)
}
/// How many bytes of recordings with knobs moved a map holds, for a phone to load it; and the seconds they may take.
const MOST_SPARE: usize = if cfg!(test) { 1 << 19 } else { 6 << 20 };
const MOST_PRACTICE: Duration = Duration::from_secs(420);
/// Of them, those of single knobs.
const MOST_SINGLE: usize = MOST_SPARE / 2;
/// [`Map::shift`] from which a sound is recorded on closer keys.
const STEEP: f32 = 3.0;
/// How many of the keys a preset is played on are recorded.
const MOST_KEYS: usize = 24;
/// The most sounds beside the first ([`Map::layers`]), and what each of them has of the above: there may be many waves
/// to an oscillator, so its recordings are on few keys.
const MOST_LAYERS: usize = 3;
const LAYER_KNOBS: usize = 20;
const LAYER_SPARE: usize = if cfg!(test) { 1 << 19 } else { 4 << 20 };
const LAYER_PRACTICE: Duration = Duration::from_secs(100);
const LAYER_KEYS: [u8; 3] = [45, 60, 75];
const MOST_WAVES: usize = 17;
/// How many places are listened to for each that is recorded, and how many in a row may have nothing to teach.
const LISTENED: usize = 4;
const LEARNED: usize = 6;
/// The most knobs measured, the most heard first.
const MOST_KNOBS: usize = 32;
/// The most positions a knob is measured at.
const MOST_POSITIONS: usize = 9;
/// Farther than this from the plugin, a filtered anchor asks for a recording.
const MISS: f32 = 0.06;
/// The range of a band that counts, dB under the loudest.
const RANGE: f32 = 70.0;
const CHECKS: usize = 24;
/// The least a knob changes the sound to be measured.
const HEARD: f32 = 0.015;
/// Two takes of one note less alike than this: the plugin moves by itself, and what a knob does is the mean of several.
const RESTLESS: f32 = 0.93;
const RESTLESS_TAKES: usize = 8;
const POSITION_TAKES: usize = 4;
const SURE_TAKES: usize = 3;

const CONTEXT: ProcessContext = ProcessContext {
    sample_rate: RATE as f32,
    tempo_bpm: 120.0,
    start_beat: 0.0,
    playing: false,
};

pub type Play<'a> = dyn FnMut(Ask) -> Result<Audio, Fail> + 'a;

/// The take, or `$skip` where its knobs end the plugin.
macro_rules! take {
    ($take:expr, $skip:expr) => {
        match $take {
            Ok(take) => take,
            Err(Fail::Skip) => $skip,
            Err(Fail::Stop) => return None,
        }
    };
    (@lost $take:expr, $skip:expr) => {
        match $take {
            Ok(take) => take,
            Err(Fail::Skip) => $skip,
            Err(Fail::Stop) => return Err(Undone::Lost(line!())),
        }
    };
}
pub(crate) use take;

fn alike(a: &Audio, b: &Audio) -> f32 {
    likeness([&a[0], &a[1]], [&b[0], &b[1]], RATE)
}

/// How much the plugin changes from one take to the next with nothing touched.
#[derive(Default)]
struct Chance {
    /// The takes of a knob's position, 0 for a steady plugin (one then).
    takes: usize,
    /// Per key, how alike the first take is to each other one.
    selves: Vec<Vec<f32>>,
    /// Per key, the variance of each level over the takes, dB².
    spread: Vec<Levels>,
}

impl Chance {
    fn steady(&self) -> f32 {
        let of = |x: &Vec<f32>| match self.takes {
            0 => x.iter().copied().fold(1.0, f32::min),
            _ => mean(x),
        };
        self.selves.iter().map(of).fold(1.0, f32::min)
    }

    /// The deviation of how alike two takes are.
    fn wobble(&self) -> f32 {
        let Some(x) = self.selves.first().filter(|x| x.len() > 2) else {
            return 0.0;
        };
        let middle = mean(x);
        let sum: f32 = x.iter().map(|x| (x - middle) * (x - middle)).sum();
        (sum / (x.len() - 1) as f32).sqrt()
    }

    /// `change` of key `k` without what `takes` takes of it, against [`RESTLESS_TAKES`] of the anchor, vary by chance:
    /// a level's difference counts with its neighbours' in time, and as far as it stands out of the noise.
    fn settle(&self, k: usize, change: &mut [i8]) {
        if self.takes == 0 {
            return;
        }
        const NEAR: usize = 3;
        let noise = 1.0 / self.takes as f32 + 1.0 / RESTLESS_TAKES as f32;
        let raw: Vec<f32> = change.iter().map(|&x| f32::from(x) * STEP_DB).collect();
        for moment in 0..MOMENTS {
            // Held moments and the release's apart.
            let part = if moment < HELD {
                0..HELD
            } else {
                HELD..MOMENTS
            };
            let from = moment.saturating_sub(NEAR).max(part.start);
            let to = (moment + NEAR + 1).min(part.end);
            for band in 0..BANDS {
                let at = |m: usize| m * BANDS + band;
                let n = (to - from) as f32;
                let d = (from..to).map(|m| raw[at(m)]).sum::<f32>() / n;
                // Moments this near are not independent: about two of them are.
                let var = (from..to).map(|m| self.spread[k][at(m)]).sum::<f32>() / n;
                let var = var * noise / 2.0;
                let counts = (1.0 - var / (d * d).max(1e-6)).max(0.0);
                change[at(moment)] = (d * counts / STEP_DB).round().clamp(-127.0, 127.0) as i8;
            }
        }
    }
}

/// The mean power of several takes' levels.
fn together(all: &[Levels]) -> Levels {
    (0..all[0].len())
        .map(|i| {
            let sum: f32 = all.iter().map(|x| 10f32.powf(x[i] / 10.0)).sum();
            10.0 * (sum / all.len() as f32).log10()
        })
        .collect()
}

fn spread(all: &[Levels], mean: &Levels) -> Levels {
    (0..mean.len())
        .map(|i| {
            let sum: f32 = all.iter().map(|x| (x[i] - mean[i]).powi(2)).sum();
            sum / (all.len() - 1).max(1) as f32
        })
        .collect()
}

/// The map of the plugin `play` plays, whose knobs are `listed`. `None` when it is silent or `play` gave up.
pub fn make(
    plugin: &str,
    listed: &[Listed],
    presets: &[Preset],
    play: &mut Play,
    progress: &mut dyn FnMut(Stage, f32),
) -> Option<(Map, Report)> {
    let mut manner = prepare(play, progress).ok()?;
    // Each way is tried once at most: some plugins show only once their knobs are turned that they need another manner.
    loop {
        match measure(plugin, listed, presets, manner, true, play, progress) {
            Ok(made) => return Some(made),
            Err(Undone::Manner(other)) if other != manner => manner = other,
            Err(Undone::Lost(line)) => {
                if std::env::var_os("OS_DEBUG").is_some() {
                    eprintln!("[automap] {plugin} given up at line {line}, {manner:?}");
                }
                return None;
            }
            Err(Undone::Manner(_)) => return None,
        }
    }
}

/// Why there is no map.
enum Undone {
    /// It has to be measured in this manner.
    Manner(Manner),
    /// Where it was given up.
    Lost(u32),
}

fn power(audio: &Audio, from: usize, to: usize) -> f32 {
    let sum: f64 = (audio.iter())
        .flat_map(|side| side.get(from..to.min(side.len())).unwrap_or_default())
        .map(|x| f64::from(x * x))
        .sum();
    (sum / (2 * (to - from).max(1)) as f64) as f32
}

/// Listens to the plugin before anything is measured: which way its notes sound, and how long they take to say all.
fn prepare(play: &mut Play, progress: &mut dyn FnMut(Stage, f32)) -> Result<Manner, Fail> {
    const SLOW: (usize, usize) = (5 * RATE as usize, 8 * RATE as usize);
    progress(Stage::Listening, 0.0);
    let mut manner = Manner::default();
    let mut note = |manner: Manner| {
        play(Ask {
            hold: SLOW.0,
            length: SLOW.1,
            ..manner.ask(Vec::new(), 60)
        })
    };
    let stopped = note(manner)?;
    let on = Manner {
        restart: false,
        ..manner
    };
    let running = note(on)?;
    // Four times the power, or a sound that comes out the same twice where it did not.
    let of = |take: &Audio| power(take, 0, SLOW.0);
    let mut take = stopped;
    if of(&running) > 4.0 * of(&take) {
        (manner, take) = (on, running);
    } else {
        let repeats = |play: &mut dyn FnMut(Manner) -> Result<Audio, Fail>, m, first: &Audio| {
            Ok(alike(first, &play(m)?))
        };
        let itself = repeats(&mut note, manner, &take)?;
        if itself < RESTLESS && repeats(&mut note, on, &running)? > itself + 0.1 {
            (manner, take) = (on, running);
        }
    }
    let levels: Vec<f32> = (0..SLOW.1 / HOP)
        .map(|i| power(&take, i * HOP, (i + 1) * HOP))
        .collect();
    let (held, after) = levels.split_at(SLOW.0 / HOP);
    let peak = held.iter().copied().fold(0.0, f32::max);
    // Until it is half as loud as it gets; and until it is 30 dB down once let go.
    let rise = held.iter().position(|&x| x >= 0.5 * peak).unwrap_or(0);
    let last = held.last().copied().unwrap_or(0.0);
    let fall = match last > 1e-4 * peak {
        true => (after.iter())
            .rposition(|&x| x > 1e-3 * last)
            .map_or(0, |i| i + 1),
        false => 0,
    };
    let rise = (rise as f32 / (0.7 * HELD as f32)).ceil() as usize;
    let fall = fall.div_ceil(MOMENTS - HELD);
    manner.pace = rise.max(fall).clamp(1, 3);
    Ok(manner)
}

/// [`make`] in `manner`; without `first`, of a sound beside it.
fn measure(
    plugin: &str,
    listed: &[Listed],
    presets: &[Preset],
    manner: Manner,
    first: bool,
    play: &mut Play,
    progress: &mut dyn FnMut(Stage, f32),
) -> Result<(Map, Report), Undone> {
    let ask = |moved, key| manner.ask(moved, key);
    let level_of = |audio: &Audio| levels(audio, manner.pace);
    // Nothing that was tried before is left in it.
    play(Ask {
        clean: Clean::Instance,
        ..ask(Vec::new(), KNOB_KEYS[0])
    })
    .map_err(|_| Undone::Lost(line!()))?;
    // The untouched sound on the keys knobs are measured on, and how far it is from itself.
    let mut anchor = Vec::new();
    let mut chance = Chance::default();
    for key in KNOB_KEYS {
        let mut takes = vec![
            play(ask(Vec::new(), key)).map_err(|_| Undone::Lost(line!()))?,
            play(ask(Vec::new(), key)).map_err(|_| Undone::Lost(line!()))?,
        ];
        // One that moves by itself (free LFOs, oscillators that start anywhere) is heard until its mean settles.
        if alike(&takes[0], &takes[1]) < RESTLESS {
            for _ in takes.len()..RESTLESS_TAKES {
                takes.push(play(ask(Vec::new(), key)).map_err(|_| Undone::Lost(line!()))?);
            }
            chance.takes = POSITION_TAKES;
        }
        let selves = takes[1..].iter().map(|take| alike(&takes[0], take));
        chance.selves.push(selves.collect());
        let all: Vec<Levels> = takes.iter().map(level_of).collect();
        let mean = together(&all);
        chance.spread.push(spread(&all, &mean));
        anchor.push((takes.swap_remove(0), mean));
    }
    let steady = chance.steady();
    if (anchor.iter().flat_map(|(a, _)| a.iter().flatten())).all(|x| x.abs() < 1e-4) {
        return Err(Undone::Lost(line!()));
    }

    // Each knob at its ends (and its middle, where it stands at one of them).
    let mut heard = Vec::new();
    let mute = |take: &Audio| level(take) < 1e-4 * level(&anchor[0].0);
    for (i, knob) in listed.iter().enumerate().filter(|(_, k)| !k.skip) {
        progress(Stage::Listening, i as f32 / listed.len() as f32);
        let ends = [0.0, 1.0, 0.5];
        let mut most = 0.0f32;
        let mut ends_it = false;
        for end in ends
            .into_iter()
            .filter(|e| (e - f64::from(knob.value)).abs() > 0.3)
        {
            let take = take!(@lost play(ask(vec![(i, end)], KNOB_KEYS[0])), {
                ends_it = true;
                break;
            });
            let mut off = steady - alike(&anchor[0].0, &take);
            // Told from what the plugin does by itself.
            if off > HEARD && off < 5.0 * chance.wobble() {
                let mut sum = off;
                for _ in 1..SURE_TAKES {
                    let take = take!(@lost play(ask(vec![(i, end)], KNOB_KEYS[0])), break);
                    sum += steady - alike(&anchor[0].0, &take);
                }
                off = sum / SURE_TAKES as f32;
                if off < 2.5 * chance.wobble() / (SURE_TAKES as f32).sqrt() {
                    off = 0.0;
                }
            }
            most = most.max(off);
            // Well heard: the rest of its turn is listened to later.
            if most > 0.2 {
                break;
            }
        }
        if ends_it {
            continue;
        }
        // One put back that is not heard to be back would spoil every take after it.
        if most > 0.1 {
            let gone = |take: &Audio| {
                mute(take) || steady - alike(&anchor[0].0, take) > (4.0 * chance.wobble()).max(0.05)
            };
            let back = |clean, play: &mut Play| {
                play(Ask {
                    clean,
                    ..ask(Vec::new(), KNOB_KEYS[0])
                })
                .map_err(|_| Undone::Lost(line!()))
            };
            let first = gone(&back(Clean::Knobs, play)?);
            let still = first && gone(&back(Clean::Knobs, play)?);
            if first && !still && !manner.warm {
                return Err(Undone::Manner(Manner {
                    warm: true,
                    ..manner
                }));
            }
            if still {
                if !manner.all {
                    return Err(Undone::Manner(Manner {
                        all: true,
                        ..manner
                    }));
                }
                // Not even with every knob set again: it is left out, and the plugin starts anew.
                back(Clean::Instance, play)?;
                if mute(&back(Clean::Knobs, play)?) {
                    return Err(Undone::Lost(line!()));
                }
                continue;
            }
        }
        if most > HEARD {
            heard.push((most, i));
        }
    }
    let count = (heard.len(), listed.len());
    heard.sort_by(|a, b| b.0.total_cmp(&a.0));
    let sources = match first {
        true => beside(listed, &heard, &anchor[0].0, &manner, play)?,
        false => Vec::new(),
    };
    // What turns another sound on is that one's knob.
    heard.retain(|h| sources.iter().all(|s| s.gate.0 != h.1));
    heard.truncate(if first { MOST_KNOBS } else { LAYER_KNOBS });

    let mut map = Map {
        plugin: plugin.to_owned(),
        curve: 1.0,
        pace: manner.pace as u32,
        ..Map::default()
    };
    for (loud, (_, levels)) in map.loud.iter_mut().zip(&anchor) {
        *loud = (0..BANDS)
            .map(|b| (4..HELD).map(|m| levels[m * BANDS + b]).sum::<f32>() / (HELD - 4) as f32)
            .collect();
    }
    let soft = play(Ask {
        velocity: VELOCITY / 2,
        ..ask(Vec::new(), KNOB_KEYS[0])
    })
    .map_err(|_| Undone::Lost(line!()))?;
    map.curve = (0.5 * (level(&anchor[0].0) / level(&soft)).log2()).clamp(0.0, 3.0);
    // How loud each band is on the anchor's keys, for what a knob that moves the pitch is compared with.
    let mut scale: Vec<(u8, Levels)> = Vec::new();
    for key in anchor_keys().filter(|k| first || k.is_multiple_of(4)) {
        scale.push((
            key,
            level_of(&play(ask(Vec::new(), key)).map_err(|_| Undone::Lost(line!()))?),
        ));
        let (hold, length) = manner.long();
        let take = play(Ask {
            hold,
            length,
            ..ask(Vec::new(), key)
        })
        .map_err(|_| Undone::Lost(line!()))?;
        map.sources.extend(source(None, key, take, hold));
    }

    // How badly the sound takes being moved to another key: recordings are made as close as it needs.
    let mut moved = 0.0;
    for key in KNOB_KEYS {
        let mut one = map.clone();
        one.sources.retain(|s| s.key == key);
        let real = play(ask(Vec::new(), key + 3)).map_err(|_| Undone::Lost(line!()))?;
        let ours = render(&one, &[], key + 3, manner.hold(), manner.length());
        moved += 0.5 * (steady - alike(&ours, &real)).max(0.0);
    }
    map.shift = (60.0 * moved / 3.0).clamp(SHIFT, 8.0);
    let step = if map.shift > STEEP { 3 } else { 6 };

    // Each heard knob along its turn, closer where it changes the most between two positions.
    let mut spare = Vec::new();
    let base = map.clone();
    for (n, &(_, i)) in heard.iter().enumerate() {
        progress(Stage::Measuring, n as f32 / heard.len() as f32);
        let knob = &listed[i];
        let stands = f64::from(knob.value);
        let stepped = knob.steps > 0;
        let fit = |v: f64| match stepped {
            true => (v * f64::from(knob.steps)).round() / f64::from(knob.steps),
            false => v,
        };
        let mut takes: Vec<(f64, [Audio; 2], [Levels; 2])> = Vec::new();
        let mut hear =
            |takes: &mut Vec<(f64, [Audio; 2], [Levels; 2])>, value: f64| -> Result<bool, Undone> {
                let value = fit(value);
                if takes.iter().any(|t| (t.0 - value).abs() < 1e-4) {
                    return Ok(false);
                }
                let mut takes_of = |key: u8| -> Result<(Audio, Levels), Fail> {
                    let first = play(ask(vec![(i, value)], key))?;
                    let mut all = vec![level_of(&first)];
                    for _ in 1..chance.takes {
                        all.push(level_of(&play(ask(vec![(i, value)], key))?));
                    }
                    Ok((first, together(&all)))
                };
                let [low, high] = KNOB_KEYS.map(&mut takes_of);
                let low = take!(@lost low, return Ok(false));
                let high = take!(@lost high, return Ok(false));
                let at = takes
                    .iter()
                    .position(|t| t.0 > value)
                    .unwrap_or(takes.len());
                takes.insert(at, (value, [low.0, high.0], [low.1, high.1]));
                Ok(true)
            };
        takes.push((
            stands,
            [anchor[0].0.clone(), anchor[1].0.clone()],
            [anchor[0].1.clone(), anchor[1].1.clone()],
        ));
        let evenly = match stepped {
            true if !first => (knob.steps as usize + 1).min(MOST_WAVES),
            true => (knob.steps as usize + 1).min(MOST_POSITIONS),
            false => 5,
        };
        for k in 0..evenly {
            hear(&mut takes, k as f64 / (evenly - 1) as f64)?;
        }
        let mut tried = Vec::new();
        while !stepped && takes.len() < MOST_POSITIONS {
            let gap = (takes.windows(2))
                .map(|w| (1.0 - alike(&w[0].1[0], &w[1].1[0]), w[0].0, w[1].0))
                .filter(|(off, a, b)| {
                    *off > 1.0 - steady + 0.12
                        && b - a > 0.03
                        && !tried.contains(&(a.to_bits(), b.to_bits()))
                })
                .max_by(|a, b| a.0.total_cmp(&b.0));
            let Some((_, a, b)) = gap else { break };
            tried.push((a.to_bits(), b.to_bits()));
            hear(&mut takes, 0.5 * (a + b))?;
        }
        let mut positions: Vec<Position> = (takes.iter())
            .map(|(value, audio, levels)| match *value == stands {
                true => Position {
                    value: *value as f32,
                    pitch: 0.0,
                    side: 0.0,
                    miss: 0.0,
                    change: [vec![0; MOMENTS * BANDS], vec![0; MOMENTS * BANDS]],
                },
                false => position(
                    *value as f32,
                    &anchor,
                    &scale,
                    (audio, levels),
                    &chance,
                    true,
                ),
            })
            .collect();
        // What filtering the anchor does not reach.
        let alone = |positions: &[Position]| Knob {
            param: i as u32,
            name: knob.name.clone(),
            anchor: knob.value,
            stepped,
            texts: knob.texts.clone(),
            positions: positions.to_vec(),
        };
        for at in 0..positions.len() {
            if takes[at].0 == stands {
                continue;
            }
            let miss = |positions: &[Position]| -> f32 {
                let mut one = base.clone();
                one.knobs = vec![alone(positions)];
                let value = positions[at].value;
                let miss: f32 = (0..2)
                    .map(|k| {
                        let audio =
                            render(&one, &[value], KNOB_KEYS[k], manner.hold(), manner.length());
                        (steady - alike(&audio, &takes[at].1[k])).max(0.0)
                    })
                    .sum();
                0.5 * miss
            };
            positions[at].miss = miss(&positions);
            // What repeats an octave off may be another timbre at the same pitch: the nearer one counts.
            if positions[at].pitch != 0.0 {
                let mut still = positions.clone();
                still[at] = position(
                    still[at].value,
                    &anchor,
                    &scale,
                    (&takes[at].1, &takes[at].2),
                    &chance,
                    false,
                );
                still[at].miss = miss(&still);
                if still[at].miss < positions[at].miss {
                    positions = still;
                }
            }
        }
        for (at, (value, ..)) in takes.iter().enumerate() {
            if positions[at].miss > MISS {
                spare.push((positions[at].miss, (n as u16, at as u16), (i, *value)));
            }
        }
        map.knobs.push(alone(&positions));
    }
    let of = |i: usize| heard.iter().any(|h| h.1 == i);
    map.others = (listed.iter().enumerate())
        .filter(|(i, k)| !k.skip && !of(*i))
        .map(|(i, k)| (i as u32, k.value))
        .collect();
    spare.sort_by(|a, b| b.0.total_cmp(&a.0));
    let layers = layers(plugin, listed, &sources, manner, play, progress)?;
    map.layers = layers;
    let mut learner = Learner {
        loud: level(&anchor[0].0),
        play,
        manner,
        steady,
        keys: match first {
            true => spare_keys(step).collect(),
            false => LAYER_KEYS.to_vec(),
        },
        step,
        most: match first {
            true => (MOST_SINGLE, MOST_SPARE, MOST_PRACTICE),
            false => (LAYER_SPARE * 3 / 4, LAYER_SPARE, LAYER_PRACTICE),
        },
        began: Instant::now(),
        bytes: 0,
    };
    let learned = learner.presets(&mut map, presets, progress);
    learner.alone(&mut map, spare);
    let unpractised = map.clone();
    learner.practise(&mut map, progress);
    let (map, mut report) = learner
        .check(map, unpractised, progress)
        .ok_or(Undone::Lost(line!()))?;
    (report.heard, report.presets) = (count, learned);
    Ok((map, report))
}

/// Teaches `map`, made by [`make`], the plugin's `presets` it does not know, and practises where it is weakest. The
/// plugin has to stand where the map was made from.
pub fn train(
    mut map: Map,
    presets: &[Preset],
    play: &mut Play,
    progress: &mut dyn FnMut(Stage, f32),
) -> Option<(Map, Report)> {
    let mut manner = prepare(play, progress).ok()?;
    manner.pace = map.pace.max(1) as usize;
    let takes = [(); 3].map(|()| play(manner.ask(Vec::new(), KNOB_KEYS[0])));
    let [Ok(a), Ok(b), Ok(c)] = takes else {
        return None;
    };
    let was = render(
        &map,
        &map.anchor(),
        KNOB_KEYS[0],
        manner.hold(),
        manner.length(),
    );
    let steady = 0.5 * (alike(&a, &b) + alike(&a, &c));
    // Another sound than the map's: nothing it learned here would be true.
    if steady - alike(&was, &a) > 0.25 {
        return None;
    }
    let step = if map.shift > STEEP { 3 } else { 6 };
    let mut learner = Learner {
        loud: level(&a),
        play,
        manner,
        steady,
        keys: spare_keys(step).collect(),
        step,
        most: (MOST_SINGLE, MOST_SPARE, MOST_PRACTICE),
        began: Instant::now(),
        bytes: (map.sources.iter())
            .filter(|s| s.at.is_some() || s.point.is_some())
            .map(|s| s.ogg.len())
            .sum(),
    };
    let learned = learner.presets(&mut map, presets, progress);
    let unpractised = map.clone();
    learner.practise(&mut map, progress);
    let (map, mut report) = learner.check(map, unpractised, progress)?;
    report.heard = (map.knobs.len(), map.knobs.len() + map.others.len());
    report.presets = learned;
    Some((map, report))
}

/// How far filtering the anchor stays from a knob's position, that position, and the knob as it is turned.
type Spare = (f32, (u16, u16), (usize, f64));

/// What records whole settings of the plugin into a map.
struct Learner<'a, 'b> {
    play: &'a mut Play<'b>,
    manner: Manner,
    /// How alike the plugin is to itself.
    steady: f32,
    /// How loud its anchor is.
    loud: f32,
    /// How many keys apart it is recorded, and the keys of what is not a preset.
    step: usize,
    keys: Vec<u8>,
    /// The bytes single knobs may take, and all of them; and for how long.
    most: (usize, usize, Duration),
    began: Instant,
    bytes: usize,
}

impl Learner<'_, '_> {
    fn ours(&self, map: &Map, values: &[f32], key: u8) -> Audio {
        render(map, values, key, self.manner.hold(), self.manner.length())
    }

    /// A note in state `state`, with `knobs` of `map` moved.
    fn hear(
        &mut self,
        map: &Map,
        state: usize,
        knobs: &[(u16, f32)],
        key: u8,
    ) -> Result<Audio, Fail> {
        let of = |&(n, value): &(u16, f32)| {
            let param = map.param(usize::from(n)).unwrap_or(usize::MAX);
            (param, f64::from(value))
        };
        (self.play)(Ask {
            state,
            ..self.manner.ask(knobs.iter().map(of).collect(), key)
        })
    }

    fn keep(&mut self, map: &mut Map, made: Option<Source>) {
        self.bytes += made.as_ref().map_or(0, |s| s.ogg.len());
        map.sources.extend(made);
    }

    /// The presets, each as it stands, whatever they weigh: they are what is played.
    fn presets(
        &mut self,
        map: &mut Map,
        presets: &[Preset],
        progress: &mut dyn FnMut(Stage, f32),
    ) -> Vec<Option<(f32, f32)>> {
        let mut learned = Vec::new();
        for (i, preset) in presets.iter().enumerate() {
            progress(Stage::Presets, i as f32 / presets.len() as f32);
            learned.push(self.preset(map, 1 + i, preset));
        }
        learned
    }

    fn preset(&mut self, map: &mut Map, state: usize, preset: &Preset) -> Option<(f32, f32)> {
        let mut values = map.anchor();
        for (param, &value) in preset.values.iter().enumerate() {
            if let Some(place) = map.place(param) {
                values[place] = value;
            }
        }
        let anchor = map.anchor();
        let knobs: Vec<(u16, f32)> = (values.iter().zip(&anchor).enumerate())
            .filter(|(_, (a, b))| (*a - *b).abs() > 1e-4)
            .map(|(i, (a, _))| (i as u16, *a))
            .collect();
        // Heard where it is played, or in the middle.
        let key = preset.keys.first().copied().unwrap_or(55);
        let real = self.hear(map, state, &[], key).ok()?;
        if level(&real) < 1e-5 * self.loud {
            return None;
        }
        let before = alike(&self.ours(map, &values, key), &real);
        // The anchor itself, or one it has already.
        let close = |p: &Point| {
            p.knobs.len() == knobs.len()
                && (p.knobs.iter().zip(&knobs)).all(|(a, b)| a.0 == b.0 && (a.1 - b.1).abs() < 1e-3)
        };
        if knobs.is_empty() || map.points.iter().any(|p| p.own > 0.0 && close(p)) {
            return Some((before, before));
        }
        // Its own keys, and closely enough around them for what is written with it later.
        let mut keys: Vec<u8> = preset.keys.iter().copied().take(MOST_KEYS).collect();
        for key in (36..=84).step_by(self.step.min(4)) {
            if keys.iter().all(|k| k.abs_diff(key) > 1) {
                keys.push(key);
            }
        }
        let at = map.points.len() as u16;
        let mut sources = Vec::new();
        for key in keys {
            let audio = match self.hear(map, state, &[], key) {
                Ok(audio) => audio,
                Err(Fail::Skip) => continue,
                Err(Fail::Stop) => return None,
            };
            let made = source(None, key, audio, self.manner.hold());
            sources.extend(made.map(|s| Source {
                point: Some(at),
                ..s
            }));
        }
        if sources.is_empty() {
            return None;
        }
        map.points.push(Point {
            knobs,
            own: (self.steady - before).clamp(0.05, 1.0),
        });
        map.sources.extend(sources);
        let after = alike(&self.ours(map, &values, key), &real);
        Some((before, after))
    }

    /// Where filtering the anchor does not reach a knob: `spare` are how far it stays, the position, and the knob.
    fn alone(&mut self, map: &mut Map, spare: Vec<Spare>) {
        for (_, at, moved) in spare {
            if self.bytes > self.most.0 || self.began.elapsed() > self.most.2 {
                break;
            }
            for key in self.keys.clone() {
                match (self.play)(self.manner.ask(vec![moved], key)) {
                    Ok(audio) => {
                        let made = source(Some(at), key, audio, self.manner.hold());
                        self.keep(map, made);
                    }
                    Err(Fail::Skip) => {}
                    Err(Fail::Stop) => return,
                }
            }
        }
    }

    /// Where the map is the least like the plugin with several knobs moved, it is recorded.
    fn practise(&mut self, map: &mut Map, progress: &mut dyn FnMut(Stage, f32)) {
        // Not the places it was at before.
        let mut random = dice(0x1234_5678 ^ (map.points.len() as u32) << 8);
        let mut nothing = 0;
        while map.knobs.len() > 1 && self.bytes < self.most.1 && nothing < LEARNED {
            let took = self.began.elapsed().as_secs_f32() / self.most.2.as_secs_f32();
            if took > 1.0 {
                break;
            }
            let far = (self.bytes as f32 / self.most.1 as f32).max(took);
            progress(Stage::Practicing, far);
            let mut worst: Option<(f32, Vec<(u16, f32)>)> = None;
            for k in 0..LISTENED {
                let mut knobs: Vec<(u16, f32)> = Vec::new();
                for _ in 0..2 + k % 3 {
                    let n = (random() * map.knobs.len() as f64) as usize;
                    let knob = &map.knobs[n];
                    let at = (random() * knob.positions.len() as f64) as usize;
                    let value = knob.positions[at].value;
                    if value != knob.anchor && knobs.iter().all(|k| usize::from(k.0) != n) {
                        knobs.push((n as u16, value));
                    }
                }
                let key = 41 + (random() * 38.0) as u8;
                let real = match self.hear(map, 0, &knobs, key) {
                    Ok(real) => real,
                    Err(Fail::Skip) => continue,
                    Err(Fail::Stop) => return,
                };
                if level(&real) < 1e-5 * self.loud {
                    continue;
                }
                let mut values = map.anchor();
                for &(n, value) in &knobs {
                    values[usize::from(n)] = value;
                }
                let off = self.steady - alike(&self.ours(map, &values, key), &real);
                if worst.as_ref().is_none_or(|w| off > w.0) {
                    worst = Some((off, knobs));
                }
            }
            let Some((_, knobs)) = worst.filter(|w| w.0 > MISS) else {
                nothing += 1;
                continue;
            };
            nothing = 0;
            let point = map.points.len() as u16;
            for key in self.keys.clone() {
                match self.hear(map, 0, &knobs, key) {
                    Ok(audio) => {
                        let made = source(None, key, audio, self.manner.hold());
                        let made = made.map(|s| Source {
                            point: Some(point),
                            ..s
                        });
                        self.keep(map, made);
                    }
                    Err(Fail::Skip) => {}
                    Err(Fail::Stop) => break,
                }
            }
            map.points.push(Point { knobs, own: 0.0 });
        }
    }

    /// Notes and knobs it was not measured at: how alike they are, and whichever is more so of `map` and what it was
    /// before it practised.
    fn check(
        &mut self,
        mut map: Map,
        unpractised: Map,
        progress: &mut dyn FnMut(Stage, f32),
    ) -> Option<(Map, Report)> {
        let mut report = Report::default();
        let mut random = dice(0x2545_F491);
        let mut without = Vec::new();
        let mut tries = 0;
        // Each knob by its place, with the one that lets its layer be heard.
        type On = Option<(u16, f32)>;
        let mut all: Vec<(u16, &Knob, On)> = Vec::new();
        for (n, knob) in map.knobs.iter().enumerate() {
            all.push((n as u16, knob, None));
        }
        for layer in &map.layers {
            // Where it stood while the layer was measured, and does not in the first sound.
            let gate = (layer.knobs.iter()).find_map(|k| {
                let place = map.place(k.param as usize)?;
                let moved = (map.anchor()[place] - k.anchor).abs() > 1e-4;
                (moved && place >= map.knobs.len()).then_some((place as u16, k.anchor))
            });
            for knob in &layer.knobs {
                let Some(place) = map.place(knob.param as usize) else {
                    continue;
                };
                if all.iter().all(|a| usize::from(a.0) != place) {
                    all.push((place as u16, knob, gate));
                }
            }
        }
        while report.map.len() < CHECKS && tries < 3 * CHECKS {
            progress(Stage::Checking, report.map.len() as f32 / CHECKS as f32);
            tries += 1;
            let key = 41 + (random() * 38.0) as u8;
            let mut values = map.anchor();
            let mut knobs: Vec<(u16, f32)> = Vec::new();
            for _ in 0..1 + tries % 4 {
                if all.is_empty() {
                    break;
                }
                let (n, knob, gate) = all[(random() * all.len() as f64) as usize];
                if knobs.iter().all(|k| k.0 != n) {
                    if let Some(gate) =
                        gate.filter(|g| g.0 != n && knobs.iter().all(|k| k.0 != g.0))
                    {
                        knobs.push(gate);
                    }
                    let mut value = random() as f32;
                    if knob.stepped {
                        let to = |p: &&crate::automap::Position| (p.value - value).abs();
                        value = (knob.positions.iter())
                            .min_by(|a, b| to(a).total_cmp(&to(b)))?
                            .value;
                    }
                    knobs.push((n, value));
                }
            }
            for &(n, value) in &knobs {
                values[usize::from(n)] = value;
            }
            let hear = |own: &mut Self, knobs: &[(u16, f32)]| match own.hear(&map, 0, knobs, key) {
                Ok(real) => Ok(Some(real)),
                Err(Fail::Skip) => Ok(None),
                Err(Fail::Stop) => Err(()),
            };
            let Some(real) = hear(self, &knobs).ok()? else {
                continue;
            };
            // A sound the knobs silenced says nothing.
            if level(&real) < 1e-5 * self.loud {
                continue;
            }
            let Some(again) = hear(self, &knobs).ok()? else {
                continue;
            };
            let still = hear(self, &[]).ok()??;
            report
                .map
                .push(alike(&self.ours(&map, &values, key), &real));
            without.push(alike(&self.ours(&unpractised, &values, key), &real));
            report.itself.push(alike(&again, &real));
            report.untouched.push(alike(&still, &real));
            let name = |n: u16| all.iter().find(|a| a.0 == n).map_or("", |a| &a.1.name);
            let names = knobs.iter().map(|&(n, v)| format!("{} {v:.2}", name(n)));
            let names: Vec<String> = names.collect();
            report.notes.push(format!("{key}: {}", names.join(", ")));
        }
        // What it practised is kept only where it helps with what it did not hear.
        if mean(&without) > mean(&report.map) {
            map = unpractised;
            report.map = without;
        }
        map.likeness = mean(&report.map);
        Some((map, report))
    }
}

/// A sound the plugin has beside the first, silent where it was found.
struct Beside {
    /// The param that lets it be heard, and where to.
    gate: (usize, f64),
    /// Its sound alone, on the first of [`KNOB_KEYS`].
    alone: Audio,
    /// The first sound's own params that silence only that one, and where to.
    mutes: Vec<(usize, f64)>,
}

/// Finds them among `heard`: with a knob that silences the first sound turned, another one brings a sound, and what is
/// heard without the former is both together.
fn beside(
    listed: &[Listed],
    heard: &[(f32, usize)],
    first: &Audio,
    manner: &Manner,
    play: &mut Play,
) -> Result<Vec<Beside>, Undone> {
    let mut hear = |moved: Vec<(usize, f64)>| match play(manner.ask(moved, KNOB_KEYS[0])) {
        Ok(take) => Ok(Some(take)),
        Err(Fail::Skip) => Ok(None),
        Err(Fail::Stop) => Err(Undone::Lost(line!())),
    };
    let loud = level(first);
    let (mut mutes, mut gates) = (Vec::new(), Vec::new());
    for &(_, i) in heard {
        for end in [0.0, 1.0] {
            if (end - f64::from(listed[i].value)).abs() < 0.3 {
                continue;
            }
            match hear(vec![(i, end)])? {
                Some(take) if level(&take) < 1e-4 * loud => mutes.push((i, end)),
                Some(take) => gates.push((i, end, take)),
                None => {}
            }
        }
    }
    gates.sort_by_key(|g| g.0);
    let mut found: Vec<Beside> = Vec::new();
    for (i, end, both) in gates {
        if found.len() == MOST_LAYERS {
            break;
        }
        let mut own = Vec::new();
        let mut alone = None;
        for &mute in mutes.iter().filter(|m| m.0 != i) {
            if let Some(take) = hear(vec![(i, end), mute])?
                && level(&take) > 1e-3 * loud
            {
                own.push(mute);
                alone.get_or_insert(take);
            }
        }
        let Some(alone) = alone else { continue };
        if !adds_up(first, &alone, &both, manner.pace) {
            continue;
        }
        // Another way to the same one is no more to hear with both.
        let mut again = false;
        for other in &found {
            if alike(&other.alone, &alone) > 0.8
                && let Some(take) = hear(vec![(i, end), other.gate, own[0]])?
            {
                again |= level(&take) < 1.25 * level(&alone).max(level(&other.alone));
            }
        }
        if !again {
            found.push(Beside {
                gate: (i, end),
                alone,
                mutes: own,
            });
        }
    }
    Ok(found)
}

/// Whether `both` is `a` and `b` heard together, band by band.
fn adds_up(a: &Audio, b: &Audio, both: &Audio, pace: usize) -> bool {
    let held = |x: &Audio| -> Vec<f32> {
        let levels = levels(x, pace);
        (0..BANDS)
            .map(|b| {
                let power = |m: usize| 10f32.powf(levels[m * BANDS + b] / 10.0);
                (4..HELD).map(power).sum::<f32>() / (HELD - 4) as f32
            })
            .collect()
    };
    let (a, b, both) = (held(a), held(b), held(both));
    let loudest = both.iter().copied().fold(0.0, f32::max);
    let (mut off, mut count) = (0.0, 0);
    for ((a, b), both) in a.iter().zip(&b).zip(&both) {
        if (a + b).max(*both) > 1e-4 * loudest {
            off += (10.0 * ((a + b).max(1e-12) / both.max(1e-12)).log10()).abs();
            count += 1;
        }
    }
    off / (count.max(1) as f32) < 3.5
}

/// A map of each of `sources`, measured where it is heard alone.
fn layers(
    plugin: &str,
    listed: &[Listed],
    sources: &[Beside],
    manner: Manner,
    play: &mut Play,
    progress: &mut dyn FnMut(Stage, f32),
) -> Result<Vec<Map>, Undone> {
    let mut out = Vec::new();
    for (n, source) in sources.iter().enumerate() {
        let ground = [source.gate, source.mutes[0]];
        let mut listed = listed.to_vec();
        // The knobs that turn the other sounds on and off are not its own.
        for other in sources {
            let mutes = other.mutes.iter().map(|m| m.0);
            let gate = Some(other.gate.0).filter(|g| *g != source.gate.0);
            for i in mutes.chain(gate) {
                listed[i].skip = true;
            }
        }
        for (i, value) in ground {
            listed[i].value = value as f32;
        }
        let mut through = |mut ask: Ask| {
            let moved = |i: usize| ask.moved.iter().any(|m| m.0 == i);
            let more: Vec<_> = ground.into_iter().filter(|g| !moved(g.0)).collect();
            ask.moved.extend(more);
            play(ask)
        };
        let share = 1.0 / sources.len() as f32;
        let mut said = |_: Stage, done: f32| progress(Stage::Beside, share * (n as f32 + done));
        match measure(plugin, &listed, &[], manner, false, &mut through, &mut said) {
            Ok((map, _)) if map.knobs.iter().any(|k| k.param as usize == source.gate.0) => {
                out.push(map);
            }
            // One that is no use alone is left out, unless the plugin is gone.
            _ => {
                play(manner.ask(Vec::new(), KNOB_KEYS[0])).map_err(|_| Undone::Lost(line!()))?;
            }
        }
    }
    Ok(out)
}

/// The energy of a take.
fn level(audio: &Audio) -> f32 {
    let sum: f64 = audio.iter().flatten().map(|x| f64::from(x * x)).sum();
    (sum as f32).max(1e-9)
}

/// Numbers from 0 to 1, the same ones each time.
pub(crate) fn dice(mut seed: u32) -> impl FnMut() -> f64 {
    move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        f64::from(seed) / 4_294_967_296.0
    }
}

/// A note of `map` with its knobs at `values`.
pub fn render(map: &Map, values: &[f32], key: u8, hold: usize, length: usize) -> Audio {
    let mut instrument = Mapped::new(RATE as f32, map.clone());
    instrument.stand(values);
    let mut out = [vec![0.0; length], vec![0.0; length]];
    let [left, right] = &mut out;
    instrument.note_on(key, f32::from(VELOCITY) / 127.0, 0.5);
    for (at, (l, r)) in left.chunks_mut(512).zip(right.chunks_mut(512)).enumerate() {
        if at * 512 == hold {
            instrument.note_off(key);
        }
        instrument.process(l, r, CONTEXT);
    }
    out
}

fn source(at: Option<(u16, u16)>, key: u8, mut audio: Audio, hold: usize) -> Option<Source> {
    if audio.iter().flatten().all(|x| x.abs() < 1e-4) {
        return None;
    }
    let mut looped = None;
    // The loop's seam is written into the held part, which the release after it does not touch.
    if let Some((a, b)) = find_loop(&mut audio, hold, RATE) {
        looped = Some((a as u32, b as u32));
    }
    let end = (audio.iter())
        .filter_map(|side| side.iter().rposition(|x| x.abs() > 1e-4))
        .max()?;
    let end = (end + 1).max(hold + 64).min(audio[0].len());
    audio.iter_mut().for_each(|side| side.truncate(end));
    Some(Source {
        at,
        point: None,
        key,
        hold: hold as u32,
        looped,
        ogg: pack(&audio),
        sound: Decoded::default(),
    })
}

/// The level of each band at each moment, dB.
fn levels([left, right]: &Audio, pace: usize) -> Levels {
    const FRAME: usize = 4096;
    let bin = |band: usize| edge(band as f64) * FRAME as f64 / f64::from(RATE);
    let mut out = Vec::with_capacity(MOMENTS * BANDS);
    for moment in 0..MOMENTS {
        let from = (moment * HOP * pace) as isize - FRAME as isize / 2;
        let take = |side: &[f32]| -> Vec<f64> {
            (0..FRAME)
                .map(|i| {
                    let x = usize::try_from(from + i as isize)
                        .ok()
                        .and_then(|i| side.get(i));
                    let w = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / FRAME as f64).cos();
                    x.map_or(0.0, |&x| f64::from(x)) * w
                })
                .collect()
        };
        let (mut re, mut im) = (take(left), take(right));
        fft(&mut re, &mut im);
        let power = |k: usize| {
            let j = (FRAME - k) % FRAME;
            re[k] * re[k] + im[k] * im[k] + re[j] * re[j] + im[j] * im[j]
        };
        out.extend((0..BANDS).map(|band| {
            let low = (bin(band).round() as usize).max(1);
            let high = (bin(band + 1).round() as usize).clamp(low + 1, FRAME / 2);
            let sum: f64 = (low..high).map(power).sum();
            10.0 * (sum + 1e-9).log10() as f32
        }));
    }
    out
}

fn position(
    value: f32,
    anchor: &[(Audio, Levels)],
    scale: &[(u8, Levels)],
    (takes, heard): (&[Audio; 2], &[Levels; 2]),
    chance: &Chance,
    moves: bool,
) -> Position {
    let mut moved = Vec::new();
    for ((base, _), take) in anchor.iter().zip(takes) {
        moved.extend(pitch(take).zip(pitch(base)).map(|(a, b)| a - b));
    }
    // Both keys agree on how far a knob moves the pitch, or it does something else.
    let pitch = match moved[..] {
        [a, b] if moves && (a - b).abs() < 0.15 && a.abs() > 0.02 => 0.5 * (a + b),
        _ => 0.0,
    };
    let side = |audio: &Audio| {
        let sum = |x: &[f32]| x.iter().map(|x| x * x).sum::<f32>() + 1e-6;
        10.0 * (sum(&audio[1]) / sum(&audio[0])).log10()
    };
    let turned = (side(&takes[0]) - side(&anchor[0].0)).clamp(-60.0, 60.0);
    let change = [0, 1].map(|k| {
        // Where the pitch moved, the anchor's own note there is what the sound is made from.
        let note = f32::from(KNOB_KEYS[k]) + pitch;
        let near = (scale.iter()).min_by(|a, b| {
            (f32::from(a.0) - note)
                .abs()
                .total_cmp(&(f32::from(b.0) - note).abs())
        });
        let (base, off) = match near.filter(|_| pitch.abs() >= 1.0) {
            Some((key, levels)) => (levels, note - f32::from(*key)),
            None => (&anchor[k].1, pitch),
        };
        let mut change = change(base, &heard[k], off);
        chance.settle(k, &mut change);
        change
    });
    Position {
        value,
        pitch,
        side: if turned.abs() > 1.0 { turned } else { 0.0 },
        miss: 0.0,
        change,
    }
}

/// What `take` has over `base`, whose sound is first moved by `pitch` semitones, in [`STEP_DB`]s.
fn change(base: &Levels, take: &Levels, pitch: f32) -> Vec<i8> {
    let loudest = |x: &Levels| x.iter().copied().fold(f32::MIN, f32::max);
    // Each under its own loudest: a quiet sound is measured as finely as a loud one.
    let floors = [loudest(base) - RANGE, loudest(take) - RANGE];
    let bands = pitch / 12.0 * 2f32.ln() / (600f32.ln() / BANDS as f32);
    let mut out = Vec::with_capacity(MOMENTS * BANDS);
    for (base, take) in base.chunks(BANDS).zip(take.chunks(BANDS)) {
        let base = |band: usize| {
            let at = (band as f32 - bands).clamp(0.0, (BANDS - 1) as f32);
            let (i, t) = (at as usize, at.fract());
            base[i] + (base[(i + 1).min(BANDS - 1)] - base[i]) * t
        };
        let known: Vec<Option<f32>> = (0..BANDS)
            .map(|b| {
                let (x, y) = (base(b), take[b]);
                (x > floors[0] || y > floors[1]).then(|| y.max(floors[1]) - x.max(floors[0]))
            })
            .collect();
        for band in 0..BANDS {
            // A band with nothing in it changes as the nearest one with something.
            let near = (0..BANDS)
                .filter_map(|b| Some((b.abs_diff(band), known[b]?)))
                .min_by_key(|x| x.0);
            let db = near.map_or(0.0, |x| x.1);
            out.push((db / STEP_DB).round().clamp(-127.0, 127.0) as i8);
        }
    }
    out
}

/// The pitch of the held sound, in semitones, where it has one: the lag at which it repeats itself.
fn pitch(audio: &Audio) -> Option<f32> {
    const BY: usize = 2;
    let from = HELD * HOP / 2;
    let x: Vec<f32> = (audio[0][from..from + 16_384].chunks(BY))
        .zip(audio[1][from..].chunks(BY))
        .map(|(l, r)| l.iter().chain(r).sum())
        .collect();
    let rate = RATE as f32 / BY as f32;
    let window = 2048;
    let power: f32 = x[..window].iter().map(|x| x * x).sum();
    if power < 1e-5 {
        return None;
    }
    let longest = (rate / 25.0) as usize;
    let mut sum = 0.0;
    let mut dips = vec![1.0f32; longest + 2];
    for lag in 1..=longest + 1 {
        let apart = apart(&x[..window], &x[lag..]);
        sum += apart;
        dips[lag] = apart * lag as f32 / sum.max(1e-20);
    }
    let mut lag = (4..=longest).find(|&l| dips[l] < 0.12)?;
    while lag < longest && dips[lag + 1] < dips[lag] {
        lag += 1;
    }
    let [a, b, c] = [dips[lag - 1], dips[lag], dips[lag + 1]];
    let bend = a - 2.0 * b + c;
    let lag = lag as f32
        + if bend > 0.0 {
            (0.5 * (a - c) / bend).clamp(-0.5, 0.5)
        } else {
            0.0
        };
    Some(12.0 * (rate / lag / 440.0).log2() + 69.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A saw with a volume and a filter, and what is wrong with it.
    #[derive(Default)]
    struct Synth {
        /// Swallows the note after a restart.
        swallows: bool,
        /// Its third knob mutes it until there is a new instance.
        mutes: bool,
        /// Its third knob ends it.
        ends: bool,
        /// How long it takes to be loud, seconds.
        rise: f32,
        muted: bool,
    }

    impl Synth {
        fn play(&mut self, ask: Ask) -> Result<Audio, Fail> {
            let knob = |i: usize, or: f64| {
                (ask.moved.iter().find(|m| m.0 == i)).map_or(or, |m| m.1) as f32
            };
            if ask.clean == Clean::Instance {
                self.muted = false;
            }
            if ask.moved.iter().any(|m| m.0 == 2) {
                if self.ends {
                    return Err(Fail::Skip);
                }
                self.muted |= self.mutes;
            }
            let silent = self.muted || self.swallows && ask.manner.restart;
            let (volume, cutoff) = (knob(0, 0.5), knob(1, 0.5));
            let step = 440.0 * 2f32.powf((f32::from(ask.key) - 69.0) / 12.0) / RATE as f32;
            let (mut phase, mut low) = (0.0f32, 0.0f32);
            let side: Vec<f32> = (0..ask.length)
                .map(|i| {
                    phase = (phase + step).fract();
                    low += (0.02 + 0.9 * cutoff * cutoff) * (phase - 0.5 - low);
                    let rise = (i as f32 / (self.rise * RATE as f32).max(1.0)).min(1.0);
                    let fall = (1.0 - (i.saturating_sub(ask.hold)) as f32 / 4800.0).max(0.0);
                    match silent {
                        true => 0.0,
                        false => low * volume * rise * fall * f32::from(ask.velocity) / 127.0,
                    }
                })
                .collect();
            Ok([side.clone(), side])
        }

        fn map(self) -> (Map, Report) {
            self.taught(&[], None)
        }

        fn taught(mut self, presets: &[Preset], known: Option<Map>) -> (Map, Report) {
            // A preset's state stands where its values say.
            let states: Vec<Vec<f32>> = presets.iter().map(|p| p.values.clone()).collect();
            let mut play = move |mut ask: Ask| {
                if let Some(state) = ask.state.checked_sub(1) {
                    let stands = states[state].iter().enumerate();
                    ask.moved = stands.map(|(i, &v)| (i, f64::from(v))).collect();
                }
                self.play(ask)
            };
            let knob = |name: &str| Listed {
                name: name.into(),
                value: 0.5,
                steps: 0,
                texts: Vec::new(),
                skip: false,
            };
            let listed = ["Volume", "Cutoff", "Trouble"].map(knob);
            match known {
                Some(map) => train(map, presets, &mut play, &mut |_, _| {}),
                None => make("Synth", &listed, presets, &mut play, &mut |_, _| {}),
            }
            .expect("a map")
        }
    }

    fn knobs(map: &Map) -> Vec<&str> {
        map.knobs.iter().map(|k| k.name.as_str()).collect()
    }

    #[test]
    fn a_plugin_that_swallows_its_note_after_a_restart_is_not_restarted() {
        let (map, report) = Synth {
            swallows: true,
            ..Synth::default()
        }
        .map();
        assert_eq!(map.knobs.len(), 2);
        assert!(map.likeness > 0.75, "{:?} {:?}", report.map, report.notes);
    }

    #[test]
    fn a_knob_that_mutes_or_ends_the_plugin_is_left_out() {
        for mutes in [true, false] {
            let (map, _) = Synth {
                mutes,
                ends: !mutes,
                ..Synth::default()
            }
            .map();
            assert_eq!(knobs(&map).len(), 2, "{:?}", knobs(&map));
            assert!(!knobs(&map).contains(&"Trouble") && map.likeness > 0.75);
        }
    }

    #[test]
    fn a_slow_sound_is_measured_for_longer_and_says_so_in_its_bytes() {
        let (map, _) = Synth {
            rise: 2.5,
            ..Synth::default()
        }
        .map();
        assert!(map.pace > 1);
        assert_eq!(Map::read(&map.write()).unwrap().pace, map.pace);
    }

    #[test]
    fn a_map_learns_the_presets_it_is_given_later_and_keeps_them_in_its_bytes() {
        let (map, _) = Synth::default().map();
        let preset = Preset {
            values: vec![0.9, 0.12, 0.5],
            keys: vec![50, 53],
        };
        let bytes = map.write();
        let known = Map::read(&bytes).unwrap();
        let (more, report) = Synth::default().taught(std::slice::from_ref(&preset), Some(known));
        let (_, now) = report.presets[0].expect("it sounds");
        assert!(now > 0.9, "{:?}", report.presets);
        assert!(more.points.len() > map.points.len());
        let read = Map::read(&more.write()).unwrap();
        assert_eq!((&read.points, &read.others), (&more.points, &more.others));
        assert_eq!(read.sources.len(), more.sources.len());
        // Known already: it is not recorded again.
        let points = |m: &Map| m.points.iter().filter(|p| p.own > 0.0).count();
        let (again, _) = Synth::default().taught(&[preset], Some(read));
        assert_eq!((points(&more), points(&again)), (1, 1));
    }
}
