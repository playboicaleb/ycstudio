//! Reverbs, delays and saturators mapped from outside, and played where they cannot run.
//!
//! What one does is a curve the sound is bent by, and what one sample of sound leaves behind it for the next three
//! seconds: the sound itself, its echoes and its tail. Both are recorded once, where the plugin does the most. Each knob is
//! then what it does to them: how much louder or softer each part of the tail gets, in time and in pitch, how far its
//! echoes move, and how hard the curve is driven. In dB, so that knobs turned together add up.

use serde::{Deserialize, Serialize};

use crate::automap_make::{Audio, Fail};
use crate::autotune_map::{Listed, RATE};
use crate::eqmap::{Feed, Play, Report};
use crate::levelmap::{LEAST_ALIKE, spoiled, sung};
use crate::multisample::likeness;
use crate::slicer::fft;
use crate::{ExternalEffect, ProcessContext};

/// Starts a map's bytes in a module's data; its JSON follows, and the recording.
pub const MAGIC: &[u8] = b"YCECHO01";

/// How long what it leaves behind is listened to, in frames.
pub const LONG: usize = 3 * RATE as usize;
const MS: usize = RATE as usize / 1000;

/// Where each stretch of the tail starts, ms: the first is the sound itself.
const EDGES: [usize; 13] = [0, 4, 12, 25, 45, 80, 140, 230, 370, 600, 1000, 1600, 2300];
const TIMES: usize = EDGES.len();
/// The pitches they are told in, Hz.
const TONES: usize = 8;
const LOWEST: f32 = 90.0;
/// Octaves from one to the next.
const APART: f32 = 1.0;
const CELLS: usize = TIMES * TONES;

/// Most a knob makes a part louder or softer, dB.
const MOST_DB: f32 = 60.0;
/// The most steps of a list that are each recorded.
const OWN: usize = 6;
/// How many overtones tell a stretch of the curve.
const TURNS: usize = 24;
/// Points of the curve on each side of nothing, and how far it goes down, in tens.
const GRID: usize = 32;
const DEEP: f32 = 3.0;

/// What a knob does where it stands.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub at: f32,
    /// Tenths of dB on each part, by time and then by pitch; of the left and of the right.
    pub db: [Vec<i16>; 2],
    /// How many octaves later the echoes come, on each side.
    pub later: [f32; 2],
    /// And how many frames more, all of what comes after the sound itself.
    #[serde(default)]
    pub after: [f32; 2],
    /// dB more into the curve.
    pub drive: f32,
    /// A curve of its own, where it is a list's.
    pub curve: Option<Vec<f32>>,
    /// The recording it has of its own, where it is a list's: an algorithm is no louder or softer part of another.
    #[serde(default)]
    pub tail: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Link {
    /// One that did not add up with the others has a single point: what it does where it stood.
    pub knob: usize,
    pub name: String,
    pub texts: Vec<String>,
    pub stepped: bool,
    pub points: Vec<Point>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Map {
    pub plugin: String,
    pub links: Vec<Link>,
    /// Where all its knobs stood.
    pub stands: Vec<f32>,
    /// What comes out for what goes in ([`bent`]); empty where it bends nothing.
    pub curve: Vec<f32>,
    /// The left hears the left only, and the right the right; or both hear both.
    pub apart: bool,
    pub missing: Vec<String>,
    /// The share of what the plugin does that the copy does too.
    pub likeness: f32,
    /// How many are recorded.
    pub recorded: usize,
    /// What was recorded: where its knobs stood then, and what its [`Point::tail`]s are.
    #[serde(skip)]
    pub tails: Vec<Audio>,
}

/// Everything the knobs do together.
#[derive(Clone, Debug, PartialEq)]
struct Now {
    db: [Vec<f32>; 2],
    later: [f32; 2],
    after: [f32; 2],
    drive: f32,
    curve: Option<Vec<f32>>,
    tail: usize,
}

impl Default for Now {
    fn default() -> Self {
        Self {
            db: [vec![0.0; CELLS], vec![0.0; CELLS]],
            later: [0.0; 2],
            after: [0.0; 2],
            drive: 0.0,
            curve: None,
            tail: 0,
        }
    }
}

impl Link {
    fn at(&self, value: f32, out: &mut Now) {
        let last = self.points.len() - 1;
        let after = (self.points.iter().position(|p| p.at >= value)).unwrap_or(last);
        let (a, b) = (&self.points[after.saturating_sub(1)], &self.points[after]);
        let t = match b.at > a.at {
            true => ((value - a.at) / (b.at - a.at)).clamp(0.0, 1.0),
            false => 1.0,
        };
        let t = if self.stepped { t.round() } else { t };
        for side in 0..2 {
            for ((out, a), b) in out.db[side].iter_mut().zip(&a.db[side]).zip(&b.db[side]) {
                let (a, b) = (0.1 * f32::from(*a), 0.1 * f32::from(*b));
                // What is gone at one end comes in as loud as it is, not as its dB.
                *out += match (a - b).abs() > 20.0 {
                    true => 20.0 * (db(a) + (db(b) - db(a)) * t).max(1e-4).log10(),
                    false => a + (b - a) * t,
                };
            }
            out.after[side] += a.after[side] + (b.after[side] - a.after[side]) * t;
            let (a, b) = (a.later[side].exp2(), b.later[side].exp2());
            out.later[side] += (a + (b - a) * t).log2();
        }
        out.drive += a.drive + (b.drive - a.drive) * t;
        if let (Some(a), Some(b)) = (&a.curve, &b.curve) {
            out.curve = Some(a.iter().zip(b).map(|(a, b)| a + (b - a) * t).collect());
        }
        if let Some(tail) = (if t < 0.5 { a } else { b }).tail {
            out.tail = tail;
        }
    }
}

fn db(db: f32) -> f32 {
    10f32.powf(0.05 * db)
}

/// Frames that share a loudness in what is kept.
const SHARE: usize = 32;

impl Map {
    /// The knobs that do something in the copy.
    pub fn turning(&self) -> impl Iterator<Item = &Link> {
        self.links.iter().filter(|l| l.points.len() > 1)
    }

    fn now(&self, values: &[f32]) -> Now {
        let mut now = Now::default();
        for link in &self.links {
            if let Some(value) = values.get(link.knob) {
                link.at(*value, &mut now);
            }
        }
        for x in now.db.iter_mut().flatten() {
            *x = x.clamp(-2.0 * MOST_DB, MOST_DB);
        }
        now
    }

    pub fn write(&self) -> Option<Vec<u8>> {
        let json = serde_json::to_vec(self).ok()?;
        let mut out = MAGIC.to_vec();
        out.extend((json.len() as u32).to_le_bytes());
        out.extend(json);
        for side in self.tails.iter().flatten() {
            out.extend((side.len() as u32).to_le_bytes());
            // Eight bits beside the loudest of each few: half a dB is a step of that.
            for some in side.chunks(SHARE) {
                let most = some.iter().fold(0.0f32, |m, x| m.max(x.abs()));
                let step = (2.0 * 20.0 * most.max(1e-6).log10() + 1.0).ceil();
                let step = (step + 240.0).clamp(0.0, 255.0);
                out.push(step as u8);
                let by = 127.0 / db(0.5 * (step - 240.0));
                let small = |x: &f32| (x * by).round().clamp(-127.0, 127.0) as i8;
                out.extend(some.iter().map(|x| small(x) as u8));
            }
        }
        Some(out)
    }

    /// Only the JSON: the knobs and how alike it is.
    pub fn head(bytes: &[u8]) -> Option<(Self, &[u8])> {
        let (size, rest) = bytes.strip_prefix(MAGIC)?.split_first_chunk::<4>()?;
        let (json, tail) = rest.split_at_checked(u32::from_le_bytes(*size) as usize)?;
        let map: Self = serde_json::from_slice(json).ok()?;
        let whole = |l: &Link| {
            let full = |p: &Point| {
                p.db.iter().all(|side| side.len() == CELLS)
                    && p.tail.is_none_or(|t| t < map.recorded)
            };
            !l.points.is_empty() && l.points.iter().all(full)
        };
        let recorded = (1..=OWN + 2).contains(&map.recorded);
        (recorded && map.links.iter().all(whole)).then_some((map, tail))
    }

    pub fn read(bytes: &[u8]) -> Option<Self> {
        let (mut map, mut rest) = Self::head(bytes)?;
        map.tails = vec![Audio::default(); map.recorded];
        for side in map.tails.iter_mut().flatten() {
            let (size, all) = rest.split_first_chunk::<4>()?;
            let size = u32::from_le_bytes(*size) as usize;
            if size > LONG {
                return None;
            }
            let (own, after) = all.split_at_checked(size + size.div_ceil(SHARE))?;
            for some in own.chunks(SHARE + 1) {
                let by = db(0.5 * (f32::from(some[0]) - 240.0)) / 127.0;
                side.extend(some[1..].iter().map(|x| f32::from(*x as i8) * by));
            }
            rest = after;
        }
        Some(map)
    }
}

/// Which parts frame `at` is between, and how far to the second.
fn part_of(at: f32) -> (usize, usize, f32) {
    let ms = at / MS as f32;
    let next = EDGES.iter().position(|&e| e as f32 > ms).unwrap_or(TIMES);
    let own = next - 1;
    // The sound itself does not run into its echoes.
    if own == 0 {
        return (0, 0, 0.0);
    }
    let middle = |i: usize| {
        let end = EDGES.get(i + 1).map_or(3000, |e| *e);
        0.5 * (EDGES[i] + end) as f32
    };
    let (a, b) = match ms < middle(own) {
        true => (own.saturating_sub(1).max(1), own),
        false => (own, (own + 1).min(TIMES - 1)),
    };
    let t = match a < b {
        true => ((ms - middle(a)) / (middle(b) - middle(a))).clamp(0.0, 1.0),
        false => 0.0,
    };
    (a, b, t)
}

fn tone_of(hz: f32) -> (usize, f32) {
    let at = ((hz.max(1.0) / LOWEST).log2() / APART).clamp(0.0, (TONES - 1) as f32);
    let low = (at as usize).min(TONES - 2);
    (low, at - low as f32)
}

// ---- Playing ----

/// The first are worked out one by one, then in parts this long, and from [`FAR`] in longer ones.
const PART: usize = 128;
const FAR: usize = 4096;
const WIDE: usize = 2048;
/// Parts of the sound that [`WIDE`] holds.
const TURN: usize = WIDE / PART;

/// Two sides' spectra as they are kept: what is over half is the other half's.
#[derive(Clone, Default)]
struct Bins {
    re: Vec<f32>,
    im: Vec<f32>,
}

impl Bins {
    fn new(size: usize) -> Self {
        Self {
            re: vec![0.0; size + 1],
            im: vec![0.0; size + 1],
        }
    }

    fn add(&mut self, x: &Self, h: &Self) {
        let own = self.re.iter_mut().zip(&mut self.im);
        let of = (x.re.iter().zip(&x.im)).zip(h.re.iter().zip(&h.im));
        for ((re, im), ((xr, xi), (hr, hi))) in own.zip(of) {
            *re += xr * hr - xi * hi;
            *im += xr * hi + xi * hr;
        }
    }
}

/// A sound run through a filter in parts of one size.
struct Stage {
    size: usize,
    /// Of each side, its parts.
    filter: [Vec<Bins>; 2],
    heard: std::collections::VecDeque<[Bins; 2]>,
    sum: [Bins; 2],
    work: [Vec<f64>; 2],
}

impl Stage {
    fn new(size: usize, parts: usize) -> Self {
        let bins = || Bins::new(size);
        let all = || (0..parts).map(|_| bins()).collect();
        Self {
            size,
            filter: [all(), all()],
            heard: (0..parts).map(|_| [bins(), bins()]).collect(),
            sum: [bins(), bins()],
            work: [vec![0.0; 2 * size], vec![0.0; 2 * size]],
        }
    }

    /// Takes the newest two parts of both sides, as one number's two halves.
    fn hear(&mut self, sound: [&[f32]; 2], apart: bool) {
        let Some(mut new) = self.heard.pop_back() else {
            return;
        };
        for (work, sound) in self.work.iter_mut().zip(sound) {
            for (work, x) in work.iter_mut().zip(sound) {
                *work = f64::from(*x);
            }
        }
        let [re, im] = &mut self.work;
        fft(re, im);
        let n = 2 * self.size;
        for k in 0..=self.size {
            let m = (n - k) % n;
            let left = (0.5 * (re[k] + re[m]), 0.5 * (im[k] - im[m]));
            let right = (0.5 * (im[k] + im[m]), 0.5 * (re[m] - re[k]));
            let both = (0.5 * (left.0 + right.0), 0.5 * (left.1 + right.1));
            for (new, own) in new.iter_mut().zip([left, right]) {
                let own = if apart { own } else { both };
                (new.re[k], new.im[k]) = (own.0 as f32, own.1 as f32);
            }
        }
        self.heard.push_front(new);
        for sum in &mut self.sum {
            sum.re.fill(0.0);
            sum.im.fill(0.0);
        }
    }

    /// Works out these of its parts.
    fn work(&mut self, parts: std::ops::Range<usize>) {
        for part in parts {
            let Some(heard) = self.heard.get(part) else {
                return;
            };
            for ((sum, heard), filter) in self.sum.iter_mut().zip(heard).zip(&self.filter) {
                sum.add(heard, &filter[part]);
            }
        }
    }

    /// What comes out of all of them.
    fn say(&mut self, out: [&mut [f32]; 2]) {
        let n = 2 * self.size;
        let [l, r] = &self.sum;
        let [re, im] = &mut self.work;
        // Backwards is forwards with its halves swapped.
        for k in 0..=self.size {
            let m = (n - k) % n;
            (re[k], im[k]) = (f64::from(l.re[k] - r.im[k]), f64::from(l.im[k] + r.re[k]));
            if m != k {
                (re[m], im[m]) = (f64::from(l.re[k] + r.im[k]), f64::from(r.re[k] - l.im[k]));
            }
        }
        fft(im, re);
        for (out, work) in out.into_iter().zip([&*re, &*im]) {
            for (out, x) in out.iter_mut().zip(&work[self.size..]) {
                *out = (x / n as f64) as f32;
            }
        }
    }

    fn silence(&mut self) {
        let quiet = |b: &mut Bins| {
            b.re.fill(0.0);
            b.im.fill(0.0);
        };
        self.heard.iter_mut().flatten().for_each(quiet);
        self.sum.iter_mut().for_each(quiet);
    }
}

/// An echo of its own: nothing is heard before it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Event {
    from: usize,
    to: usize,
}

