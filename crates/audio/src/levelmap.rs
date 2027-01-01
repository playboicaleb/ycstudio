//! Compressors, gates and de-essers mapped from outside, and played where they cannot run.
//!
//! What one does is a law over how loud it hears the sound: a curve of gain (a threshold, a ratio, a knee, the most it
//! takes away, a gate under it), how fast it comes and goes, which part of the sound it listens to, and whether it moves
//! all of it or only that part. The law is fitted to tones at rising levels and to jumps between them. Each knob is then
//! what it moves in the law, so that knobs turned together add up.

use serde::{Deserialize, Serialize};

use crate::automap_make::{Audio, Fail, mean};
use crate::autotune_map::{Listed, RATE};
use crate::eqmap::{Feed, Play, Report};
use crate::multiband::Splitter;
use crate::multisample::likeness;
use crate::{ExternalEffect, ProcessContext};

/// Starts a map's bytes in a module's data; its JSON follows.
pub const MAGIC: &[u8] = b"YCLEVEL1\0";

/// The law's numbers.
pub const LAWS: usize = 29;
/// dB added to all of it.
pub const MAKEUP: usize = 0;
/// Where it starts to press, dB, how much of what is over it takes away (1 is a limiter), how far the knee goes to each
/// side, dB, and the most it takes away, dB.
pub const THRESHOLD: usize = 1;
pub const SLOPE: usize = 2;
pub const KNEE: usize = 3;
pub const RANGE: usize = 4;
/// The gate: where it starts to close, dB, by how many dB for each under it, and the most.
pub const GATE: usize = 5;
pub const GATE_SLOPE: usize = 6;
pub const GATE_RANGE: usize = 7;
/// Octaves over 1 ms: how fast it presses, and lets go, first and at the end, and how much of it the first way.
pub const ATTACK: usize = 8;
pub const RELEASE: usize = 9;
pub const RELEASE_LATE: usize = 10;
pub const EARLY: usize = 11;
/// The same of the gate opening and closing.
pub const OPEN: usize = 12;
pub const CLOSE: usize = 13;
/// Octaves over 1 kHz: what it listens to goes from here to here.
pub const LOW: usize = 14;
pub const HIGH: usize = 15;
/// Whether it moves only what is over [`LOW`] (from 0.5), or all.
pub const SPLIT: usize = 16;
/// How much of what comes out is pressed: the rest is the sound as it came in, made as loud by [`MAKEUP`].
pub const MIX: usize = 17;
/// dB louder than the sound is that it hears it: far under 0 where it listens to another input, with nothing in it.
pub const HEARS: usize = 18;
/// It presses only where what it listens to is this loud, dB, beside all of the sound: an ess is, a vowel is not.
pub const ESS: usize = 19;
/// How long before the sound its gain comes, ms: it hears the sound first, and lets it out late.
pub const AHEAD: usize = 20;
/// Octaves from [`LOW`] to where the sound is split.
pub const CROSS: usize = 21;
/// How much of the left and of the right comes out, beside the louder of them.
pub const LEFT: usize = 22;
pub const RIGHT: usize = 23;
/// It does nothing to what it hears under this, dB, and all it does at once over it: far under where it has none.
pub const TRIP: usize = 24;
/// From 0.5 it is switched off: the sound goes by untouched, whatever the rest says.
pub const OFF: usize = 25;
/// dB added to what is pressed, and how loud the sound as it came in is beside it: [`MAKEUP`] is of both.
pub const WET: usize = 26;
pub const DRY: usize = 27;
/// Octaves over [`Ear::mean`]: how long it listens, where that is more than the peaks.
pub const LONGER: usize = 28;

pub type Law = [f32; LAWS];

/// One that does nothing.
pub const NOTHING: Law = [
    0.0, 0.0, 0.0, 3.0, 60.0, -100.0, 0.0, 0.0, 2.0, 6.0, 7.0, 1.0, 0.0, 6.0, -7.0, 5.0, 0.0, 1.0,
    0.0, -60.0, 0.0, 0.0, 1.0, 1.0, -110.0, 0.0, 0.0, -100.0, 0.0,
];
/// What is no small change of each.
const SPAN: Law = [
    12.0, 20.0, 0.5, 10.0, 20.0, 20.0, 2.0, 30.0, 3.0, 3.0, 3.0, 0.5, 3.0, 3.0, 2.0, 2.0, 1.0, 0.5,
    20.0, 10.0, 5.0, 0.7, 0.5, 0.5, 20.0, 1.0, 12.0, 20.0, 2.0,
];
const LEAST: Law = [
    -80.0, -90.0, -1.0, 0.0, 0.0, -110.0, 0.0, 0.0, -4.0, 0.0, 0.0, 0.0, -4.0, 0.0, -7.0, -3.0,
    0.0, 0.0, -150.0, -60.0, 0.0, -3.0, 0.0, 0.0, -110.0, 0.0, -120.0, -100.0, -7.0,
];
const MOST: Law = [
    80.0, 30.0, 1.6, 40.0, 100.0, 0.0, 40.0, 100.0, 9.0, 13.0, 13.0, 1.0, 9.0, 13.0, 4.0, 5.0, 1.0,
    1.0, 60.0, 10.0, 20.0, 3.0, 1.0, 1.0, 20.0, 1.0, 80.0, 60.0, 6.0,
];

/// The numbers that are turned down rather than moved: two knobs that halve one leave a quarter of it.
const SCALED: [usize; 8] = [
    SLOPE, RANGE, GATE_SLOPE, GATE_RANGE, EARLY, MIX, LEFT, RIGHT,
];

/// [`LEFT`] and [`RIGHT`] where the right is so many dB louder.
fn sides(louder: f32) -> [f32; 2] {
    let of = |db: f32| {
        if db < -59.0 {
            0.0
        } else {
            10f32.powf(db / 20.0)
        }
    };
    [of(-louder.max(0.0)), of(louder.min(0.0))]
}

/// What brings `base` to `law`, and back again: what a [`Link`] holds.
fn between(base: &Law, law: &Law) -> Law {
    std::array::from_fn(|i| match scales(base, i) {
        true => law[i] / base[i] - 1.0,
        false => law[i] - base[i],
    })
}

fn scales(base: &Law, i: usize) -> bool {
    SCALED.contains(&i) && base[i].abs() > 0.05 * SPAN[i]
}

/// How it hears how loud it is: the time its mean goes over, ms; 0 is the peaks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Ear {
    pub mean: f32,
    /// It lets go first and is slowed by its attack after, both ways; or it goes by one or the other.
    pub after: bool,
    /// What it listens to is cut off twice as steeply.
    #[serde(default)]
    pub steep: bool,
    /// The peaks are let go of at once, and only its release slows it.
    #[serde(default)]
    pub quick: bool,
}

impl Ear {
    /// How long the peaks are held, ms.
    fn held(self) -> f32 {
        match self.quick {
            true => QUICK,
            false => HELD,
        }
    }
}

/// Each with whether it is a [`Ear::quick`] one.
const EARS: [(f32, bool); 6] = [
    (0.0, false),
    (0.0, true),
    (3.0, false),
    (10.0, false),
    (30.0, false),
    (100.0, false),
];

/// A plugin's knob, and what it moves.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Link {
    pub knob: usize,
    pub name: String,
    pub texts: Vec<String>,
    pub stepped: bool,
    /// Where it stood, and what each number of the law is moved by there.
    pub points: Vec<(f32, Law)>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Map {
    pub plugin: String,
    pub base: Law,
    pub ear: Ear,
    pub links: Vec<Link>,
    /// Where all its knobs stood.
    pub stands: Vec<f32>,
    pub missing: Vec<String>,
    /// The share of what the plugin does that the copy does too: one that does nothing has 0.
    pub likeness: f32,
}

impl Link {
    fn at(&self, base: &Law, value: f32, out: &mut Law) {
        let last = self.points.len() - 1;
        let after = (self.points.iter().position(|p| p.0 >= value)).unwrap_or(last);
        let (a, b) = (&self.points[after.saturating_sub(1)], &self.points[after]);
        let t = match b.0 > a.0 {
            true => ((value - a.0) / (b.0 - a.0)).clamp(0.0, 1.0),
            false => 1.0,
        };
        let t = if self.stepped { t.round() } else { t };
        for (i, out) in out.iter_mut().enumerate() {
            let by = a.1[i] + (b.1[i] - a.1[i]) * t;
            match scales(base, i) {
                true => *out *= 1.0 + by,
                false => *out += by,
            }
        }
    }
}

impl Map {
    /// The law with the plugin's knobs at `values`.
    pub fn law(&self, values: &[f32]) -> Law {
        let mut law = self.base;
        for link in &self.links {
            if let Some(value) = values.get(link.knob) {
                link.at(&self.base, *value, &mut law);
            }
        }
        for (i, x) in law.iter_mut().enumerate() {
            *x = x.clamp(LEAST[i], MOST[i]);
        }
        law
    }

    pub fn write(&self) -> Option<Vec<u8>> {
        Some([MAGIC, &serde_json::to_vec(self).ok()?].concat())
    }

    pub fn read(bytes: &[u8]) -> Option<Self> {
        let mut all: serde_json::Value = serde_json::from_slice(bytes.strip_prefix(MAGIC)?).ok()?;
        // One made before its law had all the numbers it has now: those it lacks do nothing.
        let longer = |law: &mut serde_json::Value, rest: &Law| {
            if let Some(law) = law.as_array_mut() {
                law.extend(rest.iter().skip(law.len()).map(|x| (*x).into()));
            }
        };
        longer(all.get_mut("base")?, &NOTHING);
        for link in all.get_mut("links")?.as_array_mut()? {
            for point in link.get_mut("points")?.as_array_mut()? {
                longer(point.get_mut(1)?, &[0.0; LAWS]);
            }
        }
        let map: Self = serde_json::from_value(all).ok()?;
        (map.links.iter().all(|l| !l.points.is_empty())).then_some(map)
    }
}

// ---- The law ----

/// `over` with a knee of `knee` to each side.
fn soft(over: f32, knee: f32) -> f32 {
    if over >= knee {
        over
    } else if over <= -knee {
        0.0
    } else {
        (over + knee).powi(2) / (4.0 * knee)
    }
}

/// Over how many dB it goes from hearing no ess, or nothing loud enough, to hearing it.
const TRIPS: f32 = 2.0;

