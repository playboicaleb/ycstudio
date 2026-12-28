//! `Grabar todos los presets`: every factory preset of an instrument recorded into an instrument that plays anywhere,
//! under its own name. Where the presets are is told by the plugin ([`Source::of`]); what the plugin itself calls
//! phrases or drums is left out, and told, and nothing else is: in doubt a preset is recorded.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use honeydew_audio::automap_make::{Ask, Clean, Manner};
use honeydew_audio::eqmap::Feed;
use honeydew_audio::multisample::{Note, Slots, cut, instrument_in_one};
use serde::{Deserialize, Serialize};

use crate::RATE;
use crate::remote::Remote;
use crate::wire::{Load, Open};

/// The keys recorded: C1 to C7, six semitones apart, at one velocity: a preset is then about 1.5 MB.
const KEYS: std::ops::RangeInclusive<u8> = 24..=96;
const KEY_STEP: usize = 6;
const VELOCITY: u8 = 100;
/// How long each note is held, and in all, in frames.
const HOLD: usize = 3 * RATE as usize;
const LENGTH: usize = 4 * RATE as usize;
/// Presets in a row that are silent, or that all sound the same, before the plugin is given up.
const ENOUGH: usize = 4;
const AUDIBLE: f32 = 1e-3;

/// A preset, as the plugin names it. Its number in its category tells two of one name apart.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Named {
    pub category: String,
    pub number: usize,
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Status {
    Recorded,
    /// The plugin's own category says it is none to play notes with.
    LeftOut,
    Failed,
}

/// What became of a preset.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    #[serde(flatten)]
    pub preset: Named,
    pub status: Status,
    pub reason: String,
}

/// A recorded preset: its SFZ, which names [`SAMPLE`] in the folder [`FOLDER`], and that file.
pub struct Recorded {
    pub preset: Named,
    pub text: String,
    pub sample: Vec<u8>,
}

/// Stands for the sample's folder in [`Recorded::text`].
pub const FOLDER: &str = "\u{1}folder";
pub const SAMPLE: &str = "notas.ogg";

/// Where an instrument's presets are.
pub enum Source {
    /// Each with how it is loaded.
    List(Vec<(Named, Load)>),
    /// Purity: its presets are only reached by MIDI (bank 127, the category, the program), and its state then says the
    /// name of the one it is in. Which category has which number is found out by asking.
    Purity(HashMap<String, Vec<String>>),
}

/// SonicCat Purity's VST2 identifier.
const PURITY: &str = "4C584352";
const PURITY_BANKS: &str = "/Library/Application Support/SonicCat/Purity";
/// Where the preset's name is in its state.
const PURITY_NAME: usize = 26;
/// A `.pth` file: a header, then a record a preset, which starts with its name.
const PTH_HEADER: usize = 48;
const PTH_NAME: usize = 24;

impl Source {
    /// The presets of the instrument `open`; the error, for the user, when this program does not know how to get at
    /// them.
    pub fn of(open: &Open, name: &str, vendor: &str) -> Result<Self, String> {
        if open.id.eq_ignore_ascii_case(PURITY) {
            let banks = purity(Path::new(PURITY_BANKS));
            return match banks.is_empty() {
                true => Err(format!(
                    "No encontré los presets de Purity en {PURITY_BANKS}"
                )),
                false => Ok(Self::Purity(banks)),
            };
        }
        let list = vstpresets(&preset_folders(name, vendor));
        match list.is_empty() || !open.format.eq_ignore_ascii_case("vst3") {
            true => Err(format!(
                "Todavía no sé pasar solo los presets de «{name}». Puedes grabarlos uno por uno"
            )),
            false => Ok(Self::List(list)),
        }
    }

    /// How many of each category a trial of `most` takes, so that it has some of them all.
    fn each(&self, most: usize) -> usize {
        let kept = |category: &&str| left_out(category).is_none();
        let categories: HashSet<&str> = match self {
            Self::List(list) => list
                .iter()
                .map(|(p, _)| p.category.as_str())
                .filter(|c| kept(c))
                .collect(),
            Self::Purity(banks) => banks
                .keys()
                .map(String::as_str)
                .filter(|c| kept(c))
                .collect(),
        };
        most.div_ceil(categories.len().max(1))
    }