/// One where it cannot run.
pub struct Echoed {
    map: Map,
    values: Vec<f32>,
    rate: f32,
    now: Now,
    /// The recordings at this rate, and their echoes.
    tails: Vec<(Audio, [Vec<Event>; 2])>,
    /// Its first part, as it is and as it was a part ago.
    first: [Vec<f32>; 2],
    before: Option<[Vec<f32>; 2]>,
    near: Stage,
    far: Stage,
    /// Parts of its filter that are still those of where its knobs were.
    stale: std::ops::Range<usize>,
    moved: bool,
    bend: Bend,
    /// The last sounds, twice over; what comes out of each stage.
    heard: [Vec<f32>; 2],
    long: [Vec<f32>; 2],
    near_out: [Vec<f32>; 2],
    far_out: [Vec<f32>; 2],
    at: usize,
    turn: usize,
}

impl Echoed {
    pub fn new(map: Map, values: &[f32], rate: f32) -> Self {
        let mut all = map.stands.clone();
        for (own, value) in all.iter_mut().zip(values) {
            *own = *value;
        }
        let mut points = map.links.iter().flat_map(|l| &l.points);
        let shifts = points.any(|p| p.after != [0.0; 2]);
        let tails: Vec<(Audio, [Vec<Event>; 2])> = (map.tails.iter())
            .map(|tail| {
                let tail = [0, 1].map(|i| at_rate(&tail[i], rate));
                let mut events = [0, 1].map(|i| events(&tail[i], rate));
                if shifts {
                    // What comes after is moved whole, though it starts before the sound itself is over.
                    let at = (0.001 * EDGES[1] as f32 * rate).ceil() as usize;
                    for side in &mut events {
                        if let Some(i) = side.iter().position(|e| e.from < at && e.to > at) {
                            side.insert(
                                i + 1,
                                Event {
                                    from: at,
                                    ..side[i]
                                },
                            );
                            side[i].to = at;
                        }
                    }
                }
                (tail, events)
            })
            .collect();
        // Echoes that a knob may put later than all that was recorded are let go.
        let sizes = tails.iter().flat_map(|t| &t.0).map(Vec::len);
        let size = sizes.max().unwrap_or(0);
        let later = (map.links.iter())
            .map(|l| {
                let of = l.points.iter().flat_map(|p| p.later);
                of.fold(0.0, f32::max)
            })
            .sum::<f32>();
        let after = (map.links.iter())
            .flat_map(|l| l.points.iter().flat_map(|p| p.after))
            .fold(0.0, f32::max);
        let room = (size as f32 * later.exp2() + after * rate / RATE as f32) as usize;
        let size = room.min((6.0 * rate) as usize).max(size);
        let near = size.min(FAR).saturating_sub(PART).div_ceil(PART);
        let far = size.saturating_sub(FAR).div_ceil(WIDE);
        let now = map.now(&all);
        let sides = |n: usize| [vec![0.0; n], vec![0.0; n]];
        let mut new = Self {
            bend: Bend::new(&map, &now),
            now,
            values: all,
            rate,
            tails,
            first: sides(PART),
            before: None,
            near: Stage::new(PART, near),
            far: Stage::new(WIDE, far),
            stale: 0..0,
            moved: false,
            heard: sides(3 * PART),
            long: sides(2 * WIDE),
            near_out: sides(PART),
            far_out: sides(WIDE),
            at: 0,
            turn: 0,
            map,
        };
        new.fresh();
        new.before = None;
        new
    }

    /// All of its filter, at once.
    fn fresh(&mut self) {
        self.head();
        (0..self.parts()).for_each(|part| self.build(part));
        self.stale = 0..0;
    }

    fn parts(&self) -> usize {
        self.near.filter[0].len() + self.far.filter[0].len()
    }

    /// The first of its filter.
    fn head(&mut self) {
        let [mut left, mut right] = [vec![0.0; 4 * PART], vec![0.0; 4 * PART]];
        for (side, out) in [&mut left, &mut right].into_iter().enumerate() {
            self.cut(side, 0, &mut out[..PART]);
        }
        let mut im = right.iter().map(|x| f64::from(*x)).collect::<Vec<_>>();
        let mut re = left.iter().map(|x| f64::from(*x)).collect::<Vec<_>>();
        fft(&mut re, &mut im);
        self.color(&mut re, &mut im, 0);
        fft(&mut im, &mut re);
        let n = re.len() as f64;
        // What its color puts before the start is let go; it rings a little into the next.
        let new = [re, im].map(|x| x[..PART].iter().map(|x| (x / n) as f32).collect());
        self.before = Some(std::mem::replace(&mut self.first, new));
    }

