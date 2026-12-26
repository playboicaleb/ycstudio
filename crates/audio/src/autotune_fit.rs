//! Fits [`crate::autotune`] to another pitch corrector: given a voice as it went into that one and as it came out, finds
//! the settings that sound the most like it, and how alike they are.
//!
//! The key comes from the notes the voice was moved to. The other knobs are searched one at a time, each value heard on
//! the loudest [`SECONDS`] of the voice: how far its pitch is from the other's, moment by moment, and how alike their
//! spectra are ([`crate::multisample::likeness`]).

use crate::autotune::{
    AMOUNT, AutotuneState, DEFAULTS, FLEX, FORMANT, HUMANIZE, KEEP_VIBRATO, KEY, MODE, NOTES,
    PARAMS, RETUNE, SCALE, SCALES, SEMITONES, TRACKING, TRANSPOSE, VIBRATO, VOICE,
};
use crate::multisample::{BANDS, bands, bands_alike};

/// How much of the voice is heard.
const SECONDS: f64 = 12.0;
/// The most the other corrector may lag the voice, s.
const MAX_LAG: f64 = 0.25;
/// Pitch is read this often, s, at about [`PITCH_RATE`] Hz, between these two.
const HOP: f64 = 0.005;
const PITCH_RATE: f64 = 12_000.0;
const LOWEST: f64 = 70.0;
const HIGHEST: f64 = 1_000.0;
/// The least of the voice that must have a pitch, s.
const LEAST: f64 = 0.5;
/// Off by this much, cents, the pitch is not alike at all.
const UNLIKE_CENTS: f64 = 100.0;
/// How much of the likeness is the pitch's; the spectrum's is the rest.
const PITCH_SHARE: f64 = 0.6;
/// The major scale; the minor ones hold the same notes in another key.
const MAJOR: [bool; 12] = [
    true, false, true, false, true, true, false, true, false, true, false, true,
];

/// The settings found.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fit {
    pub params: [f32; PARAMS],
    /// How alike they sound, 0 to 1.
    pub likeness: f32,
    /// How much of what the other did to the voice this does, 0 to 1 ([`share`]).
    pub share: f32,
}

/// How much of the way from the voice left alone, `untouched`, to as alike as can be, `most`, a copy comes. A voice a
/// little out of tune is mostly itself after any corrector, so `alike` alone is high for a copy that does nothing.
/// `None` where the corrector did nothing to hear.
pub fn share(alike: f32, untouched: f32, most: f32) -> Option<f32> {
    let way = most - untouched;
    (way > 0.02).then(|| ((alike - untouched) / way).clamp(0.0, 1.0))
}