    /// The presets it knows of before it starts.
    pub fn count(&self) -> usize {
        match self {
            Self::List(list) => list.len(),
            Self::Purity(banks) => banks.values().map(Vec::len).sum(),
        }
    }
}

/// Why presets of `category` are left out, if they are.
pub fn left_out(category: &str) -> Option<&'static str> {
    let category = category.to_lowercase();
    let mut words = category.split(|c: char| !c.is_alphanumeric());
    words
        .find_map(|word| match word {
            "phrase" | "phrases" | "motive" | "motives" | "motif" | "motifs" => Some("frases"),
            "drum" | "drums" | "drumkit" | "drumkits" | "percussion" => Some("drums"),
            _ => None,
        })
        .or_else(|| category.contains("gm rhythm").then_some("drums"))
}

fn text(bytes: &[u8]) -> Option<String> {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    let name = String::from_utf8_lossy(&bytes[..end]).trim().to_owned();
    (!name.is_empty() && !name.contains(char::is_control)).then_some(name)
}

/// The names in a `.pth` file: its records are of one size, which nothing in it is known to say, so it is the size at
/// which each record starts with a name.
fn pth_names(bytes: &[u8]) -> Option<Vec<String>> {
    let body = bytes.get(PTH_HEADER..)?;
    let named = |record: &[u8]| {
        let field = &record[..PTH_NAME];
        let end = field.iter().position(|&b| b == 0).unwrap_or(PTH_NAME);
        let printable = end > 1 && field[..end].iter().all(|b| (32..127).contains(b));
        printable.then(|| text(field)).flatten()
    };
    (1..=128usize)
        .rev()
        .filter(|n| body.len() % n == 0 && body.len() / n > PTH_NAME)
        .find_map(|n| body.chunks_exact(body.len() / n).map(named).collect())
}

/// The names in each category of Purity's `folder`.
fn purity(folder: &Path) -> HashMap<String, Vec<String>> {
    let mut banks = HashMap::new();
    let mut folders = vec![folder.to_owned()];
    while let Some(folder) = folders.pop() {
        for path in std::fs::read_dir(folder)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
        {
            if path.is_dir() {
                folders.push(path);
            } else if path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("pth"))
                && let Some(names) = std::fs::read(&path).ok().and_then(|b| pth_names(&b))
            {
                let category = path.file_stem().unwrap_or_default().to_string_lossy();
                banks.insert(category.into_owned(), names);
            }
        }
    }
    banks
}

/// Where a VST3 plugin's presets go, as Steinberg has it.
fn preset_folders(name: &str, vendor: &str) -> Vec<PathBuf> {
    let home =
        std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from);
    let mut roots: Vec<PathBuf> = Vec::new();
    if cfg!(target_os = "macos") {
        roots.push("/Library/Audio/Presets".into());
        roots.extend(home.map(|h| h.join("Library/Audio/Presets")));
    } else if cfg!(windows) {
        roots.push("C:/ProgramData/VST3 Presets".into());
        roots.extend(home.map(|h| h.join("Documents/VST3 Presets")));
    } else {
        roots.push("/usr/share/vst3/presets".into());
        roots.extend(home.map(|h| h.join(".vst3/presets")));
    }
    roots
        .iter()
        .map(|root| root.join(vendor).join(name))
        .collect()
}

/// The `.vstpreset` files under `folders`, each in the category its folder names.
fn vstpresets(folders: &[PathBuf]) -> Vec<(Named, Load)> {
    let mut found = Vec::new();
    for root in folders {
        let mut open = vec![root.clone()];
        while let Some(folder) = open.pop() {
            let list = std::fs::read_dir(&folder).into_iter().flatten().flatten();
            for path in list.map(|e| e.path()) {
                if path.is_dir() {
                    open.push(path);
                } else if path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("vstpreset"))
                {
                    let category = folder.strip_prefix(root).unwrap_or(Path::new(""));
                    found.push((category.to_string_lossy().into_owned(), path));
                }
            }
        }
    }
    found.sort();
    let mut numbers: HashMap<String, usize> = HashMap::new();
    (found.into_iter())
        .map(|(category, path)| {
            let number = numbers.entry(category.clone()).or_default();
            *number += 1;
            let name = path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            (
                Named {
                    number: *number - 1,
                    category,
                    name,
                },
                Load::File(path),
            )
        })
        .collect()
}