    /// Part `part` of its filter, near ones first.
    fn build(&mut self, part: usize) {
        let near = self.near.filter[0].len();
        let (size, from) = match part < near {
            true => (PART, PART * (1 + part)),
            false => (WIDE, FAR + WIDE * (part - near)),
        };
        let mut sides = [vec![0.0f32; 2 * size], vec![0.0f32; 2 * size]];
        for (side, out) in sides.iter_mut().enumerate() {
            self.cut(side, from, &mut out[..size]);
        }
        let [mut re, mut im] = sides.map(|s| s.iter().map(|x| f64::from(*x)).collect::<Vec<_>>());
        fft(&mut re, &mut im);
        self.color(&mut re, &mut im, from + size / 2);
        let stage = if part < near {
            &mut self.near
        } else {
            &mut self.far
        };
        let at = if part < near { part } else { part - near };
        let n = 2 * size;
        for k in 0..=size {
            let m = (n - k) % n;
            let [left, right] = &mut stage.filter;
            left[at].re[k] = (0.5 * (re[k] + re[m])) as f32;
            left[at].im[k] = (0.5 * (im[k] - im[m])) as f32;
            right[at].re[k] = (0.5 * (im[k] + im[m])) as f32;
            right[at].im[k] = (0.5 * (re[m] - re[k])) as f32;
        }
    }

    /// The recording from frame `from`, its echoes where the knobs put them.
    fn cut(&self, side: usize, from: usize, out: &mut [f32]) {
        let by = self.now.later[side].exp2();
        let after = self.now.after[side] * self.rate / RATE as f32;
        let (tail, events) = &self.tails[self.now.tail];
        let tail = &tail[side];
        let direct = (0.001 * EDGES[1] as f32 * self.rate) as usize;
        for event in &events[side] {
            let (start, end) = (event.from, event.to);
            let to = match event.from < direct {
                true => start,
                false => (start as f32 * by + after).round().max(0.0) as usize,
            };
            let first = to.max(from);
            let last = (to + end - start).min(from + out.len());
            for i in first..last {
                out[i - from] += tail[start + i - to];
            }
        }
    }

    /// Makes both sides' spectra (one number's two halves) as loud as the knobs say, for what is around frame `at`.
    fn color(&self, re: &mut [f64], im: &mut [f64], at: usize) {
        let n = re.len();
        let scale = RATE as f32 / self.rate;
        let parts = [0, 1].map(|side| {
            let early = at as f32 * scale;
            let early = match early < (EDGES[1] * MS) as f32 {
                true => early,
                false => {
                    let own = (early - self.now.after[side]) / self.now.later[side].exp2();
                    own.max((EDGES[1] * MS) as f32)
                }
            };
            part_of(early)
        });
        let gain = |side: usize, hz: f32| {
            let (a, b, t) = parts[side];
            let (tone, up) = tone_of(hz);
            let of = |time: usize| {
                let of = &self.now.db[side][time * TONES..];
                of[tone] + (of[tone + 1] - of[tone]) * up
            };
            f64::from(db(of(a) + (of(b) - of(a)) * t))
        };
        for k in 0..=n / 2 {
            let m = (n - k) % n;
            let hz = k as f32 * self.rate / n as f32;
            let (l, r) = (gain(0, hz), gain(1, hz));
            let left = (0.5 * (re[k] + re[m]) * l, 0.5 * (im[k] - im[m]) * l);
            let right = (0.5 * (im[k] + im[m]) * r, 0.5 * (re[m] - re[k]) * r);
            (re[k], im[k]) = (left.0 - right.1, left.1 + right.0);
            (re[m], im[m]) = (left.0 + right.1, right.0 - left.1);
        }
    }

    fn step(&mut self) {
        // A part of the filter at a time, so that a knob costs no block more than another.
        for _ in 0..2 {
            if let Some(part) = self.stale.next() {
                self.build(part);
            }
        }
        if self.moved && self.stale.is_empty() {
            self.moved = false;
            let now = self.map.now(&self.values);
            if now != self.now {
                self.now = now;
                self.bend = Bend::new(&self.map, &self.now);
                self.stale = 0..self.parts();
                self.head();
            }
        }
        let apart = self.map.apart;
        let [l, r] = &self.heard;
        self.near.hear([&l[PART..], &r[PART..]], apart);
        self.near.work(0..self.near.heard.len());
        let [l, r] = &mut self.near_out;
        self.near.say([l, r]);
        for (long, heard) in self.long.iter_mut().zip(&self.heard) {
            let at = WIDE + self.turn * PART;
            long[at..at + PART].copy_from_slice(&heard[2 * PART..]);
        }
        // The long ones of the last turn are worked out along this one, and come out in the next.
        if !self.far.heard.is_empty() {
            let parts = self.far.heard.len();
            let some = parts.div_ceil(TURN);
            self.far.work(self.turn * some..(self.turn + 1) * some);
        }
        self.turn += 1;
        if self.turn == TURN {
            self.turn = 0;
            if !self.far.heard.is_empty() {
                let [l, r] = &mut self.far_out;
                self.far.say([l, r]);
                let [l, r] = &self.long;
                self.far.hear([l, r], apart);
            }
            for long in &mut self.long {
                long.copy_within(WIDE.., 0);
            }
        }
        for heard in &mut self.heard {
            heard.copy_within(PART.., 0);
        }
    }
}

impl ExternalEffect for Echoed {
    fn set_parameter(&mut self, index: usize, value: f32) {
        if let Some(v) = index.checked_sub(1).and_then(|i| self.values.get_mut(i))
            && *v != value
        {
            (*v, self.moved) = (value, true);
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], _context: ProcessContext) {
        for (l, r) in left.iter_mut().zip(right) {
            (*l, *r) = (self.bend.run(0, *l), self.bend.run(1, *r));
            let at = 2 * PART + self.at;
            (self.heard[0][at], self.heard[1][at]) = (*l, *r);
            let t = (self.at as f32 + 0.5) / PART as f32;
            for (side, out) in [l, r].into_iter().enumerate() {
                let last = &self.heard[side][at + 1 - PART..=at];
                let run = |h: &[f32]| -> f32 {
                    (h.iter().zip(last.iter().rev())).map(|(h, x)| h * x).sum()
                };
                let now = run(&self.first[side]);
                let first = match &self.before {
                    Some(before) => run(&before[side]) * (1.0 - t) + now * t,
                    None => now,
                };
                *out = first
                    + self.near_out[side][self.at]
                    + self.far_out[side][self.turn * PART + self.at];
            }
            self.at += 1;
            if self.at == PART {
                (self.at, self.before) = (0, None);
                self.step();
            }
        }
    }

    fn reset(&mut self) {
        self.near.silence();
        self.far.silence();
        let sounds = (self.heard.iter_mut().chain(&mut self.long))
            .chain(&mut self.near_out)
            .chain(&mut self.far_out);
        sounds.for_each(|x| x.fill(0.0));
        self.bend.past = [[0.0; 2]; 2];
        (self.at, self.turn) = (0, 0);
    }
}

/// What a sound is bent by.
struct Bend {
    /// What comes out for what goes in, from -1 to 1; nothing where it does not bend.
    curve: Vec<f32>,
    /// The last that went in and came out, of each side: a steady push off the middle is not let through.
    past: [[f32; 2]; 2],
}

const FINE: usize = 1024;

/// Where `x` is in [`Bend::curve`], 0 to 1: finer where it is soft.
fn folded(x: f32) -> f32 {
    0.5 + 0.5 * (1.0 + SOFTEN) * x / (x.abs() + SOFTEN)
}

const SOFTEN: f32 = 0.03;

impl Bend {
    fn new(map: &Map, now: &Now) -> Self {
        let law = now.curve.as_ref().unwrap_or(&map.curve);
        let into = db(now.drive);
        // As loud as it came, where it is soft: how loud it comes out is the filter's.
        let up = (bent(law, SOFT * into) / SOFT).abs().max(1e-3);
        let curve = match law.is_empty() {
            true => Vec::new(),
            false => (0..=FINE)
                .map(|i| {
                    let u = (2.0 * i as f32 / FINE as f32 - 1.0) / (1.0 + SOFTEN);
                    bent(law, into * u * SOFTEN / (1.0 - u.abs())) / up
                })
                .collect(),
        };
        Self {
            curve,
            past: [[0.0; 2]; 2],
        }
    }

    fn run(&mut self, side: usize, x: f32) -> f32 {
        if self.curve.is_empty() {
            return x;
        }
        let at = folded(x.clamp(-1.0, 1.0)) * FINE as f32;
        let low = (at as usize).min(FINE - 1);
        let y = self.curve[low] + (self.curve[low + 1] - self.curve[low]) * (at - low as f32);
        let past = &mut self.past[side];
        past[1] = y - past[0] + 0.9995 * past[1];
        past[0] = y;
        past[1]
    }
}

/// What `law` makes of `x`: it is told at points evenly apart in dB, from the softest on, first under nothing and then
/// over it.
fn bent(law: &[f32], x: f32) -> f32 {
    let Some(law) = (law.len() == 2 * GRID)
        .then(|| law.split_at(GRID))
        .map(|(under, over)| if x < 0.0 { under } else { over })
    else {
        return x;
    };
    let size = x.abs().min(1.0);
    let at = (size.max(1e-9).log10() / DEEP + 1.0) * (GRID - 1) as f32;
    if at <= 0.0 {
        return law[0] * size / 10f32.powf(-DEEP);
    }
    let low = (at as usize).min(GRID - 2);
    law[low] + (law[low + 1] - law[low]) * (at - low as f32)
}

/// How loud the points of a law are.
fn points() -> impl Iterator<Item = f32> + Clone {
    (0..GRID).map(|i| 10f32.powf(DEEP * (i as f32 / (GRID - 1) as f32 - 1.0)))
}

