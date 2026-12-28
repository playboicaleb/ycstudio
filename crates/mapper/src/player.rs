//! Plays takes on a plugin instance, with some of its knobs moved ([`Ask`]).

use std::collections::BTreeSet;

use honeydew_audio::automap_make::{Ask, Audio, Clean, Listed};
use honeydew_audio::eqmap::Feed;
use honeydew_audio::{autotune_map, levelmap};
use os_host::{Plugin, SharedPlugin};

use crate::RATE;
use crate::wire::Load;

const BLOCK: usize = 512;
/// Blocks the take before may ring on for, at most.
const TAIL: usize = RATE as usize / BLOCK;
/// The same for a plugin that nothing else silences.
const LONG_TAIL: usize = 6 * TAIL;

/// The note before a take ([`honeydew_audio::automap_make::Manner::warm`]).
const WARM: usize = TAIL / 8;

/// How long a plugin is given to bring up a preset.
const LOADING: std::time::Duration = std::time::Duration::from_millis(800);

pub struct Player {
    plugin: SharedPlugin,
    /// The state it was opened in, then its presets; and what each param stands at in each.
    states: Vec<(Vec<u8>, Vec<f64>)>,
    /// The one it is in.
    now: usize,
    ids: Vec<u32>,
    moved: BTreeSet<usize>,
    /// The knobs that are part of the sound.
    usable: Vec<usize>,
    /// The voice an effect is fed; an instrument has none.
    voice: Option<Vec<f32>>,
    /// What a compressor is measured and judged with.
    stairs: Option<Vec<f32>>,
    sung: Option<Vec<f32>>,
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
        settle(&mut *p, instrument);
        let state = p.save_state().unwrap_or(state);
        let infos: Vec<_> = (0..p.param_count())
            .filter_map(|i| p.param_info(i))
            .collect();
        let mut listed = Vec::with_capacity(infos.len());
        let mut turned = false;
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
                let at = |i: u32| f64::from(i) / f64::from(steps);
                let show =
                    |p: &dyn Plugin, i| clean(&p.param_text(info.id, at(i)).unwrap_or_default());
                knob.texts = (0..=steps).map(|i| show(&*p, i)).collect();
                // A VST2 plugin only says what it stands at.
                if knob.texts.iter().filter(|t| !t.is_empty()).count() < 2 {
                    let was = p.param_value(info.id).unwrap_or(info.default);
                    for i in 0..=steps {
                        p.set_param(info.id, at(i));
                        // It may stop at the nearest place it knows.
                        let at = p.param_value(info.id).unwrap_or(at(i));
                        knob.texts[i as usize] =
                            clean(&p.param_text(info.id, at).unwrap_or_default());
                    }
                    p.set_param(info.id, was);
                    turned = true;
                }
                knob.list();
            }
            listed.push(knob);
        }
        // Some knobs move others along.
        if turned {
            p.load_state(&state);
            settle(&mut *p, instrument);
        }
        drop(p);
        let player = Self {
            plugin,
            states: vec![(state, listed.iter().map(|k| f64::from(k.value)).collect())],
            now: 0,
            ids: infos.iter().map(|i| i.id).collect(),
            moved: BTreeSet::new(),
            usable: (0..listed.len()).filter(|&i| !listed[i].skip).collect(),
            voice: (!instrument).then(autotune_map::melody),
            stairs: (!instrument).then(levelmap::stairs),
            sung: (!instrument).then(levelmap::sung),
        };
        Some((player, listed))
    }

    /// Takes `state` for one of its presets, and says what each param stands at in it. `None` once the plugin stopped.
    pub fn preset(&mut self, state: Vec<u8>) -> Option<Vec<f32>> {
        let mut p = self.plugin.lock().ok()?;
        p.load_state(&state);
        settle(&mut *p, self.voice.is_none());
        let was = &self.states[0].1;
        let values: Vec<f64> = (self.ids.iter().zip(was))
            .map(|(&id, &was)| p.param_value(id).unwrap_or(was))
            .collect();
        let state = p.save_state().unwrap_or(state);
        let shown = values.iter().map(|&v| v as f32).collect();
        self.states.push((state, values));
        self.now = self.states.len() - 1;
        p.stopped().is_none().then_some(shown)
    }

    /// Puts the plugin in one of its presets, which is then the state its takes are from. `None` when it did not take it.
    pub fn load(&mut self, load: &Load, pump: &mut dyn FnMut()) -> Option<Vec<u8>> {
        let instrument = self.voice.is_none();
        let mut p = self.plugin.lock().ok()?;
        p.reset();
        match load {
            Load::File(path) => {
                if !p.load_state(&std::fs::read(path).ok()?) {
                    return None;
                }
            }
            Load::Midi([high, low, program]) => {
                p.midi(0, [0xB0, 0, *high]);
                p.midi(0, [0xB0, 32, *low]);
                p.midi(0, [0xC0, *program, 0]);
            }
        }
        // Some read the preset's sounds on a thread of theirs, or when their host's main thread is idle.
        let since = std::time::Instant::now();
        while since.elapsed() < LOADING {
            settle(&mut *p, instrument);
            pump();
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let state = p.save_state()?;
        let was = &self.states[0].1;
        let values = (self.ids.iter().zip(was))
            .map(|(&id, &was)| p.param_value(id).unwrap_or(was))
            .collect();
        self.states = vec![(state.clone(), values)];
        self.now = 0;
        self.moved.clear();
        p.stopped().is_none().then_some(state)
    }

    /// The take; `None` once the plugin stopped.
    pub fn take(&mut self, ask: &Ask) -> Option<Audio> {
        let mut p = self.plugin.lock().ok()?;
        // Before any knob is set: with one waiting, it may hand it over in an empty block, which some plugins (all of
        // DISTRHO's) throw away.
        p.idle();
        let moved = std::mem::take(&mut self.moved);
        let (state, values) = self.states.get(ask.state)?;
        if ask.state != self.now {
            p.load_state(state);
            settle(&mut *p, self.voice.is_none());
            self.now = ask.state;
        }
        for i in moved {
            p.set_param(self.ids[i], values[i]);
        }
        // One that moved others along (a preset list, a mode) is undone by the whole state.
        let off = |(&id, &value): (&u32, &f64)| {
            p.param_value(id)
                .is_some_and(|now| (now - value).abs() > 1e-3)
        };
        if ask.clean != Clean::Knobs || self.ids.iter().zip(values).any(off) {
            p.load_state(state);
        }
        if ask.manner.all {
            for &i in &self.usable {
                p.set_param(self.ids[i], values[i]);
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
        // Until its knobs, which slide there, have arrived.
        if !instrument {
            blocks(&mut *p, false, ask.hold / BLOCK, false);
        }
        let click;
        let voice = match (&self.voice, ask.feed) {
            (Some(_), Feed::Click(level) | Feed::Left(level)) => {
                let mut one = vec![0.0; ask.length.max(BLOCK)];
                one[0] = level;
                click = Some(one);
                &click
            }
            (Some(_), Feed::Stairs) => &self.stairs,
            (Some(_), Feed::Sung) => &self.sung,
            (voice, _) => voice,
        };
        let length = voice.as_ref().map_or(ask.length, Vec::len);
        let mut out: Audio = [Vec::with_capacity(length), Vec::with_capacity(length)];
        for at in (0..length).step_by(BLOCK) {
            left.fill(0.0);
            right.fill(0.0);
            match voice {
                Some(voice) => {
                    let n = (length - at).min(BLOCK);
                    left[..n].copy_from_slice(&voice[at..at + n]);
                    if !matches!(ask.feed, Feed::Left(_)) {
                        right[..n].copy_from_slice(&voice[at..at + n]);
                    }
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

/// Some take a state, or fill in their parameters, only once they play.
fn settle(p: &mut dyn Plugin, instrument: bool) {
    let (mut left, mut right) = ([0.0; BLOCK], [0.0; BLOCK]);
    for _ in 0..8 {
        match instrument {
            true => p.process(RATE, &mut left, &mut right),
            false => p.process_fx(RATE, &mut left, &mut right),
        }
        p.idle();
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
