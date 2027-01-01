//! Equalizers mapped from outside, and played where they cannot run.
//!
//! An equalizer is what it does to an impulse: a curve over frequency. Its knobs come in bands, and a band's curve adds
//! to the others' (in dB), so each band is measured by itself: which of its knobs switch it, which list its shapes, and,
//! per shape, a [`Table`] of curves over the turns of the rest. A frequency knob slides the curve, so between two of its
//! positions the curves are slid, not mixed.
//!
//! [`Equalized`] plays the sum as a minimum-phase filter.

use serde::{Deserialize, Serialize};

use crate::automap_make::{Audio, Fail, mean};
use crate::autotune_map::{Listed, RATE};
use crate::eq_dynamics::{self, Dynamics};
use crate::multisample::likeness;
use crate::slicer::fft;
use crate::{ExternalEffect, ProcessContext};

/// Starts a map's bytes in a module's data; the length of its JSON, the JSON and the curves follow.
pub const MAGIC: &[u8] = b"YCEQMP1\0";
/// A curve's points, evenly spread over the octaves from [`LOW`] to [`HIGH`].
pub const POINTS: usize = 192;
const LOW: f64 = 20.0;
const HIGH: f64 = 20_000.0;
/// What a curve's numbers are worth, dB.
const STEP: f32 = 0.01;
/// Below this, dB, there is nothing.
const FLOOR: f32 = -120.0;

/// dB at each point.
pub type Curve = Vec<f32>;

/// A knob a table turns.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Axis {
    /// Its place in [`Band::knobs`].
    pub knob: usize,
    pub values: Vec<f32>,
    pub stepped: bool,
    /// How many points it slides the curve by at positions evenly spread over its turn, where it does.
    pub slides: Vec<f32>,
}

/// The curves of a band over the turns of its knobs, for one shape.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Table {
    /// Where its shape's list stands.
    pub shape: f32,
    pub axes: Vec<Axis>,
    /// The first of its curves in [`Map::curves`]; the last axis runs fastest.
    pub first: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Band {
    /// The plugin's knobs, as they are listed.
    pub knobs: Vec<usize>,
    /// Knobs (places in `knobs`) that have to stand on this side of the middle for the band to be heard.
    pub switches: Vec<(usize, bool)>,
    /// The knob that lists its shapes.
    pub shapes: Option<usize>,
    pub tables: Vec<Table>,
    /// The band whose tables are its own too.
    pub like: Option<usize>,
}

/// A knob for the card.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Knob {
    pub param: usize,
    pub name: String,
    pub texts: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Map {
    pub plugin: String,
    /// Where all its knobs stood, and the curve then.
    pub stands: Vec<f32>,
    pub base: Curve,
    pub bands: Vec<Band>,
    pub knobs: Vec<Knob>,
    /// The knobs that do something else, which the copy does not.
    pub missing: Vec<String>,
    pub likeness: f32,
    /// What its bands do as the sound gets louder.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dynamics: Vec<eq_dynamics::Band>,
    #[serde(skip)]
    pub curves: Vec<i16>,
}

/// `curve` slid up by `by` points.
fn slid(curve: impl Fn(usize) -> f32, at: usize, by: f32) -> f32 {
    let from = (at as f32 - by).clamp(0.0, (POINTS - 1) as f32);
    let (i, t) = (from as usize, from.fract());
    let a = curve(i);
    a + (curve((i + 1).min(POINTS - 1)) - a) * t
}

impl Axis {
    /// The two positions around `value`, and how far it is from the first to the second.
    fn around(&self, value: f32) -> (usize, usize, f32) {
        let last = self.values.len() - 1;
        let after = (self.values.iter().position(|v| *v >= value)).unwrap_or(last);
        let before = after.saturating_sub(1);
        let (a, b) = (self.values[before], self.values[after]);
        let t = match b > a {
            true => ((value - a) / (b - a)).clamp(0.0, 1.0),
            false => 1.0,
        };
        (before, after, if self.stepped { t.round() } else { t })
    }

    fn slide(&self, value: f32) -> f32 {
        let at = value.clamp(0.0, 1.0) * (self.slides.len() - 1) as f32;
        let (i, t) = (at as usize, at.fract());
        let a = self.slides[i];
        a + (self.slides[(i + 1).min(self.slides.len() - 1)] - a) * t
    }
}

impl Table {
    /// Adds `gain` times its curve with the band's knobs at `values` to `out`.
    fn add(&self, curves: &[i16], values: &[f32], gain: f32, out: &mut [f32]) {
        let around: Vec<_> = (self.axes.iter())
            .map(|a| (a, a.around(values[a.knob])))
            .collect();
        // Each corner of the cell the knobs stand in.
        for corner in 0..1usize << around.len() {
            let (mut at, mut share, mut by) = (0, gain, 0.0);
            for (i, (axis, (a, b, t))) in around.iter().enumerate() {
                let second = corner >> i & 1 == 1;
                let position = if second { *b } else { *a };
                at = at * axis.values.len() + position;
                share *= if second { *t } else { 1.0 - t };
                if !axis.slides.is_empty() {
                    by += axis.slide(values[axis.knob]) - axis.slide(axis.values[position]);
                }
            }
            if share == 0.0 {
                continue;
            }
            let from = self.first + at * POINTS;
            let Some(curve) = curves.get(from..from + POINTS) else {
                continue;
            };
            for (i, out) in out.iter_mut().enumerate() {
                *out += share * STEP * slid(|i| f32::from(curve[i]), i, by);
            }
        }
    }
}

impl Map {
    /// Adds `gain` times what band `band` does with all knobs at `values`.
    fn band(&self, band: &Band, values: &[f32], gain: f32, out: &mut [f32]) {
        let own: Vec<f32> = (band.knobs.iter())
            .map(|&k| values.get(k).copied().unwrap_or_default())
            .collect();
        let off = |&(knob, up): &(usize, bool)| (own[knob] >= 0.5) != up;
        if band.switches.iter().any(off) {
            return;
        }
        let laws = band.like.and_then(|b| self.bands.get(b)).unwrap_or(band);
        let table = match laws.shapes {
            None => laws.tables.first(),
            Some(knob) => (laws.tables.iter()).min_by(|a, b| {
                let far = |t: &Table| (t.shape - own[knob]).abs();
                far(a).total_cmp(&far(b))
            }),
        };
        if let Some(table) = table {
            table.add(&self.curves, &own, gain, out);
        }
    }

    /// The whole curve with the plugin's knobs at `values`.
    pub fn curve(&self, values: &[f32]) -> Curve {
        let mut out = self.base.clone();
        for band in &self.bands {
            let moved = |&k: &usize| values.get(k) != self.stands.get(k);
            if band.knobs.iter().any(moved) {
                self.band(band, values, 1.0, &mut out);
                self.band(band, &self.stands, -1.0, &mut out);
            }
        }
        out
    }

    /// The switches that stood off when it was mapped and keep `knob` from being heard, and where they are on.
    pub fn asleep(&self, knob: usize) -> Vec<(usize, f32)> {
        let mut out = Vec::new();
        for band in self.bands.iter().filter(|b| b.knobs.contains(&knob)) {
            let switch = |&(at, up): &(usize, bool)| (band.knobs[at], up);
            // A switch is turned by itself, not by another.
            if band.switches.iter().any(|s| switch(s).0 == knob) {
                continue;
            }
            out.extend((band.switches.iter().map(switch)).filter_map(|(at, up)| {
                let stood = *self.stands.get(at)? >= 0.5;
                (stood != up).then_some((at, f32::from(u8::from(up))))
            }));
        }
        out
    }

    pub fn write(&self) -> Option<Vec<u8>> {
        let json = serde_json::to_vec(self).ok()?;
        let mut out = MAGIC.to_vec();
        out.extend((json.len() as u32).to_le_bytes());
        out.extend(json);
        out.extend(self.curves.iter().flat_map(|x| x.to_le_bytes()));
        Some(out)
    }

    /// Only the JSON: the knobs and how alike it is.
    pub fn head(bytes: &[u8]) -> Option<(Self, &[u8])> {
        let (size, rest) = bytes.strip_prefix(MAGIC)?.split_first_chunk::<4>()?;
        let (json, curves) = rest.split_at_checked(u32::from_le_bytes(*size) as usize)?;
        let map: Self = serde_json::from_slice(json).ok()?;
        let whole = |band: &Band| {
            let laws = band.like.map_or(Some(band), |b| map.bands.get(b));
            let n = band.knobs.len();
            let turns = |a: &Axis| a.knob < n && !a.values.is_empty() && a.slides.len() != 1;
            laws.is_some_and(|laws| {
                laws.shapes.is_none_or(|s| s < n)
                    && laws
                        .tables
                        .iter()
                        .all(|t| t.axes.len() < 8 && t.axes.iter().all(turns))
            }) && band.switches.iter().all(|s| s.0 < n)
        };
        (map.base.len() == POINTS && map.bands.iter().all(whole)).then_some((map, curves))
    }

    pub fn read(bytes: &[u8]) -> Option<Self> {
        let (mut map, curves) = Self::head(bytes)?;
        map.curves = (curves.as_chunks().0.iter())
            .map(|x| i16::from_le_bytes(*x))
            .collect();
        Some(map)
    }
}

// ---- Playing ----

/// The filter's length, and how much of it is worked on at a time: the latency.
const TAPS: usize = 4096;
const PART: usize = 128;
const PARTS: usize = TAPS / PART;
const FRAME: usize = 2 * PART;
/// Parts between two filters while a knob turns: one is a millisecond's work.
const REST: usize = 6;

/// A filter in parts, in frequency.
type Filter = Vec<[Vec<f64>; 2]>;