/// `side` as it is at another rate.
fn at_rate(side: &[f32], rate: f32) -> Vec<f32> {
    let by = RATE as f32 / rate;
    if (by - 1.0).abs() < 1e-4 {
        return side.to_vec();
    }
    const REACH: isize = 12;
    let open = (1.0 / by).min(1.0);
    (0..(side.len() as f32 / by) as usize)
        .map(|i| {
            let at = i as f64 * f64::from(by);
            let near = at as isize;
            let sum: f64 = (1 - REACH..=REACH)
                .map(|k| {
                    let far = (near + k) as f64 - at;
                    let x = std::f64::consts::PI * far * f64::from(open);
                    let peak = if x.abs() < 1e-9 { 1.0 } else { x.sin() / x };
                    let fade =
                        0.5 + 0.5 * (std::f64::consts::PI * far / REACH as f64).cos().max(-1.0);
                    let own = usize::try_from(near + k).ok().and_then(|i| side.get(i));
                    f64::from(own.copied().unwrap_or(0.0)) * peak * fade * f64::from(open)
                })
                .sum();
            (sum * f64::from(by)) as f32
        })
        .collect()
}

/// The echoes of `tail` that are apart from one another: each after a silence.
fn events(tail: &[f32], rate: f32) -> Vec<Event> {
    let gap = (0.003 * rate) as usize;
    let few = (0.001 * rate) as usize;
    let most = tail.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    // Beside what comes near it, so that the last echoes are told apart too.
    let loud: Vec<f32> = tail
        .chunks(few.max(1))
        .map(|c| c.iter().fold(0.0f32, |m, x| m.max(x.abs())))
        .collect();
    let near = 150;
    let heard = |i: usize| {
        let around = &loud[i.saturating_sub(near)..(i + near).min(loud.len())];
        let around = around.iter().fold(0.0f32, |m, x| m.max(*x));
        loud[i] > (0.01 * around).max(1e-5 * most)
    };
    let mut out: Vec<Event> = Vec::new();
    for i in (0..loud.len()).filter(|&i| heard(i)) {
        let (from, to) = (i * few, ((i + 1) * few).min(tail.len()));
        match out.last_mut() {
            Some(last) if from <= last.to + gap => last.to = to,
            _ => out.push(Event { from, to }),
        }
    }
    // Each goes on until the next: what is so soft between them goes with the one before.
    let starts: Vec<usize> = out.iter().map(|e| e.from).collect();
    for (event, next) in out.iter_mut().zip(starts.iter().skip(1)) {
        event.to = *next;
    }
    if let Some(last) = out.last_mut() {
        last.to = tail.len();
    }
    out
}

// ---- Measuring ----

/// The tone a curve is told by, Hz.
const HUM: f32 = 187.5;
/// How loud it is each time, and for how long.
const LOUD: [f32; 6] = [1.0, 0.3, 0.1, 0.03, 0.01, 0.003];
const TOLD_FOR: usize = 350 * MS;

/// The tone, softer each time.
pub fn hum() -> Vec<f32> {
    let turn = std::f64::consts::TAU * f64::from(HUM) / f64::from(RATE);
    (0..LOUD.len() * TOLD_FOR)
        .map(|i| {
            let fade = (i % TOLD_FOR) as f32 / (10 * MS) as f32;
            LOUD[i / TOLD_FOR] * fade.min(1.0) * (turn * i as f64).sin() as f32
        })
        .collect()
}

/// How loud a click it is told by: soft, where it bends what is loud.
const CLICK: f32 = 0.5;
const SOFT: f32 = 0.01;
/// How much of a full tone's loudness has to be overtones for it to be bent.
const BENT: f32 = 0.01;

type Moved = Vec<(usize, f32)>;

/// What was heard with its knobs somewhere.
#[derive(Clone)]
struct Heard {
    tail: Audio,
    /// What each part of it holds, by side.
    cells: [Vec<f32>; 2],
    /// Its curve, if it was listened to, and how much of the loud tone is overtones.
    law: Vec<f32>,
    dirt: f32,
}

/// How much is in each part of `tail`.
fn cells(tail: &[f32]) -> Vec<f32> {
    let mut out = vec![0.0; CELLS];
    for time in 0..TIMES {
        let from = (EDGES[time] * MS).min(tail.len());
        let to = (EDGES.get(time + 1).map_or(LONG, |e| e * MS)).min(tail.len());
        for some in tail[from..to].chunks(4096) {
            let size = some.len().max(4096).next_power_of_two();
            let mut re: Vec<f64> = some.iter().map(|x| f64::from(*x)).collect();
            re.resize(size, 0.0);
            let mut im = vec![0.0; size];
            fft(&mut re, &mut im);
            for k in 1..size / 2 {
                let (tone, up) = tone_of(k as f32 * RATE as f32 / size as f32);
                let power = ((re[k] * re[k] + im[k] * im[k]) / size as f64) as f32;
                out[time * TONES + tone] += power * (1.0 - up);
                out[time * TONES + tone + 1] += power * up;
            }
        }
    }
    out
}

/// The overtones of the tone of one loudness in a take of [`hum`], the tone itself first.
fn overtones(take: &[f32], time: usize) -> Vec<f32> {
    let size = 8192;
    let from = (time + 1) * TOLD_FOR - size - 10 * MS;
    let Some(some) = take.get(from..from + size) else {
        return Vec::new();
    };
    let fade = |i: usize| 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / size as f64).cos();
    let mut re: Vec<f64> = (some.iter().enumerate())
        .map(|(i, x)| f64::from(*x) * fade(i))
        .collect();
    let mut im = vec![0.0; size];
    fft(&mut re, &mut im);
    let step = f64::from(HUM) * size as f64 / f64::from(RATE);
    let at = |turn: usize| {
        let k = (turn as f64 * step).round() as usize;
        (4.0 * re[k] / size as f64, 4.0 * im[k] / size as f64)
    };
    // How far the tone itself is turned tells which way each overtone goes.
    let one = at(1);
    let turned = one.1.atan2(one.0) + std::f64::consts::FRAC_PI_2;
    (1..=TURNS)
        .map(|turn| {
            let (re, im) = at(turn);
            let loud = re.hypot(im);
            // cos nθ where the tone is cos θ: the tone starts as a sine, a quarter turn before.
            let phase = im.atan2(re) - turn as f64 * (turned - std::f64::consts::FRAC_PI_2);
            (loud
                * phase.cos().signum()
                * if turn == 1 {
                    1.0
                } else {
                    phase.cos().abs().sqrt()
                }) as f32
        })
        .collect()
}

/// How much of it is overtones.
fn dirt(turns: &[f32]) -> f32 {
    let over = turns.iter().skip(1).map(|x| x * x).sum::<f32>().sqrt();
    let one = turns.first().copied().unwrap_or(0.0).abs();
    if one < 1e-4 { 0.0 } else { over / one }
}

/// The curve a take of [`hum`] tells: each loudness tells the stretch under it, as the sum of what makes its overtones.
fn law(take: &[f32]) -> Vec<f32> {
    let turns: Vec<Vec<f32>> = (0..LOUD.len()).map(|i| overtones(take, i)).collect();
    let sum = |turns: &[f32], x: f32| -> f32 {
        let (mut a, mut b) = (1.0, x);
        let mut y = 0.0;
        for turn in turns {
            y += turn * b;
            (a, b) = (b, 2.0 * x * b - a);
        }
        y
    };
    let of = |x: f32| {
        // The softest that reaches it, which tells it the finest.
        let own = LOUD
            .iter()
            .rposition(|l| *l >= 0.999 * x.abs())
            .unwrap_or(0);
        sum(&turns[own], x / LOUD[own]) - sum(&turns[own], 0.0)
    };
    (points().map(|x| of(-x))).chain(points().map(of)).collect()
}

struct Bench<'a, 'b> {
    play: &'a mut Play<'b>,
    /// It is bent somewhere, so that clicks are to be soft.
    bends: bool,
    late: usize,
}

impl Bench<'_, '_> {
    fn hear(&mut self, moved: &Moved) -> Result<Option<Heard>, String> {
        let level = if self.bends { SOFT } else { CLICK };
        let take = match (self.play)(moved, Feed::Long(level)) {
            Ok(take) => take,
            Err(Fail::Skip) => return Ok(None),
            Err(Fail::Stop) => return Err(String::new()),
        };
        let late = self.late;
        let tail = take.map(|side| {
            let own = side.iter().skip(late).map(|x| x / level);
            own.collect::<Vec<f32>>()
        });
        let (law, dirt) = match self.bends {
            true => match (self.play)(moved, Feed::Hum) {
                Ok(take) => (law(&take[0]), dirt(&overtones(&take[0], 0))),
                Err(Fail::Skip) => return Ok(None),
                Err(Fail::Stop) => return Err(String::new()),
            },
            false => (Vec::new(), 0.0),
        };
        let cells = [0, 1].map(|i| cells(&tail[i]));
        Ok(Some(Heard {
            tail,
            cells,
            law,
            dirt,
        }))
    }
}

/// `moved` with `knob` at `value` instead.
fn with(moved: &Moved, knob: usize, value: f32) -> Moved {
    let mut new: Moved = moved.iter().copied().filter(|m| m.0 != knob).collect();
    new.push((knob, value));
    new
}

/// Where a knob is tried: each step of a list, or along its turn and where it stands.
fn places(knob: &Listed, awake: Option<f32>) -> Vec<f32> {
    let n = match knob.steps {
        n @ 1..=24 => n,
        _ => 10,
    };
    let mut at: Vec<f32> = (0..=n).map(|i| i as f32 / n as f32).collect();
    if knob.steps == 0 {
        at.push(knob.value);
        at.extend(awake);
        at.sort_by(f32::total_cmp);
        at.dedup_by(|a, b| (*a - *b).abs() < 1e-4);
    }
    at
}

