//! The ready-made voice presets (YC Studio's own), one tap each: a chain of the app's own effects, so a voice sounds the
//! same on the phone and on the computer. The next one takes the last one's place: its modules are known by their
//! [`CATEGORY`], which the song keeps.

use honeydew_audio::{autotune as tune, dynamic_eq as deq};

use crate::song::{Channel, ModuleInstance};
use crate::ui::{modules_browser::InsertAt, rack};

/// The preset category of the modules a preset adds; their preset name is its own.
const CATEGORY: &str = "Presets de voz";

const EQ: u16 = 3;
const DISTORTION: u16 = 6;
const COMPRESSOR: u16 = 8;
const CHORUS: u16 = 11;
const TAPE_DELAY: u16 = 18;
const GATE: u16 = 27;
const LIMITER: u16 = 28;
const REVERB: u16 = 32;
const DE_ESSER: u16 = 1006;

/// A module's type and the params that are not its defaults.
type Fx = (u16, Vec<(usize, f32)>);

pub(super) struct Preset {
    pub name: &'static str,
    pub about: &'static str,
    chain: fn() -> Vec<Fx>,
}

pub(super) const PRESETS: [Preset; 9] = [
    Preset {
        name: "Limpia",
        about: "Clara y pareja, afinación suave",
        chain: || {
            vec![
                autotune(65., 0., 0.2),
                eq([
                    (Low, 90., -9.),
                    (Bell, 300., -2.),
                    (Bell, 3500., 2.),
                    (High, 10000., 3.),
                ]),
                de_ess(),
                compress(-22., 0.3),
                reverb(0.25, 0.1),
                limit(13.),
            ]
        },
    },
    Preset {
        name: "Rap",
        about: "Al frente, seca y con punch",
        chain: || {
            vec![
                autotune(20., 0., 0.2),
                eq([
                    (Low, 100., -10.),
                    (Bell, 350., -3.),
                    (Bell, 2800., 3.),
                    (High, 9000., 3.),
                ]),
                de_ess(),
                compress(-26., 0.42),
                drive(0.06, TUBE),
                delay(0.35, 0.15, 0.08),
                limit(17.),
            ]
        },
    },
    Preset {
        name: "Autotune duro",
        about: "Afinado al instante, estilo trap",
        chain: || {
            vec![
                autotune(0., 0., 0.),
                eq([
                    (Low, 110., -10.),
                    (Bell, 400., -3.),
                    (Bell, 3500., 2.5),
                    (High, 10000., 4.),
                ]),
                de_ess(),
                compress(-26., 0.42),
                delay(0.55, 0.25, 0.12),
                reverb(0.4, 0.16),
                limit(19.),
            ]
        },
    },
    Preset {
        name: "Rage",
        about: "Autotune duro con distorsión",
        chain: || {
            vec![
                autotune(0., 0., 0.),
                eq([
                    (Low, 130., -11.),
                    (Bell, 450., -4.),
                    (Bell, 3000., 4.),
                    (High, 9000., 4.),
                ]),
                compress(-28., 0.5),
                drive(0.22, CLIP),
                delay(0.55, 0.3, 0.14),
                reverb(0.5, 0.2),
                limit(21.),
            ]
        },
    },
    Preset {
        name: "Melódico",
        about: "Afinado suave, con aire",
        chain: || {
            vec![
                autotune(35., 0., 0.35),
                eq([
                    (Low, 100., -9.),
                    (Bell, 350., -2.),
                    (Bell, 4000., 2.),
                    (High, 11000., 4.),
                ]),
                de_ess(),
                compress(-24., 0.33),
                delay(0.6, 0.3, 0.14),
                reverb(0.55, 0.22),
                limit(16.),
            ]
        },
    },
    Preset {
        name: "Hyperpop",
        about: "Aguda, brillante y afinada",
        chain: || {
            vec![
                autotune(0., 2.5, 0.),
                eq([
                    (Low, 160., -12.),
                    (Bell, 500., -3.),
                    (Bell, 4500., 3.),
                    (High, 10000., 5.),
                ]),
                de_ess(),
                compress(-28., 0.5),
                chorus(0.22),
                reverb(0.35, 0.15),
                limit(22.),
            ]
        },
    },
    Preset {
        name: "Teléfono",
        about: "Finita y vieja, para intros",
        chain: || {
            vec![
                autotune(10., 0., 0.2),
                eq([
                    (Low, 500., -12.),
                    (Low, 350., -12.),
                    (Bell, 1600., 6.),
                    (High, 3500., -12.),
                ]),
                eq([
                    (Low, 400., -12.),
                    (Low, 250., -12.),
                    (Bell, 1600., 0.),
                    (High, 4000., -12.),
                ]),
                drive(0.2, HARD),
                compress(-24., 0.4),
                limit(16.),
            ]
        },
    },
    Preset {
        name: "Ambiente",
        about: "Lejos, con mucho eco y espacio",
        chain: || {
            vec![
                autotune(60., 0., 0.4),
                eq([
                    (Low, 150., -10.),
                    (Bell, 400., -3.),
                    (Bell, 3000., 0.),
                    (High, 9000., 2.),
                ]),
                compress(-24., 0.33),
                chorus(0.25),
                delay(0.7, 0.45, 0.25),
                reverb(0.8, 0.42),
                limit(19.),
            ]
        },
    },
    // The owner's own, from BandLab: its compressor, delay and brightness, with less boom and less hiss between phrases.
    Preset {
        name: "PARTYNEXTDOOR",
        about: "R&B oscuro, brillante y limpia",
        chain: || {
            vec![
                gate(-42.),
                autotune(5., 0., 0.1),
                (
                    COMPRESSOR,
                    // -25.3 dB, 3.9:1, 1 ms, 69 ms.
                    vec![
                        (1, 0.3675),
                        (2, 0.391),
                        (3, 0.141),
                        (4, 0.347),
                        (5, 0.),
                        (7, 0.),
                    ],
                ),
                tone([
                    (Low, 303., 1., -8.4),
                    (Bell, 1155., 0.87, 3.9),
                    (Bell, 2254., 4.31, 4.1),
                    (High, 10714., 1., 13.),
                ]),
                (DE_ESSER, vec![(1, 0.699), (2, 0.4), (3, 0.458)]),
                // 104 ms.
                delay(0.3225, 0.15, 0.9),
                reverb(0.35, 0.17),
                limit(17.),
            ]
        },
    },
];