/// `curve` as a minimum-phase filter at `rate`.
fn filter(curve: &[f32], rate: f64) -> Filter {
    const N: usize = 4 * TAPS;
    let mut re = vec![0.0; N];
    let mut im = vec![0.0; N];
    for k in 0..=N / 2 {
        let hz = (k as f64 * rate / N as f64).max(1.0);
        let at = (hz / LOW).ln() / (HIGH / LOW).ln() * (POINTS - 1) as f64;
        // Under the lowest point it goes on as steeply as it came.
        let db = match at < 0.0 {
            true => {
                let slope = f64::from(curve[4] - curve[0]) / 4.0;
                f64::from(curve[0]) + (at * slope.max(0.0)).max(-40.0)
            }
            false => f64::from(slid(|i| curve[i], 0, -at as f32)),
        };
        let log = db.clamp(f64::from(FLOOR), 60.0) * std::f64::consts::LN_10 / 20.0;
        re[k] = log;
        re[(N - k) % N] = log;
    }
    // The cepstrum, folded onto its causal half.
    fft(&mut re, &mut im);
    for k in 0..N {
        let fold = match k {
            0 => 1.0,
            k if k == N / 2 => 1.0,
            k if k < N / 2 => 2.0,
            _ => 0.0,
        };
        re[k] *= fold / N as f64;
        im[k] = 0.0;
    }
    fft(&mut re, &mut im);
    for (re, im) in re.iter_mut().zip(&mut im) {
        let gain = re.exp();
        (*re, *im) = (gain * im.cos(), gain * im.sin());
    }
    // Back: the inverse is the forward one with its parts swapped.
    fft(&mut im, &mut re);
    (0..PARTS)
        .map(|part| {
            let mut own = [vec![0.0; FRAME], vec![0.0; FRAME]];
            for (i, own) in own[0][..PART].iter_mut().enumerate() {
                let at = part * PART + i;
                let fade = 0.5 + 0.5 * (std::f64::consts::PI * at as f64 / TAPS as f64).cos();
                let end = if at < TAPS / 2 { 1.0 } else { 2.0 * fade };
                *own = re[at] / N as f64 * end;
            }
            let [re, im] = &mut own;
            fft(re, im);
            own
        })
        .collect()
}

/// An equalizer where it cannot run.
pub struct Equalized {
    map: Map,
    values: Vec<f32>,
    moved: bool,
    /// Parts to go before it may have a new filter.
    rest: usize,
    rate: f64,
    filter: Filter,
    /// Both sides at once, as a number's two parts: the filter is the same for both.
    heard: std::collections::VecDeque<[Vec<f64>; 2]>,
    input: [Vec<f64>; 2],
    output: [Vec<f32>; 2],
    at: usize,
    dynamics: Dynamics,
}

impl Equalized {
    pub fn new(map: Map, values: &[f32], rate: f32) -> Self {
        let rate = f64::from(rate);
        let mut all = map.stands.clone();
        for (own, value) in all.iter_mut().zip(values) {
            *own = *value;
        }
        let mut new = Self {
            filter: filter(&map.curve(&all), rate),
            map,
            values: all,
            moved: false,
            rest: 0,
            rate,
            heard: Default::default(),
            input: Default::default(),
            output: Default::default(),
            at: 0,
            dynamics: Dynamics::default(),
        };
        new.reset();
        new
    }

    /// The next part through `filter`, from what was heard.
    fn part(&self, filter: &Filter) -> [Vec<f64>; 2] {
        let mut sum = [vec![0.0; FRAME], vec![0.0; FRAME]];
        let [re, im] = &mut sum;
        for (x, h) in self.heard.iter().zip(filter) {
            for k in 0..FRAME {
                re[k] += x[0][k] * h[0][k] - x[1][k] * h[1][k];
                im[k] += x[0][k] * h[1][k] + x[1][k] * h[0][k];
            }
        }
        fft(im, re);
        sum
    }

    fn step(&mut self) {
        let Some(mut frame) = self.heard.pop_back() else {
            return;
        };
        for (own, input) in frame.iter_mut().zip(&self.input) {
            own.copy_from_slice(input);
        }
        let [re, im] = &mut frame;
        fft(re, im);
        self.heard.push_front(frame);
        for side in &mut self.input {
            side.copy_within(PART.., 0);
        }
        let was = self.part(&self.filter);
        self.rest = self.rest.saturating_sub(1);
        let now = (self.moved && self.rest == 0).then(|| {
            (self.moved, self.rest) = (false, REST);
            self.filter = filter(&self.map.curve(&self.values), self.rate);
            self.part(&self.filter)
        });
        for (side, out) in self.output.iter_mut().enumerate() {
            for (i, out) in out.iter_mut().enumerate() {
                let x = was[side][PART + i];
                let t = (i as f64 + 0.5) / PART as f64;
                let x = now.as_ref().map_or(x, |y| x + (y[side][PART + i] - x) * t);
                *out = (x / FRAME as f64) as f32;
            }
        }
    }
}

impl ExternalEffect for Equalized {
    fn set_parameter(&mut self, index: usize, value: f32) {
        if let Some(v) = index.checked_sub(1).and_then(|i| self.values.get_mut(i))
            && *v != value
        {
            (*v, self.moved) = (value, true);
            self.dynamics
                .turn(&self.map.dynamics, &self.values, self.rate as f32);
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], _context: ProcessContext) {
        self.dynamics.process(left, right, self.rate as f32);
        for (l, r) in left.iter_mut().zip(right) {
            self.input[0][PART + self.at] = f64::from(*l);
            self.input[1][PART + self.at] = f64::from(*r);
            (*l, *r) = (self.output[0][self.at], self.output[1][self.at]);
            self.at += 1;
            if self.at == PART {
                self.at = 0;
                self.step();
            }
        }
    }

    fn reset(&mut self) {
        self.heard = (0..PARTS)
            .map(|_| [vec![0.0; FRAME], vec![0.0; FRAME]])
            .collect();
        self.input = [vec![0.0; FRAME], vec![0.0; FRAME]];
        self.output = [vec![0.0; PART], vec![0.0; PART]];
        self.at = 0;
        self.dynamics.reset();
        self.dynamics
            .turn(&self.map.dynamics, &self.values, self.rate as f32);
    }
}

// ---- Measuring ----

/// What is sent through the plugin.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Feed {
    /// The melody ([`crate::autotune_map::melody`]).
    Voice,
    /// One sample this loud, in a second or so of nothing.
    Click(f32),
    /// The same on the left alone.
    Left(f32),
    /// Tones at rising levels ([`crate::levelmap::stairs`]).
    Stairs,
    /// A voice with its whispers and esses ([`crate::levelmap::sung`]).
    Sung,
    /// [`Feed::Click`], and what goes on for [`crate::echomap::LONG`] after.
    Long(f32),
    /// One tone, loud and then soft ([`crate::echomap::hum`]).
    Hum,
}

/// How alike the check settings were; and why there is no map.
#[derive(Clone, Debug, Default)]
pub struct Report {
    pub map: Vec<f32>,
    pub untouched: Vec<f32>,
    pub notes: Vec<String>,
    /// Why knobs were left out, for who works on this.
    pub left: Vec<String>,
}

pub type Play<'a> = dyn FnMut(&[(usize, f32)], Feed) -> Result<Audio, Fail> + 'a;

/// A change under this, dB, on average over its widest third, is none.
const HEARD: f32 = 0.25;
/// Most curves in a table.
const MOST: usize = 500;
/// The same with more than three knobs.
const MOST_WIDE: usize = 1200;
/// Most steps of a list.
const MOST_STEPS: usize = 32;
const CHECKS: usize = 24;
/// Under this likeness it does more than equalize.
const LEAST: f32 = 0.7;
const LAW: usize = 33;

fn respond(audio: &Audio, level: f32) -> Curve {
    const N: usize = 16_384;
    let mut re: Vec<f64> = (audio[0].iter()).map(|x| f64::from(x / level)).collect();
    let mut im: Vec<f64> = (audio[1].iter()).map(|x| f64::from(x / level)).collect();
    re.resize(N, 0.0);
    im.resize(N, 0.0);
    fft(&mut re, &mut im);
    let power = |k: usize| {
        let j = (N - k) % N;
        0.25 * (re[k] * re[k] + im[k] * im[k] + re[j] * re[j] + im[j] * im[j])
    };
    let bin =
        |at: f64| LOW * (HIGH / LOW).powf(at / (POINTS - 1) as f64) * N as f64 / f64::from(RATE);
    (0..POINTS)
        .map(|i| {
            let (from, to) = (bin(i as f64 - 0.5), bin(i as f64 + 0.5));
            let sum = match to - from < 1.5 {
                true => {
                    let at = bin(i as f64);
                    let (k, t) = (at as usize, at.fract());
                    // Both sides of a real sound are in each: half is one's.
                    power(k) + (power(k + 1) - power(k)) * t
                }
                false => {
                    let (from, to) = (from.round() as usize, to.round() as usize);
                    (from..to).map(power).sum::<f64>() / (to - from) as f64
                }
            };
            (10.0 * sum.max(1e-13).log10()) as f32
        })
        .collect()
}

/// How far apart two curves are, dB: over the third of them where they are the farthest.
fn apart(a: &Curve, b: &Curve) -> f32 {
    let low = |x: f32| x.max(-60.0);
    let mut off: Vec<f32> = (a.iter().zip(b))
        .map(|(a, b)| (low(*a) - low(*b)).abs())
        .collect();
    off.sort_by(|a, b| b.total_cmp(a));
    mean(&off[..POINTS / 3])
}

/// How many points `b` is slid from `a`, and how far apart they are then.
fn slide(a: &Curve, b: &Curve) -> (f32, f32) {
    let off = |by: f32| -> f32 {
        let sum: f32 = (0..POINTS)
            .map(|i| (slid(|i| a[i].max(-60.0), i, by) - b[i].max(-60.0)).abs())
            .sum();
        sum / POINTS as f32
    };
    let most = POINTS as i32;
    let whole = (-most..=most).map(|by| (by as f32, off(by as f32)));
    let (at, _) = whole.min_by(|a, b| a.1.total_cmp(&b.1)).unwrap_or_default();
    let fine = (-10..=10)
        .map(|by| at + by as f32 * 0.1)
        .map(|by| (by, off(by)));
    fine.min_by(|a, b| a.1.total_cmp(&b.1)).unwrap_or_default()
}

