//! `Mapear perillas` (YC Studio's own, a test): what each knob of an instrument plugin does, taken from the plugin
//! itself for building its sound where it cannot run. A fresh instance plays short notes at its defaults with one knob
//! moved at a time, and the presets the song uses with one setting at a time put back at its default. Each take that
//! differs from the untouched sound is kept in one Ogg Vorbis file, and a text says what each take is and which bytes
//! of the plugin's state each knob moves.
//!
//! A preset on a channel named `Base…` is a simple sound (one oscillator, no filter) the knobs are moved from instead of
//! the plugin's own defaults, so that each is heard apart. `Base x|632=0..140` also hears setting 632 at each of those.
//!
//! The plugin's calls are the app thread's, so [`Mapper::work`] does a slice of the work each frame.

use std::collections::HashMap;
use std::fmt::Write;
use std::time::{Duration, Instant};

use honeydew_audio::multisample::likeness;
use honeydew_audio::ogg_writer::OggEncoder;
use os_host::SharedPlugin;

const RATE: u32 = 48_000;
const BLOCK: usize = 512;
/// The positions a knob is heard at.
const POSITIONS: [f64; 5] = [0.0, 0.25, 0.5, 0.75, 1.0];
/// The keys of the untouched sound, and those a moved knob is heard at.
const KEYS: [u8; 5] = [36, 48, 60, 72, 84];
const KNOB_KEYS: [u8; 2] = [48, 72];
const SETTING_KEYS: [u8; 1] = [60];
/// From here on a take is the untouched sound again, and is not kept.
const SAME: f32 = 0.995;
/// The most knobs looked at (some plugins list thousands, one per MIDI controller), and the most presets.
const MOST_KNOBS: usize = 600;
const MOST_PRESETS: usize = 6;
/// A state's bytes changed by one knob, listed up to this many runs.
const MOST_RUNS: usize = 12;

/// What is moved for a take.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Change {
    None,
    /// The knob with this index, at this value.
    Knob(usize, f64),
    /// The setting with this index in a FabFilter state ([`settings`]).
    Setting(usize, f32),
}

#[derive(Clone, Copy, Debug)]
enum Step {
    /// A knob's texts and state bytes.
    Look(usize),
    Take {
        preset: usize,
        change: Change,
        key: u8,
        velocity: u8,
        hold: f64,
        length: f64,
    },
}

struct Preset {
    name: String,
    state: Vec<u8>,
}

impl Preset {
    fn base(&self) -> bool {
        self.name.starts_with("Base")
    }

    /// The settings a base's name asks to hear, each with its values.
    fn asked(&self) -> Vec<(usize, std::ops::RangeInclusive<u16>)> {
        (self.name.split('|').skip(1))
            .filter_map(|part| {
                let (setting, values) = part.split_once('=')?;
                let (from, to) = values.split_once("..")?;
                let range = from.trim().parse().ok()?..=to.trim().parse().ok()?;
                Some((setting.trim().parse().ok()?, range))
            })
            .collect()
    }
}

/// A plugin being mapped.
pub struct Mapper {
    plugin: SharedPlugin,
    knobs: Vec<(u32, String)>,
    presets: Vec<Preset>,
    steps: Vec<Step>,
    done: usize,
    /// The untouched takes, by preset, key and velocity, what the others are compared with.
    untouched: HashMap<(usize, u8, u8), [Vec<f32>; 2]>,
    text: String,
    sound: OggEncoder,
    frames: usize,
}

