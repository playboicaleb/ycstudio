//! What a dynamic equalizer's bands do over their curves: each listens to its own part of the sound and moves its gain,
//! by its range at most, once that is louder than its threshold.
//!
//! The laws are those of a real one, measured with tones: the gain it moves by is the dB over the threshold, with a soft
//! knee as wide as the range is long; it comes and goes with one time each, the way back smoothed twice.

use serde::{Deserialize, Serialize};

/// The knobs of a band's dynamics, and of what they move, as the plugin lists them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Band {
    pub hz: Scale,
    pub gain: Scale,
    pub q: Scale,
    /// The list of its shapes; what a shape is called says what it does.
    pub shape: Option<usize>,
    pub shapes: Vec<String>,
    pub range: Scale,
    pub threshold: Scale,
    /// 0 to 1, slower as it is turned up.
    pub attack: Option<usize>,
    pub release: Option<usize>,
    /// Knobs that have to stand on this side of the middle for any of it.
    pub switches: Vec<(usize, bool)>,
    /// On this side of the middle the threshold finds its place by itself.
    pub auto: Option<(usize, bool)>,
}

/// A knob, and what it is worth at positions evenly spread over its turn.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Scale {
    pub knob: usize,
    pub worth: Vec<f32>,
}

impl Scale {
    fn at(&self, values: &[f32]) -> f32 {
        let value = values.get(self.knob).copied().unwrap_or_default();
        along(&self.worth, value)
    }
}

impl Scale {
    /// Where it is worth closest to `worth`.
    pub(crate) fn near(&self, worth: f32) -> f32 {
        let far = |i: &usize| (self.worth[*i] - worth).abs();
        let at = (0..self.worth.len()).min_by(|a, b| far(a).total_cmp(&far(b)));
        at.unwrap_or(0) as f32 / (self.worth.len().max(2) - 1) as f32
    }
}

/// `points`, evenly spread over 0 to 1, at `at`.
fn along(points: &[f32], at: f32) -> f32 {
    let Some(last) = points.len().checked_sub(1) else {
        return 0.0;
    };
    let at = at.clamp(0.0, 1.0) * last as f32;
    let (i, t) = (at as usize, at.fract());
    points[i] + (points[(i + 1).min(last)] - points[i]) * t
}

/// The number a plugin shows, in Hz where it is a frequency.
fn number(text: &str) -> Option<f32> {
    let text = text.trim().to_lowercase();
    let end = (text.char_indices())
        .find(|(i, c)| !(c.is_ascii_digit() || *c == '.' || (*i == 0 && matches!(c, '-' | '+'))))
        .map_or(text.len(), |(i, _)| i);
    let value: f32 = text[..end].trim_start_matches('+').parse().ok()?;
    let kilo = text[end..].trim_start().starts_with('k');
    Some(if kilo { 1000.0 * value } else { value })
}

/// What `knob` shows over its turn; `None` where most of it is no number.
fn scale(knob: usize, texts: &[String]) -> Option<Scale> {
    let read: Vec<Option<f32>> = texts.iter().map(|t| number(t)).collect();
    if read.len() < 5 || 5 * read.iter().flatten().count() < 4 * read.len() {
        return None;
    }
    let mut last = *read.iter().flatten().next()?;
    let mut worth = Vec::with_capacity(read.len());
    for x in read {
        last = x.unwrap_or(last);
        worth.push(last);
    }
    Some(Scale { knob, worth })
}

