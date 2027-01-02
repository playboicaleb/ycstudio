//! Autotune (module type [`AUTOTUNE`]), YC Studio's own effect: Skatotune's engine (`vendor/skatotune`, ISC), whose
//! controls are the ones Auto-Tune users know.
//!
//! **Params**, normalized, in this order (the saved one): 0 Enable, then the constants below. The laws from `v`:
//! - Key `round(11v)`, 0 = C; Scale `round(23v)` of [`ScaleKind::ALL`].
//! - Retune `400v²` ms, the correction's time constant; 0 snaps to the note.
//! - Flex, Humanize, Amount, Tracking `100v` %.
//! - Vibrato `200v` %: the depth of the sung vibrato, while Keep Vibrato has the correction follow the note's centre.
//! - Formant and Transpose `24v − 12` semitones.
//! - Notes ([`NOTES`]): Smooth waits until the voice is clearly on another note, so that a tremble stays on its own;
//!   Direct goes to the nearest note at once, vibrato and all, which is what Auto-Tune does; its Retune, Flex and
//!   Humanize follow the laws measured on it, so that the same numbers sound alike.
//! - Detune `200v − 100` cents.
//! - The vibrato it makes: Depth `100v` cents, 0 for none; Rate `0.1 + 9.9v` Hz; Delay and Ramp `2000v²` ms, from each
//!   note on.
//! - Mode: Modern (PSOLA, keeps the formants) or Classic (cycle splicing). Voice: the range it listens in.
//!
//! **Latency.** 7 ms ([`LATENCY_MS`]) for every Voice, so that switching it only fades the voice out and in, on the
//! audio thread. Nothing allocates while it runs.

use skato_core::{
    EngineConfig, EngineKind, LatencyMode, QualityTier, ScaleKind, Settings, SynthVibrato,
    VoiceRange,
};
use skato_engine::Engine;

/// The module type: YC Studio's own id, which a song file keeps apart from FL Studio Mobile's modules.
pub const AUTOTUNE: u16 = 1009;

pub const KEY: usize = 1;
pub const SCALE: usize = 2;
pub const RETUNE: usize = 3;
pub const FLEX: usize = 4;
pub const HUMANIZE: usize = 5;
pub const KEEP_VIBRATO: usize = 6;
pub const VIBRATO: usize = 7;
pub const FORMANT: usize = 8;
pub const TRANSPOSE: usize = 9;
pub const MODE: usize = 10;
pub const VOICE: usize = 11;
pub const AMOUNT: usize = 12;
pub const TRACKING: usize = 13;
pub const NOTES: usize = 14;
pub const DETUNE: usize = 15;
/// The vibrato it makes itself.
pub const MADE_DEPTH: usize = 16;
pub const MADE_RATE: usize = 17;
pub const MADE_DELAY: usize = 18;
pub const MADE_RAMP: usize = 19;
pub const PARAMS: usize = 20;

/// Retune's slowest, ms.
pub const RETUNE_MS: f32 = 400.0;
/// Formant and Transpose reach this far either way, semitones.
pub const SEMITONES: f32 = 12.0;
/// Detune reaches this far either way, cents.
pub const DETUNE_CENTS: f32 = 100.0;
/// The made vibrato's deepest, cents, its slowest and fastest, Hz, and its longest delay and ramp, ms.
pub const MADE_CENTS: f32 = 100.0;
pub const MADE_HZ: [f32; 2] = [0.1, 10.0];
pub const MADE_MS: f32 = 2000.0;
/// The lowest that every Voice's grains fit in.
const LATENCY_MS: f32 = 7.0;
/// The frames [`AutotuneState::prepare_block`] runs ahead at once; a longer block's others run one by one.
const BLOCK: usize = 4096;

/// The names of Scale's items, in [`ScaleKind::ALL`]'s order.
pub const SCALES: [&str; 24] = {
    let mut names = [""; 24];
    let mut i = 0;
    while i < names.len() {
        names[i] = ScaleKind::ALL[i].name();
        i += 1;
    }
    names
};
pub const MODES: [&str; 2] = ["Modern", "Classic"];
pub const NOTES_KINDS: [&str; 2] = ["Smooth", "Direct"];
pub const VOICES: [&str; 4] = ["Low Male", "Alto/Tenor", "Soprano", "Wide"];
const RANGES: [VoiceRange; 4] = [
    VoiceRange::LowMale,
    VoiceRange::AltoTenor,
    VoiceRange::Soprano,
    VoiceRange::Wide,
];

/// A new module's params: chromatic, a 16 ms Retune, the sung vibrato corrected with the rest, Modern, Alto/Tenor, Smooth.
pub const DEFAULTS: [f32; PARAMS] = [
    1.0,
    0.0,
    0.0,
    0.2,
    0.0,
    0.0,
    0.0,
    0.5,
    0.5,
    0.5,
    0.0,
    1.0 / 3.0,
    1.0,
    0.5,
    0.0,
    0.5,
    0.0,
    0.55,
    0.35,
    0.35,
];