impl Mapper {
    /// Of a fresh instance `plugin`, with the states of the song's presets of it by name.
    pub fn new(plugin: SharedPlugin, name: &str, presets: Vec<(String, Vec<u8>)>) -> Option<Self> {
        let mut p = plugin.lock().ok()?;
        p.set_offline(true);
        let knobs: Vec<_> = (0..p.param_count())
            .filter_map(|i| p.param_info(i))
            .filter(|info| !info.name.starts_with("MIDI CC"))
            .take(MOST_KNOBS)
            .map(|info| (info.id, info.name))
            .collect();
        drop(p);
        let mut mapper = Self {
            plugin,
            knobs,
            presets: Vec::new(),
            steps: Vec::new(),
            done: 0,
            untouched: HashMap::new(),
            text: format!("plugin\t{}\nrate\t{RATE}\n", clean(name)),
            sound: OggEncoder::new(RATE, false),
            frames: 0,
        };
        mapper.run(BLOCK);
        let state = mapper.plugin.lock().ok()?.save_state()?;
        let name = "Inicial".to_owned();
        mapper.presets.push(Preset { name, state });
        for (name, state) in presets {
            let known = mapper.presets.iter().any(|p| p.state == state);
            if !known && !state.is_empty() && mapper.presets.len() <= MOST_PRESETS {
                mapper.presets.push(Preset { name, state });
            }
        }
        mapper.plan();
        Some(mapper)
    }

    /// Lists the steps, and what there is, in the text.
    fn plan(&mut self) {
        for (i, (id, name)) in self.knobs.iter().enumerate() {
            let _ = writeln!(self.text, "knob\t{i}\t{id}\t{}", clean(name));
        }
        self.steps.extend((0..self.knobs.len()).map(Step::Look));
        let mut initial = Vec::new();
        let bases = self.presets.iter().any(Preset::base);
        for preset in 0..self.presets.len() {
            self.put(preset, Change::None);
            let values = self.values();
            let (base, asked) = (self.presets[preset].base(), self.presets[preset].asked());
            let Preset { name, state } = &self.presets[preset];
            let _ = write!(self.text, "preset\t{preset}\t{}\t", clean(name));
            for byte in state {
                let _ = write!(self.text, "{byte:02x}");
            }
            let _ = write!(self.text, "\nvalues\t{preset}");
            for value in &values {
                let _ = write!(self.text, "\t{value}");
            }
            self.text.push('\n');
            let take = |change, key, velocity, hold, length| Step::Take {
                preset,
                change,
                key,
                velocity,
                hold,
                length,
            };
            let steps = &mut self.steps;
            steps.extend(KEYS.map(|key| take(Change::None, key, 100, 0.8, 1.2)));
            steps.extend([40, 127].map(|v| take(Change::None, 60, v, 0.8, 1.2)));
            steps.push(take(Change::None, 60, 101, 3.0, 5.0));
            let mut hear = |change, keys: &[u8]| {
                let takes = keys.iter().map(|&key| take(change, key, 100, 0.8, 1.2));
                steps.extend(takes);
            };
            if base || (preset == 0 && !bases) {
                for knob in 0..self.knobs.len() {
                    for value in POSITIONS {
                        hear(Change::Knob(knob, value), &KNOB_KEYS);
                    }
                }
            }
            for (setting, range) in asked {
                for value in range {
                    hear(Change::Setting(setting, f32::from(value)), &KNOB_KEYS);
                }
            }
            if preset == 0 {
                initial = values;
                continue;
            }
            if base {
                continue;
            }
            for (knob, (&value, &initial)) in values.iter().zip(&initial).enumerate() {
                if (value - initial).abs() > 1e-6 {
                    hear(Change::Knob(knob, initial), &KNOB_KEYS);
                }
            }
            let (own, first) = (settings(state), settings(&self.presets[0].state));
            if let (Some(own), Some(first)) = (own, first)
                && own.len() == first.len()
            {
                for (i, (value, initial)) in own.iter().zip(&first).enumerate() {
                    if value.to_bits() != initial.to_bits() {
                        hear(Change::Setting(i, *initial), &SETTING_KEYS);
                    }
                }
            }
        }
    }

    /// How far it is, 0 to 1.
    pub fn progress(&self) -> f32 {
        self.done as f32 / self.steps.len().max(1) as f32
    }

    /// Works for about `time`; whether all is done.
    pub fn work(&mut self, time: Duration) -> bool {
        let start = Instant::now();
        while let Some(&step) = self.steps.get(self.done) {
            match step {
                Step::Look(knob) => self.look(knob),
                Step::Take { .. } => self.take(step),
            }
            self.done += 1;
            if start.elapsed() >= time {
                break;
            }
        }
        self.done == self.steps.len()
    }