/// The dynamics of the band with these `knobs`: each its place in the list, its name without the band's number, what it
/// shows over its turn. `None` where it has none that can be told by its names.
pub fn find(knobs: &[(usize, &str, &[String])]) -> Option<Band> {
    let named = |word: &str| {
        knobs.iter().find(|k| {
            let name = k.1.to_lowercase();
            let mut words = name.split_whitespace();
            let is = |w: &str| w == word || (word.len() > 1 && w.starts_with(word));
            !name.contains("side") && words.any(is)
        })
    };
    let worth = |word: &str| named(word).and_then(|k| scale(k.0, k.2));
    // Which side of a switch says `word`.
    let side = |texts: &[String], word: &str| {
        let ends = [texts.first()?, texts.last()?].map(|t| t.to_lowercase());
        (ends[0].contains(word) != ends[1].contains(word)).then(|| ends[1].contains(word))
    };
    let range = worth("range")?;
    // One that goes both ways from nothing.
    let (least, most) =
        (range.worth.iter()).fold((0.0f32, 0.0f32), |m, x| (m.0.min(*x), m.1.max(*x)));
    if least > -3.0 || most < 3.0 {
        return None;
    }
    let shape = (named("shape").or_else(|| named("type"))).filter(|k| k.2.len() > 2);
    let mut switches = Vec::new();
    for word in ["used", "enabled"] {
        for k in knobs.iter().filter(|k| k.1.to_lowercase().ends_with(word)) {
            let other = ["spectral", "side"];
            if k.2.len() == 2 && !other.iter().any(|o| k.1.to_lowercase().contains(o)) {
                switches.push((k.0, true));
            }
        }
    }
    Some(Band {
        hz: worth("freq")?,
        gain: worth("gain")?,
        q: worth("q").filter(|q| q.worth.iter().all(|x| *x > 0.0))?,
        shape: shape.map(|k| k.0),
        shapes: shape.map(|k| k.2.to_vec()).unwrap_or_default(),
        range,
        threshold: worth("threshold")?,
        attack: named("attack").map(|k| k.0),
        release: named("release").map(|k| k.0),
        switches,
        auto: named("auto").and_then(|k| Some((k.0, side(k.2, "auto")?))),
    })
}

/// Milliseconds of the way in, and of the two of the way back, over the turn of their knobs.
const ATTACK: [f32; 5] = [0.3, 1.0, 3.56, 13.0, 38.7];
const RELEASE: [f32; 5] = [111.4, 147.5, 242.6, 369.6, 614.1];
const AFTER: [f32; 5] = [9.5, 17.9, 50.9, 97.1, 186.8];
/// How far to each side of the threshold the knee goes, dB, for ranges of 0, 6, ... 30 dB.
const KNEE: [f32; 6] = [0.5, 3.57, 5.33, 9.53, 15.5, 22.96];
/// The most it moves a gain by, dB, and the lowest threshold it keeps to.
const MOST: f32 = 30.0;
const LOWEST: f32 = -72.0;
/// A threshold that finds its place by itself stands this far under full scale, and the range under that.
const ITSELF: f32 = -40.0;
/// Samples between two moves of its gain.
const STEP: usize = 16;
/// It holds the loudest of this many steps: a low tone's own swing is no change.
const HOLD: usize = 24;

/// How many dB it moves by with the sound `over` dB over the threshold.
fn moves(over: f32, range: f32) -> f32 {
    let knee = along(&KNEE, range.abs() / MOST);
    let by = match over {
        x if x >= knee => x,
        x if x <= -knee => 0.0,
        x => (x + knee).powi(2) / (4.0 * knee),
    };
    by.min(range.abs()).copysign(range)
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Bell,
    Low,
    High,
}

/// Two poles and two zeros, on both sides.
#[derive(Clone, Copy, Debug, Default)]
struct Two {
    b: [f32; 3],
    a: [f32; 2],
    past: [[f32; 2]; 2],
}

impl Two {
    fn set(&mut self, b: [f32; 3], a: [f32; 3]) {
        self.b = b.map(|x| x / a[0]);
        self.a = [a[1] / a[0], a[2] / a[0]];
    }

    fn run(&mut self, side: usize, x: f32) -> f32 {
        let past = &mut self.past[side];
        let y = self.b[0] * x + past[0];
        past[0] = self.b[1] * x - self.a[0] * y + past[1];
        past[1] = self.b[2] * x - self.a[1] * y;
        y
    }

    /// `db` at `hz`.
    fn shape(&mut self, kind: Kind, hz: f32, q: f32, db: f32, rate: f32) {
        let (b, a) = shape(kind, hz, q, db, rate);
        self.set(b, a);
    }
}

