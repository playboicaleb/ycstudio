//! Any instrument plugin's sound with its knobs, measured by itself (YC Studio's own; [`crate::automap_make`] measures).
//! What plays is always a recording of the plugin: the knobs it was recorded at are its anchor, and turning one filters
//! that recording, moment by moment, by what the plugin's own sound was measured to lose and gain when that knob moved.
//! Where a knob makes a sound no filter gets out of the anchor's (another wave, an octave), a recording at that knob's
//! position plays instead ([`Source`]).
//!
//! The changes are levels in [`BANDS`] bands each [`HOP`] frames at [`RATE`], on two keys, added up over the knobs that
//! are off their anchor. A voice reads its recording at the note's pitch, and [`WINDOW`]-long pieces of it go through an
//! FFT, the gains, and back.

use std::f64::consts::PI;
use std::sync::{Arc, OnceLock};

use crate::ProcessContext;
use crate::instrument::Instrument;
use crate::ogg_writer::OggEncoder;
use crate::sample::decode_with_limit;
use crate::slicer::fft;

/// Starts a map's bytes.
pub const MAGIC: &[u8] = b"YCAMAP1\0";
pub const RATE: u32 = 48_000;
pub const BANDS: usize = 40;
/// Between two measured moments, and how many a measured note has held and in all.
pub const HOP: usize = 2048;
pub const HELD: usize = 28;
pub const MOMENTS: usize = 47;
/// The keys a knob is measured on.
pub const KNOB_KEYS: [u8; 2] = [48, 72];
/// A change is stored in steps of this many decibels.
pub const STEP_DB: f32 = 0.75;
/// Two positions farther apart than this in a band, dB, are mixed as volumes.
const FAR_DB: f32 = 15.0;
/// This far down, dB, there is nothing: a change cannot say how much less.
const NOTHING_DB: f32 = -90.0;
/// The most a recording is made louder in a band, dB.
const MOST_BOOST: f32 = 30.0;

/// How loud each band is at each moment, dB: `MOMENTS × BANDS`.
pub type Levels = Vec<f32>;

/// What a knob does at one position, against the anchor.
#[derive(Clone, Debug, PartialEq)]
pub struct Position {
    pub value: f32,
    /// How many semitones the sound moves.
    pub pitch: f32,
    /// The right side over the left, dB.
    pub side: f32,
    /// How far filtering the anchor stays from the plugin here, 0 to 1.
    pub miss: f32,
    /// Per key of [`KNOB_KEYS`], in [`STEP_DB`], `MOMENTS × BANDS`.
    pub change: [Vec<i8>; 2],
}

#[derive(Clone, Debug, PartialEq)]
pub struct Knob {
    /// Its index among the plugin's knobs.
    pub param: u32,
    pub name: String,
    /// What the plugin shows along its turn, evenly spread.
    pub texts: Vec<String>,
    pub anchor: f32,
    /// It jumps between its positions (a switch, a list).
    pub stepped: bool,
    /// By value; the anchor's own is among them, with no change.
    pub positions: Vec<Position>,
}

/// A recording of the plugin.
#[derive(Clone, Debug)]
pub struct Source {
    /// The knob off its anchor and its position; `None` is the anchor.
    pub at: Option<(u16, u16)>,
    /// The [`Map::points`] it is of instead, with several knobs off theirs.
    pub point: Option<u16>,
    pub key: u8,
    /// The frame it was let go at.
    pub hold: u32,
    /// Where its sustain loops.
    pub looped: Option<(u32, u32)>,
    pub ogg: Arc<[u8]>,
    /// It decoded, once for all copies of the map.
    pub sound: Decoded,
}

/// [`Source::sound`]; `None` inside where it doesn't decode.
pub type Decoded = Arc<OnceLock<Option<Arc<Sound>>>>;

/// Knobs set together and recorded as they stood: a preset, or a place knobs measured one by one do not add up to.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Point {
    /// Each knob off its anchor, by its place in [`Map::knobs`] and, after them, [`Map::others`]; and its value.
    pub knobs: Vec<(u16, f32)>,
    /// How far, 0 to 1, the sound is from what the map makes of these values without it: what a preset has that no
    /// mapped knob says.
    pub own: f32,
}

#[derive(Clone, Debug, Default)]
pub struct Map {
    pub plugin: String,
    /// How alike the check notes were, 0 to 1.
    pub likeness: f32,
    pub knobs: Vec<Knob>,
    /// How loud the anchor is per key of [`KNOB_KEYS`] and band, held, dB.
    pub loud: [Vec<f32>; 2],
    /// The gain of velocity: a note at `v` of 1 plays `v^curve` as loud.
    pub curve: f32,
    pub sources: Vec<Source>,
    /// How many [`HOP`]s its moments are apart, 1 at least: a slow sound is measured for longer. 0 says 1.
    pub pace: u32,
    pub points: Vec<Point>,
    /// The plugin's other params, with the anchor's values: they only tell its presets apart.
    pub others: Vec<(u32, f32)>,
    /// What playing a recording a semitone off costs, as [`Mapped::choose`] counts; 0 says [`SHIFT`].
    pub shift: f32,
    /// The sounds the plugin has beside this one, silent where it was found (an oscillator at no volume): each a map of
    /// its own, from where that one plays alone. They are heard together.
    pub layers: Vec<Self>,
}