/// A knob's name without its first number, and that number.
fn numbered(name: &str) -> Option<(String, u32)> {
    let from = name.find(|c: char| c.is_ascii_digit())?;
    let rest = &name[from..];
    let to = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    Some((
        format!("{}#{}", &name[..from], &rest[to..]),
        rest[..to].parse().ok()?,
    ))
}

/// Whether its knobs are numbered by the band they are of.
pub fn has_bands(listed: &[Listed]) -> bool {
    let shared = listed.iter().filter_map(|k| numbered(&k.name));
    let names: Vec<String> = shared.map(|n| n.0).collect();
    (names.iter().enumerate()).any(|(i, name)| names[..i].contains(name))
}

struct Bench<'a, 'b> {
    play: &'a mut Play<'b>,
    listed: &'a [Listed],
    stands: Vec<f32>,
    base: Curve,
    curves: Vec<i16>,
    /// Where the knobs that jump stand at each step; empty for one that turns freely.
    steps: Vec<Vec<f32>>,
    melody: Vec<f32>,
    /// Why each knob was left out, for who works on this.
    why: Vec<String>,
    /// The last voice [`Self::equalizes`] heard.
    voice: Audio,
    /// What comes in on the left comes out on both sides, untouched.
    mono: bool,
    /// The curve without the band being measured, where it can be switched off: what its own are told apart from.
    without: Curve,
}

type Moved = Vec<(usize, f32)>;

impl Bench<'_, '_> {
    fn hear(&mut self, moved: &[(usize, f32)]) -> Result<Curve, Fail> {
        let click = 0.5;
        Ok(respond(&(self.play)(moved, Feed::Click(click))?, click))
    }

    /// One that ends the plugin counts as doing nothing.
    fn off(&mut self, moved: &[(usize, f32)], from: &Curve) -> Option<f32> {
        match self.hear(moved) {
            Ok(curve) => Some(apart(&curve, from)),
            Err(Fail::Skip) => Some(0.0),
            Err(Fail::Stop) => None,
        }
    }

    fn turns(&self, knob: usize) -> Vec<f32> {
        match self.steps[knob].len() {
            0 => vec![0.0, 1.0, 0.3, 0.7],
            n if n <= 12 => self.steps[knob].clone(),
            _ => (0..=11).map(|i| self.fit(knob, i as f32 / 11.0)).collect(),
        }
    }

    fn fit(&self, knob: usize, value: f32) -> f32 {
        let near = (self.steps[knob].iter()).min_by(|a, b| {
            let far = |x: &f32| (x - value).abs();
            far(a).total_cmp(&far(b))
        });
        near.copied().unwrap_or(value)
    }

    /// Whether `knob`, which the plugin does not say jumps, does so from `state`: many plugins' lists are such knobs.
    fn jumps(&mut self, knob: usize, state: &Moved) -> Option<()> {
        const TRIES: usize = 97;
        if self.listed[knob].steps > 0 || !self.steps[knob].is_empty() {
            return Some(());
        }
        let mut runs: Vec<(f32, f32)> = Vec::new();
        let mut last: Option<Curve> = None;
        for i in 0..TRIES {
            let value = i as f32 / (TRIES - 1) as f32;
            let curve = match self.hear(&Self::with(state, knob, value)) {
                Ok(curve) => curve,
                Err(Fail::Skip) => continue,
                Err(Fail::Stop) => return None,
            };
            match runs.last_mut() {
                Some(run) if last.as_ref().is_some_and(|l| apart(l, &curve) < 0.01) => {
                    run.1 = value
                }
                _ => runs.push((value, value)),
            }
            if runs.len() > MOST_STEPS && i < 2 * MOST_STEPS {
                return Some(());
            }
            last = Some(curve);
        }
        // Even runs: one that does nothing over part of its turn is no list.
        let widest = runs.iter().map(|r| r.1 - r.0).fold(0.0, f32::max);
        if (2..=MOST_STEPS).contains(&runs.len()) && widest * runs.len() as f32 <= 3.0 {
            self.steps[knob] = runs.iter().map(|r| 0.5 * (r.0 + r.1)).collect();
        }
        Some(())
    }

    /// `state` with `knob` at `value`.
    fn with(state: &[(usize, f32)], knob: usize, value: f32) -> Moved {
        let mut moved: Moved = state.iter().copied().filter(|m| m.0 != knob).collect();
        moved.push((knob, value));
        moved
    }

    /// The band of `knobs` in a state it is heard in, not at the end of its turn; `None` where nothing in it is.
    fn wake(&mut self, knobs: &[usize]) -> Option<Option<Moved>> {
        let base = self.base.clone();
        let mut best: (f32, Moved) = (HEARD, Vec::new());
        let switches: Vec<(usize, f32)> = (knobs.iter())
            .filter(|&&k| self.steps[k].len() == 2)
            .map(|&k| (k, 1.0 - self.stands[k].round()))
            .collect();
        for switch in std::iter::once(None).chain(switches.into_iter().map(Some)) {
            let state: Moved = switch.into_iter().collect();
            let mut alone = vec![state.clone()];
            for &knob in knobs.iter().filter(|&&k| switch.is_none_or(|s| s.0 != k)) {
                // A switch by itself may be a mute, after which nothing else says a thing: each has its own go.
                if switch.is_none() && self.steps[knob].len() == 2 {
                    continue;
                }
                let turns = self.turns(knob);
                alone.extend(turns.into_iter().map(|v| Self::with(&state, knob, v)));
            }
            for moved in alone {
                let off = self.off(&moved, &base)?;
                // The ends only where nothing else is heard.
                let end = moved
                    .iter()
                    .any(|&(k, v)| self.steps[k].is_empty() && (v == 0.0 || v == 1.0));
                let only = switch.is_some() && moved.len() == 1;
                let off = off * if end || only { 0.2 } else { 1.0 };
                if off > best.0 {
                    best = (off, moved);
                }
            }
            if !best.1.is_empty() {
                break;
            }
        }
        // Two that say nothing alone: a shape that is off, and a gain at 0 dB.
        if best.1.is_empty() && knobs.len() <= 16 {
            for &a in knobs {
                for v in [0.3, 0.7, 0.15].map(|v| self.fit(a, v)) {
                    for &b in knobs.iter().filter(|&&b| b != a) {
                        for w in [0.7, 0.3].map(|w| self.fit(b, w)) {
                            let moved = vec![(a, v), (b, w)];
                            let off = self.off(&moved, &base)?;
                            if off > best.0 {
                                best = (off, moved);
                            }
                        }
                    }
                }
            }
        }
        Some((!best.1.is_empty()).then_some(best.1))
    }

    /// Which of `knobs` change the sound from `state`, the most first.
    fn heard(&mut self, knobs: &[usize], state: &Moved) -> Option<Vec<(f32, usize)>> {
        let from = match self.hear(state) {
            Ok(curve) => curve,
            Err(_) => return None,
        };
        let mut heard = Vec::new();
        for &knob in knobs {
            let mut most = 0.0f32;
            for value in self.turns(knob) {
                most = most.max(self.off(&Self::with(state, knob, value), &from)?);
            }
            if most > HEARD {
                heard.push((most, knob));
            }
        }
        heard.sort_by(|a, b| b.0.total_cmp(&a.0));
        Some(heard)
    }

    /// `state` with another knob moved where that lets more of `knobs` be heard (a gain that stands at 0 dB hides the
    /// rest), and those that are.
    fn open(&mut self, knobs: &[usize], state: &Moved) -> Option<(Moved, Vec<usize>)> {
        let first = self.heard(knobs, state)?;
        let mut best = (state.clone(), first.clone());
        for &(_, knob) in first.iter().take(3) {
            let own = state
                .iter()
                .find(|m| m.0 == knob)
                .map_or(self.stands[knob], |m| m.1);
            for value in [0.72, 0.28].map(|v| self.fit(knob, v)) {
                if (value - own).abs() < 0.1 {
                    continue;
                }
                let state = Self::with(state, knob, value);
                let heard = self.heard(knobs, &state)?;
                if heard.len() > best.1.len() {
                    best = (state, heard);
                }
            }
        }
        // One heard only from where it stood counts too.
        let mut all: Vec<usize> = best.1.iter().map(|h| h.1).collect();
        all.extend(
            first
                .iter()
                .map(|h| h.1)
                .filter(|k| best.1.iter().all(|h| h.1 != *k)),
        );
        Some((best.0, all))
    }

    /// Measures the band of `knobs`. `None`: the plugin is gone. A band that is not heard has no tables.
    fn band(&mut self, knobs: Vec<usize>) -> Option<Band> {
        let mut band = Band {
            knobs: knobs.clone(),
            ..Band::default()
        };
        let Some(state) = self.wake(&knobs)? else {
            return Some(band);
        };
        let base = self.base.clone();
        let place = |knob: usize| knobs.iter().position(|&k| k == knob).unwrap_or_default();
        let heard = self.heard(&knobs, &state)?;
        for &(_, knob) in &heard {
            self.jumps(knob, &state)?;
        }
        // A switch: turned the other way, nothing else in the band is heard.
        self.without.clone_from(&base);
        let mut rest = Vec::new();
        for &(_, knob) in &heard {
            if self.steps[knob].len() == 2 {
                let at = state
                    .iter()
                    .find(|m| m.0 == knob)
                    .map_or(self.stands[knob], |m| m.1);
                let off = Self::with(&state, knob, 1.0 - at.round());
                let others: Vec<usize> = heard.iter().map(|h| h.1).filter(|k| *k != knob).collect();
                if !others.is_empty() && self.heard(&others, &off)?.is_empty() {
                    let Ok(without) = self.hear(&off) else {
                        return None;
                    };
                    self.without = without;
                    band.switches.push((place(knob), at >= 0.5));
                    continue;
                }
            }
            rest.push(knob);
        }
        // The list that changes it the most lists its shapes.
        // One that only leaves the band out in some places (the speakers it is for) lists none, and stays as it is.
        let mut shapes = None;
        let mut most = 2;
        let mut stays = Vec::new();
        for &knob in &rest {
            if !(3..=MOST_STEPS).contains(&self.steps[knob].len()) {
                continue;
            }
            let mut kinds = vec![base.clone()];
            for value in self.steps[knob].clone() {
                match self.hear(&Self::with(&state, knob, value)) {
                    Ok(curve) if kinds.iter().all(|k| apart(k, &curve) > 0.5) => kinds.push(curve),
                    Err(Fail::Stop) => return None,
                    _ => {}
                }
            }
            if kinds.len() <= 2 {
                stays.push(knob);
            } else if kinds.len() > most {
                (shapes, most) = (Some(knob), kinds.len());
            }
        }
        band.shapes = shapes.map(place);
        let steps = shapes.map_or(vec![0.0], |k| self.steps[k].clone());
        for shape in steps {
            let mut state = state.clone();
            if let Some(knob) = shapes {
                state = Self::with(&state, knob, shape);
            }
            let others: Vec<usize> = knobs
                .iter()
                .copied()
                .filter(|k| Some(*k) != shapes && !stays.contains(k))
                .collect();
            let (state, heard) = self.open(&others, &state)?;
            let turned: Vec<usize> = (heard.into_iter())
                .filter(|&k| !band.switches.iter().any(|s| s.0 == place(k)))
                .take(6)
                .collect();
            for &knob in &turned {
                self.jumps(knob, &state)?;
            }
            let table = self.table(&state, &turned, shape, &place)?;
            band.tables.push(table);
        }
        Some(band)
    }