/// What it presses at `level` dB, and what its gate takes away, dB, both as they are heard: under 0 is less.
fn still(law: &Law, level: f32) -> (f32, f32) {
    let level = level + law[HEARS];
    let by = law[SLOPE] * soft(level - law[THRESHOLD], law[KNEE].max(0.01));
    let trips = match law[TRIP] > -109.0 {
        true => ((level - law[TRIP]) / TRIPS + 0.5).clamp(0.0, 1.0),
        false => 1.0,
    };
    let press = -by.clamp(-law[RANGE], law[RANGE]) * trips;
    let gate = (law[GATE_SLOPE] * soft(law[GATE] - level, 1.0)).min(law[GATE_RANGE]);
    (press, -gate)
}

/// How much of an ess the sound is, 0 to 1, where what it listens to is `beside` dB louder than all of it.
fn ess(law: &Law, beside: f32) -> f32 {
    match law[ESS] > -59.0 {
        true => ((beside - law[ESS]) / TRIPS + 0.5).clamp(0.0, 1.0),
        false => 1.0,
    }
}

/// The mean that tells an ess goes over this long, ms.
const TELLS: f32 = 5.0;

/// How far it goes in a step of `step` ms at `octaves` over 1 ms.
fn part(octaves: f32, step: f32) -> f32 {
    1.0 - (-step / octaves.exp2()).exp()
}

/// What comes out where it is pressed by `db`: the untouched sound beside it, and all of it made louder.
fn mixed(law: &Law, db: f32) -> f32 {
    let gain = 10f32.powf(db.clamp(-120.0, 80.0) / 20.0);
    louder(law) * (wet(law) * (1.0 - law[MIX] + law[MIX] * gain) + dry(law))
}

fn wet(law: &Law) -> f32 {
    10f32.powf(law[WET] / 20.0)
}

fn dry(law: &Law) -> f32 {
    match law[DRY] > -99.0 {
        true => 10f32.powf(law[DRY] / 20.0),
        false => 0.0,
    }
}

fn louder(law: &Law) -> f32 {
    10f32.powf(law[MAKEUP] / 20.0)
}

/// The gain as it moves.
#[derive(Clone, Copy, Debug, Default)]
struct Motion {
    early: f32,
    late: f32,
    gate: f32,
    pressed: f32,
}

/// The parts of the way in a step, of a law.
#[derive(Clone, Copy, Debug, Default)]
struct Pace {
    attack: f32,
    early: f32,
    late: f32,
    open: f32,
    close: f32,
}

impl Pace {
    fn new(law: &Law, step: f32) -> Self {
        Self {
            attack: part(law[ATTACK], step),
            early: part(law[RELEASE], step),
            late: part(law[RELEASE_LATE], step),
            open: part(law[OPEN], step),
            close: part(law[CLOSE], step),
        }
    }
}

impl Motion {
    /// A step towards what the sound at `level` asks for; the dB it moves by.
    fn step(&mut self, law: &Law, pace: &Pace, after: bool, (level, ess): (f32, f32)) -> f32 {
        let (press, gate) = still(law, level);
        let press = press * ess;
        let more = |now: f32| press.abs() > now.abs();
        for (now, release) in [(&mut self.early, pace.early), (&mut self.late, pace.late)] {
            let by = match (more(*now), after) {
                (true, true) => 1.0,
                (true, false) => pace.attack,
                (false, _) => release,
            };
            *now += (press - *now) * by;
        }
        let by = if gate < self.gate {
            pace.close
        } else {
            pace.open
        };
        self.gate += (gate - self.gate) * by;
        let now = law[EARLY] * self.early + (1.0 - law[EARLY]) * self.late;
        self.pressed = match after {
            true => self.pressed + (now - self.pressed) * pace.attack,
            false => now,
        };
        self.pressed + self.gate
    }
}

// ---- Playing ----

/// Samples between two gains.
const STEP: usize = 16;
/// The peaks are held this long, ms: a low tone's own swing is no change.
const HELD: f32 = 6.0;
/// The same for a [`Ear::quick`] one.
const QUICK: f32 = 1.0;

/// Two poles, for what it listens to.
#[derive(Clone, Copy, Debug, Default)]
struct Two {
    b: [f32; 3],
    a: [f32; 2],
    past: [f32; 2],
}

impl Two {
    /// Passes what is over `hz`, or under it.
    fn set(&mut self, over: bool, hz: f32, rate: f32) {
        let (sin, cos) = (std::f32::consts::TAU * hz.min(0.45 * rate) / rate).sin_cos();
        let alpha = sin * std::f32::consts::FRAC_1_SQRT_2;
        let a = 1.0 + alpha;
        let (edge, middle) = match over {
            true => ((1.0 + cos) / 2.0, -(1.0 + cos)),
            false => ((1.0 - cos) / 2.0, 1.0 - cos),
        };
        self.b = [edge / a, middle / a, edge / a];
        self.a = [-2.0 * cos / a, (1.0 - alpha) / a];
    }

    fn run(&mut self, x: f32) -> f32 {
        let y = self.b[0] * x + self.past[0];
        self.past[0] = self.b[1] * x - self.a[0] * y + self.past[1];
        self.past[1] = self.b[2] * x - self.a[1] * y + 1e-20;
        y
    }
}

/// One where it cannot run.
pub struct Leveled {
    map: Map,
    values: Vec<f32>,
    rate: f32,
    law: Law,
    pace: Pace,
    motion: Motion,
    ears: [[[Two; 2]; 2]; 2],
    split: Splitter,
    /// The mean of its squares, or its held peak.
    loud: f32,
    peak: f32,
    /// The means of the squares of what it listens to and of all.
    beside: [f32; 2],
    at: usize,
    gain: f32,
    to: f32,
    /// The sound and the gains that wait: the gain comes [`AHEAD`] of the sound.
    late: Vec<[f32; 3]>,
    now: usize,
}

/// The sound is let out this late at most, ms: nothing makes up for it in a song.
const LATEST: f32 = 6.0;

impl Leveled {
    pub fn new(map: Map, values: &[f32], rate: f32) -> Self {
        let mut all = map.stands.clone();
        for (own, value) in all.iter_mut().zip(values) {
            *own = *value;
        }
        let ahead = (map.links.iter())
            .map(|l| l.points.iter().map(|p| p.1[AHEAD]).fold(0.0, f32::max))
            .sum::<f32>();
        let ahead = (map.base[AHEAD] + ahead).clamp(0.0, LATEST);
        let mut new = Self {
            beside: [0.0; 2],
            late: vec![[0.0; 3]; (0.001 * ahead * rate) as usize + 1],
            now: 0,
            law: NOTHING,
            pace: Pace::default(),
            motion: Motion::default(),
            ears: Default::default(),
            split: Splitter::new(1000.0, rate),
            loud: 0.0,
            peak: 0.0,
            at: 0,
            gain: 1.0,
            to: 1.0,
            values: all,
            rate,
            map,
        };
        new.turn();
        new.reset();
        new
    }

    fn turn(&mut self) {
        self.law = self.map.law(&self.values);
        self.pace = Pace::new(&self.law, 1000.0 * STEP as f32 / self.rate);
        for ear in &mut self.ears {
            for (i, over) in [(LOW, true), (HIGH, false)] {
                for two in &mut ear[i - LOW] {
                    two.set(over, 1000.0 * self.law[i].exp2(), self.rate);
                }
            }
        }
        let at = (1000.0 * (self.law[LOW] + self.law[CROSS]).exp2()).clamp(20.0, 0.45 * self.rate);
        self.split.set_frequency(at, self.rate);
    }

    fn step(&mut self) {
        let level = match self.map.ear.mean > 0.0 {
            // A tone's peak is 3 dB over its mean.
            true => 10.0 * (2.0 * self.loud + 1e-12).log10(),
            false => {
                let fall = (-(STEP as f32) / (0.001 * self.map.ear.held() * self.rate)).exp();
                self.loud = self.peak.max(self.loud * fall);
                self.peak = 0.0;
                20.0 * (self.loud + 1e-6).log10()
            }
        };
        let beside = (self.beside[0] + 1e-12) / (self.beside[1] + 1e-12);
        let ess = ess(&self.law, 10.0 * beside.log10());
        let db = self
            .motion
            .step(&self.law, &self.pace, self.map.ear.after, (level, ess));
        self.to = mixed(&self.law, db);
    }
}

impl ExternalEffect for Leveled {
    fn set_parameter(&mut self, index: usize, value: f32) {
        if let Some(v) = index.checked_sub(1).and_then(|i| self.values.get_mut(i))
            && *v != value
        {
            *v = value;
            self.turn();
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], _context: ProcessContext) {
        let mean = match self.map.ear.mean > 0.0 {
            true => {
                let over = self.map.ear.mean * self.law[LONGER].exp2();
                1.0 - (-1.0 / (0.001 * over * self.rate)).exp()
            }
            false => 0.0,
        };
        let off = self.law[OFF] >= 0.5;
        let (split, steep) = (self.law[SPLIT] >= 0.5, self.map.ear.steep);
        let makeup = louder(&self.law) * (wet(&self.law) + dry(&self.law));
        // Where it hears all there is, nothing is taken from what it hears.
        let (low, high) = (self.law[LOW] > -6.0, self.law[HIGH] < 4.5);
        let tells = 1.0 - (-1.0 / (0.001 * TELLS * self.rate)).exp();
        let most = self.late.len() - 1;
        let ahead = ((0.001 * self.law[AHEAD] * self.rate) as usize).min(most);
        for (l, r) in left.iter_mut().zip(right) {
            let mut heard = [*l, *r];
            for (x, ear) in heard.iter_mut().zip(&mut self.ears) {
                for (_, ear) in [low, high].iter().zip(ear).filter(|e| *e.0) {
                    *x = ear[0].run(*x);
                    if steep {
                        *x = ear[1].run(*x);
                    }
                }
            }
            match mean > 0.0 {
                true => {
                    let now = (heard[0] * heard[0]).max(heard[1] * heard[1]);
                    self.loud += (now - self.loud) * mean;
                }
                false => self.peak = self.peak.max(heard[0].abs()).max(heard[1].abs()),
            }
            let of = |[a, b]: [f32; 2]| (a * a).max(b * b);
            for (mean, now) in self.beside.iter_mut().zip([of(heard), of([*l, *r])]) {
                *mean += (now - *mean) * tells;
            }
            self.gain += (self.to - self.gain) / STEP as f32;
            // The sound of `most` ago, and the gain of so long after it.
            let size = self.late.len();
            self.late[self.now] = [*l, *r, self.gain];
            let old = self.late[(self.now + 1) % size];
            let gain = self.late[(self.now + 1 + ahead) % size][2];
            self.now = (self.now + 1) % size;
            (*l, *r) = (old[0], old[1]);
            if off {
            } else if split {
                let (under, over) = self.split.process(*l, *r);
                (*l, *r) = (
                    under.0 * makeup + over.0 * gain,
                    under.1 * makeup + over.1 * gain,
                );
            } else {
                *l *= gain;
                *r *= gain;
            }
            if !off {
                *l *= self.law[LEFT];
                *r *= self.law[RIGHT];
            }
            self.at += 1;
            if self.at == STEP {
                self.at = 0;
                self.step();
            }
        }
    }

