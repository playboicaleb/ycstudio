//! `Mapear perillas` (YC Studio's own): any plugin's knobs learned by turning them, so that the plugin plays, knobs and
//! all, where it cannot run. An instrument's map is [`honeydew_audio::automap`]'s; a pitch corrector's is our Autotune's
//! settings for each of its own ([`honeydew_audio::autotune_map`]).
//!
//! The measuring runs on a worker and asks for one take after another; the plugin's calls are the app thread's, so
//! [`Mapping::work`] plays a slice of the take asked for each frame, on an instance of its own.

use std::collections::BTreeSet;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use honeydew_audio::automap_make::{self, Ask, Audio, Stage};
use honeydew_audio::autotune_map::{self, Listed};
use os_host::SharedPlugin;

pub const RATE: u32 = honeydew_audio::automap::RATE;
const BLOCK: usize = 512;
/// How long the frames before a take may ring on, in tenths of a second.
const TAIL: usize = 10;

/// What a finished map is.
pub struct Mapped {
    /// The module's data ([`crate::song::ModuleFileState::custom_data`]).
    pub data: Vec<u8>,
    /// How alike it is at settings that were not measured, 0 to 1.
    pub likeness: f32,
    /// How many knobs it has, and what the user is told besides.
    pub knobs: usize,
    pub notes: Vec<String>,
}

/// A take being played.
struct Playing {
    ask: Ask,
    /// Silent blocks to go before it starts.
    before: usize,
    at: usize,
    out: Audio,
}

/// A plugin being mapped.
pub struct Mapping {
    plugin: SharedPlugin,
    state: Vec<u8>,
    ids: Vec<u32>,
    values: Vec<f64>,
    moved: BTreeSet<usize>,
    /// The voice an effect is fed; an instrument has none.
    voice: Option<Vec<f32>>,
    asks: Receiver<Ask>,
    takes: Sender<Audio>,
    found: Receiver<Option<Mapped>>,
    playing: Option<Playing>,
    progress: Arc<Mutex<(String, f32)>>,
}

impl Mapping {
    /// Of the fresh instance `plugin`, active at [`RATE`], in `state`.
    pub fn new(plugin: SharedPlugin, name: &str, instrument: bool, state: Vec<u8>) -> Option<Self> {
        Self::of(plugin, name, instrument, state, |_| true)
    }

    /// [`Self::new`] with only the knobs whose name is `wanted`.
    fn of(
        plugin: SharedPlugin,
        name: &str,
        instrument: bool,
        state: Vec<u8>,
        wanted: fn(&str) -> bool,
    ) -> Option<Self> {
        let mut p = plugin.lock().ok()?;
        p.set_offline(true);
        if !state.is_empty() {
            p.load_state(&state);
        }
        let (mut left, mut right) = ([0.0; BLOCK], [0.0; BLOCK]);
        match instrument {
            true => p.process(RATE, &mut left, &mut right),
            false => p.process_fx(RATE, &mut left, &mut right),
        }
        p.idle();
        let state = p.save_state().unwrap_or(state);
        let infos: Vec<_> = (0..p.param_count())
            .filter_map(|i| p.param_info(i))
            .collect();
        let ids: Vec<u32> = infos.iter().map(|i| i.id).collect();
        let mut listed = Vec::with_capacity(infos.len());
        for info in &infos {
            let value = p.param_value(info.id).unwrap_or(info.default) as f32;
            let skip = info.read_only
                || info.hidden
                || info.bypass
                || info.name.starts_with("MIDI CC")
                || info.name.trim().is_empty()
                || !wanted(&info.name);
            let mut knob = Listed {
                name: info.name.clone(),
                value,
                steps: info.steps,
                texts: Vec::new(),
                skip,
            };
            if !skip {
                let show = |v: f64| p.param_text(info.id, v).unwrap_or_default();
                let steps = match info.steps {
                    n @ 1..=128 => n,
                    _ => 100,
                };
                knob.texts = (0..=steps)
                    .map(|i| clean(&show(f64::from(i) / f64::from(steps))))
                    .collect();
                knob.list();
            }
            listed.push(knob);
        }
        drop(p);
        let (ask, asks) = channel();
        let (takes, taken) = channel();
        let (find, found) = channel();
        let progress = Arc::new(Mutex::new((String::new(), 0.0)));
        let told = progress.clone();
        let tell = move |what: &str, done: f32| {
            if let Ok(mut told) = told.lock() {
                *told = (what.to_owned(), done);
            }
        };
        let (name, values) = (
            name.to_owned(),
            listed.iter().map(|k| f64::from(k.value)).collect(),
        );
        std::thread::spawn(move || {
            let mut play = |wanted: Ask| -> Option<Audio> {
                ask.send(wanted).ok()?;
                taken.recv().ok()
            };
            let mapped = match instrument {
                true => instrument_map(&name, &listed, &mut play, &tell),
                false => corrector_map(&name, &listed, &mut play, &tell),
            };
            let _ = find.send(mapped);
        });
        Some(Self {
            plugin,
            state,
            ids,
            values,
            moved: BTreeSet::new(),
            voice: (!instrument).then(autotune_map::melody),
            asks,
            takes,
            found,
            playing: None,
            progress,
        })
    }