    /// How far `knob` slides the curve along its turn; empty where it does something else to it.
    fn law(&mut self, state: &Moved, knob: usize) -> Option<Vec<f32>> {
        let flat = vec![0.0; POINTS];
        let mut curves: Vec<Curve> = Vec::with_capacity(LAW);
        for i in 0..LAW {
            let at = Self::with(state, knob, i as f32 / (LAW - 1) as f32);
            curves.push(match self.hear(&at) {
                Ok(curve) => curve
                    .iter()
                    .zip(&self.without)
                    .map(|(a, b)| a - b)
                    .collect(),
                Err(Fail::Skip) => flat.clone(),
                Err(Fail::Stop) => return None,
            });
        }
        // From the middle: at an end, part of the curve may be out of sight.
        let from = &curves[LAW / 2];
        let fits: Vec<(usize, f32)> = (curves.iter().enumerate())
            .filter_map(|(i, own)| {
                let (by, off) = slide(from, own);
                (off < 0.2 * apart(own, &flat).max(1.0)).then_some((i, by))
            })
            .collect();
        let up = fits.windows(2).filter(|w| w[1].1 >= w[0].1 - 0.5).count();
        let span = fits.last().map_or(0.0, |l| l.1 - fits[0].1);
        if fits.len() * 2 < LAW || span < 20.0 || up * 10 < (fits.len() - 1) * 8 {
            return Some(Vec::new());
        }
        // Where it is out of sight, it goes on as it came.
        let slides = (0..LAW).map(|i| {
            let after = fits.partition_point(|f| f.0 < i).clamp(1, fits.len() - 1);
            let (a, b) = (fits[after - 1], fits[after]);
            a.1 + (b.1 - a.1) * (i as f32 - a.0 as f32) / (b.0 - a.0) as f32
        });
        Some(slides.collect())
    }

    /// How alike a voice comes out of the plugin with `moved` and of what a click says it does then: less where
    /// it does more than equalize (a compressor, one side alone). `None` where it leaves too little to say.
    fn equalizes(&mut self, moved: &Moved) -> Result<Option<f32>, Fail> {
        let click = (self.play)(moved, Feed::Click(0.5))?;
        let left = (self.play)(moved, Feed::Left(0.5))?;
        let voice = (self.play)(moved, Feed::Voice)?;
        self.voice.clone_from(&voice);
        let energy = |x: &[f32]| x.iter().map(|x| x * x).sum::<f32>();
        if energy(&voice[0]) + energy(&voice[1]) < 2e-3 * energy(&self.melody) {
            return Ok(None);
        }
        // One that still rings where the click ends (a narrow band down low) is not all there to compare with.
        let end = click[0].len() * 3 / 4;
        if energy(&click[0][end..]) > 1e-5 * energy(&click[0]) {
            return Ok(None);
        }
        // Each side the same, and nothing of one in the other.
        let sides = [0, 1].map(|i| respond(&[click[i].clone(), click[i].clone()], 0.5));
        if apart(&sides[0], &sides[1]) > 1.0
            || (!self.mono && energy(&left[1]) > 1e-3 * energy(&left[0]))
        {
            return Ok(Some(0.0));
        }
        let ours = through(&click, 0.5, &self.melody);
        let alike = likeness([&ours[0], &ours[1]], [&voice[0], &voice[1]], RATE);
        Ok(Some(alike))
    }

    /// The first of `some` that `knobs` are heard without.
    fn spared(&mut self, knobs: &[usize], some: &[usize]) -> Option<Option<usize>> {
        for &one in some {
            let rest: Vec<usize> = knobs.iter().copied().filter(|k| *k != one).collect();
            if self.wake(&rest)?.is_some() {
                return Some(Some(one));
            }
        }
        Some(None)
    }

    /// Where the most of `knobs` are heard, if it is not `awake`: in another place of its list of shapes.
    fn full(&mut self, knobs: &[usize], awake: &Moved) -> Option<Option<Moved>> {
        let lists = |k: &usize| (3..=MOST_STEPS).contains(&self.steps[*k].len());
        let lists: Vec<usize> = knobs.iter().copied().filter(lists).collect();
        let mut best = (self.heard(knobs, awake)?.len(), None);
        let Some(shapes) = (self.heard(&lists, awake)?).first().map(|h| h.1) else {
            return Some(None);
        };
        for shape in self.steps[shapes].clone() {
            let state = Self::with(awake, shapes, shape);
            let (state, heard) = self.open(knobs, &state)?;
            if heard.len() > best.0 {
                best = (heard.len(), Some(state));
            }
        }
        Some(best.1)
    }

    /// The knobs of `knobs` that do something else than equalize from `awake`, or change what `other`, another band's
    /// state, does (a solo).
    fn foreign(
        &mut self,
        knobs: &[usize],
        awake: &Moved,
        other: Option<&Moved>,
    ) -> Option<Vec<usize>> {
        // One that ends the plugin is not to be touched either.
        let score = |own: &mut Self, moved: &Moved| match own.equalizes(moved) {
            Ok(score) => Some(score),
            Err(Fail::Skip) => Some(Some(0.0)),
            Err(Fail::Stop) => None,
        };
        let least = score(self, awake)?.map_or(0.92, |s| (s - 0.06).min(0.92));
        let curve = |own: &mut Self, moved: &Moved| match own.hear(moved) {
            Ok(curve) => Some(curve),
            Err(Fail::Skip) => Some(own.base.clone()),
            Err(Fail::Stop) => None,
        };
        let still = self.voice.clone();
        let from = curve(self, awake)?;
        let both: Option<Moved> = other.map(|o| awake.iter().chain(o).copied().collect());
        let with_both = match &both {
            Some(both) => Some(curve(self, both)?),
            None => None,
        };
        let mut out = Vec::new();
        for &knob in knobs {
            let mut values = self.turns(knob);
            if values.len() > 4 {
                let last = values.len() - 1;
                values = [0, last, last / 3, 2 * last / 3]
                    .map(|i| values[i])
                    .to_vec();
            }
            // One extreme may be more than a voice, or a click, says well: it is told by half of its turns.
            let (mut odd, mut all) = (0, 0);
            let mut heard_as = Vec::new();
            for value in values {
                let moved = Self::with(awake, knob, value);
                let now = curve(self, &moved)?;
                let mut other_too = false;
                // Only a switch is one of those.
                if let (Some(both), Some(was)) = (&both, &with_both)
                    && self.steps[knob].len() == 2
                {
                    let then = curve(self, &Self::with(both, knob, value))?;
                    // What it changes with the other band is what it changes without, where anything is left to hear.
                    let kept = |p: &usize| [&now, &then, was, &from].iter().all(|c| c[*p] > -50.0);
                    let (mut lost, mut count) = ([0.0, 0.0], 0);
                    for p in (0..POINTS).filter(kept) {
                        lost[0] += ((then[p] - was[p]) - (now[p] - from[p])).abs();
                        lost[1] += (was[p] - from[p]).abs();
                        count += 1;
                    }
                    // Most of what the other does is gone, not a rest of how the two were measured.
                    let [lost, all] = lost.map(|x| x / count.max(1) as f32);
                    other_too = count > POINTS / 8 && lost > HEARD && lost > 0.6 * all;
                }
                if other_too {
                    (odd, all) = (1, 1);
                    heard_as.push(format!("{value:.2} as a solo"));
                    break;
                }
                let alike = score(self, &moved)?;
                odd += usize::from(alike.is_some_and(|s| s < least));
                heard_as.push(format!("{value:.2} {:.2}", alike.unwrap_or(f32::NAN)));
                let turned = [&self.voice[0][..], &self.voice[1]];
                let heard = still[0].len() != turned[0].len()
                    || likeness(turned, [&still[0], &still[1]], RATE) < 0.98;
                all += usize::from(heard);
            }
            if odd > 0 {
                let from: Vec<String> = (awake.iter())
                    .map(|(k, v)| format!("{} {v:.2}", self.listed[*k].name))
                    .collect();
                self.why.push(format!(
                    "{}: {odd} of {all}, {} (from {}, {least:.2})",
                    self.listed[knob].name,
                    heard_as.join(", "),
                    from.join(", ")
                ));
            }
            if odd > 0 && 2 * odd >= all {
                out.push(knob);
            }
        }
        Some(out)
    }