    fn reset(&mut self) {
        (self.loud, self.peak, self.at) = (0.0, 0.0, 0);
        self.motion = Motion {
            gate: still(&self.law, -120.0).1,
            ..Motion::default()
        };
        self.step();
        self.gain = self.to;
        self.beside = [0.0; 2];
        self.late.fill([0.0, 0.0, self.to]);
        self.ears
            .iter_mut()
            .flatten()
            .flatten()
            .for_each(|e| e.past = [0.0; 2]);
        self.split.clear();
    }
}

// ---- Measuring ----

/// A part of the test: a tone, its frequency and how loud its peak is, dB; esses, as loud as a tone whose peak that is;
/// and for how long, ms.
#[derive(Clone, Copy, Debug)]
struct Part {
    tone: Option<(f32, f32)>,
    hiss: Option<f32>,
    ms: usize,
}

/// Where the esses are, kHz: over [`HISS`].
const HISS: f32 = 5000.0;
/// How many steps the stair of tones has, and that of esses, and how long each is, ms.
const STAIR: usize = 23;
const HISSES: usize = 16;
const TREAD: usize = 80;
/// Between the stairs, for it to let go.
const REST: usize = 4 * TREAD;

/// What it is measured with: stairs at 1 kHz and of esses, jumps, esses in a vowel, and a few levels elsewhere.
fn parts() -> Vec<Part> {
    let tone = |hz: f32, level: f32, ms| Part {
        tone: Some((hz, level)),
        hiss: None,
        ms,
    };
    let hiss = |level: f32, ms| Part {
        tone: None,
        hiss: Some(level),
        ms,
    };
    let both = |tone: f32, level: f32| Part {
        tone: Some((300.0, tone)),
        hiss: Some(level),
        ms: 120,
    };
    let mut all: Vec<Part> = (0..STAIR)
        .map(|i| tone(1000.0, 3.0 * i as f32 - 66.0, TREAD))
        .collect();
    all.push(tone(1000.0, -66.0, REST));
    all.extend((0..HISSES).map(|i| hiss(4.0 * i as f32 - 66.0, TREAD)));
    let jumps = [
        (-40.0, 250),
        (-6.0, 250),
        (-30.0, 600),
        (-6.0, 30),
        (-40.0, 400),
        (-12.0, 200),
    ];
    all.extend(jumps.map(|(level, ms)| tone(1000.0, level, ms)));
    all.push(tone(1000.0, -66.0, 400));
    let jumps = [
        (-50.0, 100),
        (-8.0, 150),
        (-45.0, 300),
        (-14.0, 30),
        (-60.0, 200),
    ];
    all.extend(jumps.map(|(level, ms)| hiss(level, ms)));
    let vowels = [
        (-10.0, -40.0),
        (-10.0, -28.0),
        (-16.0, -22.0),
        (-24.0, -20.0),
        (-34.0, -20.0),
    ];
    all.extend(vowels.map(|(tone, hiss)| both(tone, hiss)));
    for hz in [100.0, 300.0, 3000.0, 5000.0, 8000.0, 12_000.0] {
        all.extend([-50.0, -34.0, -18.0, -4.0].map(|level| tone(hz, level, TREAD)));
    }
    all
}

const MS: usize = RATE as usize / 1000;

/// The latest that a plugin is waited for, samples.
const LATE: usize = 9600;

/// Noise from -1 to 1.
struct Noise(u32);

impl Noise {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 8) as f32 / (1 << 23) as f32 - 1.0
    }
}

/// The test's sound.
pub fn stairs() -> Vec<f32> {
    let mut out = Vec::new();
    let (mut noise, mut over) = (Noise(3), Splitter::new(HISS, RATE as f32));
    for part in parts() {
        let from = out.len();
        let mut esses: Vec<f32> = (0..part.ms * MS)
            .map(|_| over.process(noise.next(), 0.0).1.0)
            .collect();
        let power = esses.iter().map(|x| x * x).sum::<f32>() / esses.len() as f32;
        let by = part
            .hiss
            .map_or(0.0, |level| (10f32.powf(level / 10.0) / 2.0 / power).sqrt());
        esses.iter_mut().for_each(|x| *x *= by);
        out.extend(esses);
        if let Some((hz, level)) = part.tone {
            let peak = 10f32.powf(level / 20.0);
            let turn = std::f64::consts::TAU * f64::from(hz) / f64::from(RATE);
            for (i, x) in out[from..].iter_mut().enumerate() {
                *x += peak * (turn * i as f64).sin() as f32;
            }
        }
    }
    // For what comes out late.
    out.extend([0.0; LATE]);
    out
}

/// A voice that whispers and shouts, breathes, and has its esses: what the copy is judged by.
pub fn sung() -> Vec<f32> {
    let mut out = crate::autotune_map::melody();
    let loudest = out.iter().fold(1e-9f32, |m, x| m.max(x.abs()));
    let mut over = Splitter::new(HISS, RATE as f32);
    let mut noise = Noise(1);
    let loud = [-4.0, -16.0, -8.0, -28.0, -2.0, -12.0, -22.0, -6.0];
    let word = 420 * MS;
    for (i, x) in out.iter_mut().enumerate() {
        let (_, (hiss, _)) = over.process(noise.next(), 0.0);
        let (at, ms) = (i / word, (i % word) as f32 / MS as f32);
        let level = 10f32.powf(loud[at % loud.len()] / 20.0);
        // The word fades in 15 ms and out in 60, an ess of 90 ms ends it, and a breath follows.
        let vowel = (ms / 15.0).min(1.0) * ((280.0 - ms) / 60.0).clamp(0.0, 1.0);
        let ess = (1.0 - ((ms - 310.0) / 45.0).powi(2)).max(0.0);
        let ess = ess * [0.5, 0.15, 0.9][at % 3];
        *x = level * (*x / loudest * vowel + hiss * ess) + 0.0007 * hiss;
    }
    out.extend([0.0; LATE]);
    out
}

/// What it did to each millisecond of [`stairs`], dB; how loud what it added is beside it at the loud ones, dB.
fn gains(take: &[f32], late: usize) -> (Vec<f32>, f32) {
    static SENT: std::sync::LazyLock<Vec<f32>> = std::sync::LazyLock::new(stairs);
    let (mut out, mut at, mut dirt) = (Vec::new(), 0, Vec::new());
    for part in parts() {
        // Whole turns of the tone; and enough of the noise.
        let window = match (part.hiss, part.tone) {
            (None, Some((hz, _))) if hz > 900.0 => 1,
            (None, _) => 10,
            _ => 5,
        };
        for from in (0..part.ms).step_by(window) {
            let n = window * MS;
            let start = at + from * MS;
            let heard = take.get(late + start..late + start + n).unwrap_or_default();
            let sent = &SENT[start..start + n];
            let energy = |x: &[f32]| x.iter().map(|&x| f64::from(x * x)).sum::<f64>();
            let (own, all) = match (part.hiss, part.tone) {
                (None, Some((hz, _))) => {
                    let turn = std::f64::consts::TAU * f64::from(hz) / f64::from(RATE);
                    let (mut re, mut im) = (0.0f64, 0.0f64);
                    for (i, &x) in heard.iter().enumerate() {
                        let (sin, cos) = (turn * i as f64).sin_cos();
                        re += f64::from(x) * sin;
                        im += f64::from(x) * cos;
                    }
                    (2.0 * (re * re + im * im) / n as f64, energy(heard))
                }
                _ => (energy(heard), 0.0),
            };
            let gain = 10.0 * (own / energy(sent).max(1e-20) + 1e-6).log10();
            out.extend(std::iter::repeat_n(gain as f32, window));
            let loud = part.tone.is_some_and(|t| t.1 > -20.0);
            if part.hiss.is_none() && loud && from >= part.ms / 2 && own > 1e-9 {
                dirt.push((10.0 * ((all - own).max(0.0) / own + 1e-9).log10()) as f32);
            }
        }
        at += part.ms * MS;
    }
    dirt.sort_by(f32::total_cmp);
    (out, dirt.get(dirt.len() / 2).copied().unwrap_or(-90.0))
}

type Powers = Vec<(f32, f32)>;

/// What a part has at each frequency: octaves over 1 kHz, and its power, as that of a tone with a peak of 1.
fn powers(part: &Part) -> Powers {
    let mut all = Vec::new();
    if let Some((hz, level)) = part.tone {
        all.push(((hz / 1000.0).log2(), 10f32.powf(level / 10.0)));
    }
    if let Some(level) = part.hiss {
        let share = |khz: f32| {
            let r4 = (khz * 1000.0 / HISS).powi(4);
            (r4 / (1.0 + r4)).powi(2)
        };
        let khz = [
            3.5f32, 5.0, 6.5, 8.0, 9.5, 11.0, 12.5, 14.0, 15.5, 17.0, 18.5, 20.0, 21.5, 23.0,
        ];
        let whole: f32 = khz.iter().map(|&k| share(k)).sum();
        let level = 10f32.powf(level / 10.0);
        all.extend(khz.map(|k| (k.log2(), level * share(k) / whole)));
    }
    all
}

/// How far the held peaks of noise are over those of a tone as loud, dB.
const SPIKY: f32 = 6.0;

