//! Autotune ([`honeydew_audio::autotune`]), YC Studio's own effect: its params and value texts, in the engine's order
//! and laws.

use honeydew_audio::autotune::{
    self as a, AMOUNT, DEFAULTS, FLEX, FORMANT, HUMANIZE, KEEP_VIBRATO, KEY, MODE, MODES, PARAMS,
    RETUNE, RETUNE_MS, SCALE, SCALES, SEMITONES, TRACKING, TRANSPOSE, VIBRATO, VOICE, VOICES,
};

use super::{Display, ModuleSpec, ParamSpec as P};

const KEYS: &[&str] = &[
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

const PERCENT: Display = Display::linear(0.0, 100.0, 0, " %");
const SHIFT: Display = Display::linear(-(SEMITONES as f64), SEMITONES as f64, 1, " st");

static PARAM_SPECS: [P; PARAMS] = {
    let mut p = [P::ENABLE; PARAMS];
    p[KEY] = P::menu("Key", DEFAULTS[KEY], KEYS);
    p[SCALE] = P::menu("Scale", DEFAULTS[SCALE], &SCALES);
    p[RETUNE] = P::cont(
        "Retune Speed",
        DEFAULTS[RETUNE],
        Display::power(0.0, RETUNE_MS as f64, 2, 0, " ms"),
    );
    p[FLEX] = P::cont("Flex", DEFAULTS[FLEX], PERCENT);
    p[HUMANIZE] = P::cont("Humanize", DEFAULTS[HUMANIZE], PERCENT);
    p[KEEP_VIBRATO] = P::toggle("Keep Vibrato", DEFAULTS[KEEP_VIBRATO]);
    p[VIBRATO] = P::cont(
        "Vibrato",
        DEFAULTS[VIBRATO],
        Display::linear(0.0, 200.0, 0, " %"),
    );
    p[FORMANT] = P::cont("Formant", DEFAULTS[FORMANT], SHIFT);
    p[TRANSPOSE] = P::cont("Transpose", DEFAULTS[TRANSPOSE], SHIFT);
    p[MODE] = P::menu("Mode", DEFAULTS[MODE], &MODES);
    p[VOICE] = P::menu("Voice", DEFAULTS[VOICE], &VOICES);
    p[AMOUNT] = P::cont("Amount", DEFAULTS[AMOUNT], PERCENT);
    p[TRACKING] = P::cont("Tracking", DEFAULTS[TRACKING], PERCENT);
    p
};

/// The module. Not in [`super::modules`]: that is FL Studio Mobile's effects.
pub static MODULE: ModuleSpec = ModuleSpec::effect(
    a::AUTOTUNE,
    "Autotune",
    "Autotune",
    false,
    &PARAM_SPECS,
    &[],
);