    /// The map: its text and its sound.
    pub fn finish(self) -> Vec<(String, Vec<u8>)> {
        vec![
            ("mapa.txt".into(), self.text.into_bytes()),
            ("mapa.ogg".into(), self.sound.finish()),
        ]
    }

    fn values(&self) -> Vec<f64> {
        let Ok(p) = self.plugin.lock() else {
            return Vec::new();
        };
        (self.knobs.iter())
            .map(|(id, _)| p.param_value(*id).unwrap_or(0.0))
            .collect()
    }

    /// Plays `frames` with no note.
    fn run(&mut self, frames: usize) -> f32 {
        let Ok(mut p) = self.plugin.lock() else {
            return 0.0;
        };
        let mut loudest = 0.0f32;
        for _ in 0..frames.div_ceil(BLOCK) {
            let (mut left, mut right) = ([0.0; BLOCK], [0.0; BLOCK]);
            p.process(RATE, &mut left, &mut right);
            loudest = (left.iter().chain(&right)).fold(loudest, |m, x| m.max(x.abs()));
        }
        loudest
    }

    /// The plugin at `preset` with `change`, silent.
    fn put(&mut self, preset: usize, change: Change) {
        let state = &self.presets[preset].state;
        if let Ok(mut p) = self.plugin.lock() {
            match change {
                Change::Setting(index, value) => {
                    p.load_state(&with_setting(state, index, value));
                }
                _ => {
                    p.load_state(state);
                }
            }
        }
        // Some plugins take a state up only as they play, over a knob moved before that.
        self.run(BLOCK);
        if let Ok(mut p) = self.plugin.lock() {
            if let Change::Knob(knob, value) = change {
                p.set_param(self.knobs[knob].0, value);
            }
            p.reset();
        }
        // What still rings of the last take, a second at most.
        for _ in 0..10 {
            if self.run(RATE as usize / 10) < 1e-5 {
                break;
            }
        }
    }

    fn look(&mut self, knob: usize) {
        self.put(0, Change::None);
        let state = |plugin: &SharedPlugin| plugin.lock().ok().and_then(|p| p.save_state());
        let before = state(&self.plugin).unwrap_or_default();
        let id = self.knobs[knob].0;
        for value in POSITIONS {
            let text = self.plugin.lock().ok().and_then(|mut p| {
                p.set_param(id, value);
                p.param_text(id, value)
            });
            self.run(BLOCK);
            let after = state(&self.plugin).unwrap_or_default();
            let text = clean(&text.unwrap_or_default());
            let _ = write!(self.text, "look\t{knob}\t{value}\t{text}");
            if before.len() != after.len() {
                let _ = write!(self.text, "\tsize {}", after.len());
            }
            for (at, bytes) in runs(&before, &after).into_iter().take(MOST_RUNS) {
                let _ = write!(self.text, "\t{at}:");
                for byte in bytes {
                    let _ = write!(self.text, "{byte:02x}");
                }
            }
            self.text.push('\n');
        }
    }