/// What a law does to each millisecond of [`stairs`], dB.
fn does(law: &Law, ear: Ear) -> Vec<f32> {
    const PARTS: usize = 3;
    static SENT: std::sync::LazyLock<Vec<(Part, Powers)>> =
        std::sync::LazyLock::new(|| parts().into_iter().map(|p| (p, powers(&p))).collect());
    let step = 1.0 / PARTS as f32;
    let pace = Pace::new(law, step);
    let mut motion = Motion {
        gate: still(law, -120.0).1,
        ..Motion::default()
    };
    let mut pressed = Vec::with_capacity(9000);
    let mut heard = if ear.mean > 0.0 { 0.0 } else { -120.0 };
    let mut beside = [0.0f32; 2];
    let fall = 20.0 * std::f32::consts::LOG10_E * step / ear.held();
    let (mean, tells) = (
        1.0 - (-step / (ear.mean * law[LONGER].exp2()).max(1e-3)).exp(),
        1.0 - (-step / TELLS).exp(),
    );
    // How much two poles let by, or four.
    let order = if ear.steep { 2 } else { 1 };
    let by = |octaves: f32| (1.0 / (1.0 + (-4.0 * octaves).exp2())).powi(order);
    for (part, powers) in SENT.iter() {
        let lets = |octave: f32| {
            let low = if law[LOW] > -6.0 {
                by(octave - law[LOW])
            } else {
                1.0
            };
            low * if law[HIGH] < 4.5 {
                by(law[HIGH] - octave)
            } else {
                1.0
            }
        };
        let power: f32 = powers.iter().map(|p| p.1 * lets(p.0)).sum();
        let whole: f32 = powers.iter().map(|p| p.1).sum();
        let spiky = if part.tone.is_none() { SPIKY } else { 0.0 };
        let own = 10.0 * (power + 1e-12).log10() + spiky;
        for at in 0..part.ms {
            let (before, was, were) = (motion, heard, beside);
            let mut db = 0.0;
            for _ in 0..PARTS {
                let now = match ear.mean > 0.0 {
                    true => {
                        heard += (power - heard) * mean;
                        10.0 * (heard + 1e-12).log10()
                    }
                    false => {
                        heard = own.max(heard - fall);
                        heard
                    }
                };
                beside[0] += (power - beside[0]) * tells;
                beside[1] += (whole - beside[1]) * tells;
                let ess = match law[ESS] > -59.0 {
                    true => ess(
                        law,
                        10.0 * ((beside[0] + 1e-12) / (beside[1] + 1e-12)).log10(),
                    ),
                    false => 1.0,
                };
                db += motion.step(law, &pace, ear.after, (now, ess)) / PARTS as f32;
            }
            pressed.push(db);
            // Once it has settled, it stays so until the part's end.
            let settled = |a: f32, b: f32| (a - b).abs() < 1e-3;
            if settled(before.early, motion.early)
                && settled(before.late, motion.late)
                && settled(before.pressed, motion.pressed)
                && settled(before.gate, motion.gate)
                && (was - heard).abs() <= 1e-4 * heard.abs()
                && (0..2).all(|i| (were[i] - beside[i]).abs() <= 1e-3 * beside[i])
            {
                pressed.extend(std::iter::repeat_n(db, part.ms - 1 - at));
                break;
            }
        }
    }
    // As it comes, ahead of the sound; and on the part of the sound that it moves.
    let (whole, some) = (law[AHEAD] as usize, law[AHEAD].fract());
    let last = pressed.len() - 1;
    let mut out = Vec::with_capacity(pressed.len());
    let makeup = louder(law) * (wet(law) + dry(law));
    for (part, powers) in SENT.iter() {
        let split = law[SPLIT] >= 0.5;
        // The power that is left alone, crossed, and moved.
        let (mut rest, mut cross, mut moved) = (0.0, 0.0, 0.0);
        for &(octave, power) in powers {
            let over = match split {
                true => 1.0 / (1.0 + (-4.0 * (octave - law[LOW] - law[CROSS])).exp2()),
                false => 1.0,
            };
            let under = (1.0 - over) * makeup;
            rest += power * under * under;
            cross += 2.0 * power * under * over;
            moved += power * over * over;
        }
        let all: f32 = powers.iter().map(|p| p.1).sum();
        let mut same = (f32::NAN, 0.0);
        for _ in 0..part.ms {
            let at = out.len() + whole;
            let (a, b) = (pressed[at.min(last)], pressed[(at + 1).min(last)]);
            let db = a + (b - a) * some;
            if db != same.0 {
                let gain = mixed(law, db);
                let power = (rest + gain * (cross + gain * moved)) / all;
                same = (db, 10.0 * (power + 1e-6).log10());
            }
            out.push(same.1);
        }
    }
    out
}

/// How much each millisecond counts.
fn weights() -> Vec<f32> {
    (parts().into_iter())
        .flat_map(|part| {
            let level = (part.tone.map(|t| t.1).into_iter().chain(part.hiss)).fold(-90.0, f32::max);
            let loud = ((level + 72.0) / 40.0).clamp(0.4, 1.0);
            std::iter::repeat_n(loud, part.ms)
        })
        .collect()
}

/// A miss is no worse than this many dB on the whole: one wild spot does not bend the rest.
const WILD: f32 = 6.0;

/// The law that does what `heard` shows, from `start`, no farther from `near` than it has to; and its miss, dB.
fn fit(
    heard: &[f32],
    weights: &[f32],
    ear: Ear,
    (start, near): (&Law, &Law),
    free: &[usize],
) -> (Law, f32) {
    // What nothing tells of stays where it was; how loud it hears and comes out, all tells of.
    const PULL: f32 = 0.05;
    let pull = |i: usize| {
        if [MAKEUP, HEARS, WET, DRY].contains(&i) {
            0.0
        } else {
            PULL * PULL
        }
    };
    let count = heard.len() as f32;
    let judge = |law: &Law| -> (Vec<f32>, f32) {
        let off: Vec<f32> = (does(law, ear).iter().zip(heard).zip(weights))
            .map(|((ours, theirs), w)| {
                let off = ours - theirs;
                w * off / (1.0 + off.abs() / WILD).sqrt()
            })
            .collect();
        let far: f32 = (0..LAWS)
            .map(|i| pull(i) * ((law[i] - near[i]) / SPAN[i]).powi(2))
            .sum();
        let cost = off.iter().map(|x| x * x).sum::<f32>() / count + far;
        (off, cost)
    };
    let mut law = *start;
    let (mut off, mut cost) = judge(&law);
    let mut damp = 0.01f32;
    for _ in 0..25 {
        let slopes: Vec<Vec<f32>> = (free.iter())
            .map(|&i| {
                let mut moved = law;
                let by = 0.02 * SPAN[i];
                let by = if law[i] + by > MOST[i] { -by } else { by };
                moved[i] += by;
                let (new, _) = judge(&moved);
                let by = by / SPAN[i];
                new.iter().zip(&off).map(|(a, b)| (a - b) / by).collect()
            })
            .collect();
        let n = free.len();
        let mut square = vec![vec![0.0f64; n]; n];
        let mut down = vec![0.0f64; n];
        for a in 0..n {
            for b in 0..=a {
                let sum: f32 = slopes[a].iter().zip(&slopes[b]).map(|(x, y)| x * y).sum();
                square[a][b] = f64::from(sum / count);
                square[b][a] = square[a][b];
            }
            let i = free[a];
            let sum: f32 = slopes[a].iter().zip(&off).map(|(x, y)| x * y).sum();
            down[a] = f64::from(-sum / count - pull(i) * (law[i] - near[i]) / SPAN[i]);
            square[a][a] += f64::from(PULL * PULL);
        }
        let mut better = false;
        for _ in 0..6 {
            let mut bent = square.clone();
            for (a, row) in bent.iter_mut().enumerate() {
                row[a] *= 1.0 + f64::from(damp);
            }
            let step = solve(bent, down.clone());
            let mut next = law;
            for (&i, by) in free.iter().zip(&step) {
                next[i] =
                    (law[i] + (*by as f32).clamp(-1.0, 1.0) * SPAN[i]).clamp(LEAST[i], MOST[i]);
            }
            let (new, less) = judge(&next);
            if less < cost {
                better = less < 0.998 * cost;
                (law, off, cost) = (next, new, less);
                damp = (damp * 0.3).max(1e-5);
                break;
            }
            damp *= 5.0;
        }
        if !better {
            break;
        }
    }
    (law, miss(&law, ear, heard, weights))
}

/// The numbers that are fitted when those in `free` move: where it splits comes with whether it does.
fn fitted(free: &[usize]) -> Vec<usize> {
    let of = |&i: &usize| if i == SPLIT { CROSS } else { i };
    free.iter().map(of).collect()
}

/// The laws of a knob's takes, moving only the numbers in `free`: outwards from `home`, each from the one beside it.
fn along(
    takes: &[Option<&Vec<f32>>],
    home: usize,
    map: &Map,
    weights: &[f32],
    free: &[usize],
) -> Vec<Option<(Law, f32)>> {
    let own = fitted(free);
    let mut laws = vec![None; takes.len()];
    if let (Some(law), Some(Some(take))) = (laws.get_mut(home), takes.get(home)) {
        *law = Some((map.base, miss(&map.base, map.ear, take, weights)));
    }
    let from = home.min(takes.len());
    let ways: [Vec<usize>; 2] = [(from + 1..takes.len()).collect(), (0..from).rev().collect()];
    for way in ways {
        let mut last = map.base;
        for at in way {
            let Some(take) = takes[at] else {
                continue;
            };
            let mut starts = vec![last, map.base];
            if free.contains(&ESS) {
                let mut near = last;
                near[ESS] = if last[ESS] > -59.0 { LEAST[ESS] } else { -12.0 };
                starts.push(near);
            }
            // One that is not heard at all has nowhere to go from there.
            if free.contains(&DRY) {
                for dry in [-30.0, -12.0, 0.0] {
                    let mut near = last;
                    near[DRY] = dry;
                    starts.push(near);
                }
            }
            // Nothing tells of a most that is never reached.
            for most in [RANGE, GATE_RANGE] {
                if free.contains(&most) {
                    let mut near = last;
                    near[most] = (0.3 * last[most]).min(8.0);
                    starts.push(near);
                }
            }
            if free.contains(&SPLIT) {
                let mut other = last;
                other[SPLIT] = 1.0 - other[SPLIT];
                starts.push(other);
                other[CROSS] = 0.7;
                starts.push(other);
            }
            let laws_here =
                (starts.iter()).map(|start| fit(take, weights, map.ear, (start, &last), &own));
            let best = laws_here.min_by(|a, b| a.1.total_cmp(&b.1));
            last = best.map_or(last, |b| b.0);
            laws[at] = best;
        }
    }
    laws
}

/// How far a law is from what was heard, dB.
fn miss(law: &Law, ear: Ear, heard: &[f32], weights: &[f32]) -> f32 {
    let off: f32 = (does(law, ear).iter().zip(heard).zip(weights))
        .map(|((a, b), w)| w * (a - b).abs())
        .sum();
    off / weights.iter().sum::<f32>()
}