/// [`Map::shift`] of a sound that is moved well.
pub const SHIFT: f32 = 0.8;

pub(crate) fn edge(band: f64) -> f64 {
    30.0 * 600f64.powf(band / BANDS as f64)
}

impl Knob {
    /// The positions around `value` and how far it is from the first to the second.
    fn around(&self, value: f32) -> (usize, usize, f32) {
        let after = (self.positions.iter())
            .position(|p| p.value >= value)
            .unwrap_or(self.positions.len() - 1);
        let before = after.saturating_sub(1);
        let (a, b) = (self.positions[before].value, self.positions[after].value);
        let t = match b > a {
            true => ((value - a) / (b - a)).clamp(0.0, 1.0),
            false => 1.0,
        };
        match self.stepped {
            true => (before, after, t.round()),
            false => (before, after, t),
        }
    }

    /// How many positions along its turn `value` is.
    fn along(&self, value: f32) -> f32 {
        let (a, _, t) = self.around(value);
        a as f32 + t
    }

    /// How far a recording with this knob at `from` is from one with it at `to`, as what filtering does not reach.
    fn apart(&self, from: f32, to: f32) -> f32 {
        if same(from, to) {
            return 0.0;
        }
        let miss = |value| match same(value, self.anchor) {
            true => 0.0,
            false => self.mix(self.around(value), |p| p.miss),
        };
        // Between two positions the nearer one's recording stands for both.
        let far = match same(from, self.anchor) || same(to, self.anchor) {
            true => 1.0,
            false => (self.along(from) - self.along(to)).abs().min(1.0),
        };
        far * (miss(to) + 0.3 * miss(from)).max(miss(from))
    }

    fn mix(&self, (a, b, t): (usize, usize, f32), of: impl Fn(&Position) -> f32) -> f32 {
        let (a, b) = (of(&self.positions[a]), of(&self.positions[b]));
        a + (b - a) * t
    }
}

fn same(a: f32, b: f32) -> bool {
    (a - b).abs() <= 1e-5
}

fn between_keys(key: f32) -> f32 {
    let [a, b] = KNOB_KEYS.map(f32::from);
    ((key - a) / (b - a)).clamp(0.0, 1.0)
}

// ---- The bytes ----

struct Out(Vec<u8>);

impl Out {
    fn u32(&mut self, x: usize) {
        self.0.extend((x as u32).to_le_bytes());
    }
    fn f32(&mut self, x: f32) {
        self.0.extend(x.to_le_bytes());
    }
    fn bytes(&mut self, x: &[u8]) {
        self.u32(x.len());
        self.0.extend(x);
    }
}

struct In<'a>(&'a [u8]);

impl<'a> In<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (a, b) = self.0.split_at_checked(n)?;
        self.0 = b;
        Some(a)
    }
    fn u32(&mut self) -> Option<usize> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?) as usize)
    }
    fn f32(&mut self) -> Option<f32> {
        let x = f32::from_le_bytes(self.take(4)?.try_into().ok()?);
        x.is_finite().then_some(x)
    }
    fn bytes(&mut self) -> Option<&'a [u8]> {
        let n = self.u32()?;
        self.take(n)
    }
    /// A count of things of at least `size` bytes each.
    fn count(&mut self, size: usize) -> Option<usize> {
        let n = self.u32()?;
        (n <= self.0.len() / size).then_some(n)
    }
}

/// How alike the map in `bytes` was measured, without reading the rest of it.
pub fn likeness(bytes: &[u8]) -> Option<f32> {
    let mut i = In(bytes.strip_prefix(MAGIC)?);
    i.bytes()?;
    i.f32()
}

impl Map {
    /// The knobs of this sound and of its layers, each once.
    pub fn all_knobs(&self) -> Vec<&Knob> {
        let mut all: Vec<&Knob> = Vec::new();
        for knob in std::iter::once(self)
            .chain(&self.layers)
            .flat_map(|m| &m.knobs)
        {
            if all.iter().all(|k| k.param != knob.param) {
                all.push(knob);
            }
        }
        all
    }

    /// The plugin's param at `place`, in the order of [`Self::anchor`].
    pub fn param(&self, place: usize) -> Option<usize> {
        let knob = self.knobs.get(place).map(|k| k.param);
        let other = || self.others.get(place - self.knobs.len()).map(|o| o.0);
        knob.or_else(other).map(|p| p as usize)
    }

    /// Where the plugin's param `param` is among its knobs and the others.
    pub fn place(&self, param: usize) -> Option<usize> {
        let knobs = self.knobs.iter().map(|k| k.param);
        knobs
            .chain(self.others.iter().map(|o| o.0))
            .position(|p| p as usize == param)
    }

    /// The anchor's value of each.
    pub fn anchor(&self) -> Vec<f32> {
        let knobs = self.knobs.iter().map(|k| k.anchor);
        knobs.chain(self.others.iter().map(|o| o.1)).collect()
    }