/// How much later `now`'s echoes come than `base`'s, in octaves, and how sure that is: their loudness over time, slid
/// along a time that is told in octaves.
fn later(base: &[f32], now: &[f32]) -> Option<f32> {
    const STEPS: usize = 48;
    let first = EDGES[1] * MS;
    let slots = STEPS * 10;
    let along = |x: &[f32]| -> Vec<f32> {
        let mut out = vec![0.0f32; slots];
        for (i, x) in x.iter().enumerate().skip(first) {
            let at = (i as f32 / first as f32).log2() * STEPS as f32;
            let own = (at as usize).min(slots - 1);
            out[own] = out[own].max(x.abs());
        }
        let most = out.iter().fold(1e-9f32, |m, x| m.max(*x));
        // What is found is a time, not how loud it is there.
        let sharp: Vec<f32> = (out.iter())
            .map(|x| (1.0 + 20.0 * (x / most).max(1e-4).log10() / 40.0).max(0.0))
            .collect();
        (0..slots)
            .map(|i| {
                let near = |d: isize| {
                    let at = usize::try_from(i as isize + d).ok();
                    at.and_then(|i| sharp.get(i)).copied().unwrap_or(0.0)
                };
                near(0) + 0.6 * (near(-1) + near(1)) + 0.2 * (near(-2) + near(2))
            })
            .collect()
    };
    let (a, b) = (along(base), along(now));
    let power = |x: &[f32]| x.iter().map(|x| x * x).sum::<f32>();
    let whole = [power(&a), power(&b)];
    if whole[0].min(whole[1]) < 1e-3 {
        return None;
    }
    // Of what both have room for: later echoes are fewer before the recording ends.
    let alike = |slide: isize| -> f32 {
        let by = slide.unsigned_abs().min(slots);
        let (a, b) = match slide > 0 {
            true => (&a[..slots - by], &b[by..]),
            false => (&a[by..], &b[..slots - by]),
        };
        let parts = [power(a), power(b)];
        if parts[0] < 0.04 * whole[0] || parts[1] < 0.8 * whole[1].min(whole[0]) {
            return 0.0;
        }
        let both: f32 = a.iter().zip(b).map(|(a, b)| a * b).sum();
        both / (parts[0] * parts[1]).sqrt()
    };
    let reach = 7 * STEPS as isize;
    let best = (-reach..=reach).max_by(|&x, &y| alike(x).total_cmp(&alike(y)))?;
    (alike(best) > 0.7 && alike(best) > alike(0) + 0.04).then(|| {
        // Between the steps too.
        let [l, m, r] = [-1, 0, 1].map(|d| alike(best + d));
        let off = 0.5 * (l - r) / (l - 2.0 * m + r).min(-1e-6);
        (best as f32 + off.clamp(-0.5, 0.5)) / STEPS as f32
    })
}

/// How many frames later all of `now` comes that comes after the sound itself: it is the same then, sample by sample.
fn shifted(base: &[f32], now: &[f32]) -> Option<f32> {
    let size = (2 * LONG).next_power_of_two();
    let direct = EDGES[1] * MS;
    let (mut re, mut im) = (vec![0.0f64; size], vec![0.0f64; size]);
    let mut power = [0.0f64; 2];
    for i in direct..LONG {
        let of = |x: &[f32]| f64::from(x.get(i).copied().unwrap_or(0.0));
        (re[i], im[i]) = (of(now), of(base));
        power[0] += re[i] * re[i];
        power[1] += im[i] * im[i];
    }
    if power[0].min(power[1]) < 1e-9 {
        return None;
    }
    fft(&mut re, &mut im);
    // Both were one number's two halves: now × the base's mirror.
    let (mut a, mut b) = (vec![0.0; size], vec![0.0; size]);
    for k in 0..size {
        let m = (size - k) % size;
        let x = (0.5 * (re[k] + re[m]), 0.5 * (im[k] - im[m]));
        let y = (0.5 * (im[k] + im[m]), 0.5 * (re[m] - re[k]));
        (a[k], b[k]) = (x.0 * y.0 + x.1 * y.1, x.1 * y.0 - x.0 * y.1);
    }
    fft(&mut b, &mut a);
    let by = (power[0] * power[1]).sqrt() * size as f64;
    let best = (0..size).max_by(|&x, &y| a[x].total_cmp(&a[y]))?;
    let after = if best > size / 2 {
        best as f32 - size as f32
    } else {
        best as f32
    };
    (a[best] / by > 0.88).then_some(after)
}

/// `tail` as it would be with its echoes back where they were.
fn unslid(tail: &[f32], later: f32, after: f32) -> Vec<f32> {
    if after != 0.0 {
        let direct = EDGES[1] * MS;
        let of = |i: usize| match i < direct {
            true => tail[i],
            false => {
                let from = usize::try_from(i as isize + after.round() as isize).ok();
                let from = from.filter(|f| *f >= direct);
                from.and_then(|i| tail.get(i)).copied().unwrap_or(0.0)
            }
        };
        return (0..tail.len()).map(of).collect();
    }
    if later == 0.0 {
        return tail.to_vec();
    }
    let direct = EDGES[1] * MS;
    let mut out = vec![0.0; tail.len()];
    let by = (-later).exp2();
    for event in events(tail, RATE as f32) {
        let to = match event.from < direct {
            true => event.from,
            false => (event.from as f32 * by).round() as usize,
        };
        let to = out.iter_mut().skip(to);
        for (out, own) in to.zip(&tail[event.from..event.to]) {
            *out += own;
        }
    }
    out
}

/// When the first echo comes, in frames.
fn first_echo(tail: &[f32]) -> Option<usize> {
    let after = tail.get(EDGES[1] * MS..)?;
    let all = tail.iter().fold(1e-5f32, |m, x| m.max(x.abs()));
    let most = after.iter().fold(0.02 * all, |m, x| m.max(x.abs()));
    let at = after.iter().position(|x| x.abs() > 0.3 * most)?;
    Some(at + EDGES[1] * MS)
}

/// What a knob does to its echoes' times.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Moves {
    Nothing,
    /// Each as many times later.
    Later,
    /// All as much later.
    After,
}

/// What brings `base` to `now`.
fn point(base: &Heard, now: &Heard, at: f32, moves: Moves, own: bool) -> Point {
    let slid = [0, 1].map(|side| match moves {
        Moves::Later => later(&base.tail[side], &now.tail[side]).unwrap_or(0.0),
        _ => 0.0,
    });
    let after = [0, 1].map(|side| match moves {
        Moves::After => shifted(&base.tail[side], &now.tail[side]).unwrap_or(0.0),
        _ => 0.0,
    });
    // One side may have too little to tell by.
    let floor = 1e-8 * base.cells.iter().flatten().fold(1e-9f32, |m, x| m.max(*x));
    let sides = [0, 1].map(|side| {
        let cells = match slid[side] == 0.0 && after[side] == 0.0 {
            true => now.cells[side].clone(),
            false => cells(&unslid(&now.tail[side], slid[side], after[side])),
        };
        let mut db: Vec<Option<f32>> = (cells.iter().zip(&base.cells[side]).enumerate())
            .map(|(i, (now, base))| {
                // What was moved out of the recording is not known, nor what is between two echoes.
                let ends = EDGES.get(i / TONES + 1).map_or(LONG, |e| e * MS) as f32;
                let heard = ends * slid[side].exp2() + after[side] <= 1.05 * LONG as f32;
                let some = now.max(*base) > 100.0 * floor;
                let by = 10.0 * ((now + floor) / (base + floor)).log10();
                (heard && some).then(|| by.clamp(-MOST_DB, MOST_DB))
            })
            .collect();
        for tone in 0..TONES {
            let all: Vec<Option<f32>> = (0..TIMES).map(|t| db[t * TONES + tone]).collect();
            for time in (0..TIMES).filter(|&t| all[t].is_none()) {
                // As the nearest: the sound itself only where there is no other.
                let near = (0..TIMES)
                    .filter(|&t| all[t].is_some())
                    .min_by_key(|&t| t.abs_diff(time) + if t == 0 { TIMES } else { 0 });
                db[time * TONES + tone] = near.and_then(|t| all[t]);
            }
        }
        // A pitch with nothing in it is as the one beside it.
        for i in (0..CELLS).filter(|i| i % TONES > 0) {
            db[i] = db[i].or(db[i - 1]);
        }
        for i in (0..CELLS).rev().filter(|i| i % TONES < TONES - 1) {
            db[i] = db[i].or(db[i + 1]);
        }
        (db.iter())
            .map(|x| (10.0 * x.unwrap_or(0.0)).round() as i16)
            .collect()
    });
    let bent = base.dirt > BENT;
    let drive = if bent && !own {
        drive(&base.law, &now.law).0
    } else {
        0.0
    };
    Point {
        at,
        db: sides,
        later: slid,
        after,
        drive,
        curve: (own && !now.law.is_empty()).then(|| even(&now.law)),
        tail: None,
    }
}

/// `law` as loud as it came where it is soft, so that two are mixed by their shapes.
fn even(law: &[f32]) -> Vec<f32> {
    let up = bent(law, SOFT) / SOFT;
    let up = if up.abs() < 1e-4 { 1.0 } else { up };
    law.iter().map(|y| y / up).collect()
}

/// How many dB more into `base` makes the curve `now`, however loud that comes out; and how far off that is, dB.
fn drive(base: &[f32], now: &[f32]) -> (f32, f32) {
    let told: Vec<f32> = points().map(|x| -x).chain(points()).collect();
    let loud = |y: f32| 20.0 * y.abs().max(1e-7).log10();
    let miss = |into: f32| -> f32 {
        let off: Vec<f32> = (told.iter().zip(now))
            .map(|(x, now)| loud(*now) - loud(bent(base, x * db(into))))
            .collect();
        let all = off.iter().sum::<f32>() / off.len() as f32;
        off.iter().map(|x| (x - all).abs()).sum::<f32>() / off.len() as f32
    };
    (-120..=40)
        .map(|x| (0.5 * x as f32, miss(0.5 * x as f32)))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .unwrap_or((0.0, 0.0))
}