/// Goes on with a plugin's presets: `done` says what became of each before, `trial` how many to record at most, a few
/// of each category; `wanted` ones are never left out. `ended` is told of each preset, with its recording when there is one; `false` from it stops.
pub fn record(
    remote: &mut Remote,
    source: &Source,
    done: &[Entry],
    wanted: &dyn Fn(&Named) -> bool,
    trial: Option<usize>,
    ended: &mut dyn FnMut(Entry, Option<Recorded>) -> bool,
) -> Result<(), String> {
    // One that failed is tried again, and one left out that is wanted now recorded.
    let known = done.iter().filter(|e| match e.status {
        Status::Recorded => true,
        Status::LeftOut => !wanted(&e.preset),
        Status::Failed => false,
    });
    let mut run = Run {
        remote,
        known: known.map(|e| e.preset.clone()).collect(),
        wanted,
        trial,
        most: trial.map_or(usize::MAX, |most| source.each(most)),
        recorded: 0,
        each: HashMap::new(),
        silent: 0,
        first: None,
        changes: false,
        same: 0,
        ended,
    };
    match source {
        Source::List(list) => {
            for (preset, load) in list {
                if run.passes(preset) {
                    if run.over() {
                        return Ok(());
                    }
                    continue;
                }
                let loaded = run.remote.load(load).is_ok();
                if !run.one(preset, loaded)? {
                    return Ok(());
                }
            }
        }
        Source::Purity(banks) => run.purity(banks)?,
    }
    Ok(())
}

struct Run<'a> {
    remote: &'a mut Remote,
    known: HashSet<Named>,
    wanted: &'a dyn Fn(&Named) -> bool,
    trial: Option<usize>,
    recorded: usize,
    /// The most to record of a category, and what was of each.
    most: usize,
    each: HashMap<String, usize>,
    /// Silent ones in a row, until one sounds.
    silent: usize,
    /// What the first that sounded played, whether another played something else, and how many did not.
    first: Option<Vec<f32>>,
    changes: bool,
    same: usize,
    ended: &'a mut dyn FnMut(Entry, Option<Recorded>) -> bool,
}