    pub fn write(&self) -> Vec<u8> {
        let mut o = Out(MAGIC.to_vec());
        o.bytes(self.plugin.as_bytes());
        o.f32(self.likeness);
        o.f32(self.curve);
        for x in self.loud.iter().flatten() {
            o.f32(*x);
        }
        o.u32(self.knobs.len());
        for knob in &self.knobs {
            o.u32(knob.param as usize);
            o.bytes(knob.name.as_bytes());
            o.bytes(knob.texts.join("\n").as_bytes());
            o.f32(knob.anchor);
            o.u32(knob.stepped.into());
            o.u32(knob.positions.len());
            for p in &knob.positions {
                for x in [p.value, p.pitch, p.side, p.miss] {
                    o.f32(x);
                }
                o.0.extend(p.change.iter().flatten().map(|&x| x as u8));
            }
        }
        let source = |o: &mut Out, [of, position]: [usize; 2], s: &Source| {
            let (from, to) = s.looped.unwrap_or_default();
            for x in [of, position, s.key.into()] {
                o.u32(x);
            }
            for x in [s.hold, from, to] {
                o.u32(x as usize);
            }
            o.bytes(&s.ogg);
        };
        let pointed = |s: &&Source| s.point.is_some();
        o.u32(self.sources.iter().filter(|s| !pointed(s)).count());
        for s in self.sources.iter().filter(|s| !pointed(s)) {
            let of = s.at.map_or([usize::MAX, 0], |(k, p)| [k.into(), p.into()]);
            source(&mut o, of, s);
        }
        // After all that a map without them had: an older reader plays what it knows.
        o.u32(self.pace as usize);
        o.u32(self.others.len());
        for &(param, value) in &self.others {
            o.u32(param as usize);
            o.f32(value);
        }
        o.u32(self.points.len());
        for point in &self.points {
            o.f32(point.own);
            o.u32(point.knobs.len());
            for &(knob, value) in &point.knobs {
                o.u32(knob.into());
                o.f32(value);
            }
        }
        o.u32(self.sources.iter().filter(pointed).count());
        for s in self.sources.iter().filter(pointed) {
            source(&mut o, [s.point.unwrap_or_default().into(), 0], s);
        }
        o.f32(self.shift);
        o.u32(self.layers.len());
        for layer in &self.layers {
            o.bytes(&layer.write());
        }
        o.0
    }

    pub fn read(bytes: &[u8]) -> Option<Self> {
        let mut i = In(bytes.strip_prefix(MAGIC)?);
        let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
        let mut map = Self {
            plugin: text(i.bytes()?),
            likeness: i.f32()?,
            curve: i.f32()?,
            ..Self::default()
        };
        for side in &mut map.loud {
            *side = (0..BANDS).map(|_| i.f32()).collect::<Option<_>>()?;
        }
        let size = MOMENTS * BANDS;
        for _ in 0..i.count(12)? {
            let (param, name) = (i.u32()? as u32, text(i.bytes()?));
            let texts = text(i.bytes()?).lines().map(str::to_owned).collect();
            let (anchor, stepped) = (i.f32()?, i.u32()? != 0);
            let positions = (0..i.count(2 * size)?)
                .map(|_| {
                    let [value, pitch, side, miss] = [i.f32()?, i.f32()?, i.f32()?, i.f32()?];
                    let mut change = || Some(i.take(size)?.iter().map(|&x| x as i8).collect());
                    Some(Position {
                        value,
                        pitch: pitch.clamp(-96.0, 96.0),
                        side,
                        miss,
                        change: [change()?, change()?],
                    })
                })
                .collect::<Option<Vec<_>>>()?;
            if positions.is_empty() {
                return None;
            }
            map.knobs.push(Knob {
                param,
                name,
                texts,
                anchor,
                stepped,
                positions,
            });
        }
        let source = |i: &mut In| {
            let (of, position, key) = (i.u32()?, i.u32()?, i.u32()?);
            let [hold, from, to] = [i.u32()?, i.u32()?, i.u32()?];
            let source = Source {
                at: None,
                point: None,
                key: u8::try_from(key).ok()?.min(127),
                hold: hold as u32,
                looped: (to > from).then_some((from as u32, to as u32)),
                ogg: i.bytes()?.into(),
                sound: Decoded::default(),
            };
            Some((of, position, source))
        };
        for _ in 0..i.count(28)? {
            let (knob, position, mut one) = source(&mut i)?;
            if knob != u32::MAX as usize {
                map.knobs.get(knob)?.positions.get(position)?;
                one.at = Some((knob as u16, position as u16));
            }
            map.sources.push(one);
        }
        map.pace = i.u32().map_or(1, |x| x.clamp(1, 8) as u32);
        // One made before there were points ends here.
        if i.0.is_empty() {
            return Some(map);
        }
        for _ in 0..i.count(8)? {
            map.others.push((i.u32()? as u32, i.f32()?));
        }
        for _ in 0..i.count(8)? {
            let mut point = Point {
                own: i.f32()?,
                ..Point::default()
            };
            for _ in 0..i.count(8)? {
                let (knob, value) = (i.u32()?, i.f32()?);
                if knob >= map.knobs.len() + map.others.len() {
                    return None;
                }
                point.knobs.push((knob as u16, value));
            }
            map.points.push(point);
        }
        for _ in 0..i.count(28)? {
            let (point, _, mut one) = source(&mut i)?;
            map.points.get(point)?;
            one.point = Some(point as u16);
            map.sources.push(one);
        }
        map.shift = i.f32().unwrap_or_default();
        for _ in 0..i.count(4).unwrap_or_default() {
            let layer = Self::read(i.bytes()?)?;
            // One deep.
            if !layer.layers.is_empty() {
                return None;
            }
            map.layers.push(layer);
        }
        Some(map)
    }
}