fn shape(kind: Kind, hz: f32, q: f32, db: f32, rate: f32) -> ([f32; 3], [f32; 3]) {
    let (sin, cos) = (std::f32::consts::TAU * hz.min(0.49 * rate) / rate).sin_cos();
    let (g, alpha) = (10f32.powf(db / 40.0), sin / (2.0 * q.max(0.02)));
    if kind == Kind::Bell {
        return (
            [1.0 + alpha * g, -2.0 * cos, 1.0 - alpha * g],
            [1.0 + alpha / g, -2.0 * cos, 1.0 - alpha / g],
        );
    }
    // The high one is the low one mirrored.
    let c = if kind == Kind::Low { cos } else { -cos };
    let (up, down, root) = (g + 1.0, g - 1.0, 2.0 * g.sqrt() * alpha);
    let turn = if kind == Kind::Low { 1.0 } else { -1.0 };
    (
        [
            g * (up - down * c + root),
            turn * 2.0 * g * (down - up * c),
            g * (up - down * c - root),
        ],
        [
            up + down * c + root,
            turn * -2.0 * (down + up * c),
            up + down * c - root,
        ],
    )
}

/// What a band's knobs say.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Set {
    kind: Kind,
    hz: f32,
    q: f32,
    gain: f32,
    range: f32,
    threshold: f32,
    /// What is left of the way after a step.
    attack: f32,
    release: f32,
    after: f32,
}

impl Band {
    /// The params that take part in it.
    pub fn knobs(&self) -> impl Iterator<Item = usize> {
        [self.range.knob, self.threshold.knob]
            .into_iter()
            .chain(self.attack)
            .chain(self.release)
            .chain(self.auto.map(|a| a.0))
    }

    fn set(&self, values: &[f32], rate: f32) -> Option<Set> {
        let value = |knob: usize| values.get(knob).copied().unwrap_or_default();
        let stands = |&(knob, up): &(usize, bool)| (value(knob) >= 0.5) == up;
        let range = self.range.at(values);
        if range.abs() < 0.01 || !self.switches.iter().all(stands) {
            return None;
        }
        let called = self.shape.and_then(|s| {
            let last = self.shapes.len().checked_sub(1)?;
            self.shapes.get((value(s) * last as f32).round() as usize)
        });
        let kind = match called.map(|c| c.to_lowercase()) {
            None => Kind::Bell,
            Some(c) if c.contains("bell") || c.contains("peak") => Kind::Bell,
            Some(c) if c.contains("shelf") && c.contains("low") => Kind::Low,
            Some(c) if c.contains("shelf") && c.contains("high") => Kind::High,
            Some(_) => return None,
        };
        // At its end a threshold that has a place of its own for it finds it itself.
        let itself = self.auto.as_ref().is_some_and(stands) || value(self.threshold.knob) > 0.995;
        let threshold = match itself {
            true => ITSELF - range.abs(),
            false => self.threshold.at(values),
        };
        let left = |ms: f32| (-(STEP as f32) / (0.001 * ms * rate)).exp();
        let turn = |knob: Option<usize>| knob.map_or(0.5, value);
        Some(Set {
            kind,
            hz: self.hz.at(values).clamp(10.0, 0.45 * rate),
            q: self.q.at(values),
            gain: self.gain.at(values),
            range,
            threshold: threshold.max(LOWEST),
            attack: left(along(&ATTACK, turn(self.attack))),
            release: left(along(&RELEASE, turn(self.release))),
            after: left(along(&AFTER, turn(self.release))),
        })
    }
}

/// A band while it plays.
#[derive(Clone, Debug)]
struct Voice {
    band: usize,
    set: Set,
    ear: Two,
    /// Takes the band's own gain away and puts it back moved.
    out: [Two; 2],
    held: [f32; HOLD],
    peak: f32,
    at: usize,
    back: f32,
    db: f32,
}

impl Voice {
    fn new(band: usize, set: Set, rate: f32) -> Self {
        let mut new = Self {
            band,
            set,
            ear: Two::default(),
            out: [Two::default(); 2],
            held: [0.0; HOLD],
            peak: 0.0,
            at: 0,
            back: 0.0,
            db: 0.0,
        };
        new.turn(set, rate);
        new
    }

    fn turn(&mut self, set: Set, rate: f32) {
        self.set = set;
        let (sin, cos) = (std::f32::consts::TAU * set.hz / rate).sin_cos();
        let alpha = sin / (2.0 * set.q.max(0.02));
        let a = [1.0 + alpha, -2.0 * cos, 1.0 - alpha];
        self.ear.set(
            match set.kind {
                Kind::Bell => [alpha, 0.0, -alpha],
                Kind::Low => [(1.0 - cos) / 2.0, 1.0 - cos, (1.0 - cos) / 2.0],
                Kind::High => [(1.0 + cos) / 2.0, -1.0 - cos, (1.0 + cos) / 2.0],
            },
            a,
        );
        let (b, a) = shape(set.kind, set.hz, set.q, set.gain, rate);
        self.out[0].set(a, b);
        self.moved(rate);
    }