    fn table(
        &mut self,
        state: &Moved,
        turned: &[usize],
        shape: f32,
        place: &dyn Fn(usize) -> usize,
    ) -> Option<Table> {
        let mut axes = Vec::new();
        for &knob in turned {
            let steps = self.steps[knob].len();
            let slides = match steps {
                0 => self.law(state, knob)?,
                _ => Vec::new(),
            };
            axes.push(Axis {
                knob: place(knob),
                values: Vec::new(),
                stepped: steps > 0,
                slides,
            });
        }
        // One slides it; another that seems to only changes its shape.
        let span = |a: &Axis| a.slides.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        let widest = (0..axes.len()).max_by(|&a, &b| span(&axes[a]).total_cmp(&span(&axes[b])));
        for (i, axis) in axes.iter_mut().enumerate() {
            if Some(i) != widest {
                axis.slides.clear();
            }
        }
        // As many positions as fit.
        let mut counts: Vec<usize> = (turned.iter())
            .zip(&axes)
            .map(|(&k, axis)| match self.steps[k].len() {
                0 if turned.len() < 3 => 11,
                0 if !axis.slides.is_empty() => 7,
                0 => 9,
                n => n.min(12),
            })
            .collect();
        let most = if counts.len() > 3 { MOST_WIDE } else { MOST };
        while counts.iter().product::<usize>() > most {
            let free = (0..counts.len()).filter(|&i| {
                !axes[i].stepped && counts[i] > if axes[i].slides.is_empty() { 3 } else { 5 }
            });
            let Some(most) = free.max_by_key(|&i| counts[i]) else {
                break;
            };
            counts[most] -= 1;
        }
        for ((axis, &count), &knob) in axes.iter_mut().zip(&counts).zip(turned) {
            axis.values = (0..count)
                .map(|i| self.fit(knob, i as f32 / (count - 1).max(1) as f32))
                .collect();
            axis.values.dedup();
        }
        let first = self.curves.len();
        let total: usize = axes.iter().map(|a| a.values.len()).product();
        for cell in 0..total {
            let (mut moved, mut left) = (state.clone(), cell);
            for (axis, &knob) in axes.iter().zip(turned).rev() {
                let n = axis.values.len();
                moved = Self::with(&moved, knob, axis.values[left % n]);
                left /= n;
            }
            let curve = match self.hear(&moved) {
                Ok(curve) => curve,
                Err(Fail::Skip) => self.without.clone(),
                Err(Fail::Stop) => return None,
            };
            let own = curve.iter().zip(&self.without);
            (self.curves)
                .extend(own.map(|(a, b)| ((a - b) / STEP).clamp(-32_000.0, 32_000.0) as i16));
        }
        Some(Table { shape, axes, first })
    }

    /// What its bands do as the sound gets louder, where knobs that say so do it as [`eq_dynamics`] does; `Some(None)`
    /// where they do not, or something else.
    fn dynamics(&mut self, map: &Map) -> Option<Option<Vec<eq_dynamics::Band>>> {
        let mut bands: std::collections::BTreeMap<u32, Vec<(usize, String)>> = Default::default();
        for (i, knob) in self.listed.iter().enumerate().filter(|(_, k)| !k.skip) {
            if let Some((name, number)) = numbered(&knob.name) {
                bands.entry(number).or_default().push((i, name));
            }
        }
        let listed = self.listed;
        let found = bands.values().filter_map(|knobs| {
            let of: Vec<_> = (knobs.iter())
                .map(|(i, name)| (*i, name.as_str(), &listed[*i].texts[..]))
                .collect();
            eq_dynamics::find(&of)
        });
        let mut found: Vec<eq_dynamics::Band> = found.collect();
        let Some(first) = found.first().cloned() else {
            return Some(None);
        };
        // The first band says it for the rest: on, in the middle of what is heard, and moving well.
        let mut on: Moved = (first.switches.iter())
            .map(|&(knob, up)| (knob, f32::from(u8::from(up))))
            .collect();
        on.push((first.hz.knob, first.hz.near(900.0)));
        on.push((first.range.knob, first.range.near(-18.0)));
        let mut voice = |moved: &Moved| match (self.play)(moved, Feed::Voice) {
            Ok(audio) => Some(Some(audio)),
            Err(Fail::Skip) => Some(None),
            Err(Fail::Stop) => None,
        };
        // Which side of its switch leaves the threshold alone is heard: what it is called may be wrong.
        let mut auto = None;
        if let Some((knob, _)) = first.auto {
            for up in [false, true] {
                let mut heard = Vec::new();
                for db in [-45.0, -20.0] {
                    let mut moved = Self::with(&on, knob, f32::from(u8::from(up)));
                    moved = Self::with(&moved, first.threshold.knob, first.threshold.near(db));
                    heard.push(voice(&moved)?);
                }
                if let [Some(a), Some(b)] = &heard[..]
                    && likeness([&a[0], &a[1]], [&b[0], &b[1]], RATE) > 0.999
                {
                    auto = Some(up);
                }
            }
        }
        for band in &mut found {
            band.auto = (band.auto).and_then(|(knob, _)| auto.map(|up| (knob, up)));
        }
        let with = Map {
            dynamics: found.clone(),
            ..map.clone()
        };
        let mut won = Vec::new();
        for (range, threshold, hz) in [
            (-18.0, -30.0, 900.0),
            (12.0, -35.0, 400.0),
            (-10.0, -40.0, 2500.0),
        ] {
            let mut moved = on.clone();
            for (knob, value) in [
                (first.range.knob, first.range.near(range)),
                (first.threshold.knob, first.threshold.near(threshold)),
                (first.hz.knob, first.hz.near(hz)),
            ]
            .into_iter()
            .chain(
                first
                    .auto
                    .and_then(|a| Some((a.0, f32::from(u8::from(!auto?))))),
            ) {
                moved = Self::with(&moved, knob, value);
            }
            let Some(real) = voice(&moved)? else {
                continue;
            };
            let mut values = map.stands.clone();
            for &(knob, value) in &moved {
                values[knob] = value;
            }
            let copy = |map: &Map| {
                let mut ours = [self.melody.clone(), self.melody.clone()];
                let [left, right] = &mut ours;
                Equalized::new(map.clone(), &values, RATE as f32).process(left, right, CONTEXT);
                likeness([&ours[0], &ours[1]], [&real[0], &real[1]], RATE)
            };
            won.push((copy(&with), copy(map)));
        }
        let (ours, still) = won.iter().fold((0.0, 0.0), |s, w| (s.0 + w.0, s.1 + w.1));
        let n = won.len() as f32;
        Some((n > 0.0 && ours / n > 0.85 && ours > still + 0.02 * n).then_some(found))
    }

    /// The knobs that are heard by themselves, in groups of those that change what the others do; one not heard goes
    /// with the first it changes.
    fn groups(&mut self, knobs: &[usize]) -> Option<Vec<Vec<usize>>> {
        let base = self.base.clone();
        let mut heard: Vec<(usize, f32, Curve)> = Vec::new();
        let mut silent = Vec::new();
        for &knob in knobs {
            let mut best: Option<(f32, f32, Curve)> = None;
            for value in self.turns(knob) {
                let curve = match self.hear(&[(knob, value)]) {
                    Ok(curve) => curve,
                    Err(Fail::Skip) => continue,
                    Err(Fail::Stop) => return None,
                };
                let off = apart(&curve, &base);
                if off > HEARD && best.as_ref().is_none_or(|b| off > b.0) {
                    best = Some((off, value, curve));
                }
            }
            match best {
                Some((_, value, curve)) => heard.push((knob, value, curve)),
                None => silent.push(knob),
            }
        }
        let mut group: Vec<usize> = (0..heard.len()).collect();
        for i in 0..heard.len() {
            for j in i + 1..heard.len() {
                let (a, b) = (&heard[i], &heard[j]);
                let both = match self.hear(&[(a.0, a.1), (b.0, b.1)]) {
                    Ok(curve) => curve,
                    Err(Fail::Skip) => continue,
                    Err(Fail::Stop) => return None,
                };
                let sum = (0..POINTS).map(|p| a.2[p] + b.2[p] - base[p]).collect();
                if apart(&both, &sum) > 2.0 * HEARD {
                    let (from, to) = (group[j], group[i]);
                    group
                        .iter_mut()
                        .filter(|g| **g == from)
                        .for_each(|g| *g = to);
                }
            }
        }
        let mut out: Vec<Vec<usize>> = vec![Vec::new(); heard.len()];
        for (i, h) in heard.iter().enumerate() {
            out[group[i]].push(h.0);
        }
        for knob in silent {
            'found: for (i, h) in heard.iter().enumerate() {
                for value in self.turns(knob) {
                    if self.off(&[(h.0, h.1), (knob, value)], &h.2)? > HEARD {
                        out[group[i]].push(knob);
                        break 'found;
                    }
                }
            }
        }
        out.retain(|g| !g.is_empty());
        Some(out)
    }
}