/// `audio` as a source keeps it.
pub fn pack(audio: &[Vec<f32>; 2]) -> Arc<[u8]> {
    let mut ogg = OggEncoder::new(RATE, false);
    ogg.push(audio);
    ogg.finish().into()
}

// ---- Playing ----

const WINDOW: usize = 2048;
const LATER: usize = WINDOW / 2;
/// The frames a held sound gives way to its release in.
const YIELD: usize = 128;
const VOICES: usize = 12;
const PITCH_BEND: usize = 4;
/// The velocity the plugin was recorded at, of 127.
pub const VELOCITY: u8 = 100;

#[derive(Debug)]
pub struct Sound {
    /// 16 bits: a map holds minutes of them. One side of a mono one stands for both.
    sides: [Arc<[i16]>; 2],
    /// What one step of them is worth.
    unit: f32,
    /// Its level at each hundredth of a second, for a note let go before it was.
    level: Vec<f32>,
}

impl Sound {
    fn read(ogg: &[u8]) -> Option<Self> {
        let data = decode_with_limit(ogg, 20 * RATE as usize).ok()?;
        let right = data.right.clone().unwrap_or_else(|| data.left.clone());
        let level = (data.left.chunks(480).zip(right.chunks(480)))
            .map(|(l, r)| {
                let sum: f32 = l.iter().chain(r).map(|x| x * x).sum();
                (sum / 960.0).sqrt()
            })
            .collect();
        let peak = (data.left.iter().chain(right.iter())).fold(1e-9f32, |m, x| m.max(x.abs()));
        let unit = peak / 32767.0;
        let small = |side: &[f32]| -> Arc<[i16]> {
            (side.iter()).map(|x| (x / unit).round() as i16).collect()
        };
        let left = small(&data.left);
        let right = Some(small(&right)).filter(|r| *r != left);
        (left.len() > 4).then(|| Sound {
            sides: [left.clone(), right.unwrap_or(left)],
            unit,
            level,
        })
    }
}

struct Voice {
    on: bool,
    key: u8,
    sound: usize,
    gain: f32,
    pan: f32,
    /// Output frames made so far, and when it was let go.
    at: u64,
    released: Option<u64>,
    /// Where the recording is read, and the gain of its release.
    read: f64,
    fall: f32,
    /// The pieces' sum, read from `out`.
    ring: [Vec<f32>; 2],
    out: usize,
}

/// The knobs as a source was recorded.
struct Setting {
    values: Vec<f32>,
    /// [`Point::own`].
    own: f32,
    pitch: f32,
    /// What they change in each band over the held sound, dB, per key of [`KNOB_KEYS`].
    held: [[f32; BANDS]; 2],
}

/// As many recordings are decoded before a map plays; more wait until a note needs them.
const READY: usize = 160;
/// The same of each layer.
const LAYER_READY: usize = 40;

pub struct Mapped {
    rate: f64,
    map: Map,
    /// The recordings that are decoded, by source.
    sounds: Vec<Option<Arc<Sound>>>,
    /// Where the knobs stood in each source, by its place in `settings`.
    stands: Vec<usize>,
    settings: Vec<Setting>,
    values: Vec<f32>,
    voices: Vec<Voice>,
    /// Per bin, the band below it and how far it is to the next.
    bins: Vec<(usize, f32)>,
    window: Vec<f64>,
    work: [Vec<f64>; 2],
    bend: f32,
    slide: [f32; 3],
    layers: Vec<Self>,
}

/// How many semitones knobs at `values` move the sound from the anchor's pitch.
fn pitch_of(map: &Map, values: &[f32]) -> f32 {
    (map.knobs.iter().zip(values))
        .filter(|(k, v)| !same(k.anchor, **v))
        .map(|(k, v)| k.mix(k.around(*v), |p| p.pitch))
        .sum()
}

impl Setting {
    fn new(map: &Map, values: Vec<f32>, own: f32) -> Self {
        let mut held = [[0.0; BANDS]; 2];
        for (knob, &value) in map.knobs.iter().zip(&values) {
            if same(knob.anchor, value) {
                continue;
            }
            let around = knob.around(value);
            for (key, held) in held.iter_mut().enumerate() {
                for (band, held) in held.iter_mut().enumerate() {
                    *held += knob.mix(around, |p| over(&p.change[key], band));
                }
            }
        }
        Self {
            own,
            pitch: pitch_of(map, &values),
            values,
            held,
        }
    }
}

impl Source {
    fn decoded(&self) -> Option<Arc<Sound>> {
        (self
            .sound
            .get_or_init(|| Sound::read(&self.ogg).map(Arc::new)))
        .clone()
    }
}

impl Mapped {
    /// `map` at `sample_rate`; param `1 + i` is the plugin's knob `i`.
    pub fn new(sample_rate: f32, map: Map) -> Self {
        Self::ready(sample_rate, map, READY)
    }

