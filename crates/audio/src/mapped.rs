//! A plugin's sound with its knobs (type 1010): one-cycle waves recorded from the plugin, played through the filter,
//! envelope, delay and slow-modulation laws measured by moving its knobs one at a time.
//!
//! The recorded waves and what a sound fixes besides its knobs come from the module's data ([`Sound`]); the module
//! holds no wave of its own, so without data it is silent. The laws are FabFilter Twin 2's, the first plugin mapped.
//!
//! Rendering runs in ticks of [`TICK`] frames: cutoffs, tables and the envelope's line update once per tick.

use std::f64::consts::{PI, TAU};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::ProcessContext;
use crate::instrument::Instrument;

/// The module type.
pub const MAPPED: u16 = 1010;

pub const WAVE: usize = 1;
pub const LEVEL_1: usize = 2;
pub const LEVEL_2: usize = 3;
pub const DETUNE: usize = 4;
pub const SYNC: usize = 5;
pub const FREQ_1: usize = 6;
pub const PEAK_1: usize = 7;
pub const SPREAD_1: usize = 8;
pub const DRIVE: usize = 9;
pub const FREQ_2: usize = 10;
pub const PEAK_2: usize = 11;
pub const MOTION: usize = 12;
pub const CYCLE: usize = 13;
pub const ATTACK: usize = 14;
pub const RELEASE: usize = 15;
pub const DRY: usize = 16;
pub const VOLUME: usize = 17;
pub const DELAY_LEVEL: usize = 18;
pub const DELAY_TIME: usize = 19;
pub const DELAY_REPEAT: usize = 20;
pub const DELAY_TONE: usize = 21;
pub const PARAMS: usize = 22;

/// Every param's default, in index order.
pub const DEFAULTS: [f32; PARAMS] = [
    1.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.5, 0.0, 1.0, 0.0, 0.0, 0.62, 0.0, 0.0, 1.0, 0.25,
    0.0, 0.5, 0.5, 1.0,
];

/// The waves, by `Wave`'s item.
pub const WAVES: usize = 4;

/// What a knob at `v` (0…1) means, in the plugin's own knob units.
pub mod knob {
    use super::*;
    pub const DETUNE_CENTS: f64 = 40.0;
    pub const SYNC_OCTAVES: f64 = 2.0;
    pub const DRIVE_MAX: f64 = 20.0;
    pub const MOTION_MAX: f64 = 1.5;
    pub const VOLUME_MAX: f64 = 4.0;
    pub const REPEAT_MAX: f64 = 0.6;
    pub const PEAK_MAX: f64 = 0.9;
    pub const TIME: [f64; 2] = [0.1, 4.0];
    pub const DELAY: [f64; 2] = [0.02, 1.0];
    /// Attack and Release stop at half the plugin's range (2.9 s and 3.7 s).
    pub const EG_MAX: f64 = 0.5;

    pub fn wave(v: f32) -> usize {
        (v.clamp(0.0, 1.0) * (WAVES - 1) as f32).round() as usize
    }
    pub fn filter(v: f32) -> f64 {
        0.2 + 0.8 * f64::from(v)
    }
    pub fn tone(v: f32) -> f64 {
        0.3 + 0.7 * f64::from(v)
    }
    pub fn log([lo, hi]: [f64; 2], v: f32) -> f64 {
        lo * (hi / lo).powf(f64::from(v))
    }
    /// Hz of a frequency knob.
    pub fn hz(v: f64) -> f64 {
        4.812 * (75615.8f64 / 4.812).powf(v.clamp(-0.1, 1.1))
    }
    /// Seconds of the attack and release knobs.
    pub fn attack(v: f64) -> f64 {
        0.001
            + if v < 0.25 {
                14.4 * v * v
            } else {
                line(v, &[(0.25, 0.9), (0.5, 2.881), (0.75, 8.956), (1.0, 18.0)])
            }
    }
    pub fn release(v: f64) -> f64 {
        0.0058
            + if v < 0.25 {
                18.4 * v * v
            } else {
                line(v, &[(0.25, 1.15), (0.5, 3.685), (0.75, 11.45), (1.0, 23.0)])
            }
    }
}