impl Run<'_> {
    /// Whether the trial has all it wanted.
    fn over(&self) -> bool {
        self.trial.is_some_and(|most| self.recorded >= most)
    }

    /// Whether `preset` is not to be recorded now; one that is left out is told of.
    fn passes(&mut self, preset: &Named) -> bool {
        if self.known.contains(preset) || self.over() {
            return true;
        }
        if let Some(reason) = left_out(&preset.category)
            && !(self.wanted)(preset)
        {
            self.known.insert(preset.clone());
            let entry = Entry {
                preset: preset.clone(),
                status: Status::LeftOut,
                reason: reason.into(),
            };
            (self.ended)(entry, None);
            return true;
        }
        let each = self.each.get(&preset.category).copied().unwrap_or(0);
        each >= self.most
    }

    /// Records the preset the plugin is in; whether to go on.
    fn one(&mut self, preset: &Named, loaded: bool) -> Result<bool, String> {
        self.known.insert(preset.clone());
        let take = if loaded {
            self.play()
        } else {
            Err("no se pudo cargar")
        };
        let entry = |status, reason: &str| Entry {
            preset: preset.clone(),
            status,
            reason: reason.into(),
        };
        let take = match take {
            Ok(take) => take,
            Err(why) => {
                if self.remote.stopped() {
                    return Ok(false);
                }
                // A plugin that never sounds is not one with some silent presets.
                self.silent += 1;
                if self.recorded == 0 && self.silent >= ENOUGH {
                    return Err("El plugin no suena. Ábrelo y toca una nota: puede faltarle la autorización o sus sonidos".into());
                }
                return Ok((self.ended)(entry(Status::Failed, why), None));
            }
        };
        match &self.first {
            _ if self.changes => {}
            None => self.first = Some(take[0].clone()),
            Some(first) if *first == take[0] => {
                self.same += 1;
                if self.same >= ENOUGH {
                    return Err(
                        "El plugin no cambia de preset desde aquí, así que todos saldrían iguales"
                            .into(),
                    );
                }
            }
            Some(_) => self.changes = true,
        }
        let slots = Slots {
            length: LENGTH as f64,
            hold: HOLD as f64,
            rate: RATE,
        };
        let zones = cut([&take[0], &take[1]], &notes(), slots);
        if zones.is_empty() {
            return Ok((self.ended)(entry(Status::Failed, "no suena"), None));
        }
        let (text, sample) = instrument_in_one(&format!("{FOLDER}/{SAMPLE}"), &zones, RATE);
        self.recorded += 1;
        *self.each.entry(preset.category.clone()).or_default() += 1;
        let recorded = Recorded {
            preset: preset.clone(),
            text,
            sample,
        };
        let more = (self.ended)(entry(Status::Recorded, ""), Some(recorded));
        Ok(more && !self.over())
    }

    /// Every note in turn, of the preset the plugin is in.
    fn play(&mut self) -> Result<[Vec<f32>; 2], &'static str> {
        let mut out = [Vec::new(), Vec::new()];
        for note in notes() {
            let ask = Ask {
                state: 0,
                feed: Feed::Voice,
                clean: Clean::Knobs,
                manner: Manner::default(),
                moved: Vec::new(),
                key: note.key,
                velocity: note.velocity,
                hold: HOLD,
                length: LENGTH,
            };
            let take = self.remote.heard(&ask).map_err(|_| "el plugin se cerró")?;
            out.iter_mut()
                .zip(take)
                .for_each(|(out, side)| out.extend(side));
        }
        let loudest = out.iter().flatten().fold(0.0f32, |m, x| m.max(x.abs()));
        if loudest < AUDIBLE {
            return Err("no suena");
        }
        Ok(out)
    }

    /// The name of the preset Purity is in after `program` of `bank`.
    fn purity_at(&mut self, bank: u8, program: u8) -> Option<String> {
        let state = self.remote.load(&Load::Midi([127, bank, program])).ok()?;
        text(state.get(PURITY_NAME..)?.get(..PTH_NAME)?)
    }

    fn purity(&mut self, banks: &HashMap<String, Vec<String>>) -> Result<(), String> {
        let named = |category: &str| -> Vec<Named> {
            let names = banks[category].iter().enumerate();
            names
                .map(|(number, name)| Named {
                    category: category.to_owned(),
                    number,
                    name: name.clone(),
                })
                .collect()
        };
        let mut left: Vec<&str> = banks.keys().map(String::as_str).collect();
        left.sort_unstable();
        // What is left out needs no loading; a category with nothing to record is not looked for.
        left.retain(|category| {
            let presets = named(category);
            presets.iter().filter(|p| !self.passes(p)).count() > 0
        });
        let mut before: Option<String> = None;
        let mut changed = false;
        // Its own categories are high up.
        for (tried, bank) in (48..128).chain(0..48).enumerate() {
            if left.is_empty() || self.over() || self.remote.stopped() {
                return Ok(());
            }
            if tried == 40 && !changed {
                return Err("Purity no cambia de preset desde aquí. Ábrelo y comprueba que suene y esté autorizado".into());
            }
            let first = self.purity_at(bank, 0);
            changed |= before.is_some() && first != before;
            // A category that is not there leaves it in the preset it was in.
            if first.is_none() || first == before {
                continue;
            }
            let second = self.purity_at(bank, 1);
            before = second.clone().or_else(|| first.clone());
            let [first, second] = [first, second].map(Option::unwrap_or_default);
            let Some((category, shift)) = identify(banks, &left, &first, &second) else {
                continue;
            };
            left.retain(|c| *c != category);
            let presets = named(&category);
            for preset in &presets {
                if self.passes(preset) {
                    continue;
                }
                let program = u8::try_from(preset.number + shift)
                    .ok()
                    .filter(|p| *p < 128);
                let name = program.and_then(|program| self.purity_at(bank, program));
                let right = name.as_ref() == Some(&preset.name);
                before = name.or(before);
                if !self.one(preset, right)? {
                    return Ok(());
                }
            }
        }
        // None is lost without a word.
        for preset in left.iter().flat_map(|category| named(category)) {
            if self.over() || self.passes(&preset) {
                continue;
            }
            let entry = Entry {
                preset,
                status: Status::Failed,
                reason: "no se encontró su categoría".into(),
            };
            if !(self.ended)(entry, None) {
                break;
            }
        }
        Ok(())
    }
}