    fn ready(sample_rate: f32, mut map: Map, ready: usize) -> Self {
        let layers = (std::mem::take(&mut map.layers).into_iter())
            .map(|layer| Self::ready(sample_rate, layer, LAYER_READY))
            .collect();
        let rate = f64::from(sample_rate);
        let sounds = (map.sources.iter().enumerate())
            .map(|(i, s)| if i < ready { s.decoded() } else { None })
            .collect();
        let anchor = map.anchor();
        let mut settings = vec![Setting::new(&map, anchor.clone(), 0.0)];
        let mut known = std::collections::HashMap::from([((None, None), 0)]);
        let stands = (map.sources.iter())
            .map(|s| {
                *known.entry((s.at, s.point)).or_insert_with(|| {
                    let mut values = anchor.clone();
                    if let Some((k, p)) = s.at {
                        values[usize::from(k)] =
                            map.knobs[usize::from(k)].positions[usize::from(p)].value;
                    }
                    for &(k, value) in s
                        .point
                        .iter()
                        .flat_map(|&p| &map.points[usize::from(p)].knobs)
                    {
                        values[usize::from(k)] = value;
                    }
                    let own = s.point.map_or(0.0, |p| map.points[usize::from(p)].own);
                    settings.push(Setting::new(&map, values, own));
                    settings.len() - 1
                })
            })
            .collect();
        let bins = (0..=WINDOW / 2)
            .map(|k| {
                let hz = (k as f64 * rate / WINDOW as f64).max(1.0);
                // A band's level stands at its middle.
                let band = (hz / 30.0).ln() / 600f64.ln() * BANDS as f64 - 0.5;
                let band = band.clamp(0.0, (BANDS - 1) as f64);
                let low = (band as usize).min(BANDS - 2);
                (low, (band - low as f64) as f32)
            })
            .collect();
        let window = (0..WINDOW)
            .map(|i| (PI * (i as f64 + 0.5) / WINDOW as f64).sin())
            .collect();
        let voices = (0..VOICES)
            .map(|_| Voice {
                on: false,
                key: 0,
                sound: 0,
                gain: 0.0,
                pan: 0.0,
                at: 0,
                released: None,
                read: 0.0,
                fall: 1.0,
                ring: [vec![0.0; WINDOW], vec![0.0; WINDOW]],
                out: 0,
            })
            .collect();
        let mut new = Self {
            layers,
            rate,
            values: anchor.clone(),
            map,
            sounds,
            stands,
            settings,
            voices,
            bins,
            window,
            work: [vec![0.0; WINDOW], vec![0.0; WINDOW]],
            bend: 0.0,
            slide: [0.0; 3],
        };
        // A layer stands where this sound was found, not where it was measured.
        new.stand(&anchor);
        new
    }

    /// Whether nothing would be heard as the knobs stand.
    fn silent(&self, key: u8) -> bool {
        let blend = between_keys(f32::from(key));
        let now = Setting::new(&self.map, self.values.clone(), 0.0);
        let loud = |band: usize| self.loud(blend, band);
        let loudest = (0..BANDS).map(loud).fold(f32::MIN, f32::max);
        (0..BANDS).all(|band| {
            let held = now.held[0][band] + (now.held[1][band] - now.held[0][band]) * blend;
            loud(band) + held < loudest - 55.0
        })
    }

    /// The recording that needs the least made of it to play `key` as the knobs stand.
    fn choose(&mut self, key: u8) -> Option<usize> {
        let blend = between_keys(f32::from(key));
        let now = Setting::new(&self.map, self.values.clone(), 0.0);
        let mix = |s: &Setting, band: usize| {
            s.held[0][band] + (s.held[1][band] - s.held[0][band]) * blend
        };
        let wanted: [f32; BANDS] = std::array::from_fn(|band| mix(&now, band));
        let loud: [f32; BANDS] = std::array::from_fn(|band| self.loud(blend, band) + wanted[band]);
        let loudest = loud.iter().copied().fold(f32::MIN, f32::max);
        // How far the knobs are from the anchor, and from each setting.
        let away = |setting: &Setting| -> f32 {
            (setting.values.iter().zip(&self.values))
                .map(|(a, b)| (a - b).abs())
                .sum()
        };
        let away_anchor = away(&self.settings[0]);
        let nearer = |own: f32, far: f32, other: f32| match far + other > 1e-4 {
            true => own * far / (far + other),
            false => 0.0,
        };
        // What a preset has of its own is heard as far as the knobs stand near it.
        let preset = (self.settings.iter().filter(|s| s.own > 0.0))
            .map(|s| nearer(s.own, away_anchor, away(s)))
            .fold(0.0, f32::max);
        // What has to be made of a recording of each setting, but for its key.
        let costs = self.settings.iter().map(|setting| {
            let own = match setting.own > 0.0 {
                true => nearer(setting.own, away(setting), away_anchor),
                false => preset,
            };
            let knobs = self.map.knobs.iter().zip(&setting.values);
            let miss: f32 = (knobs.zip(&self.values))
                .map(|((knob, &from), &to)| knob.apart(from, to))
                .sum();
            let (mut sum, mut weight) = (0.0, 1e-6);
            for band in 0..BANDS {
                let w = (loud[band] - loudest + 50.0).max(0.0);
                let gain = wanted[band] - mix(setting, band);
                sum += w * if gain > 0.0 { gain } else { -0.4 * gain };
                weight += w;
            }
            60.0 * (miss + own) + sum / weight
        });
        let costs: Vec<f32> = costs.collect();
        let a_semitone = match self.map.shift > 0.0 {
            true => self.map.shift,
            false => SHIFT,
        };
        let cost = |i: usize| {
            let setting = &self.settings[self.stands[i]];
            let shift =
                f32::from(key) - f32::from(self.map.sources[i].key) + now.pitch - setting.pitch;
            costs[self.stands[i]] + a_semitone * shift.abs()
        };
        let mut by_cost: Vec<(usize, f32)> =
            (0..self.map.sources.len()).map(|i| (i, cost(i))).collect();
        by_cost.sort_by(|a, b| a.1.total_cmp(&b.1));
        by_cost.into_iter().map(|x| x.0).find(|&i| {
            let sound = &mut self.sounds[i];
            if sound.is_none() {
                *sound = self.map.sources[i].decoded();
            }
            sound.is_some()
        })
    }