/// Maps an equalizer. `Err` says for the user why it is none; empty when the plugin is gone.
pub fn make(
    plugin: &str,
    listed: &[Listed],
    play: &mut Play,
    progress: &mut dyn FnMut(&str, f32),
) -> Result<(Map, Report), String> {
    let gone = |_: Fail| String::new();
    progress("escuchando qué le hace al sonido", 0.0);
    let clicks = [0.5, 0.05].map(|level| Ok((level, play(&[], Feed::Click(level))?)));
    let [loud, soft] = clicks.map(|c: Result<_, Fail>| c.map_err(gone));
    let ((level, loud), (less, soft)) = (loud?, soft?);
    let energy = |x: &Audio, from: usize| -> f32 {
        x.iter()
            .flat_map(|s| &s[from.min(s.len())..])
            .map(|x| x * x)
            .sum()
    };
    if energy(&loud, 0) < 1e-9 {
        return Err("No deja pasar el sonido".into());
    }
    let peak = |s: &Vec<f32>| (0..s.len()).max_by(|&a, &b| s[a].abs().total_cmp(&s[b].abs()));
    let after = peak(&loud[0]).unwrap_or(0) + 7200;
    if energy(&loud, after) > 1e-3 * energy(&loud, 0) {
        return Err("El sonido se queda sonando después (reverb, delay o parecido)".into());
    }
    let base = respond(&loud, level);
    if apart(&base, &respond(&soft, less)) > 0.5 {
        return Err(
            "Cambia el sonido según lo fuerte que entra (compresor, distorsión o parecido)".into(),
        );
    }
    let left = play(&[], Feed::Left(level)).map_err(gone)?;
    let one = |s: &Vec<f32>| s.iter().map(|x| x * x).sum::<f32>();
    let mono = one(&left[1]) > 1e-3 * one(&left[0]);
    let mut bench = Bench {
        play,
        listed,
        stands: listed.iter().map(|k| k.value).collect(),
        base: base.clone(),
        curves: Vec::new(),
        without: base.clone(),
        melody: crate::autotune_map::melody(),
        voice: Audio::default(),
        why: Vec::new(),
        mono,
        steps: (listed.iter())
            .map(|k| match k.steps {
                0 => Vec::new(),
                n => (0..=n).map(|i| i as f32 / n as f32).collect(),
            })
            .collect(),
    };

    // Numbered knobs are of the band they number; the others go by what they do together.
    let mut bands: std::collections::BTreeMap<u32, Vec<(String, usize)>> = Default::default();
    let mut alone = Vec::new();
    for (i, knob) in listed.iter().enumerate().filter(|(_, k)| !k.skip) {
        match numbered(&knob.name) {
            Some((name, number)) => bands.entry(number).or_default().push((name, i)),
            None => alone.push(i),
        }
    }
    let mut map = Map {
        plugin: plugin.to_owned(),
        stands: bench.stands.clone(),
        base,
        ..Map::default()
    };
    let count = bands.len();
    let of = |band: &Vec<(String, usize)>| band.iter().map(|k| k.1).collect::<Vec<_>>();
    let mut solos = std::collections::BTreeSet::new();
    // What does more than equalize is told by the first bands, and is the same knob in all.
    progress("apartando lo que no es ecualizar", 0.02);
    let firsts: Vec<Vec<usize>> = bands.values().take(2).map(of).collect();
    let mut awake = Vec::new();
    if let Some(first) = firsts.first() {
        let mut first = first.clone();
        // One that wakes the band by doing something else is one of them: it is woken again, without it.
        for _ in 0..10 {
            awake = (bench.wake(&first))
                .ok_or_else(String::new)?
                .unwrap_or_default();
            let alike = match bench.equalizes(&awake) {
                Ok(alike) => alike.unwrap_or(1.0),
                Err(Fail::Skip) => 0.0,
                Err(Fail::Stop) => return Err(String::new()),
            };
            let own: Vec<usize> = awake.iter().rev().map(|m| m.0).collect();
            let foreign: Vec<usize> = match alike < 0.85 && !own.is_empty() {
                true => match bench.spared(&first, &own).ok_or_else(String::new)? {
                    Some(knob) => vec![knob],
                    None => own[..1].to_vec(),
                },
                false => {
                    let other = match firsts.get(1) {
                        Some(other) => {
                            let other: Vec<usize> = (other.iter().copied())
                                .filter(|&k| {
                                    numbered(&listed[k].name).is_none_or(|n| !solos.contains(&n.0))
                                })
                                .collect();
                            bench.wake(&other).ok_or_else(String::new)?
                        }
                        None => None,
                    };
                    let foreign = bench.foreign(&first, &awake, other.as_ref());
                    let mut foreign = foreign.ok_or_else(String::new)?;
                    // The loudest shape may leave some of them nothing to do: the one with the most to say has its go.
                    for _ in 0..4 {
                        let rest: Vec<usize> = (first.iter().copied())
                            .filter(|k| !foreign.contains(k))
                            .collect();
                        let Some(full) = bench.full(&rest, &awake).ok_or_else(String::new)? else {
                            break;
                        };
                        let alike = match bench.equalizes(&full) {
                            Ok(alike) => alike.unwrap_or(1.0),
                            Err(Fail::Skip) => 0.0,
                            Err(Fail::Stop) => return Err(String::new()),
                        };
                        // Got there by one that does something else, it says nothing of the rest.
                        let by = full.iter().rev().find(|m| !awake.contains(m));
                        if let Some(&(by, _)) = by.filter(|_| alike < 0.85) {
                            foreign.push(by);
                            continue;
                        }
                        let more = bench.foreign(&rest, &full, None);
                        foreign.extend(more.ok_or_else(String::new)?);
                        break;
                    }
                    // What was heard with it on is nothing to judge the others by.
                    let own: Vec<usize> = (awake.iter().map(|m| m.0))
                        .filter(|k| listed[*k].steps == 1 && foreign.contains(k))
                        .collect();
                    // Where one lets the other be heard, the one the band is not heard without is its own switch.
                    match bench.spared(&first, &own).ok_or_else(String::new)? {
                        Some(knob) => vec![knob],
                        None => foreign.into_iter().filter(|k| !own.contains(k)).collect(),
                    }
                }
            };
            let again = foreign.iter().any(|k| awake.iter().any(|m| m.0 == *k));
            first.retain(|k| !foreign.contains(k));
            solos.extend((foreign.iter()).filter_map(|&k| Some(numbered(&listed[k].name)?.0)));
            if !again {
                break;
            }
        }
        for band in bands.values_mut() {
            band.retain(|k| !solos.contains(&k.0));
        }
    }
    alone.truncate(64);
    let strange = (bench.foreign(&alone, &awake, None)).ok_or_else(String::new)?;
    alone.retain(|k| !strange.contains(k));
    // By the names in it: a band with the same knobs as one before is tried as that one.
    let mut known: Vec<(Vec<String>, usize)> = Vec::new();
    for (at, (number, mut knobs)) in bands.into_iter().enumerate() {
        progress(
            &format!("midiendo la banda {number}"),
            0.05 + 0.75 * at as f32 / count.max(1) as f32,
        );
        knobs.sort();
        let (names, knobs): (Vec<String>, Vec<usize>) = knobs.into_iter().unzip();
        let mut same = None;
        for &(_, like) in known.iter().filter(|k| k.0 == names) {
            let own = &map.bands[like].knobs;
            let texts = |(a, b): (&usize, &usize)| listed[*a].texts == listed[*b].texts;
            if own.iter().zip(&knobs).all(texts)
                && same_laws(own, &knobs, &mut bench).ok_or_else(String::new)?
            {
                same = Some(like);
                break;
            }
        }
        if let Some(like) = same {
            map.bands.push(Band {
                switches: map.bands[like].switches.clone(),
                shapes: map.bands[like].shapes,
                like: Some(like),
                knobs,
                tables: Vec::new(),
            });
            continue;
        }
        let band = bench.band(knobs).ok_or_else(String::new)?;
        if !band.tables.is_empty() {
            known.push((names, map.bands.len()));
            map.bands.push(band);
        }
    }
    if count >= 3 && map.bands.is_empty() {
        let left: Vec<&str> = solos.iter().map(String::as_str).collect();
        return Err(match left.is_empty() {
            true => "No encontré cómo se encienden sus bandas".into(),
            false => format!(
                "No encontré cómo se encienden sus bandas (aparté {})",
                left.join(", ")
            ),
        });
    }
    progress("midiendo las demás perillas", 0.8);
    for knobs in bench.groups(&alone).ok_or_else(String::new)? {
        let band = bench.band(knobs).ok_or_else(String::new)?;
        if !band.tables.is_empty() {
            map.bands.push(band);
        }
    }
    map.curves = std::mem::take(&mut bench.curves);
    if map.bands.is_empty() {
        return Err("Ninguna de sus perillas cambia el tono del sonido".into());
    }
    let measured = |band: &Band| -> Vec<usize> {
        let laws = band.like.map_or(band, |b| &map.bands[b]);
        let axes = laws.tables.iter().flat_map(|t| &t.axes).map(|a| a.knob);
        let mut all: Vec<usize> = (axes.chain(laws.shapes))
            .chain(band.switches.iter().map(|s| s.0))
            .collect();
        all.sort_unstable();
        all.dedup();
        all
    };
    let measured: Vec<Vec<usize>> = map.bands.iter().map(measured).collect();
    map.knobs = (map.bands.iter().zip(&measured))
        .flat_map(|(band, at)| at.iter().map(|&i| band.knobs[i]))
        .map(|i| Knob {
            param: i,
            name: listed[i].name.clone(),
            texts: listed[i].texts.clone(),
        })
        .collect();

    progress("escuchando si sus bandas se mueven con el sonido", 0.85);
    let moving = bench.dynamics(&map).ok_or_else(String::new)?;
    if let Some(moving) = moving {
        let mut own: Vec<usize> = moving.iter().flat_map(|b| b.knobs()).collect();
        own.extend(moving.iter().flat_map(|b| &b.switches).map(|s| s.0));
        for param in own {
            if map.knobs.iter().all(|k| k.param != param) {
                map.knobs.push(Knob {
                    param,
                    name: listed[param].name.clone(),
                    texts: listed[param].texts.clone(),
                });
            }
        }
        // Each band's together, as the plugin lists them.
        let band = |k: &Knob| numbered(&k.name).map_or(u32::MAX, |n| n.1);
        map.knobs.sort_by_key(band);
        map.dynamics = moving;
        for knob in &map.knobs {
            if let Some((name, _)) = numbered(&knob.name) {
                solos.remove(&name);
            }
        }
    }

    // One that does other things too would be a copy that says it is what it is not. A band like another does the same.
    let voice = |bench: &mut Bench, moved: &[(usize, f32)]| match (bench.play)(moved, Feed::Voice) {
        Ok(audio) => Ok(Some(audio)),
        Err(Fail::Skip) => Ok(None),
        Err(Fail::Stop) => Err(String::new()),
    };
    let still = voice(&mut bench, &[])?.ok_or_else(String::new)?;
    let mapped: Vec<usize> = map.knobs.iter().map(|k| k.param).collect();
    let kind = |i: usize| numbered(&listed[i].name).map_or_else(|| listed[i].name.clone(), |n| n.0);
    let mut others: Vec<usize> = strange.clone();
    for (i, knob) in listed.iter().enumerate() {
        if knob.skip || mapped.contains(&i) || others.contains(&i) || solos.contains(&kind(i)) {
            continue;
        }
        // Where its band is heard, too: a knob of the first ones says it for the rest.
        let from = match firsts.first().is_some_and(|f| f.contains(&i)) {
            true => vec![Moved::new(), awake.clone()],
            false => vec![Moved::new()],
        };
        'found: for from in from {
            let still = match from.is_empty() {
                true => still.clone(),
                false => voice(&mut bench, &from)?.unwrap_or_else(|| still.clone()),
            };
            // A list may be heard only in its middle.
            let mut values = vec![0.0, 1.0];
            if bench.steps[i].len() > 2 {
                values.extend([0.35, 0.65].map(|v| bench.fit(i, v)));
            }
            for value in values {
                if let Some(turned) = voice(&mut bench, &Bench::with(&from, i, value))?
                    && likeness([&turned[0], &turned[1]], [&still[0], &still[1]], RATE) < 0.97
                {
                    others.push(i);
                    break 'found;
                }
            }
        }
    }
    // One that shapes the sound is an equalizer whatever else it does, which is said; a volume alone is not.
    let shapes = map.curves.chunks(POINTS).any(|c| {
        let (low, high) = (c.iter()).fold((i16::MAX, i16::MIN), |m, &x| (m.0.min(x), m.1.max(x)));
        f32::from(high.saturating_sub(low)) * STEP > 3.0
    });
    let kinds = |of: &[usize]| {
        of.iter()
            .map(|&i| kind(i))
            .collect::<std::collections::BTreeSet<_>>()
    };
    if !shapes && kinds(&others).len() * 2 > kinds(&mapped).len() {
        let names: Vec<&str> = others
            .iter()
            .take(3)
            .map(|&i| listed[i].name.as_str())
            .collect();
        return Err(format!("Hace más que ecualizar ({})", names.join(", ")));
    }
    // By what they are called without their band's number, each once.
    let mut missing: Vec<String> = solos.into_iter().collect();
    missing.extend(kinds(&others));
    for name in &mut missing {
        *name = name
            .replace('#', "")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        *name = name.trim_matches(|c: char| !c.is_alphanumeric()).to_owned();
    }
    missing.sort();
    missing.dedup();
    map.missing = missing;

    // A voice through both, with knobs where they were not measured.
    let mut report = Report::default();
    let mut random = crate::automap_make::dice(0x2545_F491);
    let melody = crate::autotune_map::melody();
    let mut spare = 2 * CHECKS;
    let mut check = 0;
    while check < CHECKS {
        progress(
            "comprobando el parecido",
            0.9 + 0.1 * check as f32 / CHECKS as f32,
        );
        let mut values = map.stands.clone();
        let mut moved = Moved::new();
        for _ in 0..1 + check % 4 {
            let which = (random() * map.bands.len() as f64) as usize;
            let band = &map.bands[which];
            for &at in &measured[which] {
                let knob = band.knobs[at];
                let switch = band.switches.iter().find(|s| s.0 == at);
                let value = match switch {
                    Some(&(_, up)) => f32::from(u8::from(up)),
                    None => bench.fit(knob, random() as f32),
                };
                values[knob] = value;
                moved = Bench::with(&moved, knob, value);
            }
        }
        let Some(real) = voice(&mut bench, &moved)? else {
            check += 1;
            continue;
        };
        let alike = |x: &Audio| likeness([&x[0], &x[1]], [&real[0], &real[1]], RATE);
        // One that is hardly heard is copied by doing nothing: it says little of the map.
        if spare > 0 && alike(&still) > 0.97 {
            spare -= 1;
            continue;
        }
        check += 1;
        let mut ours = [melody.clone(), melody.clone()];
        let [left, right] = &mut ours;
        let mut own = Equalized::new(map.clone(), &values, RATE as f32);
        own.process(left, right, CONTEXT);
        report.map.push(alike(&ours));
        report.untouched.push(alike(&still));
        let names = moved
            .iter()
            .map(|(k, v)| format!("{} {v:.2}", listed[*k].name));
        report.notes.push(names.collect::<Vec<_>>().join(", "));
    }
    report.left = std::mem::take(&mut bench.why);
    map.likeness = mean(&report.map);
    if map.likeness < LEAST {
        return Err(format!(
            "Hace más que ecualizar, y la copia solo se parecería {:.0}%",
            100.0 * map.likeness
        ));
    }
    Ok((map, report))
}

