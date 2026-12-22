//! Plays takes on a plugin instance, with some of its knobs moved ([`Ask`]).

use std::collections::BTreeSet;

use honeydew_audio::automap_make::{Ask, Audio, Clean, Listed};
use honeydew_audio::autotune_map;
use os_host::{Plugin, SharedPlugin};

use crate::RATE;

const BLOCK: usize = 512;
/// Blocks the take before may ring on for, at most.
const TAIL: usize = RATE as usize / BLOCK;
/// The same for a plugin that nothing else silences.
const LONG_TAIL: usize = 6 * TAIL;

/// The note before a take ([`honeydew_audio::automap_make::Manner::warm`]).
const WARM: usize = TAIL / 8;

pub struct Player {
    plugin: SharedPlugin,
    state: Vec<u8>,
    ids: Vec<u32>,
    values: Vec<f64>,
    moved: BTreeSet<usize>,
    /// The knobs that are part of the sound.
    usable: Vec<usize>,
    /// The voice an effect is fed; an instrument has none.
    voice: Option<Vec<f32>>,
}

impl Player {
    /// Of the fresh instance `plugin`, active at [`RATE`], in `state`; and its knobs.
    pub fn new(
        plugin: SharedPlugin,
        instrument: bool,
        state: Vec<u8>,
    ) -> Option<(Self, Vec<Listed>)> {
        let mut p = plugin.lock().ok()?;
        p.set_offline(true);
        if !state.is_empty() {
            p.load_state(&state);
        }
        let (mut left, mut right) = ([0.0; BLOCK], [0.0; BLOCK]);
        // Some take a state, or fill in their parameters, only once they play.
        for _ in 0..8 {
            match instrument {
                true => p.process(RATE, &mut left, &mut right),
                false => p.process_fx(RATE, &mut left, &mut right),
            }
            p.idle();
        }
        let state = p.save_state().unwrap_or(state);
        let infos: Vec<_> = (0..p.param_count())
            .filter_map(|i| p.param_info(i))
            .collect();
        let mut listed = Vec::with_capacity(infos.len());
        for info in &infos {
            let mut knob = Listed {
                name: info.name.clone(),
                value: p.param_value(info.id).unwrap_or(info.default) as f32,
                steps: info.steps,
                texts: Vec::new(),
                skip: info.read_only
                    || info.hidden
                    || info.bypass
                    || info.name.starts_with("MIDI CC")
                    || info.name.trim().is_empty(),
            };
            if !knob.skip {
                let steps = match info.steps {
                    n @ 1..=128 => n,
                    _ => 100,
                };
                let show = |i: u32| p.param_text(info.id, f64::from(i) / f64::from(steps));
                knob.texts = (0..=steps)
                    .map(|i| clean(&show(i).unwrap_or_default()))
                    .collect();
                knob.list();
            }
            listed.push(knob);
        }
        drop(p);
        let player = Self {
            plugin,
            state,
            ids: infos.iter().map(|i| i.id).collect(),
            values: listed.iter().map(|k| f64::from(k.value)).collect(),
            moved: BTreeSet::new(),
            usable: (0..listed.len()).filter(|&i| !listed[i].skip).collect(),
            voice: (!instrument).then(autotune_map::melody),
        };
        Some((player, listed))
    }

    /// The take; `None` once the plugin stopped.
    pub fn take(&mut self, ask: &Ask) -> Option<Audio> {
        let mut p = self.plugin.lock().ok()?;
        // Before any knob is set: with one waiting, it may hand it over in an empty block, which some plugins (all of
        // DISTRHO's) throw away.
        p.idle();
        for i in std::mem::take(&mut self.moved) {
            p.set_param(self.ids[i], self.values[i]);
        }
        // One that moved others along (a preset list, a mode) is undone by the whole state.
        let off = |(&id, &value): (&u32, &f64)| {
            p.param_value(id)
                .is_some_and(|now| (now - value).abs() > 1e-3)
        };
        if ask.clean != Clean::Knobs || self.ids.iter().zip(&self.values).any(off) {
            p.load_state(&self.state);
        }
        if ask.manner.all {
            for &i in &self.usable {
                p.set_param(self.ids[i], self.values[i]);
            }
        }
        for &(i, value) in &ask.moved {
            p.set_param(*self.ids.get(i)?, value);
            self.moved.insert(i);
        }

        let instrument = self.voice.is_none();
        if instrument && ask.manner.warm {
            silence(&mut *p, ask, true);
            p.note_on(0, ask.key, f32::from(ask.velocity) / 127.0);
            blocks(&mut *p, true, WARM, false);
            p.note_off(0, ask.key);
        }
        silence(&mut *p, ask, instrument);

        let (mut left, mut right) = ([0.0f32; BLOCK], [0.0f32; BLOCK]);
        let length = self.voice.as_ref().map_or(ask.length, Vec::len);
        let mut out: Audio = [Vec::with_capacity(length), Vec::with_capacity(length)];
        for at in (0..length).step_by(BLOCK) {
            left.fill(0.0);
            right.fill(0.0);
            match &self.voice {
                Some(voice) => {
                    let n = (length - at).min(BLOCK);
                    left[..n].copy_from_slice(&voice[at..at + n]);
                    right[..n].copy_from_slice(&voice[at..at + n]);
                    p.process_fx(RATE, &mut left, &mut right);
                }
                None => {
                    if at == 0 {
                        p.note_on(0, ask.key, f32::from(ask.velocity) / 127.0);
                    } else if at == ask.hold / BLOCK * BLOCK {
                        p.note_off(0, ask.key);
                    }
                    p.process(RATE, &mut left, &mut right);
                }
            }
            for (out, side) in out.iter_mut().zip([&left, &right]) {
                out.extend(side.map(|x| if x.is_finite() { x } else { 0.0 }));
            }
        }
        out.iter_mut().for_each(|side| side.truncate(length));
        p.stopped().is_none().then_some(out)
    }
}

/// Plays up to `most` blocks of nothing, fewer once `quiet` and nothing is heard.
fn blocks(p: &mut dyn Plugin, instrument: bool, most: usize, quiet: bool) {
    for block in 0..most {
        let (mut left, mut right) = ([0.0f32; BLOCK], [0.0f32; BLOCK]);
        match instrument {
            true => p.process(RATE, &mut left, &mut right),
            false => p.process_fx(RATE, &mut left, &mut right),
        }
        // Two blocks at least take the knobs up.
        if quiet && block > 0 && left.iter().chain(&right).all(|x| x.abs() <= 1e-5) {
            break;
        }
    }
}

/// Until what was played before no longer rings.
fn silence(p: &mut dyn Plugin, ask: &Ask, instrument: bool) {
    let most = match instrument && !ask.manner.restart {
        true => LONG_TAIL,
        false => TAIL,
    };
    blocks(p, instrument, most, true);
    match instrument {
        false => p.reset_fx(),
        true if ask.manner.restart => p.reset(),
        true => {}
    }
}

fn clean(text: &str) -> String {
    text.replace(char::is_control, " ")
        .trim()
        .chars()
        .take(32)
        .collect()
}