    /// Every knob at once, in the order of [`Map::anchor`].
    pub(crate) fn stand(&mut self, values: &[f32]) {
        for (now, &value) in self.values.iter_mut().zip(values) {
            *now = value;
        }
        for layer in &mut self.layers {
            for (place, &value) in values.iter().enumerate() {
                let own = self.map.param(place).and_then(|p| layer.map.place(p));
                if let Some(own) = own {
                    layer.values[own] = value;
                }
            }
        }
    }

    fn loud(&self, blend: f32, band: usize) -> f32 {
        let [a, b] = &self.map.loud;
        a[band] + (b[band] - a[band]) * blend
    }

    /// The gain of each band, dB, for `voice` now.
    fn gains(&self, voice: &Voice, gains: &mut [f32; BANDS], sides: &mut f32) {
        let hz = self.rate / f64::from(RATE) * HOP as f64 * f64::from(self.map.pace.max(1));
        // A piece is heard around its middle, half a window after it starts.
        let now = voice.at as f64
            + if voice.out == 0 && voice.at == 0 {
                0.0
            } else {
                LATER as f64
            };
        let moment = match voice.released {
            Some(r) if now >= r as f64 => {
                let held = (r as f64 / hz).min(HELD as f64);
                // From where it was let go to the measured release.
                let since = (now - r as f64) / hz;
                match since < 0.5 {
                    true => held + (HELD as f64 - held) * since * 2.0,
                    false => HELD as f64 + since,
                }
            }
            _ => (now / hz).min((HELD - 1) as f64),
        };
        let moment = moment.min((MOMENTS - 1) as f64);
        let (m, mt) = (moment as usize, moment.fract() as f32);
        let n = (m + 1).min(MOMENTS - 1);
        let blend = between_keys(f32::from(voice.key));
        let mut add = |p: &Position, share: f32| {
            if share == 0.0 {
                return;
            }
            *sides += p.side * share;
            for (change, share) in p.change.iter().zip([1.0 - blend, blend].map(|x| x * share)) {
                let (a, b) = (share * (1.0 - mt) * STEP_DB, share * mt * STEP_DB);
                if share == 0.0 {
                    continue;
                }
                let (from, to) = (&change[m * BANDS..][..BANDS], &change[n * BANDS..][..BANDS]);
                for ((gain, &x), &y) in gains.iter_mut().zip(from).zip(to) {
                    *gain += a * f32::from(x) + b * f32::from(y);
                }
            }
        };
        let setting = &self.settings[self.stands[voice.sound]];
        // What a knob does between two of its positions, where they are far apart, moves as a volume does and not by
        // even decibels: half way to silence is not half way down to it.
        let mut far: Vec<(usize, usize, usize, f32, f32)> = Vec::new();
        let knobs = self.map.knobs.iter().zip(&self.values).zip(&setting.values);
        for (k, ((knob, &value), &from)) in knobs.enumerate() {
            if same(from, value) {
                continue;
            }
            for (value, sign) in [(value, 1.0), (from, -1.0)] {
                if same(knob.anchor, value) {
                    continue;
                }
                let (a, b, t) = knob.around(value);
                add(&knob.positions[a], sign * (1.0 - t));
                add(&knob.positions[b], sign * t);
                if t > 0.0 && t < 1.0 {
                    far.push((k, a, b, t, sign));
                }
            }
        }
        for (k, a, b, t, sign) in far {
            let positions = &self.map.knobs[k].positions;
            for (key, share) in [1.0 - blend, blend].into_iter().enumerate() {
                if share == 0.0 {
                    continue;
                }
                let at = |p: usize, band: usize| {
                    let change = &positions[p].change[key];
                    let (x, y) = (change[m * BANDS + band], change[n * BANDS + band]);
                    (f32::from(x) + (f32::from(y) - f32::from(x)) * mt) * STEP_DB
                };
                for (band, gain) in gains.iter_mut().enumerate() {
                    let (x, y) = (at(a, band), at(b, band));
                    if (x - y).abs() > FAR_DB {
                        let even = x + (y - x) * t;
                        let volume = 10f32.powf(x / 20.0) * (1.0 - t) + 10f32.powf(y / 20.0) * t;
                        *gain += sign * share * (20.0 * volume.max(1e-6).log10() - even);
                    }
                }
            }
        }
    }