/// An EQ band's kind.
#[derive(Clone, Copy)]
enum Kind {
    Low,
    Bell,
    High,
}
use Kind::*;

/// The equalizer's four bands: kind, Hz, dB.
fn eq(bands: [(Kind, f32, f32); 4]) -> Fx {
    let params = |(i, (kind, hz, db)): (usize, (Kind, f32, f32))| {
        let at = 1 + 4 * i;
        [
            (at, 0.5 + db / 24.0),
            // 32 Hz to 19.48 kHz.
            (at + 1, (hz / 32.0).ln() / 608.75f32.ln()),
            (at + 3, [0.0, 0.5, 1.0][kind as usize]),
        ]
    };
    (EQ, bands.into_iter().enumerate().flat_map(params).collect())
}

/// [`eq`] with each band's Q before its dB, up to 18 of them.
fn tone(bands: [(Kind, f32, f32, f32); deq::BANDS]) -> Fx {
    let params = |(b, (kind, hz, q, db)): (usize, (Kind, f32, f32, f32))| {
        [
            (deq::band(b, deq::ON), 1.0),
            (deq::band(b, deq::SHAPE), [0.5, 0.0, 1.0][kind as usize]),
            (deq::band(b, deq::FREQUENCY), (hz / 20.0).log(1000.0)),
            (deq::band(b, deq::Q), (q / 0.1).log(100.0)),
            (deq::band(b, deq::GAIN), 0.5 + db / 36.0),
        ]
    };
    let params = bands.into_iter().enumerate().flat_map(params).collect();
    (deq::DYNAMIC_EQ, params)
}