/// The settings that make of the voice `dry` what is most like `wet`, both at `rate`, telling `progress` how far it is,
/// 0 to 1. `None` without a voice in them, or where nothing was done to it.
pub fn fit(
    dry: [&[f32]; 2],
    wet: [&[f32]; 2],
    rate: u32,
    progress: &mut dyn FnMut(f32),
) -> Option<Fit> {
    let hz = f64::from(rate);
    let frames = (dry.iter().chain(&wet)).map(|x| x.len()).min()?;
    let lag = lag(&mono(dry, frames), &mono(wet, frames), hz);
    let frames = frames - lag;
    let length = frames.min((SECONDS * hz) as usize);
    let from = loudest(&mono(dry, frames), length);
    let dry = dry.map(|x| &x[from..from + length]);
    let wet = wet.map(|x| &x[from + lag..from + lag + length]);

    let (sung, heard) = (pitches(dry, hz), pitches(wet, hz));
    let both = || sung.iter().zip(&heard).filter_map(|(a, b)| a.zip(*b));
    if (both().count() as f64) * HOP < LEAST {
        return None;
    }
    let mut moved: Vec<f64> = both().map(|(a, b)| b - a).collect();
    moved.sort_by(f64::total_cmp);
    let transpose = moved[moved.len() / 2].round();
    let transpose = transpose.clamp(-f64::from(SEMITONES), f64::from(SEMITONES));

    let mut params = DEFAULTS;
    params[TRANSPOSE] = semitones(transpose as f32);
    if let Some(key) = key(&sung, &heard, transpose) {
        params[KEY] = key as f32 / 11.0;
        params[SCALE] = 1.0 / (SCALES.len() - 1) as f32;
    }
    let target = Target {
        dry,
        heard,
        rate,
        bands: bands(wet, rate),
    };
    let untouched = target.against(dry);
    // Together: how a corrector takes its notes is only heard at about its own speed.
    let speeds = [0.0, 0.1, 0.16, 0.22, 0.3, 0.4, 0.55, 0.75, 1.0];
    let steps: [(usize, &[f32]); 9] = [
        (VOICE, &[0.0, 1.0 / 3.0, 2.0 / 3.0, 1.0]),
        (MODE, &[0.0, 1.0]),
        (AMOUNT, &[0.4, 0.7, 0.85, 1.0]),
        (KEEP_VIBRATO, &[0.0, 1.0]),
        (VIBRATO, &[0.0, 0.25, 0.5, 0.75, 1.0]),
        (HUMANIZE, &[0.0, 0.25, 0.5, 0.75, 1.0]),
        (FLEX, &[0.0, 0.1, 0.25, 0.5]),
        (FORMANT, &[0.3, 0.4, 0.45, 0.5, 0.55, 0.6, 0.7]),
        (TRACKING, &[0.2, 0.5, 0.8]),
    ];
    // Then around what was found, by halves.
    let finer: [(usize, f32); 6] = [
        (RETUNE, 0.05),
        (HUMANIZE, 0.12),
        (FLEX, 0.05),
        (FORMANT, 0.02),
        (VIBRATO, 0.12),
        (AMOUNT, 0.07),
    ];
    let total =
        1 + 2 * speeds.len() + steps.iter().map(|(_, v)| v.len()).sum::<usize>() + 2 * finer.len();
    let mut tried = 0;
    let mut hear = |params: &[f32; PARAMS]| {
        let alike = target.likeness(params);
        tried += 1;
        progress(tried as f32 / total as f32);
        alike
    };
    let mut best = Fit {
        params,
        likeness: hear(&params),
        share: 0.0,
    };
    for notes in [0.0, 1.0] {
        for speed in speeds {
            (params[NOTES], params[RETUNE]) = (notes, speed);
            let likeness = hear(&params);
            if likeness > best.likeness {
                (best.params, best.likeness) = (params, likeness);
            }
        }
    }
    let mut attempt = |best: &mut Fit, index: usize, value: f32| {
        let mut params = best.params;
        params[index] = value.clamp(0.0, 1.0);
        let likeness = hear(&params);
        // A knob stays where it was unless moving it is heard.
        if likeness > best.likeness + 5e-4 {
            (best.params, best.likeness) = (params, likeness);
        }
    };
    for (index, values) in steps {
        for &value in values {
            attempt(&mut best, index, value);
        }
    }
    for (index, step) in finer {
        let at = best.params[index];
        attempt(&mut best, index, at - step);
        attempt(&mut best, index, at + step);
    }
    best.share = share(best.likeness, untouched, 1.0)?;
    Some(best)
}

fn semitones(st: f32) -> f32 {
    0.5 + st / (2.0 * SEMITONES)
}

#[derive(Clone)]
pub(crate) struct Target<'a> {
    pub dry: [&'a [f32]; 2],
    pub heard: Vec<Option<f64>>,
    pub rate: u32,
    /// `wet`'s own [`bands`].
    pub bands: Vec<[f64; BANDS]>,
}

impl Target<'_> {
    pub(crate) fn likeness(&self, params: &[f32; PARAMS]) -> f32 {
        let out = corrected(self.dry, params, self.rate);
        self.against([&out[0], &out[1]])
    }

    /// How alike `out` is, 0 to 1.
    pub(crate) fn against(&self, out: [&[f32]; 2]) -> f32 {
        let played = pitches(out, f64::from(self.rate));
        let (mut off, mut count) = (0.0, 0);
        for (a, b) in played.iter().zip(&self.heard) {
            // Where only one of them has a pitch they are not alike either.
            off += match (a, b) {
                (Some(a), Some(b)) => (100.0 * (a - b).abs() / UNLIKE_CENTS).min(1.0),
                (None, None) => continue,
                _ => 0.5,
            };
            count += 1;
        }
        let pitch = 1.0 - off / f64::from(count.max(1));
        let spectrum = f64::from(bands_alike(&bands(out, self.rate), &self.bands));
        (PITCH_SHARE * pitch + (1.0 - PITCH_SHARE) * spectrum) as f32
    }
}