/// How little of `b` is `a` with its parts louder or softer: 0 where it is all of it. By how alike they go at each
/// moment, as an algorithm's echoes are its own.
fn unlike(a: &Heard, b: &Heard) -> f32 {
    let off = |side: usize| {
        let after = |x: &[f32]| x[EDGES[1] * MS..EDGES[7] * MS].to_vec();
        let (a, b) = (after(&a.tail[side]), after(&b.tail[side]));
        let (mut both, mut whole) = (0.0, 0.0);
        for (a, b) in a.chunks(MS).zip(b.chunks(MS)) {
            let of = |x: &[f32], y: &[f32]| x.iter().zip(y).map(|(x, y)| x * y).sum::<f32>();
            let most = (of(a, a) * of(b, b)).sqrt();
            (both, whole) = (both + of(a, b).abs(), whole + most);
        }
        if whole < 1e-9 {
            0.0
        } else {
            1.0 - both / whole
        }
    };
    off(0).max(off(1))
}

/// `tail` with the silence at its end cut off.
fn trimmed(tail: &Audio) -> Audio {
    let most = tail.iter().flatten().fold(1e-9f32, |m, x| m.max(x.abs()));
    [0, 1].map(|i| {
        let last = tail[i].iter().rposition(|x| x.abs() > 3e-5 * most);
        tail[i][..last.map_or(PART, |l| (l + 1).max(PART))].to_vec()
    })
}

/// How much is left after the sound itself, beside it: 0 to 1 and more.
fn rings(heard: &Heard) -> f32 {
    let of = |from: usize| {
        let of = |c: &Vec<f32>| c[from * TONES..].iter().sum::<f32>();
        heard.cells.iter().map(of).sum::<f32>()
    };
    let (all, tail) = (of(0), of(2));
    if all < 1e-9 { 0.0 } else { tail / all }
}

/// Over this it is an echo or a tail.
const RINGS: f32 = 1e-3;