fn line(x: f64, points: &[(f64, f64)]) -> f64 {
    let at = points.iter().position(|p| x <= p.0);
    match at {
        Some(0) => points[0].1,
        Some(i) => {
            let ((a, b), (c, d)) = (points[i - 1], points[i]);
            b + (d - b) * (x - a) / (c - a)
        }
        None => points[points.len() - 1].1,
    }
}

fn q_of(peak: f64) -> f64 {
    const POINTS: [(f64, f64); 5] = [
        (0.0, 0.63),
        (0.25, 1.6),
        (0.5, 2.8),
        (0.75, 5.93),
        (1.0, 40.0),
    ];
    let i = POINTS.iter().position(|p| peak <= p.0).unwrap_or(4).max(1);
    let ((a, b), (c, d)) = (POINTS[i - 1], POINTS[i]);
    b * (d / b).powf(((peak - a) / (c - a)).clamp(0.0, 1.0))
}

fn repeat(v: f64) -> f64 {
    if v <= 0.5 {
        1.96 * v * v
    } else {
        line(v, &[(0.5, 0.49), (0.75, 0.915), (1.0, 1.1)])
    }
}

/// The envelope's rise, as measured: nearly straight, softer at its start.
fn rise(u: f64) -> f64 {
    line(
        u,
        &[
            (0.0, 0.0),
            (0.08, 0.036),
            (0.14, 0.1),
            (0.27, 0.28),
            (0.42, 0.48),
            (0.83, 0.9),
            (1.0, 1.0),
        ],
    )
}