/// The item of `n` that `v` picks.
fn item(v: f32, n: usize) -> usize {
    let last = n - 1;
    ((v.clamp(0.0, 1.0) * last as f32).round() as usize).min(last)
}

fn settings(params: &[f32]) -> Settings {
    let scale = ScaleKind::ALL[item(params[SCALE], ScaleKind::ALL.len())];
    let key = item(params[KEY], 12) as u8;
    let semitones = |v: f32| (2.0 * v - 1.0) * SEMITONES;
    let direct = item(params[NOTES], 2) == 1;
    Settings {
        engine: [EngineKind::Natural, EngineKind::Classic][item(params[MODE], 2)],
        key,
        scale,
        note_states: scale.note_states(key),
        retune_ms: RETUNE_MS * params[RETUNE] * params[RETUNE],
        flex_tune: 100.0 * params[FLEX],
        humanize: 100.0 * params[HUMANIZE],
        preserve_vibrato: params[KEEP_VIBRATO] >= 0.5,
        vibrato_depth: 2.0 * params[VIBRATO],
        formant_st: semitones(params[FORMANT]),
        transpose_st: semitones(params[TRANSPOSE]),
        amount: params[AMOUNT],
        tracking: 100.0 * params[TRACKING],
        detune_cents: (2.0 * params[DETUNE] - 1.0) * DETUNE_CENTS,
        synth_vibrato: SynthVibrato {
            enabled: params[MADE_DEPTH] > 0.0,
            rate_hz: MADE_HZ[0] + (MADE_HZ[1] - MADE_HZ[0]) * params[MADE_RATE],
            depth_cents: MADE_CENTS * params[MADE_DEPTH],
            delay_ms: MADE_MS * params[MADE_DELAY] * params[MADE_DELAY],
            ramp_ms: MADE_MS * params[MADE_RAMP] * params[MADE_RAMP],
        },
        ..if direct {
            Settings {
                tier: QualityTier::Eco,
                tolerance_cents: 0.0,
                direct: true,
                ignore_vibrato: false,
                ..Settings::default()
            }
        } else {
            Settings::default()
        }
    }
}

pub struct AutotuneState {
    sample_rate: f32,
    engine: Engine,
    /// The block's output, `ready` frames of it, of which `next` is the first not yet taken.
    wet: [Vec<f32>; 2],
    ready: usize,
    next: usize,
}

impl AutotuneState {
    pub fn new(params: &[f32], sample_rate: f32) -> Self {
        let mut state = Self {
            sample_rate,
            engine: engine(params, sample_rate),
            wet: std::array::from_fn(|_| vec![0.0; BLOCK]),
            ready: 0,
            next: 0,
        };
        state.refresh(params, sample_rate);
        state
    }

    /// Takes `params`; real-time safe but for a new `sample_rate`.
    pub fn refresh(&mut self, params: &[f32], sample_rate: f32) {
        if sample_rate != self.sample_rate {
            self.sample_rate = sample_rate;
            self.engine = engine(params, sample_rate);
            (self.ready, self.next) = (0, 0);
        }
        self.engine
            .set_voice_range(RANGES[item(params[VOICE], RANGES.len())]);
        self.engine.set_settings(&settings(params));
    }

    pub fn latency(&self) -> usize {
        self.engine.latency_samples() as usize
    }

    /// Runs the block's input through the engine at once, far cheaper than frame by frame; [`Self::process_frame`]
    /// then hands its output out.
    pub fn prepare_block(&mut self, left: &[f32], right: &[f32]) {
        let n = left.len().min(right.len()).min(BLOCK);
        let [l, r] = &mut self.wet;
        l[..n].copy_from_slice(&left[..n]);
        r[..n].copy_from_slice(&right[..n]);
        self.engine.process(&mut [&mut l[..n], &mut r[..n]], &[]);
        (self.ready, self.next) = (n, 0);
    }

    pub fn process_frame(&mut self, l: f32, r: f32) -> (f32, f32) {
        if self.next < self.ready {
            let at = self.next;
            self.next += 1;
            return (self.wet[0][at], self.wet[1][at]);
        }
        let (mut l, mut r) = ([l], [r]);
        self.engine.process(&mut [&mut l, &mut r], &[]);
        (l[0], r[0])
    }

    pub fn reset(&mut self) {
        self.engine.reset();
        (self.ready, self.next) = (0, 0);
    }
}

fn engine(params: &[f32], sample_rate: f32) -> Engine {
    Engine::new(EngineConfig {
        sample_rate,
        max_block: BLOCK,
        channels: 2,
        latency_mode: LatencyMode::LivePlus,
        voice_range: RANGES[item(params[VOICE], RANGES.len())],
        live_plus_ms: LATENCY_MS,
        ..EngineConfig::default()
    })
}
