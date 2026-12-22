//! Measures a [`Map`] of an instrument plugin with nobody's help: which of its knobs are heard, what each does along its
//! whole turn, where that takes a recording of its own, and, on knobs and notes it was not measured at, how alike the
//! map and the plugin sound.
//!
//! The plugin is reached through a function that plays one note ([`Ask`]), so [`make`] runs on a worker while the
//! plugin's own calls stay on the app's thread.

use serde::{Deserialize, Serialize};

use crate::ProcessContext;
use crate::automap::{
    BANDS, Decoded, HELD, HOP, KNOB_KEYS, Knob, Levels, MOMENTS, Map, Mapped, Position, RATE,
    STEP_DB, Source, VELOCITY, edge, pack,
};
use crate::autotune_fit::apart;
pub use crate::autotune_map::Listed;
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
    pub clean: Clean,
    pub manner: Manner,
    pub moved: Vec<(usize, f64)>,
    pub key: u8,
    pub velocity: u8,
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
}

pub fn mean(x: &[f32]) -> f32 {
    x.iter().sum::<f32>() / x.len().max(1) as f32
}

/// The keys the anchor is recorded on: a recording two keys off already sounds like another note of the plugin.
const KEYS: std::ops::RangeInclusive<u8> = 33..=96;
const KEY_STEP: usize = 3;
/// The keys a knob's own recordings are on, and how many positions have them at most.
const SPARE_KEYS: [u8; 7] = [42, 48, 54, 60, 66, 72, 78];
/// The most knobs measured, the most heard first.
const MOST_KNOBS: usize = 32;
/// The most positions a knob is measured at.
const MOST_POSITIONS: usize = 9;
const MOST_SPARE: usize = 14;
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
    play: &mut Play,
    progress: &mut dyn FnMut(Stage, f32),
) -> Option<(Map, Report)> {
    let mut manner = prepare(play, progress).ok()?;
    // Each way is tried once at most: some plugins show only once their knobs are turned that they need another manner.
    loop {
        match measure(plugin, listed, manner, play, progress) {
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

/// [`make`] in `manner`.
fn measure(
    plugin: &str,
    listed: &[Listed],
    manner: Manner,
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

    let level = |audio: &Audio| -> f32 {
        let sum: f64 = audio.iter().flatten().map(|x| f64::from(x * x)).sum();
        (sum as f32).max(1e-9)
    };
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
    heard.truncate(MOST_KNOBS);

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
    for key in KEYS.step_by(KEY_STEP) {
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
        let first = match stepped {
            true => (knob.steps as usize + 1).min(MOST_POSITIONS),
            false => 5,
        };
        for k in 0..first {
            hear(&mut takes, k as f64 / (first - 1) as f64)?;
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
    spare.sort_by(|a, b| b.0.total_cmp(&a.0));
    spare.truncate(MOST_SPARE);
    for (_, at, moved) in spare {
        for key in SPARE_KEYS {
            let audio = take!(@lost play(ask(vec![moved], key)), continue);
            map.sources
                .extend(source(Some(at), key, audio, manner.hold()));
        }
    }

    // Notes and knobs it was not measured at.
    let mut report = Report {
        heard: count,
        ..Report::default()
    };
    let mut seed = 0x2545_F491u32;
    let mut random = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        f64::from(seed) / 4_294_967_296.0
    };
    let mut tries = 0;
    while report.map.len() < CHECKS && tries < 3 * CHECKS {
        progress(Stage::Checking, report.map.len() as f32 / CHECKS as f32);
        tries += 1;
        let key = 41 + (random() * 38.0) as u8;
        let mut values: Vec<f32> = map.knobs.iter().map(|k| k.anchor).collect();
        let mut moved: Vec<(usize, f64)> = Vec::new();
        for _ in 0..1 + tries % 4 {
            if heard.is_empty() {
                break;
            }
            let n = (random() * heard.len() as f64) as usize;
            let i = heard[n].1;
            if moved.iter().all(|m| m.0 != i) {
                let mut value = random();
                if listed[i].steps > 0 {
                    let steps = f64::from(listed[i].steps);
                    value = (value * steps).round() / steps;
                }
                values[n] = value as f32;
                moved.push((i, value));
            }
        }
        let real = take!(@lost play(ask(moved.clone(), key)), continue);
        // A sound the knobs silenced says nothing.
        if level(&real) < 1e-5 * level(&anchor[0].0) {
            continue;
        }
        let again = take!(@lost play(ask(moved.clone(), key)), continue);
        let ours = render(&map, &values, key, manner.hold(), manner.length());
        let still = play(ask(Vec::new(), key)).map_err(|_| Undone::Lost(line!()))?;
        report.map.push(alike(&ours, &real));
        report.itself.push(alike(&again, &real));
        report.untouched.push(alike(&still, &real));
        let names = moved
            .iter()
            .map(|(i, v)| format!("{} {v:.2}", listed[*i].name));
        let names: Vec<String> = names.collect();
        report.notes.push(format!("{key}: {}", names.join(", ")));
    }
    map.likeness = mean(&report.map);
    Ok((map, report))
}

/// A note of `map` with its knobs at `values`.
pub fn render(map: &Map, values: &[f32], key: u8, hold: usize, length: usize) -> Audio {
    let mut instrument = Mapped::new(RATE as f32, map.clone());
    for (i, &value) in values.iter().enumerate() {
        instrument.set_parameter(1 + map.knobs[i].param as usize, value);
    }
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

        fn map(mut self) -> (Map, Report) {
            let knob = |name: &str| Listed {
                name: name.into(),
                value: 0.5,
                steps: 0,
                texts: Vec::new(),
                skip: false,
            };
            let listed = ["Volume", "Cutoff", "Trouble"].map(knob);
            make("Synth", &listed, &mut |ask| self.play(ask), &mut |_, _| {}).expect("a map")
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
}