    /// What it is at, and how far it is, 0 to 1.
    pub fn progress(&self) -> (String, f32) {
        self.progress.lock().map(|p| p.clone()).unwrap_or_default()
    }

    /// Plays for about `time`. `Some` once it is over: the map, or `None` when there was nothing to map.
    pub fn work(&mut self, time: Duration) -> Option<Option<Mapped>> {
        let start = Instant::now();
        while start.elapsed() < time {
            if self.playing.is_none() {
                match self.asks.try_recv() {
                    Ok(ask) => self.set(ask),
                    Err(_) => {
                        return match self.found.try_recv() {
                            Ok(found) => Some(found),
                            Err(TryRecvError::Disconnected) => Some(None),
                            Err(TryRecvError::Empty) => None,
                        };
                    }
                }
            }
            if let Some(out) = self.play() {
                let _ = self.takes.send(out);
            }
        }
        None
    }

    /// The knobs as `ask` wants them, all others as they were found.
    fn set(&mut self, ask: Ask) {
        if let Ok(mut p) = self.plugin.lock() {
            for i in std::mem::take(&mut self.moved) {
                p.set_param(self.ids[i], self.values[i]);
            }
            // One that moved others along (a preset list, a mode) is undone by the whole state.
            let off = |(&id, &value): (&u32, &f64)| {
                p.param_value(id)
                    .is_some_and(|now| (now - value).abs() > 1e-3)
            };
            if ask.fresh || self.ids.iter().zip(&self.values).any(off) {
                p.load_state(&self.state);
            }
            for &(i, value) in &ask.moved {
                p.set_param(self.ids[i], value);
                self.moved.insert(i);
            }
            p.idle();
        }
        self.playing = Some(Playing {
            ask,
            before: TAIL * RATE as usize / 10 / BLOCK,
            at: 0,
            out: Default::default(),
        });
    }

    /// The next block of the take; the take once it is whole.
    fn play(&mut self) -> Option<Audio> {
        let playing = self.playing.as_mut()?;
        let (mut left, mut right) = ([0.0; BLOCK], [0.0; BLOCK]);
        let silent = playing.before > 0;
        if let Ok(mut p) = self.plugin.lock() {
            match &self.voice {
                Some(voice) => {
                    if !silent && let Some(voice) = voice.get(playing.at..) {
                        let n = voice.len().min(BLOCK);
                        left[..n].copy_from_slice(&voice[..n]);
                        right[..n].copy_from_slice(&voice[..n]);
                    }
                    p.process_fx(RATE, &mut left, &mut right);
                }
                None => {
                    let (key, block) = (playing.ask.key, playing.at);
                    if !silent && block == 0 {
                        p.note_on(0, key, f32::from(playing.ask.velocity) / 127.0);
                    } else if !silent && block == playing.ask.hold / BLOCK * BLOCK {
                        p.note_off(0, key);
                    }
                    p.process(RATE, &mut left, &mut right);
                }
            }
        }
        if silent {
            let loud = left.iter().chain(&right).any(|x| x.abs() > 1e-5);
            // Two blocks at least take the knobs up; then as many as still ring.
            let most = TAIL * RATE as usize / 10 / BLOCK;
            playing.before = match loud || playing.before > most - 2 {
                true => playing.before - 1,
                false => 0,
            };
            if playing.before == 0
                && let Ok(mut p) = self.plugin.lock()
            {
                match self.voice {
                    Some(_) => p.reset_fx(),
                    None => p.reset(),
                }
            }
            return None;
        }
        for (out, side) in playing.out.iter_mut().zip([left, right]) {
            out.extend(side.map(|x| if x.is_finite() { x } else { 0.0 }));
        }
        playing.at += BLOCK;
        let length = self.voice.as_ref().map_or(playing.ask.length, Vec::len);
        if playing.at < length {
            return None;
        }
        let mut out = self.playing.take()?.out;
        out.iter_mut().for_each(|side| side.truncate(length));
        Some(out)
    }
}