const CONTEXT: ProcessContext = ProcessContext {
    sample_rate: RATE as f32,
    tempo_bpm: 120.0,
    start_beat: 0.0,
    playing: false,
};

/// `x` through what gave `click` from a click of `level`, whatever that is, as long as it does the same to every sound.
fn through(click: &Audio, level: f32, x: &[f32]) -> Audio {
    let size = (x.len() + click[0].len()).next_power_of_two();
    let of = |x: &[f32]| {
        let mut x: Vec<f64> = x.iter().map(|&x| f64::from(x)).collect();
        x.resize(size, 0.0);
        x
    };
    let (mut re, mut im) = (of(&click[0]), of(&click[1]));
    let (mut a, mut b) = (of(x), vec![0.0; size]);
    fft(&mut re, &mut im);
    fft(&mut a, &mut b);
    for i in 0..size {
        (re[i], im[i]) = (re[i] * a[i] - im[i] * b[i], re[i] * b[i] + im[i] * a[i]);
    }
    // Back: the inverse is the forward one with its parts swapped.
    fft(&mut im, &mut re);
    let by = 1.0 / (size as f64 * f64::from(level));
    [re, im].map(|side| side[..x.len()].iter().map(|x| (x * by) as f32).collect())
}

/// Whether turning the knobs `b` changes what turning `a` the same way does. `None`: the plugin is gone.
fn same_laws(a: &[usize], b: &[usize], bench: &mut Bench) -> Option<bool> {
    let mut random = crate::automap_make::dice(0x51ED_270B);
    let mut last: Option<[Curve; 2]> = None;
    let mut misses = 0;
    for _ in 0..12 {
        let at: Vec<f32> = a.iter().map(|_| 0.1 + 0.8 * random() as f32).collect();
        let [one, other] = [a, b].map(|knobs| {
            let on = a.iter().zip(&at).map(|(&k, &v)| bench.fit(k, v));
            let moved: Moved = knobs.iter().copied().zip(on).collect();
            bench.hear(&moved)
        });
        let now = match (one, other) {
            (Ok(one), Ok(other)) => [one, other],
            (Err(Fail::Stop), _) | (_, Err(Fail::Stop)) => return None,
            _ => continue,
        };
        // Pairs apart from each other, so that one ringing setting is one miss.
        if let Some(was) = last.take() {
            let [one, other] = [0, 1].map(|i| {
                let low = |c: &Curve, p: usize| c[p].max(-60.0);
                (0..POINTS)
                    .map(|p| low(&now[i], p) - low(&was[i], p))
                    .collect()
            });
            let off = apart(&one, &other);
            misses += usize::from(off > 1.0);
            // A narrow one still rings from before: one that is a little off says nothing.
            if misses > 1 || off > 8.0 {
                return Some(false);
            }
        } else {
            last = Some(now);
        }
    }
    Some(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn knob(name: &str, value: f32, steps: u32) -> Listed {
        Listed {
            name: name.into(),
            value,
            steps,
            texts: Vec::new(),
            skip: false,
        }
    }

    /// A bell of `db` at `hz`, `q` wide, over `x`.
    fn cut(x: &mut [f32], hz: f64) {
        let by = (-std::f64::consts::TAU * hz / f64::from(RATE)).exp();
        let mut low = 0.0;
        for x in x {
            low = f64::from(*x) * (1.0 - by) + low * by;
            *x -= low as f32;
        }
    }

    fn bell(x: &mut [f32], hz: f64, db: f64, q: f64) {
        let a = 10f64.powf(db / 40.0);
        let (sin, cos) = (std::f64::consts::TAU * hz / f64::from(RATE)).sin_cos();
        let alpha = sin / (2.0 * q);
        let (b0, b1, b2) = (1.0 + alpha * a, -2.0 * cos, 1.0 - alpha * a);
        let (a0, a1, a2) = (1.0 + alpha / a, -2.0 * cos, 1.0 - alpha / a);
        let (mut s1, mut s2) = (0.0, 0.0);
        for x in x {
            let x0 = f64::from(*x);
            let y = (b0 * x0 + s1) / a0;
            s1 = b1 * x0 - a1 * y + s2;
            s2 = b2 * x0 - a2 * y;
            *x = y as f32;
        }
    }

    /// What is wrong with it, beside its bands.
    #[derive(Clone, Copy, PartialEq)]
    enum Also {
        Nothing,
        Drive,
        /// Each band has a solo, a compressor and a side of its own; and there is a drive, off.
        Everything,
    }

    const OWN: usize = 10;

    /// Two bells, notches or low cuts, each used and enabled or not, with its gain at 0 dB.
    fn play(moved: &[(usize, f32)], feed: Feed, also: Also) -> Audio {
        let mut values: Vec<f32> = listed(also).iter().map(|k| k.value).collect();
        for &(i, v) in moved {
            values[i] = v;
        }
        let click = |level| {
            let mut x = vec![0.0; 16_384];
            x[0] = level;
            x
        };
        let mut sides = match feed {
            Feed::Voice => [crate::autotune_map::melody(), crate::autotune_map::melody()],
            Feed::Click(level) => [click(level), click(level)],
            Feed::Left(level) => [click(level), click(0.0)],
            Feed::Stairs => std::array::from_fn(|_| crate::levelmap::stairs()),
            Feed::Sung => std::array::from_fn(|_| crate::levelmap::sung()),
            Feed::Long(_) | Feed::Hum => unreachable!("an echo's"),
        };
        let bands: Vec<&[f32]> = values[..2 * OWN].chunks(OWN).collect();
        // Its speakers are both, or some that are not there.
        let on = |b: &&[f32]| b[0] >= 0.5 && b[1] >= 0.5 && (b[9] < 0.1 || b[9] > 0.9);
        let solo = bands.iter().any(|b| on(b) && b[5] >= 0.5);
        for band in bands
            .iter()
            .copied()
            .filter(on)
            .filter(|b| !solo || b[5] >= 0.5)
        {
            let v = |i: usize| f64::from(band[i]);
            // Alone, a band is heard by what it works on.
            if v(5) >= 0.5 {
                let at = 40.0 * 300f64.powf(v(2));
                sides.iter_mut().for_each(|x| cut(x, 0.5 * at));
            }
            let level = sides[0].iter().map(|x| x * x).sum::<f32>() / sides[0].len() as f32;
            // Its gain follows the level, and only on the left where it is told so.
            let squeeze = 30.0 * v(6) * f64::from((level.sqrt() / 0.03).min(1.0));
            let db = 36.0 * v(3) - 18.0 - squeeze;
            let only = if v(7) > 0.5 { 1 } else { 2 };
            for x in &mut sides[..only] {
                // A cut so steep that a voice is hardly left.
                if v(8) > 0.75 {
                    (0..6).for_each(|_| cut(x, 40.0 * 300f64.powf(v(2))));
                    continue;
                }
                let db = if v(8) > 0.25 { -40.0 } else { db };
                bell(x, 40.0 * 300f64.powf(v(2)), db, 0.4 * 10f64.powf(v(4)));
            }
        }
        let drive = if also == Also::Drive {
            3.0
        } else {
            4.0 * values[2 * OWN]
        };
        if drive > 0.0 {
            (sides.iter_mut().flatten()).for_each(|x| *x = (drive * *x).tanh() / drive);
        }
        sides
    }

    fn listed(also: Also) -> Vec<Listed> {
        let band = |n: usize, hz: f32| {
            [
                ("Used", 0.0, 1),
                ("Enabled", 1.0, 1),
                ("Freq", hz, 0),
                ("Gain", 0.5, 0),
                ("Q", 0.5, 0),
                ("Solo", 0.0, 1),
                ("Dynamics", 0.0, 0),
                ("Left", 0.0, 1),
                ("Shape", 0.0, 2),
                ("Speakers", 0.0, 5),
            ]
            .map(|(name, value, steps)| {
                let mut knob = knob(&format!("Band {n} {name}"), value, steps);
                knob.skip = also != Also::Everything
                    && ["Solo", "Dynamics", "Left", "Speakers"].contains(&name);
                knob
            })
        };
        let mut all = [band(1, 0.4), band(2, 0.7)].concat();
        all.push(Listed {
            skip: also != Also::Everything,
            ..knob("Character", 0.0, 0)
        });
        all
    }

    /// Bands that are not used, at 0 dB, are found, each knob is mapped, and the second is known for the first.
    fn mapped(also: Also) {
        let mut through = |moved: &[(usize, f32)], feed| Ok(play(moved, feed, also));
        let (map, report) = make("Eq", &listed(also), &mut through, &mut |_, _| {}).unwrap();
        assert_eq!(map.bands.len(), 2);
        let names: Vec<&str> = map.knobs.iter().map(|k| k.name.as_str()).collect();
        assert_eq!(names.len(), 12, "{names:?}");
        assert_eq!(map.bands[0].switches.len(), 2);
        assert_eq!(map.bands[1].like, Some(0));
        assert!(map.likeness > 0.95, "{} {report:?}", map.likeness);
        match also {
            Also::Everything => {
                let missing = [
                    "Band Dynamics",
                    "Band Left",
                    "Band Solo",
                    "Band Speakers",
                    "Character",
                ];
                assert_eq!(map.missing, missing);
            }
            _ => assert!(map.missing.is_empty(), "{:?}", map.missing),
        }

        let read = Map::read(&map.write().unwrap()).unwrap();
        assert_eq!(read, map);
        assert!(Map::read(&map.write().unwrap()[..40]).is_none());
        // Turning one of its knobs has to use it; whether it is enabled is left alone.
        assert_eq!(map.asleep(3), [(0, 1.0)]);
        assert!(map.asleep(0).is_empty());
        // Not used, or not enabled, a band's knobs do nothing.
        for (used, enabled) in [(0.0, 1.0), (1.0, 0.0), (0.0, 0.0)] {
            let mut values = map.stands.clone();
            (values[0], values[1], values[3]) = (used, enabled, 1.0);
            assert!(apart(&map.curve(&values), &map.base) < 0.05);
        }
    }

    #[test]
    fn an_equalizer_is_mapped_with_its_bands_off() {
        mapped(Also::Nothing);
    }

    #[test]
    fn what_is_more_than_equalizing_is_left_out() {
        mapped(Also::Everything);
    }

    /// One whose bands move with the sound keeps moving in the copy, though its switch says the opposite of what it does.
    #[test]
    fn a_dynamic_equalizer_moves() {
        let texts = |f: &dyn Fn(f32) -> String| (0..=100).map(|i| f(i as f32 / 100.0)).collect();
        let knobs: Vec<Listed> = [
            ("Used", 0.0, 1, vec!["Unused".into(), "Used".into()]),
            (
                "Frequency",
                0.5,
                0,
                texts(&|v| format!("{:.1} Hz", 40.0 * 300f32.powf(v))),
            ),
            (
                "Gain",
                0.5,
                0,
                texts(&|v| format!("{:.2} dB", 60.0 * v - 30.0)),
            ),
            (
                "Q",
                0.5,
                0,
                texts(&|v| format!("{:.3}", 0.1 * 100f32.powf(v))),
            ),
            (
                "Dynamic Range",
                0.5,
                0,
                texts(&|v| format!("{:.2} dB", 60.0 * v - 30.0)),
            ),
            (
                "Threshold",
                0.6,
                0,
                texts(&|v| format!("{:.1} dB", 80.0 * v - 80.0)),
            ),
            (
                "Dynamics Auto",
                1.0,
                1,
                vec!["Auto".into(), "Manual".into()],
            ),
        ]
        .into_iter()
        .map(|(name, value, steps, texts)| Listed {
            texts,
            ..knob(&format!("Band 1 {name}"), value, steps)
        })
        .collect();
        let of: Vec<_> = (knobs.iter().enumerate())
            .map(|(i, k)| (i, k.name.trim_start_matches("Band 1 "), &k.texts[..]))
            .collect();
        let mut band = eq_dynamics::find(&of).unwrap();
        assert_eq!(band.auto, Some((6, false)));
        band.auto = Some((6, true));
        let stands: Vec<f32> = knobs.iter().map(|k| k.value).collect();
        let mut play = |moved: &[(usize, f32)], feed: Feed| {
            let mut v = stands.clone();
            moved.iter().for_each(|&(i, x)| v[i] = x);
            let click = |level| {
                (0..16_384)
                    .map(|i| if i == 0 { level } else { 0.0 })
                    .collect()
            };
            let mut x: Audio = match feed {
                Feed::Voice => [crate::autotune_map::melody(), crate::autotune_map::melody()],
                Feed::Click(level) => [click(level), click(level)],
                Feed::Left(level) => [click(level), click(0.0)],
                Feed::Stairs => std::array::from_fn(|_| crate::levelmap::stairs()),
                Feed::Sung => std::array::from_fn(|_| crate::levelmap::sung()),
                Feed::Long(_) | Feed::Hum => unreachable!("an echo's"),
            };
            let mut dynamics = Dynamics::default();
            dynamics.turn(std::slice::from_ref(&band), &v, RATE as f32);
            let [left, right] = &mut x;
            dynamics.process(left, right, RATE as f32);
            if v[0] >= 0.5 {
                let (hz, db) = (
                    40.0 * 300f64.powf(v[1].into()),
                    60.0 * f64::from(v[2]) - 30.0,
                );
                let q = 0.1 * 100f64.powf(v[3].into());
                x.iter_mut().for_each(|x| bell(x, hz, db, q));
            }
            Ok(x)
        };
        let (map, _) = make("Moves", &knobs, &mut play, &mut |_, _| {}).unwrap();
        assert_eq!(map.dynamics.len(), 1, "missing {:?}", map.missing);
        assert_eq!(map.dynamics[0].auto, Some((6, true)));
        assert!(map.missing.is_empty(), "{:?}", map.missing);
        assert!(map.knobs.iter().any(|k| k.name == "Band 1 Threshold"));
    }

    #[test]
    fn a_distortion_is_no_equalizer() {
        let mut through = |moved: &[(usize, f32)], feed| Ok(play(moved, feed, Also::Drive));
        let why = make("Drive", &listed(Also::Drive), &mut through, &mut |_, _| {}).unwrap_err();
        assert!(why.contains("fuerte"), "{why}");
    }

    /// The filter plays the curve, a turned knob is heard soon after, and silence stays so.
    #[test]
    fn the_curve_is_played() {
        let map = Map {
            stands: vec![0.0],
            base: vec![0.0; POINTS],
            bands: vec![Band {
                knobs: vec![0],
                tables: vec![Table {
                    axes: vec![Axis {
                        knob: 0,
                        values: vec![0.0, 1.0],
                        stepped: false,
                        slides: Vec::new(),
                    }],
                    ..Table::default()
                }],
                ..Band::default()
            }],
            curves: [vec![0; POINTS], vec![602; POINTS]].concat(),
            ..Map::default()
        };
        let mut eq = Equalized::new(map, &[0.0], 44_100.0);
        let sine: Vec<f32> = (0..44_100).map(|i| 0.25 * (i as f32 * 0.1).sin()).collect();
        let (mut left, mut right) = (sine.clone(), vec![0.0; sine.len()]);
        let (first, rest) = left.split_at_mut(20_000);
        let (own, other) = right.split_at_mut(20_000);
        eq.process(first, own, CONTEXT);
        eq.set_parameter(1, 1.0);
        eq.process(rest, other, CONTEXT);
        for (i, gain) in [(15_000, 1.0), (30_000, 2.0)] {
            for i in i..i + 100 {
                assert!((left[i] - gain * sine[i - PART]).abs() < 2e-3, "{i}");
                assert!(right[i].abs() < 1e-4);
            }
        }
    }
}