/// The voice `dry` through our Autotune at `params`, on time.
pub fn corrected(dry: [&[f32]; 2], params: &[f32; PARAMS], rate: u32) -> [Vec<f32>; 2] {
    let mut state = AutotuneState::new(params, rate as f32);
    let late = state.latency();
    let [l, r] = dry;
    let mut out = [(); 2].map(|()| Vec::with_capacity(l.len() + late));
    let silence = vec![0.0; late];
    for (l, r) in [(l, r), (&silence[..], &silence[..])] {
        for (l, r) in l.chunks(1024).zip(r.chunks(1024)) {
            state.prepare_block(l, r);
            for (&l, &r) in l.iter().zip(r) {
                let (l, r) = state.process_frame(l, r);
                out[0].push(l);
                out[1].push(r);
            }
        }
    }
    out.map(|side| side[late..].to_vec())
}

pub(crate) fn mono([l, r]: [&[f32]; 2], frames: usize) -> Vec<f32> {
    (l[..frames].iter().zip(&r[..frames]))
        .map(|(l, r)| 0.5 * (l + r))
        .collect()
}

/// The level around each millisecond of `x`, over about a period of the lowest voice: its shorter ups and downs are the
/// waveform's own, which a corrector changes.
fn levels(x: &[f32], hz: f64) -> Vec<f64> {
    const AROUND: usize = 5;
    let n = ((hz / 1000.0) as usize).max(1);
    let power = |c: &[f32]| c.iter().map(|x| f64::from(x * x)).sum::<f64>() / n as f64;
    let power: Vec<f64> = x.chunks_exact(n).map(power).collect();
    let weight = |far: usize| {
        let at = std::f64::consts::PI * far as f64 / (AROUND + 1) as f64;
        0.5 + 0.5 * at.cos()
    };
    (0..power.len())
        .map(|i| {
            let near = i.saturating_sub(AROUND)..(i + AROUND + 1).min(power.len());
            let sum: f64 = near.map(|j| weight(j.abs_diff(i)) * power[j]).sum();
            sum.sqrt()
        })
        .collect()
}

/// How many frames `wet` lags `dry`: where their levels go together the most, to a millisecond.
pub fn lag(dry: &[f32], wet: &[f32], hz: f64) -> usize {
    let (dry, wet) = (levels(dry, hz), levels(wet, hz));
    let centred = |x: &[f64]| -> Vec<f64> {
        let mean = x.iter().sum::<f64>() / x.len().max(1) as f64;
        x.iter().map(|x| x - mean).collect()
    };
    let (dry, wet) = (centred(&dry), centred(&wet));
    let most = ((MAX_LAG * 1000.0) as usize).min(dry.len() / 2);
    let together = |lag: usize| -> f64 {
        let n = (dry.len() - most) as f64;
        (dry.iter().zip(&wet[lag..]))
            .take(n as usize)
            .map(|(a, b)| a * b)
            .sum()
    };
    let best = (0..=most)
        .map(|lag| (lag, together(lag)))
        .max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0)));
    (best.map_or(0, |(lag, _)| lag) as f64 * hz / 1000.0) as usize
}

/// Where the `length` frames with the most sound start.
fn loudest(x: &[f32], length: usize) -> usize {
    let step = (length / 24).max(1);
    // A voice's quiet words count as its loud ones: what matters is how much of it is sung.
    let sound: Vec<f32> = (x.chunks_exact(step))
        .map(|c| (c.iter().map(|x| x * x).sum::<f32>() / step as f32).powf(0.25))
        .collect();
    let window = length / step;
    (sound.windows(window.max(1)).enumerate())
        .map(|(i, w)| (i * step, w.iter().sum::<f32>()))
        .max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0)))
        .map_or(0, |(from, _)| from.min(x.len() - length))
}