/// The filter's own distortion: it leans to one side, so it adds even harmonics too.
fn drive(x: f64, d: f64) -> f64 {
    const BIAS: f64 = 0.2;
    let t = BIAS.tanh();
    ((d * x + BIAS).tanh() - t) / (d * (1.0 - t * t))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Osc {
    /// The wave, as [`WAVE`]'s item; oscillator 1's is the knob's.
    pub wave: usize,
    pub octave: f64,
    pub detune: f64,
    /// In octaves; oscillator 1's is the knob's.
    pub sync: f64,
    /// The level knob at which its amplitude is `amplitude`, and where it stands where no knob here sets it.
    pub level: f64,
    pub amplitude: f64,
    pub pan: f64,
    /// Its level rises with an envelope of this attack knob.
    pub attack: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Response {
    #[default]
    Low,
    High,
    Band,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Filter {
    pub on: bool,
    pub response: Response,
    /// 2-pole stages: 1 is 12 dB per octave.
    pub stages: usize,
    /// Q of the stages after the first.
    pub q: f64,
    /// Cutoff spread between the channels (filter 2's; filter 1's is a knob).
    pub spread: f64,
    /// How far envelope 2 moves the cutoff.
    pub envelope: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Routing {
    #[default]
    Serial,
    Parallel,
    PerOsc,
}

/// What a sound is besides its knobs.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Sound {
    /// Per wave, the harmonics (cosine, sine) recorded at C3 and at C5.
    pub waves: [[Vec<[f64; 2]>; 2]; WAVES],
    pub oscs: Vec<Osc>,
    /// How far the two unison voices sit apart, 0…1.
    pub unison_spread: f64,
    pub filters: [Filter; 2],
    pub routing: Routing,
    /// Envelope 2's attack knob.
    pub envelope_2: f64,
    /// Right over left delay time, right minus left repeat, second minus first tone.
    pub delay_ratio: f64,
    pub repeat_right: f64,
    pub tone_2: f64,
    pub cross: [f64; 2],
    pub delay_peak: [f64; 2],
    pub delay_band: bool,
    pub delay_parallel: bool,
    /// The delay's distortion: after its filters (serial) or inside them (parallel).
    pub delay_drive: f64,
    /// The slow modulation's steps, and what it moves on the delay's filters: cutoff and peak.
    pub steps: Vec<f64>,
    pub motion: [f64; 2],
}

/// Starts a mapped module's data; the [`Sound`] follows as JSON.
pub const MAGIC: &[u8] = b"KNOB";

const TICK: usize = 16;
const VOICES: usize = 10;
const TABLE: usize = 2048;
/// Tables per wave and key: 256 harmonics, 128 … 1.
const LEVELS: usize = 9;
const RING: usize = 1 << 19;
/// The knob the note's default velocity (100 of 127) plays at.
const VELOCITY: f32 = 100.0 / 127.0;
const PITCH_BEND: usize = 4;

#[derive(Clone, Copy, Default)]
struct Stage(f64, f64);

#[derive(Clone, Copy)]
struct Voice {
    key: u8,
    gain: f64,
    pan: f64,
    /// Frames since it started, and when it was released.
    at: u64,
    released: Option<u64>,
    phase: [[f64; 2]; 3],
    /// Per filter and channel.
    stages: [[[Stage; 4]; 2]; 2],
    on: bool,
}

const QUIET: Voice = Voice {
    key: 0,
    gain: 0.0,
    pan: 0.0,
    at: 0,
    released: None,
    phase: [[0.0; 2]; 3],
    stages: [[[Stage(0.0, 0.0); 4]; 2]; 2],
    on: false,
};

/// A [`Sound`] with its waves' tables, which take a while to add up: made once and shared by every engine that plays it.
pub struct Loaded {
    sound: Sound,
    /// Per wave, recorded key and level, `TABLE + 1` samples.
    tables: Vec<f32>,
}

pub struct Mapped {
    rate: f64,
    sound: Option<Arc<Loaded>>,
    p: [f32; PARAMS],
    voices: [Voice; VOICES],
    ring: [Vec<f32>; 2],
    head: usize,
    delay: Option<[f64; 2]>,
    filters: [[Stage; 2]; 2],
    /// Frames the delay's output has been silent.
    silent: usize,
    cycle: f64,
    bend: f64,
    slide: [f64; 3],
    seed: u32,
}

fn stage(s: &mut Stage, x: f64, g: f64, k: f64, r: Response) -> f64 {
    let a = 1.0 / (1.0 + g * (g + k));
    let v3 = x - s.1;
    let v1 = a * (s.0 + g * v3);
    let v2 = s.1 + g * v1;
    *s = Stage(2.0 * v1 - s.0, 2.0 * v2 - s.1);
    match r {
        Response::Low => v2,
        Response::High => x - k * v1 - v2,
        Response::Band => k * v1,
    }
}

impl Loaded {
    pub fn new(sound: Sound) -> Self {
        let mut tables = Vec::new();
        tables.reserve_exact(WAVES * 2 * LEVELS * (TABLE + 1));
        for harmonics in sound.waves.iter().flatten() {
            for level in 0..LEVELS {
                let mut t = [0.0f64; TABLE];
                for (h, &[re, im]) in harmonics.iter().take(256 >> level).enumerate() {
                    let (s, c) = (TAU * (h + 1) as f64 / TABLE as f64).sin_cos();
                    let (mut x, mut y) = (1.0, 0.0);
                    for out in &mut t {
                        *out += re * x - im * y;
                        (x, y) = (x * c - y * s, x * s + y * c);
                    }
                }
                tables.extend(t.iter().chain([&t[0]]).map(|&v| v as f32));
            }
        }
        Self { sound, tables }
    }
}

impl Mapped {
    /// Silent without a `sound`. At most three oscillators and four stages are played.
    pub fn new(sample_rate: f32, sound: Option<Arc<Loaded>>) -> Self {
        let ring = if sound.is_some() { RING } else { 0 };
        Self {
            rate: f64::from(sample_rate),
            sound,
            p: DEFAULTS,
            voices: [QUIET; VOICES],
            ring: [vec![0.0; ring], vec![0.0; ring]],
            head: 0,
            delay: None,
            filters: Default::default(),
            silent: usize::MAX,
            cycle: 0.0,
            bend: 0.0,
            slide: [0.0; 3],
            seed: 0x9E37_79B9,
        }
    }

    fn random(&mut self) -> f64 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 17;
        self.seed ^= self.seed << 5;
        f64::from(self.seed) / 4_294_967_296.0
    }

    fn envelope(&self, voice: &Voice, at: u64, attack: f64, release: f64) -> f64 {
        let t = at as f64 / self.rate;
        match voice.released {
            Some(r) if at > r => {
                let r = r as f64 / self.rate;
                let u = 1.0 - (t - r) / release;
                rise((r / attack).min(1.0)) * u.max(0.0).powi(2)
            }
            _ => rise((t / attack).min(1.0)),
        }
    }

    fn tick(&mut self, left: &mut [f32], right: &mut [f32]) {
        let Some(loaded) = self.sound.take() else {
            return;
        };
        let sound = &loaded.sound;
        let n = left.len();
        let mut out = [[0.0f64; TICK]; 2];
        let mut played = false;
        for i in 0..VOICES {
            if self.voices[i].on {
                let mut voice = self.voices[i];
                self.voice(&loaded, &mut voice, n, &mut out);
                self.voices[i] = voice;
                played = true;
            }
        }
        if played {
            self.silent = 0;
        }
        let dry = f64::from(self.p[DRY]).powi(2);
        let wet = f64::from(self.p[DELAY_LEVEL]);
        if wet > 0.0 && self.silent < self.rate as usize * 2 {
            self.echo(sound, dry, wet, n, &mut out);
        } else {
            out.iter_mut().flatten().for_each(|v| *v *= dry);
        }
        let gain = f64::from(self.p[VOLUME]) * knob::VOLUME_MAX;
        for s in 0..n {
            left[s] += (out[0][s] * gain) as f32;
            right[s] += (out[1][s] * gain) as f32;
        }
        self.cycle += n as f64 / self.rate / knob::log(knob::TIME, self.p[CYCLE]);
        self.cycle -= self.cycle.floor();
        self.sound = Some(loaded);
    }

    fn voice(&self, loaded: &Loaded, voice: &mut Voice, n: usize, out: &mut [[f64; TICK]; 2]) {
        let Loaded { sound, tables } = loaded;
        let (p, rate) = (&self.p, self.rate);
        let t = voice.at as f64 / rate;
        let attack = knob::attack(f64::from(p[ATTACK]) * knob::EG_MAX);
        let release = knob::release(f64::from(p[RELEASE]) * knob::EG_MAX);
        let mut buf = [[[0.0f64; TICK]; 2]; 2];
        let cents = f64::from(p[DETUNE]) * knob::DETUNE_CENTS;
        let pitch = f64::from(voice.key) - 69.0 + self.bend + self.slide[0];
        let gain = (voice.gain + self.slide[2]).max(0.0);
        for (j, osc) in sound.oscs.iter().take(3).enumerate() {
            let level = match j {
                0 => f64::from(p[LEVEL_1]),
                1 => f64::from(p[LEVEL_2]),
                _ => osc.level,
            };
            if level <= 0.0 {
                continue;
            }
            let (wave, sync) = match j {
                0 => (knob::wave(p[WAVE]), f64::from(p[SYNC]) * knob::SYNC_OCTAVES),
                _ => (osc.wave.min(WAVES - 1), osc.sync),
            };
            let sync = sync.exp2();
            let mut a = osc.amplitude * (level / osc.level.max(1e-3)).powi(2) * gain;
            if let Some(v) = osc.attack {
                a *= rise((t / knob::attack(v)).min(1.0));
            }
            let f = 440.0 * (pitch / 12.0 + osc.octave + osc.detune / 12.0).exp2();
            let to = &mut buf[usize::from(sound.routing == Routing::PerOsc && j == 1)];
            let unison = cents > 0.05;
            for u in 0..1 + usize::from(unison) {
                let side = if u == 0 { -1.0 } else { 1.0 };
                let (f, l, r) = if unison {
                    let s = side * sound.unison_spread;
                    (f * (side * cents / 1200.0).exp2(), 1.0 - s, 1.0 + s)
                } else {
                    let g = |v: f64| std::f64::consts::SQRT_2 * (PI / 4.0 * v).sin();
                    (f, g(1.0 - osc.pan), g(1.0 + osc.pan))
                };
                let (l, r, step) = (l * a, r * a, f / rate);
                // The table with the most harmonics that stay under 19 kHz.
                let mut level = 0;
                while level + 1 < LEVELS && (256 >> level) as f64 * f * sync > 19_000.0 {
                    level += 1;
                }
                let table = ((wave * 2 + usize::from(f >= 185.0)) * LEVELS + level) * (TABLE + 1);
                let table = &tables[table..table + TABLE + 1];
                let mut phase = voice.phase[j][u];
                let [l_out, r_out] = &mut *to;
                for (l_out, r_out) in l_out.iter_mut().zip(r_out).take(n) {
                    phase += step;
                    phase -= phase.floor();
                    let at = (phase * sync).fract() * TABLE as f64;
                    let i = at as usize;
                    let x = f64::from(table[i]);
                    let x = x + (f64::from(table[i + 1]) - x) * (at - i as f64);
                    *l_out += x * l;
                    *r_out += x * r;
                }
                voice.phase[j][u] = phase;
            }
        }
        let e2 = rise((t / knob::attack(sound.envelope_2)).min(1.0));
        let d = f64::from(p[DRIVE]) * knob::DRIVE_MAX;
        let (ea, eb) = (
            self.envelope(voice, voice.at, attack, release),
            self.envelope(voice, voice.at + n as u64, attack, release),
        );
        let step = (eb - ea) / n as f64;
        let pan = (voice.pan + self.slide[1]).clamp(-1.0, 1.0);
        let sides = [(1.0 - pan).min(1.0), (1.0 + pan).min(1.0)];
        for c in 0..2 {
            let side = if c == 0 { 1.0 } else { -1.0 };
            let run = |x: &mut [f64; TICK], stages: &mut [Stage; 4], i: usize| {
                let f = &sound.filters[i];
                let (freq, peak) = [(FREQ_1, PEAK_1), (FREQ_2, PEAK_2)][i];
                if !f.on && p[freq] >= 0.999 && p[peak] <= 0.001 {
                    return;
                }
                let spread = match i {
                    0 => f64::from(p[SPREAD_1]) * 2.0 - 1.0,
                    _ => f.spread,
                };
                let at = knob::filter(p[freq]) + f.envelope * e2 + side * spread * 0.285;
                let g = (PI * knob::hz(at).min(rate * 0.46) / rate).tan();
                let q = q_of(f64::from(p[peak]) * knob::PEAK_MAX);
                for (j, st) in stages.iter_mut().take(f.stages).enumerate() {
                    let k = 1.0 / if j == 0 { q } else { f.q.max(0.1) };
                    for v in &mut x[..n] {
                        *v = stage(st, *v, g, k, f.response);
                    }
                }
                if d > 0.01 {
                    for v in &mut x[..n] {
                        *v = drive(*v, d);
                    }
                }
            };
            let [one, two] = &mut buf;
            let (x, y) = (&mut one[c], &mut two[c]);
            let [first, second] = &mut voice.stages;
            if sound.routing == Routing::Parallel {
                *y = *x;
            }
            run(x, &mut first[c], 0);
            if sound.routing == Routing::Serial {
                run(x, &mut second[c], 1);
            } else {
                run(y, &mut second[c], 1);
                let half = match sound.routing {
                    Routing::Parallel => 0.5,
                    _ => 1.0,
                };
                x.iter_mut()
                    .zip(y.iter())
                    .for_each(|(x, y)| *x = (*x + *y) * half);
            }
            for s in 0..n {
                out[c][s] += x[s] * (ea + step * s as f64) * sides[c];
            }
        }
        voice.at += n as u64;
        voice.on =
            (voice.released).is_none_or(|r| (voice.at.saturating_sub(r)) as f64 / rate <= release);
    }

    fn echo(&mut self, sound: &Sound, dry: f64, wet: f64, n: usize, out: &mut [[f64; TICK]; 2]) {
        let (p, rate) = (&self.p, self.rate);
        let time = knob::log(knob::DELAY, p[DELAY_TIME]) * rate;
        let limit = (RING - 4) as f64;
        let to = [time, time * sound.delay_ratio].map(|t| t.clamp(1.0, limit));
        let mut at = self.delay.unwrap_or(to);
        let motion = match sound.steps.len() {
            0 => 0.0,
            len => {
                let i = ((self.cycle * len as f64) as usize).min(len - 1);
                sound.steps[i] * f64::from(p[MOTION]) * knob::MOTION_MAX
            }
        };
        let tone = knob::tone(p[DELAY_TONE]);
        let mut g = [0.0; 2];
        let mut k = [0.0; 2];
        for (i, tone) in [tone, tone + sound.tone_2].into_iter().enumerate() {
            let m = if i == 0 { motion } else { -motion };
            let hz = knob::hz(tone + m * sound.motion[0]).min(rate * 0.46);
            g[i] = (PI * hz / rate).tan();
            k[i] = 1.0 / q_of((sound.delay_peak[i] + m * sound.motion[1]).clamp(0.0, 1.0));
        }
        let r = f64::from(p[DELAY_REPEAT]) * knob::REPEAT_MAX;
        let back = [
            repeat(r),
            repeat((r + sound.repeat_right).clamp(0.0, knob::REPEAT_MAX)),
        ];
        let cross = sound.cross.map(repeat);
        let response = if sound.delay_band {
            Response::Band
        } else {
            Response::Low
        };
        let d = sound.delay_drive;
        let inside = sound.delay_parallel && d > 0.0;
        let limit = |x: f64| if inside { (x * d).tanh() / d } else { x };
        let mut peak = 0.0f64;
        let [left, right] = out;
        for (left, right) in left.iter_mut().zip(right).take(n) {
            let out = [left, right];
            let mut y = [0.0; 2];
            for c in 0..2 {
                at[c] += (to[c] - at[c]) * 0.0004;
                let i = at[c] as usize;
                let read = |i: usize| f64::from(self.ring[c][(self.head + RING - i) & (RING - 1)]);
                let x = read(i) + (read(i + 1) - read(i)) * (at[c] - i as f64);
                let [first, second] = &mut self.filters[c];
                let a = stage(first, x, g[0], k[0], response);
                first.0 = limit(first.0);
                let b = stage(
                    second,
                    if sound.delay_parallel { x } else { a },
                    g[1],
                    k[1],
                    response,
                );
                second.0 = limit(second.0);
                y[c] = if sound.delay_parallel {
                    limit(0.5 * (a + b))
                } else if d > 0.01 {
                    drive(b, d)
                } else {
                    b
                }
                .clamp(-4.0, 4.0);
            }
            for c in 0..2 {
                let x = *out[c];
                self.ring[c][self.head] = (x + back[c] * y[c] + cross[c] * y[1 - c]) as f32;
                *out[c] = x * dry + y[c] * wet;
                peak = peak.max(y[c].abs());
            }
            self.head = (self.head + 1) & (RING - 1);
        }
        self.delay = Some(at);
        self.silent = match peak > 1e-5 {
            true => 0,
            false => self.silent.saturating_add(n),
        };
    }

    fn clear(&mut self) {
        self.ring.iter_mut().for_each(|r| r.fill(0.0));
        self.filters = Default::default();
        self.delay = None;
        self.silent = usize::MAX;
    }
}

impl Instrument for Mapped {
    fn set_parameter(&mut self, index: usize, value: f32) {
        if let Some(p) = self.p.get_mut(index) {
            *p = value;
        }
    }

    fn note_on(&mut self, key: u8, velocity: f32, pan: f32) {
        self.note_off(key);
        // A free slot, else the oldest note.
        let slot = (self.voices.iter().position(|v| !v.on))
            .or_else(|| (0..VOICES).max_by_key(|&i| self.voices[i].at))
            .unwrap_or(0);
        let mut phase = [[0.0; 2]; 3];
        phase.iter_mut().flatten().for_each(|p| *p = self.random());
        self.voices[slot] = Voice {
            key,
            gain: f64::from(velocity / VELOCITY),
            pan: f64::from(pan * 2.0 - 1.0),
            phase,
            on: true,
            ..QUIET
        };
    }

    fn note_off(&mut self, key: u8) {
        for v in &mut self.voices {
            if v.on && v.key == key && v.released.is_none() {
                v.released = Some(v.at);
            }
        }
    }

    fn all_notes_off(&mut self) {
        for v in &mut self.voices {
            v.released.get_or_insert(v.at);
        }
    }

    fn reset(&mut self) {
        self.voices = [QUIET; VOICES];
        self.clear();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], _context: ProcessContext) {
        for (l, r) in left.chunks_mut(TICK).zip(right.chunks_mut(TICK)) {
            self.tick(l, r);
        }
    }

    fn set_controller(&mut self, index: usize, value: f32) {
        if index == PITCH_BEND {
            self.bend = f64::from(4.0 * value - 2.0);
        }
    }

    fn set_slide(&mut self, pitch: f32, pan: f32, velocity: f32) {
        self.slide = [
            f64::from(pitch),
            f64::from(pan * 2.0),
            f64::from(velocity / VELOCITY),
        ];
    }
}