    fn take(&mut self, step: Step) {
        let Step::Take {
            preset,
            change,
            key,
            velocity,
            hold,
            length,
        } = step
        else {
            return;
        };
        self.put(preset, change);
        let blocks = |seconds: f64| (seconds * f64::from(RATE)) as usize / BLOCK;
        let mut sides = [Vec::new(), Vec::new()];
        if let Ok(mut p) = self.plugin.lock() {
            for block in 0..blocks(length) {
                if block == 0 {
                    p.note_on(0, key, f32::from(velocity) / 127.0);
                } else if block == blocks(hold) {
                    p.note_off(0, key);
                }
                let (mut left, mut right) = ([0.0; BLOCK], [0.0; BLOCK]);
                p.process(RATE, &mut left, &mut right);
                sides[0].extend(left);
                sides[1].extend(right);
            }
        }
        let (kind, index, value) = match change {
            Change::None => ("untouched", 0, 0.0),
            Change::Knob(knob, value) => ("knob", knob, value),
            Change::Setting(setting, value) => ("setting", setting, f64::from(value)),
        };
        let _ = write!(
            self.text,
            "take\t{preset}\t{kind}\t{index}\t{value}\t{key}\t{velocity}\t{hold}"
        );
        let place = (preset, key, velocity);
        if let Some(untouched) = self.untouched.get(&place) {
            let (a, b) = (untouched, &sides);
            let alike = likeness([&a[0], &a[1]], [&b[0], &b[1]], RATE);
            let _ = write!(self.text, "\t{alike:.4}");
            if alike >= SAME {
                self.text.push_str("\tsame\n");
                return;
            }
        } else {
            self.text.push_str("\t1");
        }
        let frames = sides[0].len();
        let _ = writeln!(self.text, "\t{}\t{frames}", self.frames);
        self.frames += frames;
        self.sound.push(&sides);
        if change == Change::None {
            self.untouched.insert(place, sides);
        }
    }
}

/// `name` on one line, without the text's separators.
fn clean(name: &str) -> String {
    name.replace(char::is_control, " ").trim().to_owned()
}

/// Where `after` differs from `before`: each run of bytes, as it is in `after`.
fn runs<'a>(before: &[u8], after: &'a [u8]) -> Vec<(usize, &'a [u8])> {
    let mut runs = Vec::new();
    let length = before.len().min(after.len());
    let mut at = 0;
    while at < length {
        if before[at] == after[at] {
            at += 1;
            continue;
        }
        // Whole floats, for a value whose first bytes stay.
        let from = at;
        while at < length && (at < from + 4 || before[at] != after[at]) {
            at += 1;
        }
        runs.push((from, &after[from..at]));
    }
    runs
}

/// Where the settings lie in a FabFilter plugin's state: `FabF`, a version, the length of the preset's name, the name,
/// a zero, how many settings there are, and each as a 32-bit float.
fn settings_at(state: &[u8]) -> Option<(usize, usize)> {
    let at = state.windows(4).position(|w| w == b"FabF")?;
    let number = |at: usize| -> Option<usize> {
        let bytes = state.get(at..at.checked_add(4)?)?;
        usize::try_from(u32::from_le_bytes(bytes.try_into().ok()?)).ok()
    };
    let name = number(at + 8)?;
    let count = number(at.checked_add(16)?.checked_add(name)?)?;
    let from = at + 20 + name;
    (count > 0 && count <= (state.len().checked_sub(from)?) / 4).then_some((from, count))
}

fn settings(state: &[u8]) -> Option<Vec<f32>> {
    let (from, count) = settings_at(state)?;
    let (floats, _) = state[from..from + 4 * count].as_chunks::<4>();
    Some(floats.iter().map(|b| f32::from_le_bytes(*b)).collect())
}