/// Maps the reverb, delay or saturator that `play` plays. The error is for the user: nothing in it where it is none.
pub fn make(
    plugin: &str,
    listed: &[Listed],
    play: &mut Play,
    progress: &mut dyn FnMut(&str, f32),
    report: &mut Report,
) -> Result<Map, String> {
    let gone = |_: Fail| String::new();
    const NONE: &str = "No es una reverb, un delay ni un saturador";
    progress("escuchando su eco", 0.0);
    let usable: Vec<usize> = (0..listed.len()).filter(|&i| !listed[i].skip).collect();
    let mut bench = Bench {
        play,
        bends: false,
        late: 0,
    };
    // Whether it bends, as it stands or with a knob at an end.
    let mut bends = Vec::new();
    let as_is = overtones(&(bench.play)(&[], Feed::Hum).map_err(gone)?[0], 0);
    bends.push((dirt(&as_is), Vec::new()));
    for &i in &usable {
        for end in [0.0, 1.0] {
            match (bench.play)(&[(i, end)], Feed::Hum) {
                Ok(take) => bends.push((dirt(&overtones(&take[0], 0)), vec![(i, end)])),
                Err(Fail::Skip) => {}
                Err(Fail::Stop) => return Err(String::new()),
            }
        }
    }
    let bent = bends.iter().map(|b| b.0).fold(0.0, f32::max);
    // The tone's own echoes are no overtones: under this it is a reverb's modulation.
    bench.bends = bent > 5.0 * BENT;

    // Where it does the most.
    progress("buscando dónde suena más", 0.05);
    let bends = bench.bends;
    let worth = |heard: &Heard| -> f32 {
        let loud: f32 = heard.cells.iter().flatten().sum();
        if loud < 1e-6 {
            return 0.0;
        }
        // One that goes on for ever, or louder each time, hides what the other knobs do.
        let along = |time: usize| -> f32 {
            let end = EDGES.get(time + 1).map_or(3000, |e| *e);
            let of = |c: &Vec<f32>| c[time * TONES..][..TONES].iter().sum::<f32>();
            heard.cells.iter().map(of).sum::<f32>() / (end - EDGES[time]) as f32
        };
        let early = (4..8).map(along).fold(0.0, f32::max);
        if along(TIMES - 1) > 0.1 * early && early > 1e-9 {
            return 0.0;
        }
        // Both the sound itself and what comes after, each heard.
        let ring = 10.0 * (rings(heard).clamp(1e-6, 1.0)).log10() + 60.0;
        let direct = {
            let of = |c: &Vec<f32>| c[..TONES].iter().sum::<f32>();
            let own: f32 = heard.cells.iter().map(of).sum();
            10.0 * (own / loud).clamp(1e-6, 1.0).log10()
        };
        // How long it goes on, and how high.
        let full = heard.cells.iter().flatten();
        let most = heard.cells.iter().flatten().fold(0.0f32, |m, x| m.max(*x));
        let full = full.filter(|x| **x > 1e-6 * most).count() as f32 / (2 * CELLS) as f32;
        let tail = ring + direct.max(-30.0) + 40.0 * full;
        let curve = match bends {
            true => 60.0 * heard.dirt.min(1.0),
            false => 0.0,
        };
        tail + curve
    };
    let mut awake: Moved = Vec::new();
    let mut base = bench
        .hear(&awake)?
        .ok_or("El plugin se cierra al mover sus perillas")?;
    let mut best = worth(&base);
    // One that is heard as it stands is best told from near there: only a knob that brings parts there are none of is
    // moved, as no gain makes them out of nothing.
    let heard_well = match bends {
        true => base.dirt > 5.0 * BENT,
        false => rings(&base) > 3e-4,
    };
    let full = |h: &Heard| {
        let all = h.cells.iter().flatten();
        let most = all.clone().fold(0.0f32, |m, x| m.max(*x));
        all.filter(|x| **x > 1e-6 * most).count() as f32 / (2 * CELLS) as f32
    };
    for round in 0..3 {
        progress("buscando dónde suena más", 0.05 + 0.08 * (round + 1) as f32);
        let mut next = None;
        for &i in &usable {
            for value in [0.0, 0.4, 0.75, 1.0] {
                let value = match listed[i].steps {
                    0 => value,
                    n => (value * n as f32).round() / n as f32,
                };
                let state = with(&awake, i, value);
                let Some(heard) = bench.hear(&state)? else {
                    continue;
                };
                let now = worth(&heard);
                if heard_well && (now == 0.0 || full(&heard) < full(&base) + 0.08) {
                    continue;
                }
                if now > best + 3.0 {
                    best = now;
                    next = Some((state, heard));
                }
            }
        }
        let Some(next) = next else {
            break;
        };
        (awake, base) = next;
    }
    let ringing = rings(&base) > RINGS;
    if !ringing && !bends {
        return Err(NONE.into());
    }
    // How late all of it is, which the app makes up for in no plugin.
    let peak = base
        .tail
        .iter()
        .flatten()
        .fold(0.0f32, |m, x| m.max(x.abs()));
    let first = |x: &Vec<f32>| x.iter().position(|x| x.abs() > 0.05 * peak);
    let late = base.tail.iter().filter_map(first).min().unwrap_or(0);
    let late = late.saturating_sub(MS / 4);
    if late > 0 && late < 100 * MS && !awake.is_empty() {
        // Only where all its settings are: else it is a delay with none of the sound itself.
        let still = bench.hear(&Vec::new())?;
        let also = still.and_then(|h| h.tail.iter().filter_map(first).min());
        if also.is_some_and(|a| a.abs_diff(late) < MS) {
            bench.late = late;
        }
    } else if late < 100 * MS && !ringing {
        bench.late = late;
    }
    // Again, as some are not the same right after other knobs moved.
    base = bench.hear(&awake)?.ok_or(NONE)?;
    let names = |moved: &Moved| -> String {
        let of = moved
            .iter()
            .map(|(i, v)| format!("{} {v:.2}", listed[*i].name));
        of.collect::<Vec<_>>().join(", ")
    };
    report.notes.push(format!(
        "awake: {} rings {:.4} dirt {:.3} late {}",
        names(&awake),
        rings(&base),
        base.dirt,
        bench.late
    ));
    let left = (bench.play)(&awake, Feed::Left(CLICK)).map_err(gone)?;
    let energy = |x: &[f32]| x.iter().map(|x| x * x).sum::<f32>();
    let apart = energy(&left[1]) < 0.01 * energy(&left[0]);

    // What every knob does.
    let stands: Vec<f32> = listed.iter().map(|k| k.value).collect();
    let mut from: Vec<f32> = stands.clone();
    awake.iter().for_each(|&(i, v)| from[i] = v);
    let mut own_tails: Option<(f32, usize, Vec<Audio>)> = None;
    let mut links: Vec<Link> = Vec::new();
    let mut missing = Vec::new();
    for (n, &i) in usable.iter().enumerate() {
        let done = 0.3 + 0.45 * n as f32 / usable.len() as f32;
        progress(&format!("moviendo {}", listed[i].name), done);
        let stepped = listed[i].steps > 0;
        let mut heard = Vec::new();
        let own_at = awake.iter().find(|m| m.0 == i).map(|m| m.1);
        let mut ahead = places(&listed[i], own_at);
        ahead.reverse();
        let mut more = 16;
        while let Some(at) = ahead.pop() {
            match bench.hear(&with(&awake, i, at))? {
                Some(now) => heard.push((at, now)),
                None if missing.last() == Some(&listed[i].name) => {}
                None => missing.push(listed[i].name.clone()),
            }
            if !ahead.is_empty() || stepped || !ringing || more == 0 {
                continue;
            }
            // Where its echoes jump from one place to the next, one between is needed.
            heard.sort_by(|a, b| a.0.total_cmp(&b.0));
            let comes: Vec<f32> = (heard.iter())
                .map(|(_, h)| first_echo(&h.tail[0]).map_or(f32::NAN, |x| (x as f32).log2()))
                .collect();
            let jump = |i: &usize| {
                let by = (comes[i + 1] - comes[*i]).abs();
                let far = heard[i + 1].0 - heard[*i].0 > 0.002;
                // One with no echo yet heard is one beyond the recording.
                if far && !by.is_nan() { by } else { 0.0 }
            };
            let widest =
                (0..heard.len().saturating_sub(1)).max_by(|a, b| jump(a).total_cmp(&jump(b)));
            if let Some(at) = widest.filter(|i| jump(i) > 0.35) {
                ahead.push(0.5 * (heard[at].0 + heard[at + 1].0));
                more -= 1;
            }
        }
        // Its echoes move with it where they do along its turn, not at one end by chance.
        let slides = |side: usize| {
            let of = heard
                .iter()
                .filter_map(|(_, h)| later(&base.tail[side], &h.tail[side]));
            of.filter(|x| x.abs() > 0.03).count()
        };
        // A list whose steps are few is recorded at each, if they are not the same but for how loud each part is.
        let few = stepped && ringing && (1..=OWN as u32).contains(&listed[i].steps);
        // All of it as much later is told by the sound itself, so it is asked for first.
        let whole = (heard.iter())
            .filter_map(|(_, h)| shifted(&base.tail[0], &h.tail[0]))
            .filter(|x| x.abs() > 0.5 * MS as f32)
            .count();
        let most = heard.len().div_ceil(3).max(1);
        let moves = match () {
            () if !ringing || few => Moves::Nothing,
            () if whole >= 2 * most - 1 => Moves::After,
            () if slides(0).max(slides(1)) >= most => Moves::Later,
            () => Moves::Nothing,
        };
        // A list's curves are its own, and so are those of a knob that does not just drive one harder.
        let own = bends && {
            let far = |h: &Heard| (h.dirt - base.dirt).abs() > 0.02;
            let other = |h: &Heard| drive(&base.law, &h.law).1 > 1.5;
            (heard.iter()).any(|(_, h)| far(h) && (stepped || base.dirt < BENT || other(h)))
        };
        heard.sort_by(|a, b| a.0.total_cmp(&b.0));
        // Those so late that they are out of the recording are not known: the knob is kept as far as they are.
        if moves == Moves::Later && !stepped {
            let stood = own_at.unwrap_or(listed[i].value);
            // They come later and later along its turn, until what is heard is something else.
            let when: Vec<f32> = (heard.iter())
                .map(|(_, h)| {
                    let of = [0, 1].map(|i| later(&base.tail[i], &h.tail[i]).unwrap_or(0.0));
                    if of[0].abs() > of[1].abs() {
                        of[0]
                    } else {
                        of[1]
                    }
                })
                .collect();
            let at = heard.iter().position(|h| h.0 >= stood).unwrap_or(0);
            let up = {
                let steps = when.windows(2).map(|w| w[1] - w[0]);
                let near = steps.enumerate().filter(|s| s.1.abs() > 0.1);
                near.min_by_key(|s| s.0.abs_diff(at))
                    .map_or(1.0, |s| s.1.signum())
            };
            let breaks = |i: usize| up * (when[i + 1] - when[i]) < -0.1;
            let from = (0..at).rev().find(|&i| breaks(i));
            let to = (at..heard.len() - 1).find(|&i| breaks(i)).map(|i| i + 1);
            let to = to.unwrap_or(heard.len());
            let from = from.map_or(0, |i| i + 1).min(to);
            if to - from < heard.len() && to - from > 1 {
                let text = |at: f32| {
                    let texts = &listed[i].texts;
                    let last = texts.len().saturating_sub(1);
                    let own = texts.get((at * last as f32).round() as usize);
                    own.filter(|_| last > 9)
                        .cloned()
                        .unwrap_or(format!("{:.0}%", 100.0 * at))
                };
                let (a, b) = (text(heard[from].0), text(heard[to - 1].0));
                missing.push(format!("{} fuera de {a} a {b}", listed[i].name));
                heard = heard.drain(from..to).collect();
            }
        }
        let points: Vec<Point> = (heard.iter())
            .map(|(at, now)| point(&base, now, *at, moves, own))
            .collect();
        if few && heard.len() > 1 {
            let unlike = heard
                .iter()
                .map(|(_, h)| unlike(&base, h))
                .fold(0.0, f32::max);
            report
                .notes
                .push(format!("{}: unlike {unlike:.2}", listed[i].name));
            if unlike > 0.3 && own_tails.as_ref().is_none_or(|o| o.0 < unlike) {
                let tails: Vec<Audio> = heard.iter().map(|(_, h)| trimmed(&h.tail)).collect();
                own_tails = Some((unlike, i, tails));
            }
        }
        // Beside how loud each part is in all that is heard.
        let whole: f32 = base.cells.iter().flatten().sum();
        let far = points
            .iter()
            .map(|p| {
                let sides = p.db.iter().zip(&base.cells);
                let moved: f32 = sides
                    .flat_map(|(db, cells)| db.iter().zip(cells))
                    .map(|(d, c)| {
                        let part = (10.0 * (c / whole).max(1e-9).log10() + 60.0).max(0.0) / 60.0;
                        part * (0.1 * f32::from(*d)).abs().min(20.0)
                    })
                    .sum();
                moved / CELLS as f32
                    + 20.0 * p.later[0].abs().max(p.later[1].abs())
                    + p.after[0].abs().max(p.after[1].abs()) / (2 * MS) as f32
                    + p.drive.abs()
            })
            .fold(0.0, f32::max);
        if far < 0.4 && !own {
            report
                .left
                .push(format!("{}: does nothing ({far:.2})", listed[i].name));
            continue;
        }
        let told = |p: &Point| {
            let early = p.db[0][..TONES].iter().map(|x| i32::from(*x)).sum::<i32>();
            let late = p.db[0][5 * TONES..8 * TONES].iter().map(|x| i32::from(*x));
            format!(
                "{:.3}@{}:{:.0}+{:.2}/{:.1}({},{})",
                p.at,
                {
                    let own = heard.iter().find(|h| h.0 == p.at);
                    let echo = own.and_then(|h| first_echo(&h.1.tail[0]));
                    echo.map_or("-".into(), |at| (at / MS).to_string())
                },
                p.after[0] / MS as f32,
                p.later[0],
                p.drive,
                early / 10 / TONES as i32,
                late.sum::<i32>() / 30 / TONES as i32
            )
        };
        report.notes.push(format!(
            "knob {}: {far:.2} {}",
            listed[i].name,
            points.iter().map(told).collect::<Vec<_>>().join(" ")
        ));
        links.push(Link {
            knob: i,
            name: listed[i].name.clone(),
            texts: listed[i].texts.clone(),
            stepped,
            points,
        });
    }
    // One with no knobs at all is copied as it is.
    if links.is_empty() && !usable.is_empty() && !(bends || ringing) {
        return Err("Ninguna de sus perillas cambia su eco".into());
    }
    // The points are from where it was recorded: from where each knob stood then.
    let mut tails = vec![trimmed(&base.tail)];
    if let Some((_, knob, own)) = own_tails
        && let Some(link) = links.iter_mut().find(|l| l.knob == knob)
    {
        for (point, tail) in link.points.iter_mut().zip(own) {
            *point = Point {
                at: point.at,
                db: [vec![0; CELLS], vec![0; CELLS]],
                curve: point.curve.take(),
                tail: Some(tails.len()),
                ..Point::default()
            };
            tails.push(tail);
        }
    }
    let mut map = Map {
        plugin: plugin.to_owned(),
        links,
        stands,
        curve: match bends && base.dirt > BENT {
            true => even(&base.law),
            false => Vec::new(),
        },
        apart,
        missing,
        likeness: 0.0,
        recorded: tails.len(),
        tails,
    };

    // Settings it was not measured at. The first tell the knobs that do not add up; the rest judge.
    let voice = sung();
    let loud = |x: &[f32]| x.iter().map(|x| x * x).sum::<f32>().sqrt();
    let mut seed = 7u32;
    let mut dice = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as f32 / (1 << 24) as f32
    };
    let (mut off, mut still) = (0.0, 0.0);
    const TOLD: usize = 24;
    let mut heard: Vec<(Moved, f32)> = Vec::new();
    for case in 0..TOLD + 24 {
        progress("comprobando la copia", 0.76 + 0.005 * case as f32);
        if case == TOLD {
            while let Some(at) = {
                let turn = (0..map.links.len()).filter(|&l| map.links[l].points.len() > 1);
                let turn: Vec<usize> = turn.collect();
                let knobs: Vec<usize> = turn.iter().map(|&l| map.links[l].knob).collect();
                spoiled(&knobs, &heard).map(|at| turn[at])
            } {
                // It stays where it stood, which is not where the recording was made.
                let link = &mut map.links[at];
                let mut stood = Now::default();
                link.at(map.stands[link.knob], &mut stood);
                let tenths = |db: &Vec<f32>| db.iter().map(|x| (10.0 * x).round() as i16).collect();
                link.points = vec![Point {
                    at: map.stands[link.knob],
                    db: [tenths(&stood.db[0]), tenths(&stood.db[1])],
                    later: stood.later,
                    after: stood.after,
                    drive: stood.drive,
                    curve: stood.curve,
                    tail: Some(stood.tail),
                }];
                heard.retain(|(moved, _)| moved.iter().all(|m| m.0 != link.knob));
                report
                    .left
                    .push(format!("{}: does not add up with the others", link.name));
                map.missing.push(link.name.clone());
            }
        }
        let mut moved: Moved = match case % 2 {
            1 => awake.clone(),
            _ => Vec::new(),
        };
        for &knob in &usable {
            let (turned, to) = (dice() < 0.5, dice());
            let link = map
                .links
                .iter()
                .find(|l| l.knob == knob && l.points.len() > 1);
            let Some(link) = link.filter(|_| case > 0 && turned) else {
                continue;
            };
            let steps = listed[knob].steps as f32;
            let to = match link.stepped {
                true => (to * steps).round() / steps,
                false => {
                    let (a, b) = (link.points[0].at, link.points[link.points.len() - 1].at);
                    a + (b - a) * to
                }
            };
            moved = with(&moved, knob, to);
        }
        let theirs = match (bench.play)(&moved, Feed::Sung) {
            Ok(theirs) => early(theirs, bench.late),
            Err(Fail::Skip) => continue,
            Err(Fail::Stop) => return Err(String::new()),
        };
        let by = [0, 1].map(|i| loud(&theirs[i]) / loud(&voice));
        if by[0].max(by[1]) < 0.02 {
            continue;
        }
        let mut values = map.stands.clone();
        moved.iter().for_each(|&(i, v)| values[i] = v);
        let ours = through(&map, &values, &voice);
        let alike = likeness([&ours[0], &ours[1]], [&theirs[0], &theirs[1]], RATE);
        // As loud as the plugin: to turn it up is no echo.
        let dry = by.map(|by| voice.iter().map(|x| x * by).collect::<Vec<f32>>());
        let untouched = likeness([&dry[0], &dry[1]], [&theirs[0], &theirs[1]], RATE);
        if case < TOLD {
            let own = moved.iter().copied().filter(|m| map.stands[m.0] != m.1);
            heard.push((own.collect(), 1.0 - alike));
            report.left.push(format!(
                "told {alike:.3} dry {untouched:.3}: {}",
                names(&moved)
            ));
            continue;
        }
        let own = [0, 1].map(|i| loud(&ours[i]) / loud(&voice));
        off += 1.0 - alike;
        still += 1.0 - untouched;
        report.map.push(alike);
        report.untouched.push(untouched);
        report.notes.push(format!(
            "case: {alike:.3} loud {by:.3?} {own:.3?} dry {untouched:.3} {}",
            names(&moved)
        ));
    }
    map.likeness = (1.0 - off / still.max(1e-6)).clamp(0.0, 1.0);
    match map.likeness >= LEAST_ALIKE {
        true => Ok(map),
        false => Err(format!(
            "Es {}, y la copia solo haría el {:.0}% de lo que hace",
            sort(ringing),
            100.0 * map.likeness
        )),
    }
}