/// `a` x = `b`, for a square with a full diagonal.
fn solve(mut a: Vec<Vec<f64>>, mut b: Vec<f64>) -> Vec<f64> {
    let n = b.len();
    for i in 0..n {
        let pivot = a[i].clone();
        for j in i + 1..n {
            let by = a[j][i] / pivot[i].max(1e-12);
            for (x, p) in a[j].iter_mut().zip(&pivot).skip(i) {
                *x -= by * p;
            }
            b[j] -= by * b[i];
        }
    }
    for i in (0..n).rev() {
        let rest: f64 = (i + 1..n).map(|j| a[i][j] * b[j]).sum();
        b[i] = (b[i] - rest) / a[i][i].max(1e-12);
    }
    b
}

/// `work` on each of `of`, on as many cores as there are.
fn each<T: Sync, R: Send>(of: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    if cores == 1 {
        return of.iter().map(work).collect();
    }
    let (next, done) = (
        std::sync::atomic::AtomicUsize::new(0),
        std::sync::Mutex::new(Vec::new()),
    );
    std::thread::scope(|scope| {
        for _ in 0..cores.min(of.len()) {
            scope.spawn(|| {
                loop {
                    let at = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some(one) = of.get(at) else { break };
                    let new = work(one);
                    if let Ok(mut done) = done.lock() {
                        done.push((at, new));
                    }
                }
            });
        }
    });
    let mut done = done.into_inner().unwrap_or_default();
    done.sort_by_key(|d| d.0);
    done.into_iter().map(|d| d.1).collect()
}

/// Laws to start from when nothing is known.
fn starts() -> Vec<Law> {
    let mut all = Vec::new();
    for threshold in [-45.0, -25.0, -10.0] {
        for (low, split) in [(-7.0, 0.0), (2.0, 0.0), (2.0, 1.0)] {
            let mut law = NOTHING;
            (law[THRESHOLD], law[SLOPE], law[LOW], law[SPLIT]) = (threshold, 0.6, low, split);
            all.push(law);
        }
    }
    for threshold in [-50.0, -30.0] {
        let mut law = NOTHING;
        (law[THRESHOLD], law[SLOPE], law[LOW], law[ESS]) = (threshold, 0.3, 2.5, -12.0);
        all.push(law);
    }
    let mut gate = NOTHING;
    (gate[GATE], gate[GATE_SLOPE], gate[GATE_RANGE]) = (-35.0, 2.0, 40.0);
    all.extend([gate, NOTHING]);
    all
}

/// The ends of the stairs' steps, once each has settled: the tones' and the esses'.
fn ends(gains: &[f32]) -> [Vec<f32>; 2] {
    let of = |from: usize, n: usize| -> Vec<f32> {
        (from..from + n)
            .map(|i| mean(&gains[i * TREAD + TREAD / 2..(i + 1) * TREAD]))
            .collect()
    };
    [of(0, STAIR), of(STAIR + REST / TREAD, HISSES)]
}

/// How far apart what it does to a soft and to a loud sound is, dB, where it is the most.
fn swing(gains: &[f32]) -> f32 {
    let range = |x: &[f32]| {
        x.iter().copied().fold(f32::MIN, f32::max) - x.iter().copied().fold(f32::MAX, f32::min)
    };
    let stairs = ends(gains).iter().map(|x| range(x)).fold(0.0, f32::max);
    // The other tones, which are the last.
    let last: Vec<f32> = (gains.len() / TREAD - 24..gains.len() / TREAD)
        .map(|i| i * TREAD + gains.len() % TREAD)
        .map(|from| mean(&gains[from + TREAD / 2..from + TREAD]))
        .collect();
    last.chunks(4).map(range).fold(stairs, f32::max)
}

/// Under this many dB of [`swing`], it does the same to all levels.
const SWINGS: f32 = 1.0;
/// What it adds, beside the tone, dB, from which it is a distortion.
const DIRTY: f32 = -20.0;

type Moved = Vec<(usize, f32)>;

/// A take, had it come out in time.
fn early(mut take: Audio, late: usize) -> Audio {
    for side in &mut take {
        let most = side.len();
        side.drain(..late.min(most));
        side.resize(most, 0.0);
    }
    take
}

/// How late this take comes out, by an ess of what was sent, whose noise is like nothing else: a plugin may be late only
/// with some of its settings. `late` where it cannot be told.
fn lateness(take: &[f32], sent: &[f32], ess: usize, late: usize) -> usize {
    let sent = &sent[ess..ess + 40 * MS];
    let own: f32 = sent.iter().map(|x| x * x).sum();
    let alike = |late: usize| -> f32 {
        let heard = take
            .get(ess + late..ess + late + sent.len())
            .unwrap_or_default();
        let both: f32 = heard.iter().zip(sent).map(|(x, y)| x * y).sum();
        let all: f32 = heard.iter().map(|x| x * x).sum();
        both.abs() / (all * own + 1e-12).sqrt()
    };
    let best = (0..LATE / 4)
        .map(|late| (late, alike(late)))
        .max_by(|a, b| a.1.total_cmp(&b.1));
    match best {
        Some((at, alike)) if alike > 0.5 => at,
        _ => late,
    }
}

/// Where the last step of the stair of esses is, and the first ess of [`sung`].
const LOUD_ESS: usize = (STAIR * TREAD + REST + (HISSES - 1) * TREAD + 20) * MS;
const SUNG_ESS: usize = 290 * MS;

/// What a take of the stairs tells.
struct Heard {
    /// Of the louder side ([`gains`]).
    gains: Vec<f32>,
    dirt: f32,
    /// How much louder the right is, dB.
    side: f32,
}

struct Bench<'a, 'b> {
    play: &'a mut Play<'b>,
    late: usize,
    weights: Vec<f32>,
    sent: Vec<f32>,
}

impl Bench<'_, '_> {
    /// What it does with these knobs moved, and what it adds; `None` where they end it.
    fn hear(&mut self, moved: &Moved) -> Result<Option<Heard>, String> {
        match (self.play)(moved, Feed::Stairs) {
            Ok(take) => {
                let energy = |x: &[f32]| x.iter().map(|x| x * x).sum::<f32>();
                let [left, right] = [0, 1].map(|i| energy(&take[i]) + 1e-9);
                let louder = &take[usize::from(right > left)];
                let late = lateness(louder, &self.sent, LOUD_ESS, self.late);
                let (gains, dirt) = gains(louder, late);
                let side = 10.0 * (right / left).log10();
                let side = if side.abs() < 0.05 {
                    0.0
                } else {
                    side.clamp(-60.0, 60.0)
                };
                Ok(Some(Heard { gains, dirt, side }))
            }
            Err(Fail::Skip) => Ok(None),
            Err(Fail::Stop) => Err(String::new()),
        }
    }
}

/// `moved` with `knob` at `value` instead.
fn with(moved: &Moved, knob: usize, value: f32) -> Moved {
    let mut new: Moved = moved.iter().copied().filter(|m| m.0 != knob).collect();
    new.push((knob, value));
    new
}

/// Where a knob is tried: each step of a list, or along its turn.
fn places(knob: &Listed) -> Vec<f32> {
    let n = match knob.steps {
        n @ 1..=12 => n,
        _ => 10,
    };
    (0..=n).map(|i| i as f32 / n as f32).collect()
}

/// Whether the plugin does something else to loud sounds than to soft ones, with its knobs moved so.
fn swings(moved: &[(usize, f32)], play: &mut Play) -> bool {
    play(moved, Feed::Stairs).is_ok_and(|take| {
        let (gains, dirt) = gains(&take[0], 0);
        let energy = |x: &[f32]| x.iter().map(|x| x * x).sum::<f32>();
        // What goes on once the sound is over is a reverb's or a delay's.
        let tail = energy(&take[0][take[0].len() - LATE / 2..]);
        swing(&gains) > 2.0 * SWINGS && dirt < DIRTY && tail < 1e-5 * energy(&take[0])
    })
}

/// Whether it does as it stands: then it is no equalizer.
pub fn levels(play: &mut Play) -> bool {
    swings(&[], play)
}

/// Whether it does with one of its knobs at an end. The knobs of a numbered band do not count: that is an equalizer's.
/// To be asked only of one that is nothing else: an end can break what comes after (a filter that blows up).
pub fn may_level(listed: &[Listed], play: &mut Play) -> bool {
    (listed.iter().enumerate())
        .filter(|(_, k)| !k.skip && !k.name.contains(|c: char| c.is_ascii_digit()))
        .any(|(i, _)| [0.0, 1.0].into_iter().any(|end| swings(&[(i, end)], play)))
}

/// Under this likeness a map is not worth having.
pub const LEAST_ALIKE: f32 = 0.3;