fn clean(text: &str) -> String {
    text.replace(char::is_control, " ")
        .trim()
        .chars()
        .take(32)
        .collect()
}

fn instrument_map(
    name: &str,
    listed: &[Listed],
    play: &mut dyn FnMut(Ask) -> Option<Audio>,
    tell: &dyn Fn(&str, f32),
) -> Option<Mapped> {
    let (map, report) = automap_make::make(name, listed, play, &mut |stage, done| match stage {
        Stage::Listening => tell("buscando qué perillas suenan", 0.3 * done),
        Stage::Measuring => tell("grabando cada perilla", 0.3 + 0.6 * done),
        Stage::Checking => tell("comprobando el parecido", 0.9 + 0.1 * done),
    })?;
    Some(Mapped {
        data: map.write(),
        likeness: map.likeness,
        knobs: map.knobs.len(),
        notes: vec![format!(
            "Suenan {} de sus {} perillas",
            report.heard.0, report.heard.1
        )],
    })
}

fn corrector_map(
    name: &str,
    listed: &[Listed],
    play: &mut dyn FnMut(Ask) -> Option<Audio>,
    tell: &dyn Fn(&str, f32),
) -> Option<Mapped> {
    let mut through = |moved: &[(usize, f32)]| {
        play(Ask {
            fresh: false,
            moved: moved.iter().map(|&(i, v)| (i, f64::from(v))).collect(),
            key: 0,
            velocity: 0,
            hold: 0,
            length: 0,
        })
    };
    let (map, _) = autotune_map::make(name, listed, &mut through, &mut |what, done| {
        tell(what, done)
    })?;
    let knobs: BTreeSet<usize> = map.links.iter().map(|l| l.knob).collect();
    let mut notes = Vec::new();
    if !map.missing.is_empty() {
        notes.push(format!(
            "Sin equivalente en Skatotune: {}",
            map.missing.join(", ")
        ));
    }
    Some(Mapped {
        likeness: map.likeness,
        knobs: knobs.len(),
        notes,
        data: [autotune_map::MAGIC, &serde_json::to_vec(&map).ok()?].concat(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(mut mapping: Mapping, most: Duration) -> Mapped {
        let start = Instant::now();
        loop {
            if let Some(done) = mapping.work(Duration::from_millis(50)) {
                return done.expect("a map");
            }
            std::thread::sleep(Duration::from_millis(1));
            assert!(start.elapsed() < most, "{:?}", mapping.progress());
        }
    }

    /// A built-in instrument stands for the plugin.
    #[test]
    fn an_instrument_is_mapped_by_itself() {
        let trio = (crate::plugins::builtin::all().iter())
            .find(|b| b.instrument() && b.name.contains("Trio"))
            .unwrap();
        let plugin = trio.lib.clone().create(&trio.desc.id).unwrap();
        assert!(plugin.lock().unwrap().activate(RATE));
        let mapping = Mapping::of(plugin, "3x", true, Vec::new(), |knob| {
            knob.starts_with("Osc 1 ")
        })
        .unwrap();
        let mapped = run(mapping, Duration::from_secs(600));
        let map = honeydew_audio::automap::Map::read(&mapped.data).unwrap();
        assert!(mapped.knobs > 0 && map.knobs.len() == mapped.knobs);
        assert!(!map.sources.is_empty());
    }
}