/// What it is, for the user.
pub fn sort(rings: bool) -> &'static str {
    match rings {
        true => "una reverb o un delay",
        false => "un saturador",
    }
}

fn early(mut take: Audio, late: usize) -> Audio {
    for side in &mut take {
        let size = side.len();
        side.drain(..late.min(size));
        side.resize(size, 0.0);
    }
    take
}

/// `voice` through the copy.
fn through(map: &Map, values: &[f32], voice: &[f32]) -> Audio {
    let mut copy = Echoed::new(map.clone(), values, RATE as f32);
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
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn knob(name: &str, value: f32) -> Listed {
        Listed {
            name: name.into(),
            value,
            steps: 0,
            texts: Vec::new(),
            skip: false,
        }
    }

    fn feed(feed: Feed) -> Vec<f32> {
        let click = |level| {
            let mut x = vec![0.0; LONG];
            x[0] = level;
            x
        };
        match feed {
            Feed::Long(level) | Feed::Click(level) | Feed::Left(level) => click(level),
            Feed::Hum => hum(),
            _ => sung(),
        }
    }

    fn silent(tail: Audio, links: Vec<Link>) -> Map {
        Map {
            plugin: "x".into(),
            links,
            stands: vec![0.0; 4],
            curve: Vec::new(),
            apart: false,
            missing: Vec::new(),
            likeness: 0.0,
            recorded: 1,
            tails: vec![tail],
        }
    }

    /// What it plays is the sound run through what was recorded, sample by sample, kept in eight bits or not.
    #[test]
    fn plays_what_was_recorded() {
        let mut noise = 1u32;
        let mut noise = || {
            noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (noise >> 8) as f32 / (1 << 23) as f32 - 1.0
        };
        let tail: Vec<f32> = (0..20_000)
            .map(|i| {
                if i == 0 {
                    1.0
                } else {
                    0.05 * noise() * (-(i as f32) / 5000.0).exp()
                }
            })
            .collect();
        let map = silent([tail.clone(), tail.clone()], Vec::new());
        let kept = Map::read(&map.write().unwrap()).unwrap();
        let sound: Vec<f32> = (0..30_000)
            .map(|i| if i < 9000 { noise() } else { 0.0 })
            .collect();
        let ours = through(&map, &map.stands, &sound);
        let small = through(&kept, &map.stands, &sound);
        for at in [
            0, 100, 127, 128, 300, 4095, 4200, 6000, 9500, 12_345, 20_000, 28_000,
        ] {
            let exact: f32 = (0..=at.min(tail.len() - 1))
                .map(|k| tail[k] * sound[at - k])
                .sum();
            assert!(
                (ours[0][at] - exact).abs() < 1e-3,
                "{at}: {} {exact}",
                ours[0][at]
            );
            assert!(
                (small[1][at] - exact).abs() < 0.02,
                "{at}: {} {exact}",
                small[1][at]
            );
        }
    }

    /// A delay: time, feedback, how much of it.
    fn delay(moved: &[(usize, f32)], sent: Feed) -> Audio {
        let mut v = [0.4, 0.5, 0.5];
        moved.iter().for_each(|&(i, x)| v[i] = x);
        let x = feed(sent);
        let time = ((0.05 + 0.6 * v[0]) * RATE as f32) as usize;
        let mut held = vec![0.0f32; x.len()];
        for i in 0..x.len() {
            held[i] = x[i]
                + if i >= time {
                    0.8 * v[1] * held[i - time]
                } else {
                    0.0
                };
        }
        let out: Vec<f32> = (0..x.len())
            .map(|i| {
                x[i] * (1.0 - v[2])
                    + if i >= time {
                        v[2] * held[i - time]
                    } else {
                        0.0
                    }
            })
            .collect();
        [out.clone(), out]
    }

    #[test]
    fn a_delay_is_mapped() {
        let listed = [knob("Time", 0.4), knob("Feedback", 0.5), knob("Mix", 0.5)];
        let mut report = Report::default();
        let made = make(
            "d",
            &listed,
            &mut |m, f| Ok(delay(m, f)),
            &mut |_, _| {},
            &mut report,
        );
        println!("{}\n{}", report.notes.join("\n"), report.left.join("\n"));
        let map = made.unwrap();
        println!("likeness {}", map.likeness);
        assert!(map.likeness > 0.8 && map.links.len() == 3);
    }

    /// A reverb of noise: how long, how late, and which of two.
    fn reverb(moved: &[(usize, f32)], sent: Feed) -> Audio {
        let mut v = [0.4, 0.2, 0.0];
        moved.iter().for_each(|&(i, x)| v[i] = x);
        let x = feed(sent);
        let late = (v[1] * 0.1 * RATE as f32) as usize;
        let fall = (0.05 + 0.3 * v[0]) * RATE as f32;
        let side = |seed: u32| -> Vec<f32> {
            let mut noise = seed + 10 * u32::from(v[2] > 0.5);
            let tail = (0..LONG / 2).map(|i| {
                noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let noise = (noise >> 8) as f32 / (1 << 23) as f32 - 1.0;
                0.02 * noise * (-(i as f32) / fall).exp()
            });
            let mut whole = vec![0.0; 300 + late];
            whole[0] = 1.0;
            whole.extend(tail);
            whole
        };
        let map = silent([side(1), side(2)], Vec::new());
        through(&map, &map.stands, &x)
    }

    #[test]
    fn a_reverb_is_mapped() {
        let mut listed = [knob("Decay", 0.4), knob("Predelay", 0.2), knob("Type", 0.0)];
        listed[2].steps = 1;
        let mut report = Report::default();
        let made = make(
            "r",
            &listed,
            &mut |m, f| Ok(reverb(m, f)),
            &mut |_, _| {},
            &mut report,
        );
        let map = made.unwrap();
        println!("{}\nlikeness {}", report.notes.join("\n"), map.likeness);
        assert!(map.likeness > 0.8 && map.links.len() == 3 && map.recorded == 3);
    }

    /// A saturator: drive, output, how much of it.
    fn drive_box(moved: &[(usize, f32)], sent: Feed) -> Audio {
        let mut v = [0.3, 0.5, 1.0];
        moved.iter().for_each(|&(i, x)| v[i] = x);
        let (into, out) = (db(36.0 * v[0]), db(24.0 * v[1] - 12.0 - 18.0 * v[0]));
        let y: Vec<f32> = (feed(sent).iter())
            .map(|x| out * ((x * into + 0.2).tanh() - 0.2f32.tanh()))
            .collect();
        [y.clone(), y]
    }

    #[test]
    fn a_saturator_is_mapped() {
        let listed = [knob("Drive", 0.3), knob("Output", 0.5)];
        let mut report = Report::default();
        let made = make(
            "s",
            &listed,
            &mut |m, f| Ok(drive_box(m, f)),
            &mut |_, _| {},
            &mut report,
        );
        println!("{}\n{}", report.notes.join("\n"), report.left.join("\n"));
        let map = made.unwrap();
        println!("likeness {}", map.likeness);
        assert!(map.likeness > 0.7 && !map.curve.is_empty());
    }
}