/// Which of the categories `left` starts with the presets `first` and `second` (programs 0 and 1), and the program of
/// its first preset: a list may count from 0 or from 1.
fn identify(
    banks: &HashMap<String, Vec<String>>,
    left: &[&str],
    first: &str,
    second: &str,
) -> Option<(String, usize)> {
    let is = |category: &str, shift: usize| {
        let names = &banks[category];
        match (shift, names.get(1)) {
            (0, Some(next)) => names[0] == first && next == second,
            // The only one it has: program 1 changes nothing.
            (0, None) => names[0] == first,
            _ => names[0] == second && first != second,
        }
    };
    (0..2).find_map(|shift| {
        let category = left.iter().find(|c| is(c, shift))?;
        Some(((*category).to_owned(), shift))
    })
}

fn notes() -> Vec<Note> {
    let note = |key| Note {
        key,
        velocity: VELOCITY,
    };
    KEYS.step_by(KEY_STEP).map(note).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_the_plugin_calls_phrases_or_drums_is_left_out() {
        for out in [
            "Drum Loop",
            "Drums",
            "GM Rhythm",
            "Motive",
            "Phrase",
            "05 Percussion",
        ] {
            assert!(left_out(out).is_some(), "{out}");
        }
        for kept in [
            "Piano",
            "Bell & Perc",
            "Arpeggiator",
            "Lead Synth",
            "Loops",
            "",
            "Rhythm Guitar",
        ] {
            assert_eq!(left_out(kept), None, "{kept}");
        }
    }

    #[test]
    fn a_banks_names_are_read_whatever_its_records_size() {
        for (count, size) in [(1, 300), (90, 112), (64, 1000), (3, 48)] {
            let mut bytes = vec![7; PTH_HEADER];
            let names: Vec<String> = (0..count).map(|i| format!("Mellow EP {i}")).collect();
            for name in &names {
                let mut record = vec![1u8; size];
                record[..PTH_NAME].fill(0);
                record[..name.len()].copy_from_slice(name.as_bytes());
                bytes.extend(record);
            }
            assert_eq!(pth_names(&bytes), Some(names), "{count} of {size}");
        }
        assert_eq!(pth_names(&[0; 40]), None);
        assert_eq!(pth_names(&[0; 4000]), None);
    }

    #[test]
    fn a_purity_category_is_told_by_its_first_two_presets() {
        let names = |list: &[&str]| list.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>();
        let banks = HashMap::from([
            ("Piano".to_owned(), names(&["Soft", "Grand", "Bright"])),
            ("Pad".to_owned(), names(&["Soft", "Warm"])),
            ("Bell".to_owned(), names(&["Tubular"])),
        ]);
        let left = ["Bell", "Pad", "Piano"];
        let of = |first, second| identify(&banks, &left, first, second);
        assert_eq!(of("Soft", "Warm"), Some(("Pad".into(), 0)));
        assert_eq!(of("Soft", "Grand"), Some(("Piano".into(), 0)));
        // Counted from one, after a preset of another category.
        assert_eq!(of("Other", "Soft").map(|c| c.1), Some(1));
        assert_eq!(of("Tubular", "Tubular"), Some(("Bell".into(), 0)));
        assert_eq!(of("Other", "Else"), None);
    }
}