/// Maps the compressor, gate or de-esser that `play` plays. The error is for the user.
pub fn make(
    plugin: &str,
    listed: &[Listed],
    play: &mut Play,
    progress: &mut dyn FnMut(&str, f32),
    report: &mut Report,
) -> Result<Map, String> {
    let gone = |_: Fail| String::new();
    progress("escuchando qué le hace a lo fuerte y a lo suave", 0.0);
    let click = play(&[], Feed::Click(0.5)).map_err(gone)?;
    let peak = |s: &[f32]| (0..s.len()).max_by(|&a, &b| s[a].abs().total_cmp(&s[b].abs()));
    let late = peak(&click[0]).filter(|&at| at < LATE).unwrap_or(0);
    let mut bench = Bench {
        play,
        late,
        weights: weights(),
        sent: stairs(),
    };
    let usable: Vec<usize> = (0..listed.len()).filter(|&i| !listed[i].skip).collect();

    // Where it does the most, and still lets the sound by, the most knobs have something to do.
    let worth = |heard: &Heard| -> f32 {
        let through = mean(&heard.gains) > -30.0;
        match through && heard.dirt < DIRTY {
            // Both what it does under its threshold and over it are to be seen.
            true => {
                let seen = |ends: &Vec<f32>| -> f32 {
                    let n = ends.len();
                    let flat = |some: &[f32]| (some[0] - some[some.len() - 1]).abs() < 0.5;
                    let rest = match (flat(&ends[n * 3 / 4..]), flat(&ends[..n / 4])) {
                        (true, false) => Some(ends[n - 1]),
                        (_, true) => Some(ends[0]),
                        _ => None,
                    };
                    let some = rest.map_or(0, |rest| {
                        let moved = ends.iter().filter(|x| (*x - rest).abs() > 0.5).count();
                        moved.min(n - moved)
                    });
                    (some as f32 / n as f32 / 0.26).min(1.0)
                };
                let seen = ends(&heard.gains).iter().map(seen).fold(0.0, f32::max);
                swing(&heard.gains).min(18.0) * (0.4 + 0.6 * seen)
            }
            false => 0.0,
        }
    };
    let mut awake: Moved = Vec::new();
    let mut best = (bench.hear(&awake)?).map_or(0.0, |h| worth(&h));
    for round in 0..3 {
        if best >= 17.0 {
            break;
        }
        progress("buscando dónde trabaja más", 0.02 + 0.06 * round as f32);
        let mut next = (best, awake.clone());
        for &i in &usable {
            for value in [0.0, 0.3, 0.7, 1.0] {
                let state = with(&awake, i, value);
                let now = (bench.hear(&state)?).map_or(0.0, |h| worth(&h));
                if now > next.0 + 1.0 {
                    next = (now, state);
                }
            }
        }
        if next.0 < best + 2.0 {
            break;
        }
        (best, awake) = next;
    }
    // As few of them moved as it takes.
    for (i, _) in awake.clone() {
        let state: Moved = awake.iter().copied().filter(|m| m.0 != i).collect();
        let now = (bench.hear(&state)?).map_or(0.0, |h| worth(&h));
        if now > best - 1.0 {
            awake = state;
            best = best.max(now);
        }
    }
    if best < 2.0 * SWINGS {
        return Err("Suena distinto según lo fuerte que entra, pero no como un compresor".into());
    }
    let Heard {
        gains: heard,
        dirt,
        side: home_side,
    } = bench.hear(&awake)?.ok_or_else(String::new)?;
    (report.notes).push(format!(
        "awake at {awake:?}, swing {best:.1} dB, adds {dirt:.0} dB"
    ));

    (report.notes).push(format!("late {late}, stairs {:.1?}", ends(&heard)));
    progress("aprendiendo su ley", 0.2);
    let voice = sung();
    let all: Vec<usize> = (0..LAWS)
        .filter(|&i| {
            ![
                SPLIT, HEARS, CROSS, LEFT, RIGHT, TRIP, OFF, WET, DRY, LONGER,
            ]
            .contains(&i)
                && (i != AHEAD || late >= MS)
        })
        .collect();
    let theirs = early((bench.play)(&awake, Feed::Sung).map_err(gone)?, late);
    let mut map = Map {
        plugin: plugin.to_owned(),
        base: NOTHING,
        ear: Ear::default(),
        links: Vec::new(),
        stands: listed.iter().map(|k| k.value).collect(),
        missing: Vec::new(),
        likeness: 0.0,
    };
    let mut found = (0.0, map.clone(), 0.0);
    let without = |some: &[usize]| -> Vec<usize> {
        all.iter().copied().filter(|i| !some.contains(i)).collect()
    };
    let gate = [GATE, GATE_SLOPE, GATE_RANGE, OPEN, CLOSE];
    let press = [
        THRESHOLD,
        SLOPE,
        KNEE,
        RANGE,
        ATTACK,
        RELEASE,
        RELEASE_LATE,
        EARLY,
    ];
    let ear = [LOW, HIGH];
    // The simplest first: one that says more has to be told by what is heard.
    let kinds = [
        without(&[&gate[..], &ear, &[MIX, RANGE, ESS]].concat()),
        without(&[&press[..], &ear, &[MIX, ESS]].concat()),
        without(&[&gate[..], &ear, &[ESS]].concat()),
        without(&[&gate[..], &[MIX, ESS]].concat()),
        without(&[&gate[..], &[MIX]].concat()),
        without(&[&ear[..], &[MIX, ESS]].concat()),
        all.clone(),
    ];
    // What kind it is, the first ear tells as well as any.
    let mut kind: Option<(usize, Law)> = None;
    let mut ears: Vec<(f32, Law, Ear)> = Vec::new();
    // Steeper only as the best one before was.
    for round in 0..2 {
        for ((mean, quick), after) in EARS.into_iter().flat_map(|m| [(m, false), (m, true)]) {
            let so_far = found.1.ear;
            let ear = match round {
                0 => Ear {
                    mean,
                    after,
                    quick,
                    steep: false,
                },
                _ => Ear {
                    steep: true,
                    ..so_far
                },
            };
            let listens = || found.1.base[LOW] > -6.0 || found.1.base[HIGH] < 4.5;
            if round > 0 && !listens() {
                break;
            }
            let weights = &bench.weights;
            let mut best: Option<(Law, f32)> = None;
            let first = kind.is_none();
            for (n, free) in kinds.iter().enumerate() {
                if kind.is_some_and(|k| !first && k.0 != n) {
                    continue;
                }
                let mut from: Vec<Law> = (starts().into_iter())
                    .filter(|law| {
                        let own = |i: usize| law[i] == NOTHING[i] || free.contains(&i);
                        (law[SPLIT] == 0.0 || free.contains(&LOW))
                            && (0..LAWS).all(|i| i == SPLIT || own(i))
                    })
                    .collect();
                if let (false, Some((_, law))) = (first, kind) {
                    from = vec![law];
                }
                from.extend(best.map(|b| b.0));
                let laws = each(&from, |start| {
                    fit(&heard, weights, ear, (start, start), free)
                });
                let Some(new) = laws.into_iter().min_by(|a, b| a.1.total_cmp(&b.1)) else {
                    continue;
                };
                if best.is_none_or(|b| new.1 < 0.85 * b.1 && new.1 < b.1 - 0.03) {
                    best = Some(new);
                    if first {
                        kind = Some((n, new.0));
                    }
                }
                if best.is_some_and(|b| b.1 < 0.08) {
                    break;
                }
            }
            let Some((law, off)) = best else { continue };
            (map.base, map.ear) = (law, ear);
            let ours = through(&map, &map.stands, &voice);
            let alike = likeness([&ours[0], &ours[1]], [&theirs[0], &theirs[1]], RATE);
            (report.notes).push(format!(
                "ear {ear:?}: miss {off:.2} dB, voice {alike:.3}, {law:.1?}"
            ));
            // A dB on the tones is worth as much as a tenth of the voice.
            let worth = alike - 0.1 * off;
            ears.push((worth, map.base, ear));
            if found.2 == 0.0 || worth > found.0 {
                found = (worth, map.clone(), off.max(1e-6));
            }
            if round > 0 {
                break;
            }
        }
    }
    // One that starts all at once is found by trying where: between two of the test's levels nothing tells.
    let ways: Vec<Law> = (0..14)
        .flat_map(|n| [0.0, -8.0].map(|under| (3.0 * n as f32 - 6.0, under)))
        .map(|(over, under)| {
            let mut law = found.1.base;
            law[TRIP] = law[THRESHOLD] + over;
            law[THRESHOLD] += under;
            law[SLOPE] *= if under < 0.0 { 0.75 } else { 1.0 };
            law
        })
        .collect();
    let laws = each(&ways, |start| {
        fit(&heard, &bench.weights, found.1.ear, (start, start), &all)
    });
    if let Some((law, off)) = laws.into_iter().min_by(|a, b| a.1.total_cmp(&b.1)) {
        (report.notes).push(format!("all at once: miss {off:.2} dB, {law:.1?}"));
        if off < 0.85 * found.2 && off < found.2 - 0.03 {
            (found.1.base, found.2) = (law, off);
            ears = vec![(found.0, law, found.1.ear)];
        }
    }
    // A most that is out of sight is as good where it can just not be seen: a knob brings it down from there. What is
    // heard goes no deeper than 60 dB.
    let deepest = -heard.iter().copied().fold(0.0, f32::min);
    for (base, ear) in (ears.iter_mut().map(|e| (&mut e.1, e.2)))
        .chain(std::iter::once((&mut found.1.base, found.1.ear)))
    {
        for most in [RANGE, GATE_RANGE] {
            let whole = miss(base, ear, &heard, &bench.weights);
            for over in [5.0, 15.0, 30.0] {
                let mut less = *base;
                less[most] = base[most].min(deepest.max(20.0) + over);
                if deepest < 55.0 && miss(&less, ear, &heard, &bench.weights) < whole + 0.01 {
                    *base = less;
                    break;
                }
            }
        }
    }
    // What was fitted is the louder side.
    for base in ears.iter_mut().map(|e| &mut e.1).chain([&mut found.1.base]) {
        [base[LEFT], base[RIGHT]] = sides(home_side);
    }
    let (_, mut map, off) = found;
    let mut unsure: Moved = Vec::new();

    for (n, &i) in usable.iter().enumerate() {
        let knob = &listed[i];
        progress(
            "midiendo sus perillas",
            0.3 + 0.5 * n as f32 / usable.len() as f32,
        );
        let stood = awake.iter().find(|m| m.0 == i).map_or(knob.value, |m| m.1);
        let mut values = places(knob);
        if !values.iter().any(|v| (v - stood).abs() < 1e-3) {
            values.push(stood);
            values.sort_by(f32::total_cmp);
        }
        let mut takes = Vec::new();
        for &value in &values {
            takes.push(bench.hear(&with(&awake, i, value))?);
        }
        let moved: Vec<f32> = (takes.iter())
            .map(|take| {
                take.as_ref().map_or(0.0, |take| {
                    let off = take.gains.iter().zip(&heard).map(|(a, b)| (a - b).abs());
                    off.sum::<f32>() / heard.len() as f32
                })
            })
            .collect();
        let most = moved.iter().copied().fold(0.0, f32::max);
        let home = (values.iter().position(|v| (v - stood).abs() < 1e-3)).unwrap_or(0);
        let kept = takes;
        let takes: Vec<Option<&Vec<f32>>> = (kept.iter())
            .map(|take| take.as_ref().map(|t| &t.gains))
            .collect();
        let mut sides: Vec<f32> = (kept.iter())
            .map(|take| take.as_ref().map_or(home_side, |t| t.side))
            .collect();
        // The fewest numbers that tell what it does: it is what it does with other knobs elsewhere, too.
        let mut free: Vec<usize> = Vec::new();
        let mut laws = vec![Some((map.base, off)); takes.len()];
        if most >= 0.1 {
            let few: Vec<usize> = match takes.len() {
                n @ ..=4 => (0..n).filter(|&at| at != home).collect(),
                n => {
                    let mut far: Vec<usize> = vec![0, n / 4, n * 3 / 4, n - 1];
                    far.retain(|&at| at != home);
                    far
                }
            };
            let some: Vec<Option<&Vec<f32>>> = few.iter().map(|&at| takes[at]).collect();
            let off = |laws: &[Option<(Law, f32)>]| -> f32 {
                mean(&laws.iter().flatten().map(|l| l.1).collect::<Vec<_>>())
            };
            let still = |take: &Vec<f32>| miss(&map.base, map.ear, take, &bench.weights);
            let mut now = mean(&some.iter().flatten().map(|t| still(t)).collect::<Vec<_>>());
            // One that leaves it deaf (its ear on another input, with nothing there) tells so by itself.
            let mut deaf = map.base;
            deaf[HEARS] = LEAST[HEARS];
            let ends = |take: &&Vec<f32>| miss(&deaf, map.ear, take, &bench.weights) < 1.0;
            let deafens = knob.steps > 0 && few.len() == 1 && some.iter().flatten().all(ends);
            let untouched =
                |take: &&Vec<f32>| mean(&take.iter().map(|x| x.abs()).collect::<Vec<_>>()) < 0.1;
            let untouched =
                knob.steps > 0 && few.len() == 1 && some.iter().flatten().all(untouched);
            let ends = untouched && !deafens;
            while free.len() < 5 && !deafens && !ends {
                let rest: Vec<usize> = (0..LAWS)
                    .filter(|&i| !free.contains(&i) && ![CROSS, LEFT, RIGHT, OFF, WET].contains(&i))
                    .filter(|&i| (i != AHEAD || late >= MS) && (i != LONGER || map.ear.mean > 0.0))
                    // Only a switch splits the sound.
                    .filter(|&i| i != SPLIT || knob.steps > 0)
                    .collect();
                let weights = &bench.weights;
                let tries = each(&rest, |&i| {
                    let free = [&free[..], &[i]].concat();
                    // Many things look like a mix: it is the last to be thought of.
                    let odd = match i {
                        MIX => 2.5,
                        DRY => 1.5,
                        _ => 1.0,
                    };
                    let laws = along(&some, usize::MAX, &map, weights, &free);
                    (odd * off(&laws) + 0.01 * (odd - 1.0), i)
                });
                let best = tries.into_iter().min_by(|a, b| a.0.total_cmp(&b.0));
                let Some((new, i)) = best else {
                    break;
                };
                if new > 0.9 * now || new > now - 0.03 {
                    break;
                }
                now = new;
                free.push(i);
            }
            laws = along(&takes, home, &map, &bench.weights, &free);
            if deafens {
                free.push(HEARS);
                laws[few[0]] =
                    takes[few[0]].map(|t| (deaf, miss(&deaf, map.ear, t, &bench.weights)));
                if untouched {
                    unsure.push((i, values[few[0]]));
                }
            }
            if ends {
                let mut law = map.base;
                law[OFF] = 1.0;
                free.push(OFF);
                laws[few[0]] = Some((law, 0.0));
            }
        }
        // Between two places where it does very different things, it is listened to again.
        for _ in 0..if knob.steps == 0 || knob.steps > 12 {
            8
        } else {
            0
        } {
            let gap = |at: usize| -> f32 {
                let (Some(a), Some(b)) = (laws[at], laws[at + 1]) else {
                    return 0.0;
                };
                let far = |i: &usize| ((a.0[*i] - b.0[*i]) / SPAN[*i]).abs();
                match values[at + 1] - values[at] > 0.015 {
                    true => free.iter().map(far).fold(0.0, f32::max),
                    false => 0.0,
                }
            };
            let widest = (0..laws.len() - 1).max_by(|&a, &b| gap(a).total_cmp(&gap(b)));
            let Some(at) = widest.filter(|&at| gap(at) > 0.4) else {
                break;
            };
            let value = (values[at] + values[at + 1]) / 2.0;
            let Some(Heard {
                gains: take, side, ..
            }) = bench.hear(&with(&awake, i, value))?
            else {
                break;
            };
            let own = fitted(&free);
            let near = [laws[at], laws[at + 1]].map(|l| l.map_or(map.base, |l| l.0));
            let new = (near.iter())
                .map(|start| fit(&take, &bench.weights, map.ear, (start, start), &own))
                .min_by(|a, b| a.1.total_cmp(&b.1));
            values.insert(at + 1, value);
            sides.insert(at + 1, side);
            laws.insert(at + 1, new);
        }
        if sides.iter().any(|side| (side - home_side).abs() > 0.3) {
            for (law, side) in laws.iter_mut().zip(&sides) {
                if let Some((law, _)) = law {
                    [law[LEFT], law[RIGHT]] = self::sides(*side);
                }
            }
            free.extend([LEFT, RIGHT]);
        }
        let texts = knob.texts.clone();
        (report.left).push(format!(
            "{}: moves {most:.1} dB; by {free:?}; misses {:?}",
            knob.name,
            (laws.iter())
                .map(|l| l.map_or(-1.0, |l| (l.1 * 10.0).round() / 10.0))
                .collect::<Vec<_>>()
        ));
        // One that does what no law does (lets hear only what it takes away) is not copied.
        let worst = laws.iter().flatten().map(|l| l.1).fold(0.0, f32::max);
        let least = if knob.steps > 0 {
            2.5
        } else {
            1.5 + 0.15 * most
        };
        if free.is_empty() || worst > least {
            map.missing.push(knob.name.clone());
            continue;
        }
        let base = map.base;
        let points = (values.iter().zip(&laws))
            .filter_map(|(value, law)| Some((*value, between(&base, &(*law)?.0))))
            .collect();
        map.links.push(Link {
            knob: i,
            name: knob.name.clone(),
            texts,
            stepped: (1..=12).contains(&knob.steps),
            points,
        });
    }

    // One that leaves it deaf and one that switches it off are told apart by a knob that is still heard with the first.
    for (knob, value) in unsure {
        let moves = |link: &Link| -> Option<(f32, f32)> {
            let far = |p: &(f32, Law)| {
                let sides = [LEFT, RIGHT].map(|i| 20.0 * p.1[i].abs());
                (p.1[MAKEUP].abs().min(12.0).max(sides[0]).max(sides[1]), p.0)
            };
            (link.points.iter().map(far)).max_by(|a, b| a.0.total_cmp(&b.0))
        };
        let other = (map.links.iter().filter(|l| l.knob != knob))
            .filter_map(|l| Some((l.knob, moves(l)?)))
            .max_by(|a, b| a.1.0.total_cmp(&b.1.0));
        let Some((other, (_, to))) = other.filter(|o| o.1.0 > 3.0) else {
            continue;
        };
        let state = with(&with(&awake, knob, value), other, to);
        let Some(take) = bench.hear(&state)? else {
            continue;
        };
        let off = mean(&take.gains.iter().map(|x| x.abs()).collect::<Vec<_>>());
        if off < 0.3 && take.side.abs() < 0.3 {
            let base = map.base[HEARS];
            let link = map.links.iter_mut().filter(|l| l.knob == knob);
            for point in link.flat_map(|l| &mut l.points) {
                if point.1[HEARS] + base < LEAST[HEARS] + 1.0 {
                    (point.1[HEARS], point.1[OFF]) = (0.0, 1.0);
                }
            }
            (report.left).push(format!("{}: switches it off", listed[knob].name));
        }
    }

    // A gain is of all that comes out, or only of what is pressed: with the untouched sound beside it, it shows.
    let louder = |link: &Link, i: usize| {
        let of = |p: &(f32, Law)| (p.0, p.1[i]);
        (link.points.iter().map(of)).max_by(|a, b| a.1.total_cmp(&b.1))
    };
    let beside = (map.links.iter())
        .filter_map(|l| Some((l.knob, louder(l, DRY)?)))
        .max_by(|a, b| a.1.1.total_cmp(&b.1.1))
        .filter(|(_, (_, by))| map.base[DRY] + by > -20.0);
    if let Some((knob, (to, _))) = beside {
        for at in 0..map.links.len() {
            let link = &map.links[at];
            // Turned down, so that what is left is the untouched sound, or nothing.
            let down =
                (link.points.iter().map(|p| (p.0, p.1[MAKEUP]))).min_by(|a, b| a.1.total_cmp(&b.1));
            let Some((value, _)) = down.filter(|d| link.knob != knob && d.1 < -3.0) else {
                continue;
            };
            let state = with(&with(&awake, knob, to), link.knob, value);
            let Some(take) = bench.hear(&state)? else {
                continue;
            };
            let mut values = map.stands.clone();
            state.iter().for_each(|&(i, v)| values[i] = v);
            let mut other = map.clone();
            for (_, law) in &mut other.links[at].points {
                law[WET] = std::mem::take(&mut law[MAKEUP]);
            }
            let off = |map: &Map| miss(&map.law(&values), map.ear, &take.gains, &bench.weights);
            let (all, wet) = (off(&map), off(&other));
            if wet < all {
                let name = &map.links[at].name;
                (report.left).push(format!(
                    "{name}: only of what is pressed ({wet:.1}, {all:.1})"
                ));
                map = other;
            }
        }
    }

    if map.links.is_empty() {
        return Err("Ninguna de sus perillas cambia cómo comprime".into());
    }

    let loud = |x: &[f32]| x.iter().map(|x| x * x).sum::<f32>().sqrt();
    // Settings it was not measured at.
    let mut seed = 7u32;
    let mut dice = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as f32 / (1 << 24) as f32
    };
    let (mut off, mut still) = (0.0, 0.0);
    // The first are to tell the knobs that do not add up with the others, which are left out; the rest judge.
    const TOLD: usize = 24;
    let mut heard: Vec<(Moved, Audio)> = Vec::new();
    for case in 0..TOLD + 24 {
        progress("comprobando la copia", 0.8 + 0.004 * case as f32);
        if case == TOLD {
            let misses = |map: &Map, heard: &[(Moved, Audio)]| -> Vec<f32> {
                each(heard, |(moved, theirs)| {
                    let mut values = map.stands.clone();
                    moved.iter().for_each(|&(i, v)| values[i] = v);
                    let ours = through(map, &values, &voice);
                    1.0 - likeness([&ours[0], &ours[1]], [&theirs[0], &theirs[1]], RATE)
                })
            };
            let mut off = misses(&map, &heard);
            loop {
                let told = heard.iter().map(|h| &h.0).zip(&off);
                let told: Vec<(&Moved, f32)> = told.map(|(m, off)| (m, *off)).collect();
                let Some(at) = spoils(&map, &told) else {
                    break;
                };
                let link = map.links.remove(at);
                let kept = |m: &Moved| m.iter().all(|m| m.0 != link.knob);
                (heard, off) = (heard.into_iter().zip(off))
                    .filter(|(h, _)| kept(&h.0))
                    .unzip();
                (report.left).push(format!("{}: does not add up with the others", link.name));
                map.missing.push(link.name);
            }
            // One setting does not tell the ears apart; these do.
            let best = ears.iter().map(|e| e.0).fold(0.0, f32::max);
            ears.retain(|e| e.0 > best - 0.05);
            let tries = (ears.iter()).map(|&(_, base, ear)| {
                let own = Map {
                    base,
                    ear,
                    ..map.clone()
                };
                (mean(&misses(&own, &heard)), own)
            });
            if let Some((_, own)) = tries.min_by(|a, b| a.0.total_cmp(&b.0)) {
                (report.notes).push(format!("of {} ears, {:?}", ears.len(), own.ear));
                map = own;
            }
            heard.clear();
        }
        // From how it stands, and from where it does the most.
        let mapped = |m: &&(usize, f32)| map.links.iter().any(|l| l.knob == m.0);
        let mut moved: Moved = match case % 2 {
            1 => awake.iter().filter(mapped).copied().collect(),
            _ => Vec::new(),
        };
        // All are thrown for, so that the settings are the same whatever was mapped.
        for &knob in &usable {
            let (turned, to) = (dice() < 0.5, dice());
            let link = map.links.iter().find(|l| l.knob == knob);
            let Some(link) = link.filter(|_| case > 0 && turned) else {
                continue;
            };
            let steps = listed[knob].steps;
            let to = match link.stepped {
                true => (to * steps as f32).round() / steps as f32,
                false => to,
            };
            moved = with(&moved, knob, to);
        }
        let theirs = match (bench.play)(&moved, Feed::Sung) {
            Ok(theirs) => {
                let louder = usize::from(loud(&theirs[1]) > loud(&theirs[0]));
                let late = lateness(&theirs[louder], &voice, SUNG_ESS, late);
                early(theirs, late)
            }
            Err(Fail::Skip) => continue,
            Err(Fail::Stop) => return Err(String::new()),
        };
        let by = [0, 1].map(|i| loud(&theirs[i]) / loud(&voice));
        if by[0].max(by[1]) < 0.02 {
            continue;
        }
        let mut values = map.stands.clone();
        moved.iter().for_each(|&(i, v)| values[i] = v);
        if case < TOLD {
            let own = moved
                .iter()
                .copied()
                .filter(|m| map.stands[m.0] != m.1)
                .collect();
            heard.push((own, theirs));
            continue;
        }
        let ours = through(&map, &values, &voice);
        let alike = likeness([&ours[0], &ours[1]], [&theirs[0], &theirs[1]], RATE);
        // As loud as the plugin: to turn it up is no compressing.
        let dry = by.map(|by| voice.iter().map(|x| x * by).collect::<Vec<f32>>());
        let untouched = likeness([&dry[0], &dry[1]], [&theirs[0], &theirs[1]], RATE);
        off += 1.0 - alike;
        still += 1.0 - untouched;
        report.map.push(alike);
        report.untouched.push(untouched);
        let names: Vec<String> = (moved.iter())
            .map(|(i, v)| format!("{} {v:.2}", listed[*i].name))
            .collect();
        let own = [0, 1].map(|i| loud(&ours[i]) / loud(&voice));
        report.notes.push(format!(
            "case: {alike:.3} loud {by:.3?} {own:.3?} dry {untouched:.3} {}",
            names.join(", ")
        ));
    }
    map.likeness = (1.0 - off / still.max(1e-6)).clamp(0.0, 1.0);
    Ok(map)
}

