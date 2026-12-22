//! The mapped plugin sound ([`honeydew_audio::mapped`]), YC Studio's own instrument: its params and value texts, in the
//! engine's order and laws.

use honeydew_audio::mapped::{self as m, DEFAULTS, PARAMS, knob};

use super::display::half_up_index;
use super::{Display, Fmt, ModuleSpec, ParamSpec as P};

const PERCENT: Display = Display::linear(0.0, 100.0, 0, " %");
const LEFT_RIGHT: Display = Display::linear(-100.0, 100.0, 0, " %");
const CUTOFF: Display = Display::Custom(|v| hz(knob::filter(v)));
const TONE: Display = Display::Custom(|v| hz(knob::tone(v)));

fn hz(v: f64) -> String {
    match knob::hz(v) {
        // Past hearing: the filter lets everything through.
        f if f > 22_000.0 => "Open".to_owned(),
        f if f < 1000.0 => Fmt::new(0, " Hz").apply(f),
        f => Fmt::new(1, " kHz").apply(f / 1000.0),
    }
}

fn time(s: f64) -> String {
    match s {
        s if s < 1.0 => Fmt::new(0, " ms").apply(s * 1000.0),
        s => Fmt::new(2, " s").apply(s),
    }
}

static PARAM_SPECS: [P; PARAMS] = {
    let mut p = [P::ENABLE; PARAMS];
    const fn knob(name: &'static str, index: usize, display: Display) -> P {
        P::cont(name, DEFAULTS[index], display)
    }
    p[m::WAVE] = P::menu_by(
        "Wave",
        DEFAULTS[m::WAVE],
        &["Triangle", "Saw", "Square", "Sine"],
        half_up_index::<3>,
    );
    p[m::LEVEL_1] = knob("Level 1", m::LEVEL_1, PERCENT);
    p[m::LEVEL_2] = knob("Level 2", m::LEVEL_2, PERCENT);
    p[m::DETUNE] = knob(
        "Detune",
        m::DETUNE,
        Display::linear(0.0, knob::DETUNE_CENTS, 1, " ct"),
    );
    p[m::SYNC] = knob(
        "Sync",
        m::SYNC,
        Display::linear(0.0, knob::SYNC_OCTAVES, 2, " oct"),
    );
    p[m::FREQ_1] = knob("Filter 1 Freq", m::FREQ_1, CUTOFF);
    p[m::PEAK_1] = knob("Filter 1 Peak", m::PEAK_1, PERCENT);
    p[m::SPREAD_1] = knob("Filter 1 L/R", m::SPREAD_1, LEFT_RIGHT);
    p[m::DRIVE] = knob("Drive", m::DRIVE, PERCENT);
    p[m::FREQ_2] = knob("Filter 2 Freq", m::FREQ_2, CUTOFF);
    p[m::PEAK_2] = knob("Filter 2 Peak", m::PEAK_2, PERCENT);
    p[m::MOTION] = knob(
        "Motion",
        m::MOTION,
        Display::linear(0.0, 100.0 * knob::MOTION_MAX, 0, " %"),
    );
    p[m::CYCLE] = knob(
        "Cycle",
        m::CYCLE,
        Display::Custom(|v| time(knob::log(knob::TIME, v))),
    );
    p[m::ATTACK] = knob(
        "Attack",
        m::ATTACK,
        Display::Custom(|v| time(knob::attack(f64::from(v) * knob::EG_MAX))),
    );
    p[m::RELEASE] = knob(
        "Release",
        m::RELEASE,
        Display::Custom(|v| time(knob::release(f64::from(v) * knob::EG_MAX))),
    );
    p[m::DRY] = knob("Dry", m::DRY, PERCENT);
    p[m::VOLUME] = knob(
        "Volume",
        m::VOLUME,
        Display::linear(0.0, 100.0 * knob::VOLUME_MAX, 0, " %"),
    );
    p[m::DELAY_LEVEL] = knob("Delay Level", m::DELAY_LEVEL, PERCENT);
    p[m::DELAY_TIME] = knob(
        "Delay Time",
        m::DELAY_TIME,
        Display::Custom(|v| time(knob::log(knob::DELAY, v))),
    );
    p[m::DELAY_REPEAT] = knob("Delay Repeat", m::DELAY_REPEAT, PERCENT);
    p[m::DELAY_TONE] = knob("Delay Tone", m::DELAY_TONE, TONE);
    p
};

/// The module. Not in [`super::instruments`]: those are FL Studio Mobile's, and this one is silent without a plugin's
/// recorded sound, so it comes with one.
pub static MODULE: ModuleSpec =
    ModuleSpec::instrument(m::MAPPED, "Knobs", "Plugin Knobs", &PARAM_SPECS, &[]);