/// Shuts out the room and its hiss, under `threshold` dB, which what comes after would lift.
fn gate(threshold: f32) -> Fx {
    let params = [
        (1, (threshold + 60.0) / 66.0),
        (2, 0.3),
        (3, 0.002),
        (5, 0.12),
        (8, 0.08),
    ];
    (GATE, params.to_vec())
}

/// Over `threshold` dB. Its auto gain is off, which is all there before it grips: [`limit`] gives the loudness back.
fn compress(threshold: f32, ratio: f32) -> Fx {
    let params = [
        (1, 1.0 + threshold / 40.0),
        (2, ratio),
        (3, 0.15),
        (4, 0.45),
        (5, 0.0),
        (7, 0.0),
    ];
    (COMPRESSOR, params.to_vec())
}

/// The end of each chain: `gain` dB, so that the voice comes out about as loud as it went in, and never over.
fn limit(gain: f32) -> Fx {
    (LIMITER, vec![(1, 0.5 + gain / 48.0), (4, 23.0 / 24.0)])
}

fn de_ess() -> Fx {
    (DE_ESSER, vec![(3, 0.33)])
}

const HARD: usize = 0;
const TUBE: usize = 1;
const CLIP: usize = 3;
fn drive(amount: f32, kind: usize) -> Fx {
    let gain = 1.0 - amount * 0.6;
    (
        DISTORTION,
        vec![(1, amount), (3, gain), (5, kind as f32 / 3.0)],
    )
}

fn chorus(mix: f32) -> Fx {
    (CHORUS, vec![(1, 0.3), (2, 0.4), (4, mix)])
}

fn delay(time: f32, feedback: f32, mix: f32) -> Fx {
    (TAPE_DELAY, vec![(1, time), (2, feedback), (4, mix)])
}

/// Its lows are left out: they are what muddies a voice.
fn reverb(decay: f32, mix: f32) -> Fx {
    (
        REVERB,
        vec![(1, decay), (2, 0.6), (3, mix), (6, 0.15), (10, 0.3)],
    )
}

/// Auto-Tune's own numbers: a Retune Speed of `ms`, the formants `up` semitones and its Humanize, 0 to 1. Direct notes
/// follow the laws measured on it, and Modern, the default Mode, is the one that moves the formants.
fn autotune(ms: f32, up: f32, humanize: f32) -> Fx {
    let semitones = 0.5 + up / (2.0 * tune::SEMITONES);
    (
        tune::AUTOTUNE,
        vec![
            (tune::RETUNE, (ms / tune::RETUNE_MS).sqrt()),
            (tune::FORMANT, semitones),
            (tune::HUMANIZE, humanize),
            (tune::NOTES, 1.0),
        ],
    )
}

/// The name of the preset on the channel, if one is.
pub(super) fn current(ch: &Channel) -> Option<&str> {
    let ours = ch.rack.modules.iter().find(|m| is_ours(m))?;
    Some(&ours.file.preset_name)
}

fn is_ours(module: &ModuleInstance) -> bool {
    module.file.category == CATEGORY
}

/// Takes the preset's modules out. The rest of the rack stays. Returns whether there were any.
pub(super) fn clear(ch: &mut Channel) -> bool {
    let before = ch.rack.modules.len();
    ch.rack.modules.retain(|m| !is_ours(m));
    ch.rack.modules.len() != before
}