/// The knob that makes the cases it is in far worse, each case being the sum of what its knobs do to it, if there is one.
fn spoils(map: &Map, told: &[(&Moved, f32)]) -> Option<usize> {
    let knobs: Vec<usize> = map.links.iter().map(|l| l.knob).collect();
    let told: Vec<(Moved, f32)> = told.iter().map(|t| (t.0.clone(), t.1)).collect();
    spoiled(&knobs, &told)
}

/// [`spoils`] among `knobs`: which of them.
pub(crate) fn spoiled(knobs: &[usize], told: &[(Moved, f32)]) -> Option<usize> {
    let rows: Vec<Vec<f64>> = (told.iter())
        .map(|(moved, _)| {
            let has = |knob: usize| f64::from(u8::from(moved.iter().any(|m| m.0 == knob)));
            (knobs.iter().map(|&knob| has(knob))).chain([1.0]).collect()
        })
        .collect();
    let n = knobs.len() + 1;
    let square = (0..n)
        .map(|a| {
            (0..n)
                .map(|b| {
                    let sum: f64 = rows.iter().map(|r| r[a] * r[b]).sum();
                    sum + if a == b { 0.5 } else { 0.0 }
                })
                .collect()
        })
        .collect();
    let down = (0..n)
        .map(|a| {
            (rows.iter().zip(told))
                .map(|(r, t)| r[a] * f64::from(t.1))
                .sum()
        })
        .collect();
    let costs = solve(square, down);
    let worst = (0..n - 1).max_by(|&a, &b| costs[a].total_cmp(&costs[b]))?;
    let its = rows.iter().zip(told).filter(|(r, _)| r[worst] > 0.0);
    let its: Vec<f32> = its.map(|(_, t)| t.1).collect();
    (costs[worst] > 0.12 && mean(&its) > 0.15).then_some(worst)
}