fn with_setting(state: &[u8], index: usize, value: f32) -> Vec<u8> {
    let mut state = state.to_vec();
    if let Some((from, count)) = settings_at(&state)
        && index < count
    {
        state[from + 4 * index..][..4].copy_from_slice(&value.to_le_bytes());
    }
    state
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fabfilter(name: &str, values: &[f32]) -> Vec<u8> {
        let mut state = vec![0; 40];
        state.extend(b"FabF");
        state.extend(2u32.to_le_bytes());
        state.extend((name.len() as u32).to_le_bytes());
        state.extend(name.bytes());
        state.extend(0u32.to_le_bytes());
        state.extend((values.len() as u32).to_le_bytes());
        state.extend(values.iter().flat_map(|v| v.to_le_bytes()));
        state.extend(b"FFed");
        state
    }

    #[test]
    fn a_base_names_the_settings_to_hear() {
        let named = |name: &str| Preset {
            name: name.into(),
            state: Vec::new(),
        };
        let base = named("Base matriz|632=0..140| 633=1..3");
        assert!(base.base() && !named("Sine Lead").base());
        assert_eq!(base.asked(), [(632, 0..=140), (633, 1..=3)]);
        assert!(named("Base onda|x|1=2").asked().is_empty());
    }

    #[test]
    fn a_fabfilter_state_gives_its_settings_and_takes_one() {
        let state = fabfilter("Sine", &[0.0, 1.0, 0.5]);
        assert_eq!(settings(&state), Some(vec![0.0, 1.0, 0.5]));
        let moved = with_setting(&state, 1, 0.25);
        assert_eq!(settings(&moved), Some(vec![0.0, 0.25, 0.5]));
        assert_eq!(moved.len(), state.len());
        assert_eq!(settings(b"FabF\x02\0\0\0\xff\xff\xff\xff"), None);
        assert_eq!(settings(b"another plugin's"), None);
    }

    #[test]
    fn runs_are_whole_floats() {
        let (a, b) = ([0u8; 12], [0, 0, 7, 0, 0, 0, 0, 0, 0, 0, 9, 9]);
        assert_eq!(runs(&a, &b), [(2, &b[2..6]), (10, &b[10..12])]);
    }

    /// A built-in instrument stands for the plugin: every knob is looked at, and one that is heard has its takes.
    #[test]
    fn an_instrument_is_mapped() {
        let citrus = (crate::plugins::builtin::all().iter())
            .find(|b| b.instrument() && b.desc.name.contains("Citrus"))
            .unwrap();
        let plugin = citrus.lib.clone().create(&citrus.desc.id).unwrap();
        assert!(plugin.lock().unwrap().activate(RATE));
        let mut mapper = Mapper::new(plugin, "Citrus", Vec::new()).unwrap();
        // The looks, the untouched takes and the first knobs are enough here.
        let looks = mapper.knobs.len();
        assert!(looks > 0);
        mapper.steps.truncate(looks + 8 + 40);
        while !mapper.work(Duration::from_millis(50)) {}
        assert_eq!(mapper.progress(), 1.0);
        let files = mapper.finish();
        let text = String::from_utf8(files[0].1.clone()).unwrap();
        assert_eq!(
            text.lines().filter(|l| l.starts_with("look\t")).count(),
            5 * looks
        );
        let kept = |l: &&str| l.starts_with("take\t") && !l.ends_with("same");
        assert!(text.lines().filter(kept).count() >= 8);
        assert!(files[1].1.starts_with(b"OggS"));
    }

    /// The map of a VST3 plugin on this computer, of the knobs whose names have one of the words of `MAP_KNOBS`:
    /// `MAP_VST3=<path> MAP_OUT=<folder> MAP_KNOBS=<word,word>`.
    #[test]
    #[ignore = "needs an installed plugin"]
    fn an_installed_plugin_is_mapped() {
        let path = std::path::PathBuf::from(std::env::var("MAP_VST3").unwrap());
        let lib = crate::plugins::scan::load_file(&path, os_host::Format::Vst3).unwrap();
        let id = lib.plugins()[0].id.clone();
        let plugin = lib.create(&id).unwrap();
        assert!(plugin.lock().unwrap().activate(RATE));
        let mut mapper = Mapper::new(plugin, "plugin", Vec::new()).unwrap();
        let words = std::env::var("MAP_KNOBS").unwrap_or_default();
        let named = |k: usize| words.split(',').any(|w| mapper.knobs[k].1.contains(w));
        let mut steps = std::mem::take(&mut mapper.steps);
        steps.retain(|step| match *step {
            Step::Look(k) => named(k),
            Step::Take { change, .. } => !matches!(change, Change::Knob(k, _) if !named(k)),
        });
        mapper.steps = steps;
        let start = Instant::now();
        while !mapper.work(Duration::from_secs(10)) {
            eprintln!("{:.3} {:?}", mapper.progress(), start.elapsed());
        }
        let out = std::path::PathBuf::from(std::env::var("MAP_OUT").unwrap());
        for (name, bytes) in mapper.finish() {
            std::fs::write(out.join(name), bytes).unwrap();
        }
    }
}