/// Puts `preset` at the end of the rack, in place of the one there, tuned to the song's `key` (0 = C).
pub(super) fn apply(ch: &mut Channel, preset: &Preset, key: usize, minor: bool) -> bool {
    clear(ch);
    let chain: Vec<ModuleInstance> = (preset.chain)()
        .into_iter()
        .map(|(id, params)| {
            let mut module = ModuleInstance::new(id, 0);
            for (index, value) in params {
                module.params[index] = value.clamp(0.0, 1.0);
            }
            if id == tune::AUTOTUNE {
                module.params[tune::KEY] = key as f32 / 11.0;
                let scale = if minor { 2.0 } else { 1.0 };
                module.params[tune::SCALE] = scale / (tune::SCALES.len() - 1) as f32;
            }
            module.file.category = CATEGORY.into();
            module.file.preset_name = preset.name.into();
            module
        })
        .collect();
    rack::paste(ch, &chain, InsertAt::End);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::{ChannelKind, Song};
    use honeydew_audio::{AudioEffect, ProcessContext};

    #[test]
    fn a_preset_takes_the_last_ones_place_and_leaves_the_rest() {
        let mut song = Song::default();
        song.add_channel(ChannelKind::AudioClip);
        let ch = &mut song.channels[1];
        ch.rack.add(9);
        assert_eq!(current(ch), None);
        assert!(!clear(ch));
        for preset in &PRESETS {
            apply(ch, preset, 9, true);
            assert_eq!(current(ch), Some(preset.name));
            assert_eq!(ch.rack.modules.len(), 1 + (preset.chain)().len());
            let tuned = ch.rack.modules.iter().find(|m| m.type_id == tune::AUTOTUNE);
            let params = &tuned.unwrap().params;
            assert_eq!([params[tune::NOTES], params[tune::MODE]], [1.0, 0.0]);
        }
        let tuned = ch.rack.modules.iter().find(|m| m.type_id == tune::AUTOTUNE);
        assert_eq!(tuned.unwrap().params[tune::KEY], 9.0 / 11.0);
        assert!(clear(ch));
        assert_eq!(ch.rack.modules.len(), 1, "the user's own stays");
    }

    /// Each one keeps a voice about as loud as it came, and clean of anything that is no sound.
    #[test]
    fn no_preset_blows_up_or_loses_the_voice() {
        const RATE: f32 = 48_000.0;
        let mut phase = 0.0f32;
        let voice: Vec<f32> = (0..96_000)
            .map(|n| {
                phase += (180.0 + 3.0 * (n as f32 / 1_400.0).sin()) / RATE;
                let tone = |k: i32| (std::f32::consts::TAU * phase * k as f32).sin() / k as f32;
                0.15 * (1..20).map(tone).sum::<f32>()
            })
            .collect();
        let db = |x: &[f32]| {
            let power = x[48_000..].iter().map(|x| x * x).sum::<f32>() / 48_000.0;
            10.0 * power.log10()
        };
        let mut off: Vec<&str> = Vec::new();
        for preset in &PRESETS {
            let (mut l, mut r) = (voice.clone(), voice.clone());
            for (id, params) in (preset.chain)() {
                let mut effect = AudioEffect::new(id, RATE).unwrap();
                for (index, value) in params {
                    assert!((0.0..=1.0).contains(&value), "{} {id} {index}", preset.name);
                    effect.set_parameter(index, value).unwrap();
                }
                let context = ProcessContext {
                    sample_rate: RATE,
                    tempo_bpm: 120.0,
                    start_beat: 0.0,
                    playing: true,
                };
                for (l, r) in l.chunks_mut(512).zip(r.chunks_mut(512)) {
                    effect.process(l, r, context).unwrap();
                }
            }
            let gained = db(&l) - db(&voice);
            let peak = l.iter().fold(0.0f32, |m, x| m.max(x.abs()));
            assert!(l.iter().all(|x| x.is_finite()));
            off.extend((!(-6.0..=6.0).contains(&gained) || peak > 1.0).then_some(preset.name));
        }
        assert!(off.is_empty(), "{off:?}");
    }
}