/// `voice` through the copy.
fn through(map: &Map, values: &[f32], voice: &[f32]) -> Audio {
    let mut copy = Leveled::new(map.clone(), values, RATE as f32);
    let mut out: Audio = [voice.to_vec(), voice.to_vec()];
    let [left, right] = &mut out;
    copy.process(
        left,
        right,
        ProcessContext {
            sample_rate: RATE as f32,
            tempo_bpm: 120.0,
            start_beat: 0.0,
            playing: false,
        },
    );
    // In time.
    early(out, copy.late.len() - 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::de_esser::{self, DeEsserState};

    /// Maps are kept with songs and plugins: those made with fewer numbers sound as they did.
    #[test]
    fn a_map_made_before_the_last_numbers_is_read() {
        let mut base = NOTHING;
        (base[THRESHOLD], base[SLOPE]) = (-20.0, 0.5);
        let mut turned = [0.0; LAWS];
        turned[THRESHOLD] = -10.0;
        let map = Map {
            plugin: "C".into(),
            base,
            ear: Ear::default(),
            links: vec![Link {
                knob: 0,
                name: "Threshold".into(),
                texts: Vec::new(),
                stepped: false,
                points: vec![(0.0, [0.0; LAWS]), (1.0, turned)],
            }],
            stands: vec![0.0],
            missing: Vec::new(),
            likeness: 0.9,
        };
        let now = map.write().unwrap();
        let mut old: serde_json::Value = serde_json::from_slice(&now[MAGIC.len()..]).unwrap();
        old["base"].as_array_mut().unwrap().truncate(26);
        for point in old["links"][0]["points"].as_array_mut().unwrap() {
            point[1].as_array_mut().unwrap().truncate(26);
        }
        let old = [MAGIC, &serde_json::to_vec(&old).unwrap()].concat();
        assert_eq!(Map::read(&old), Some(map.clone()));
        assert_eq!(Map::read(&now), Some(map));
    }

    fn knob(name: &str, value: f32, steps: u32) -> Listed {
        Listed {
            name: name.to_owned(),
            value,
            steps,
            texts: Vec::new(),
            skip: false,
        }
    }

    fn test_sound(feed: Feed) -> Vec<f32> {
        match feed {
            Feed::Stairs => stairs(),
            Feed::Sung => sung(),
            Feed::Click(level) | Feed::Left(level) => {
                let mut one = vec![0.0; 16_384];
                one[0] = level;
                one
            }
            Feed::Voice => crate::autotune_map::melody(),
            Feed::Long(_) | Feed::Hum => unreachable!("an echo's"),
        }
    }

    /// A de-esser that comes out late is told from outside, with its frequency and its split, and its copy keeps a map.
    #[test]
    fn a_de_esser_is_copied() {
        const LATE_BY: usize = 300;
        let listed = [
            knob("Frequency", 0.6, 0),
            knob("Threshold", 0.45, 0),
            knob("Range", 0.5, 0),
            knob("Mode", 0.0, 1),
            knob("Output", 0.5, 0),
            knob("Bypass", 0.0, 1),
            knob("Listen", 0.0, 1),
        ];
        let mut play = |moved: &[(usize, f32)], feed: Feed| -> Result<Audio, Fail> {
            let mut params = [1.0, 0.6, 0.45, 0.5, 0.0, 0.5, 0.0, 0.0];
            moved.iter().for_each(|&(i, v)| params[1 + i] = v);
            let [.., output, bypass, listen] = params;
            let mut plugin = DeEsserState::new(
                &[1.0, params[1], params[2], params[3], params[4], 0.0],
                RATE as f32,
            );
            let gain = 10f32.powf((output - 0.5) * 2.0);
            let mut left = vec![0.0; LATE_BY];
            left.extend(test_sound(feed).iter().map(|&x| {
                let out = plugin.process_frame(x, x).0;
                match (bypass >= 0.5, listen >= 0.5) {
                    (true, _) => x,
                    (_, true) => gain * (x - out),
                    _ => gain * out,
                }
            }));
            left.truncate(left.len() - LATE_BY);
            Ok([left.clone(), left])
        };
        assert!(levels(&mut play));
        let mut report = Report::default();
        let map = make("De-esser", &listed, &mut play, &mut |_, _| {}, &mut report);
        println!("{:#?}\n{:#?}", report.notes, report.left);
        let map = map.unwrap();
        println!("{}", map.likeness);
        assert!(map.likeness > 0.7, "{}", map.likeness);
        let law = map.law(&map.stands);
        // The switch is told from the rest, and what lets hear only the esses is left out.
        let mut off = map.stands.clone();
        (off[4], off[5]) = (0.9, 1.0);
        assert!(map.law(&off)[OFF] >= 0.5 && law[OFF] < 0.5);
        assert!(map.missing.contains(&"Listen".to_owned()));
        assert!(law[SPLIT] >= 0.5);
        let hz = 1000.0 * law[LOW].exp2();
        assert!((hz / de_esser::hz(0.6)).log2().abs() < 0.3, "{hz} Hz");
        assert_eq!(Map::read(&map.write().unwrap()), Some(map));
    }

    /// What does the same to loud and soft is left to the equalizers.
    #[test]
    fn a_gain_does_not_change_with_the_level() {
        let listed = [knob("Gain", 0.5, 0)];
        let mut play = |moved: &[(usize, f32)], feed: Feed| -> Result<Audio, Fail> {
            let gain = 2.0 * moved.first().map_or(0.5, |m| m.1);
            let out: Vec<f32> = test_sound(feed).iter().map(|x| gain * x).collect();
            Ok([out.clone(), out])
        };
        assert!(!levels(&mut play) && !may_level(&listed, &mut play));
    }
}