    /// The next piece of voice `i`: read, filtered and added to what it plays.
    fn piece(&mut self, i: usize) {
        let voice = &self.voices[i];
        let hold = f64::from(self.map.sources[voice.sound].hold);
        if voice.at == 0 || voice.read >= hold || voice.released.is_none_or(|r| r > voice.at) {
            self.make(i);
            return;
        }
        // Let go: the half window made already is of the held sound. The release is made from its very start, as a
        // note's is, and the held sound gives way to it at once.
        let out = voice.out;
        let place = move |k: usize| (out + k) % WINDOW;
        let was = [0, 1].map(|side| -> [f32; YIELD] {
            std::array::from_fn(|k| self.voices[i].ring[side][place(k)])
        });
        self.voices[i].out = place(WINDOW - LATER);
        self.make(i);
        let voice = &mut self.voices[i];
        voice.out = out;
        for (ring, was) in voice.ring.iter_mut().zip(was) {
            for (k, was) in was.into_iter().enumerate() {
                let new = &mut ring[place(k)];
                *new = was + (*new - was) * (k as f32 + 0.5) / YIELD as f32;
            }
        }
        self.make(i);
    }

    fn make(&mut self, i: usize) {
        let mut voice = std::mem::replace(&mut self.voices[i], QUIET);
        let Some(sound) = &self.sounds[voice.sound] else {
            return;
        };
        let source = &self.map.sources[voice.sound];
        let own_pitch = self.settings[self.stands[voice.sound]].pitch;
        let shift = f32::from(voice.key) - f32::from(source.key)
            + pitch_of(&self.map, &self.values)
            - own_pitch
            + self.bend
            + self.slide[0];
        let step = 2f64.powf(f64::from(shift) / 12.0) * f64::from(RATE) / self.rate;
        let hold = f64::from(source.hold);
        if voice.released.is_some_and(|r| r <= voice.at) && voice.read < hold {
            // On to its release, as loud as it was.
            let level = |at: f64| {
                let i = (at / 480.0) as usize;
                sound.level[i.min(sound.level.len() - 1)]
            };
            let (now, then) = (level(voice.read.max(0.0)), level((hold - 480.0).max(0.0)));
            voice.fall = (now / then.max(1e-5)).min(4.0);
            voice.read = hold;
        }
        // The first piece starts half a window early, so the note's start is whole.
        let from = voice.read - LATER as f64 * step;
        let [re, im] = &mut self.work;
        let [left, right] = &sound.sides;
        let unit = f64::from(sound.unit);
        let mut at = from;
        let held = voice.released.is_none_or(|r| r > voice.at);
        for ((l, r), &w) in re.iter_mut().zip(im.iter_mut()).zip(&self.window) {
            let mut place = at;
            if held && let Some((a, b)) = source.looped {
                let (a, b) = (f64::from(a), f64::from(b));
                if place >= b {
                    place = a + (place - a) % (b - a);
                }
            }
            *l = f64::from(read(left, place)) * w * unit;
            *r = f64::from(read(right, place)) * w * unit;
            at += step;
        }
        fft(re, im);
        let (mut gains, mut side) = ([0.0f32; BANDS], 0.0);
        self.gains(&voice, &mut gains, &mut side);
        // A band is filtered where it was heard: the anchor's harmonics stay where the pitch puts them.
        let gains = gains.map(|g| f64::from(g.clamp(-110.0, MOST_BOOST)) / 20.0);
        let [re, im] = &mut self.work;
        for k in 0..=WINDOW / 2 {
            let (band, t) = self.bins[k];
            let gain = gains[band] + (gains[band + 1] - gains[band]) * f64::from(t);
            let gain = match gain * 20.0 <= f64::from(NOTHING_DB) {
                true => 0.0,
                false => 10f64.powf(gain),
            };
            re[k] *= gain;
            im[k] *= gain;
            if k > 0 && k < WINDOW / 2 {
                re[WINDOW - k] *= gain;
                im[WINDOW - k] *= gain;
            }
        }
        // Back: the inverse is the forward one with its parts swapped.
        fft(im, re);
        let turn = f64::from(side) / 2.0;
        let level = f64::from(voice.fall) / WINDOW as f64;
        let sides = [-turn, turn].map(|db| 10f64.powf(db / 20.0) * level);
        for (ring, (part, gain)) in voice
            .ring
            .iter_mut()
            .zip([(&*re, sides[0]), (&*im, sides[1])])
        {
            for (i, (&x, &w)) in part.iter().zip(&self.window).enumerate() {
                let to = &mut ring[(voice.out + i) % WINDOW];
                // The half before is the last piece's end; the half after starts anew.
                *to = if i < LATER { *to } else { 0.0 } + (x * w * gain) as f32;
            }
        }
        // It ends where its recording does.
        let last = left.len() as f64;
        voice.on = voice.read < last + 2.0 * LATER as f64 * step;
        voice.read += LATER as f64 * step;
        if held && let Some((a, b)) = source.looped {
            let (a, b) = (f64::from(a), f64::from(b));
            if voice.read >= b + LATER as f64 * step {
                voice.read -= ((voice.read - b) / (b - a)).ceil() * (b - a);
            }
        }
        self.voices[i] = voice;
    }
}