/// The sum of the squares of what `a` and `b` differ by, in lanes the compiler makes one instruction of.
pub(crate) fn apart(a: &[f32], b: &[f32]) -> f32 {
    let ((a, a_rest), (b, b_rest)) = (a.as_chunks::<8>(), b[..a.len()].as_chunks::<8>());
    let mut sums = [0.0f32; 8];
    for (a, b) in a.iter().zip(b) {
        for i in 0..8 {
            sums[i] += (a[i] - b[i]) * (a[i] - b[i]);
        }
    }
    let rest: f32 = (a_rest.iter().zip(b_rest))
        .map(|(a, b)| (a - b) * (a - b))
        .sum();
    sums.iter().sum::<f32>() + rest
}

/// The pitch each [`HOP`], in semitones (69 is A at 440 Hz), where there is one: YIN's.
pub fn pitches([l, r]: [&[f32]; 2], hz: f64) -> Vec<Option<f64>> {
    let by = (hz / PITCH_RATE).round().max(1.0) as usize;
    let rate = hz / by as f64;
    let x: Vec<f32> = (l.chunks_exact(by).zip(r.chunks_exact(by)))
        .map(|(l, r)| l.iter().chain(r).sum::<f32>() / (2 * by) as f32)
        .collect();
    let peak = x.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    let (short, long) = ((rate / HIGHEST) as usize, (rate / LOWEST) as usize);
    let window = long * 3 / 2;
    let floor = window as f32 * (peak * 0.01).powi(2);
    let mut dips = vec![1.0f32; long + 2];
    let frames = (l.len() as f64 / hz / HOP) as usize;
    (0..frames)
        .map(|frame| {
            let from = (frame as f64 * HOP * rate) as usize;
            let part = x.get(from..from + window + long + 1)?;
            if part[..window].iter().map(|x| x * x).sum::<f32>() <= floor {
                return None;
            }
            let mut sum = 0.0;
            for lag in 1..=long + 1 {
                let apart = apart(&part[..window], &part[lag..]);
                sum += apart;
                dips[lag] = apart * lag as f32 / sum.max(1e-20);
            }
            // The first dip deep enough, at its bottom.
            let mut lag = (short.max(2)..=long).find(|&lag| dips[lag] < 0.15)?;
            while lag < long && dips[lag + 1] < dips[lag] {
                lag += 1;
            }
            let [a, b, c] = [lag - 1, lag, lag + 1].map(|i| f64::from(dips[i]));
            let bend = a - 2.0 * b + c;
            let lag = lag as f64
                + if bend > 0.0 {
                    (0.5 * (a - c) / bend).clamp(-0.5, 0.5)
                } else {
                    0.0
                };
            Some(69.0 + 12.0 * (rate / lag / 440.0).log2())
        })
        .collect()
}

/// The key, 0 = C, of the major scale whose notes the voice went to, where it says more than every semitone does.
fn key(sung: &[Option<f64>], heard: &[Option<f64>], transpose: f64) -> Option<usize> {
    let snap = |note: f64, key: Option<usize>| -> f64 {
        let near = note.round() as i32;
        let allowed =
            |n: &i32| key.is_none_or(|key| MAJOR[(n - key as i32).rem_euclid(12) as usize]);
        (near - 3..=near + 3)
            .filter(allowed)
            .map(f64::from)
            .min_by(|a, b| (a - note).abs().total_cmp(&(b - note).abs()))
            .unwrap_or(note)
    };
    // Where both hold still, so that the way to a note does not count.
    let still = |x: &[Option<f64>], i: usize| -> Option<f64> {
        let part = x.get(i.checked_sub(6)?..=i + 6)?;
        let part: Vec<f64> = part.iter().copied().collect::<Option<_>>()?;
        let (low, high) =
            (part.iter()).fold((f64::MAX, f64::MIN), |(l, h), &x| (l.min(x), h.max(x)));
        (high - low < 1.5).then(|| part.iter().sum::<f64>() / part.len() as f64)
    };
    let held: Vec<(f64, f64)> = (0..sung.len().min(heard.len()))
        .filter_map(|i| Some((still(sung, i)?, still(heard, i)?)))
        .collect();
    let off = |key: Option<usize>| -> f64 {
        let off = |&(a, b): &(f64, f64)| (snap(a, key) + transpose - b).abs().min(1.0);
        held.iter().map(off).sum::<f64>() / held.len().max(1) as f64
    };
    let best = (0..12).min_by(|&a, &b| off(Some(a)).total_cmp(&off(Some(b))))?;
    (off(Some(best)) + 0.01 < off(None)).then_some(best)
}