    fn moved(&mut self, rate: f32) {
        let set = self.set;
        let db = (set.gain + self.db).clamp(-MOST, MOST);
        self.out[1].shape(set.kind, set.hz, set.q, db, rate);
    }

    /// A step's end.
    fn step(&mut self, rate: f32) {
        self.held.rotate_right(1);
        self.held[0] = std::mem::take(&mut self.peak);
        let loud = self.held.iter().fold(1e-6f32, |m, x| m.max(*x));
        let to = moves(20.0 * loud.log10() - self.set.threshold, self.set.range).abs();
        self.back = to.max(to + (self.back - to) * self.set.release);
        let now = self.db.abs();
        let left = match self.back > now {
            true => self.set.attack,
            false => self.set.after,
        };
        let next = (self.back + (now - self.back) * left).copysign(self.set.range);
        if (next - self.db).abs() > 1e-4 {
            self.db = next;
            self.moved(rate);
        }
    }
}

/// The dynamics of all bands, over a sound that goes in to the equalizer.
#[derive(Clone, Debug, Default)]
pub struct Dynamics {
    voices: Vec<Voice>,
}

impl Dynamics {
    /// Follows the plugin's knobs at `values`; what already plays goes on.
    pub fn turn(&mut self, bands: &[Band], values: &[f32], rate: f32) {
        let mut was = std::mem::take(&mut self.voices);
        for (band, set) in
            (bands.iter().enumerate()).filter_map(|(i, b)| Some((i, b.set(values, rate)?)))
        {
            let voice = match was.iter().position(|v| v.band == band) {
                Some(at) => {
                    let mut voice = was.swap_remove(at);
                    if voice.set != set {
                        voice.turn(set, rate);
                    }
                    voice
                }
                None => Voice::new(band, set, rate),
            };
            self.voices.push(voice);
        }
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], rate: f32) {
        for voice in &mut self.voices {
            let still = voice.set.gain == 0.0;
            for (l, r) in left.iter_mut().zip(right.iter_mut()) {
                let heard = [voice.ear.run(0, *l), voice.ear.run(1, *r)];
                voice.peak = voice.peak.max(heard[0].abs()).max(heard[1].abs());
                for (side, x) in [l, r].into_iter().enumerate() {
                    if !still {
                        *x = voice.out[0].run(side, *x);
                    }
                    *x = voice.out[1].run(side, *x);
                }
                voice.at += 1;
                if voice.at == STEP {
                    voice.at = 0;
                    voice.step(rate);
                }
            }
        }
    }

    pub fn reset(&mut self) {
        self.voices.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tone's level, moved by as much as the real one moved it.
    #[test]
    fn a_tone_moves_as_the_real_one_did() {
        for (range, over, by) in [
            (-18.0, -6.0, -0.3),
            (-18.0, 0.0, -2.4),
            (-18.0, 8.0, -8.0),
            (-18.0, 30.0, -18.0),
            (12.0, 2.0, 2.5),
            (6.0, 2.0, 2.1),
            (30.0, 2.0, 6.8),
        ] {
            assert!((moves(over, range) - by).abs() < 0.2, "{over} {range}");
        }
        let set = |range: f32| Set {
            kind: Kind::Bell,
            hz: 1000.0,
            q: 1.0,
            gain: 0.0,
            range,
            threshold: -30.0,
            attack: 0.9,
            release: 0.99,
            after: 0.99,
        };
        let mut all = Dynamics {
            voices: vec![Voice::new(0, set(-18.0), 48_000.0)],
        };
        let tone = |i: usize| (std::f32::consts::TAU * 1000.0 * i as f32 / 48_000.0).sin();
        let mut x: Vec<f32> = (0..48_000).map(|i| 0.126 * tone(i)).collect();
        let mut y = x.clone();
        all.process(&mut x, &mut y, 48_000.0);
        let peak = x[40_000..].iter().fold(0.0f32, |m, x| m.max(x.abs()));
        let by = 20.0 * (peak / 0.126).log10();
        assert!((by + 12.0).abs() < 0.5, "{by}");
    }
}