const QUIET: Voice = Voice {
    on: false,
    key: 0,
    sound: 0,
    gain: 0.0,
    pan: 0.0,
    at: 0,
    released: None,
    read: 0.0,
    fall: 1.0,
    ring: [Vec::new(), Vec::new()],
    out: 0,
};

/// `change` in `band`, dB, over the held sound.
fn over(change: &[i8], band: usize) -> f32 {
    let moments = [2, 8, 16, 24];
    let sum: f32 = moments
        .iter()
        .map(|m| f32::from(change[m * BANDS + band]))
        .sum();
    sum * STEP_DB / moments.len() as f32
}

fn read(x: &[i16], at: f64) -> f32 {
    if at < 0.0 {
        return 0.0;
    }
    let i = at as usize;
    let Some(p) = x.get(i.saturating_sub(1)..i + 3) else {
        return 0.0;
    };
    let t = at.fract() as f32;
    let [a, b, c, d] = if i == 0 {
        [p[0], p[0], p[1], p[2]]
    } else {
        [p[0], p[1], p[2], p[3]]
    }
    .map(f32::from);
    // Catmull-Rom.
    b + 0.5 * t * (c - a + t * (2.0 * a - 5.0 * b + 4.0 * c - d + t * (3.0 * (b - c) + d - a)))
}

impl Instrument for Mapped {
    fn set_parameter(&mut self, index: usize, value: f32) {
        if let Some(i) = self.map.place(index.wrapping_sub(1)) {
            self.values[i] = value;
        }
        for layer in &mut self.layers {
            layer.set_parameter(index, value);
        }
    }

    fn note_on(&mut self, key: u8, velocity: f32, pan: f32) {
        self.note_off(key);
        let sound = self.choose(key);
        // A recording of a preset has all of it.
        let whole = sound.is_some_and(|s| self.settings[self.stands[s]].own > 0.0);
        for layer in &mut self.layers {
            if !whole && !layer.silent(key) {
                layer.note_on(key, velocity, pan);
            }
        }
        let Some(sound) = sound else {
            return;
        };
        let slot = (self.voices.iter().position(|v| !v.on))
            .or_else(|| (0..VOICES).max_by_key(|&i| self.voices[i].at))
            .unwrap_or(0);
        let voice = &mut self.voices[slot];
        voice.ring.iter_mut().for_each(|r| r.fill(0.0));
        let ring = std::mem::take(&mut voice.ring);
        let gain = (velocity * 127.0 / f32::from(VELOCITY)).powf(self.map.curve);
        *voice = Voice {
            on: true,
            key,
            sound,
            gain,
            pan: pan * 2.0 - 1.0,
            ring,
            ..QUIET
        };
    }

    fn note_off(&mut self, key: u8) {
        for v in &mut self.voices {
            if v.on && v.key == key && v.released.is_none() {
                v.released = Some(v.at);
            }
        }
        for layer in &mut self.layers {
            layer.note_off(key);
        }
    }

    fn all_notes_off(&mut self) {
        for v in &mut self.voices {
            v.released.get_or_insert(v.at);
        }
        self.layers.iter_mut().for_each(Self::all_notes_off);
    }

    fn reset(&mut self) {
        self.voices.iter_mut().for_each(|v| v.on = false);
        self.layers.iter_mut().for_each(Self::reset);
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], context: ProcessContext) {
        for layer in &mut self.layers {
            layer.process(left, right, context);
        }
        for i in 0..VOICES {
            let mut done = 0;
            while done < left.len() && self.voices[i].on {
                let voice = &self.voices[i];
                if voice.out.is_multiple_of(LATER) {
                    if voice.at == 0 {
                        // The half window before the note, whose second half is the note's start.
                        self.piece(i);
                        let voice = &mut self.voices[i];
                        voice.out = LATER;
                    }
                    self.piece(i);
                }
                let voice = &mut self.voices[i];
                let n = (left.len() - done).min(LATER - voice.out % LATER);
                let pan = (voice.pan + self.slide[1]).clamp(-1.0, 1.0);
                let gain = (voice.gain + self.slide[2]).max(0.0);
                let (l, r) = ((1.0 - pan).min(1.0) * gain, (1.0 + pan).min(1.0) * gain);
                for k in 0..n {
                    left[done + k] += voice.ring[0][voice.out + k] * l;
                    right[done + k] += voice.ring[1][voice.out + k] * r;
                }
                voice.out = (voice.out + n) % WINDOW;
                voice.at += n as u64;
                done += n;
            }
        }
    }

    fn set_controller(&mut self, index: usize, value: f32) {
        if index == PITCH_BEND {
            self.bend = 4.0 * value - 2.0;
        }
        for layer in &mut self.layers {
            layer.set_controller(index, value);
        }
    }

    fn set_slide(&mut self, pitch: f32, pan: f32, velocity: f32) {
        self.slide = [pitch, pan * 2.0, velocity * 127.0 / f32::from(VELOCITY)];
        for layer in &mut self.layers {
            layer.set_slide(pitch, pan, velocity);
        }
    }
}
