//! `Grabar todos los presets`: every factory preset of an instrument recorded into an instrument that plays anywhere,
//! under its own name. Where the presets are is told by the plugin ([`Source::of`]); what the plugin itself calls
//! phrases or drums is left out, and told, and nothing else is: in doubt a preset is recorded.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use honeydew_audio::automap_make::{self, Ask, Clean};
use honeydew_audio::eqmap::Feed;
use honeydew_audio::multisample::{Note, Slots, cut, instrument_in_one};
use serde::{Deserialize, Serialize};

use crate::RATE;
use crate::files;
use crate::remote::Remote;
use crate::wire::{Load, Open, Own};

/// How the presets of a category are recorded: the keys, how many semitones apart, and how long each is held and in
/// all, in frames.
struct Manner {
    keys: std::ops::RangeInclusive<u8>,
    step: usize,
    hold: usize,
    length: usize,
}

/// The keys of an instrument: C1 to C7, six semitones apart, at one velocity: a preset is then about 1.5 MB.
const PLAYED: Manner = Manner {
    keys: 24..=96,
    step: 6,
    hold: 3 * RATE as usize,
    length: 4 * RATE as usize,
};
/// A kit has another sound on each key.
const KIT: Manner = Manner {
    keys: 36..=84,
    step: 1,
    hold: RATE as usize,
    length: 2 * RATE as usize,
};
/// A phrase goes on while its key is held.
const PHRASE: Manner = Manner {
    keys: 36..=84,
    step: 12,
    hold: 7 * RATE as usize,
    length: 8 * RATE as usize,
};
const VELOCITY: u8 = 100;
/// Presets in a row that are silent, or that all sound the same, before the plugin is given up.
const ENOUGH: usize = 4;
const AUDIBLE: f32 = 1e-3;
/// The programs of a MIDI bank.
const BANK: usize = 128;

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
    /// name of the one it is in.
    Purity(Vec<Bank>),
}

/// A category of Purity's, as its `.pth` file tells of it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bank {
    /// "050 Piano" is number 50, by which MIDI reaches it. Where the name has none, or it is not that one, it is found
    /// out by asking.
    number: Option<u8>,
    name: String,
    /// Its presets, or the first of them alone: one made of several sounds is longer in the file than the others, which
    /// then does not say where each starts. The plugin is asked for the rest.
    names: Vec<String>,
}

/// A category to choose.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Category {
    /// As [`Named::category`].
    pub id: String,
    pub name: String,
    /// The names of those it is in, the outermost first.
    pub within: Vec<String>,
    /// How many presets it has, where that is known before it is opened.
    pub count: Option<usize>,
    /// It holds what is not played as an instrument: drums or phrases.
    pub out: Option<&'static str>,
}

/// What to record.
#[derive(Default)]
pub struct Plan<'a> {
    /// The categories to record, by [`Category::id`]; all of them without any, but those that are left out.
    pub categories: HashSet<String>,
    /// How many to record at most, a few of each category.
    pub trial: Option<usize>,
    /// Presets that are never left out.
    pub wanted: Option<&'a dyn Fn(&Named) -> bool>,
    /// Presets that are there already.
    pub had: Option<&'a dyn Fn(&Named) -> bool>,
    /// Told how many there are, as that comes to be known.
    pub count: Option<&'a dyn Fn(usize)>,
}

impl Plan<'_> {
    fn takes(&self, category: &str) -> bool {
        self.categories.is_empty() || self.categories.contains(category)
    }

    fn wants(&self, preset: &Named) -> bool {
        self.categories.contains(&preset.category) || self.wanted.is_some_and(|w| w(preset))
    }

    fn counted(&self, count: usize) {
        if let Some(tell) = self.count {
            tell(count);
        }
    }
}

/// SonicCat Purity's VST2 identifier.
const PURITY: &str = "4C584352";
const PURITY_BANKS: &str = "/Library/Application Support/SonicCat/Purity";
/// Where the preset's name is in its state.
const PURITY_NAME: usize = 26;
/// How long its state is, and where that has the category's number; the preset's is two bytes on.
const PURITY_STATE: usize = 115_257;
const PURITY_CATEGORY: usize = 114_638;
/// A `.pth` file: a header, then a record a preset, which starts with its name.
const PTH_HEADER: usize = 48;
const PTH_NAME: usize = 24;

impl Source {
    /// The presets of the instrument `open` where they are known to be, without opening it.
    pub fn known(open: &Open, name: &str, vendor: &str) -> Option<Result<Self, String>> {
        if open.id.eq_ignore_ascii_case(PURITY) {
            let banks = purity(Path::new(PURITY_BANKS));
            return Some(match banks.is_empty() {
                true => Err(format!(
                    "No encontré los presets de Purity en {PURITY_BANKS}"
                )),
                false => Ok(Self::Purity(banks)),
            });
        }
        if !open.format.eq_ignore_ascii_case("vst3") {
            return None;
        }
        let list = files::vstpresets(&files::steinberg(name, vendor));
        (!list.is_empty()).then_some(Ok(Self::List(list)))
    }

    /// The presets the open plugin `remote` tells of itself, or files of its maker's that it takes.
    pub fn asked(remote: &mut Remote, name: &str, vendor: &str) -> Option<Self> {
        Self::asked_in(remote, &files::roots(), name, vendor)
    }

    fn asked_in(remote: &mut Remote, roots: &[PathBuf], name: &str, vendor: &str) -> Option<Self> {
        let own = told(remote.presets());
        if own.len() > 1 {
            return Some(Self::List(own));
        }
        (files::likely(roots, name, vendor).into_iter().take(3))
            .find(|list| takes(remote, list))
            .map(Self::List)
    }

    /// The presets of an instrument that may be here in several formats, and the format they are had by: `opens` is
    /// each, the wanted one first. The error is for the user.
    pub fn find(
        program: &Path,
        opens: Vec<Open>,
        name: &str,
        vendor: &str,
        stop: &Arc<AtomicBool>,
    ) -> Result<(Open, Self), String> {
        for open in &opens {
            if let Some(known) = Self::known(open, name, vendor) {
                return Ok((open.clone(), known?));
            }
        }
        let mut why = None;
        for open in opens {
            match Remote::open(program.to_owned(), open.clone(), stop.clone()) {
                Ok((mut remote, _)) => {
                    if let Some(source) = Self::asked(&mut remote, name, vendor) {
                        return Ok((open, source));
                    }
                }
                Err(failed) => why = why.or(Some(failed)),
            }
        }
        Err(why.unwrap_or_else(|| {
            format!(
                "«{name}» no le dice a otros programas qué presets tiene, así que no puedo mostrarte sus categorías. Úsalo en una canción en tu Mac: el preset que pongas se guarda solo"
            )
        }))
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
                .iter()
                .map(|b| b.name.as_str())
                .filter(|c| kept(c))
                .collect(),
        };
        most.div_ceil(categories.len().max(1))
    }

    /// Its categories, in the plugin's own order.
    pub fn categories(&self) -> Vec<Category> {
        match self {
            Self::List(list) => {
                let mut found: Vec<Category> = Vec::new();
                let mut at: HashMap<&str, usize> = HashMap::new();
                for (preset, _) in list {
                    let id = preset.category.as_str();
                    let i = *at.entry(id).or_insert_with(|| {
                        let mut within: Vec<_> = (id.split(['/', '\\']))
                            .filter(|p| !p.is_empty())
                            .map(str::to_owned)
                            .collect();
                        found.push(Category {
                            id: id.to_owned(),
                            name: within.pop().unwrap_or_else(|| "Sin categoría".into()),
                            within,
                            count: Some(0),
                            out: left_out(id),
                        });
                        found.len() - 1
                    });
                    found[i].count = found[i].count.map(|n| n + 1);
                }
                found
            }
            Self::Purity(banks) => {
                // It lists its kinds of synth, and the user's four, one after another.
                let within = |number: Option<u8>| match number {
                    Some(60..=69) => vec!["Synth".to_owned()],
                    Some(120..) => vec!["User".to_owned()],
                    _ => Vec::new(),
                };
                (banks.iter())
                    .map(|bank| Category {
                        id: bank.name.clone(),
                        name: bank.name.clone(),
                        within: within(bank.number),
                        count: (bank.names.len() > 1).then_some(bank.names.len()),
                        out: left_out(&bank.name),
                    })
                    .collect()
            }
        }
    }

    /// The presets it knows of before it starts.
    pub fn count(&self) -> usize {
        match self {
            Self::List(list) => list.len(),
            Self::Purity(banks) => banks.iter().map(|b| b.names.len()).sum(),
        }
    }
}

/// Whether the state of the plugin `id` says which preset it is in ([`preset_in`]).
pub fn says_preset(id: &str) -> bool {
    id.eq_ignore_ascii_case(PURITY)
}

/// The preset the plugin `id` is in, by its `state`: its name, and its category where that is known too. `None` for a
/// plugin whose state is not known to say.
pub fn preset_in(id: &str, state: &[u8]) -> Option<(String, Option<String>)> {
    says_preset(id)
        .then(|| purity_in(state, &purity(Path::new(PURITY_BANKS))))
        .flatten()
}

fn purity_in(state: &[u8], banks: &[Bank]) -> Option<(String, Option<String>)> {
    let name = text(state.get(PURITY_NAME..)?.get(..PTH_NAME)?)?;
    let number = (state.len() == PURITY_STATE).then(|| state[PURITY_CATEGORY]);
    let bank = banks
        .iter()
        .find(|b| b.number.is_some() && b.number == number);
    Some((name, bank.map(|b| b.name.clone())))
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
fn purity(folder: &Path) -> Vec<Bank> {
    let mut banks = Vec::new();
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
                let file = path.file_stem().unwrap_or_default().to_string_lossy();
                banks.push(Bank::new(&file, names));
            }
        }
    }
    banks.sort_by(|a, b| (a.number, &a.name).cmp(&(b.number, &b.name)));
    banks
}

impl Bank {
    fn new(file: &str, names: Vec<String>) -> Self {
        let (number, name) = (file.split_once(' '))
            .and_then(|(number, name)| Some((number.parse().ok()?, name.trim())))
            .map_or((None, file), |(number, name): (u8, _)| (Some(number), name));
        Self {
            number: number.filter(|n| *n < 128),
            name: name.to_owned(),
            names,
        }
    }

    /// Whether it starts with the presets `first` and `second` (programs 0 and 1), and the program of its first: a list
    /// may count from 0 or from 1.
    fn starts(&self, first: &str, second: &str) -> Option<usize> {
        let is = |shift: usize| match (shift, self.names.get(1)) {
            (0, Some(next)) => self.names[0] == first && next == second,
            // The only one known.
            (0, None) => self.names[0] == first,
            _ => self.names[0] == second && first != second,
        };
        (0..2).find(|shift| is(*shift))
    }
}

/// A category from the names of those it is in, the outermost first.
pub(crate) fn plain_folder(parts: impl Iterator<Item = impl AsRef<str>>) -> String {
    let parts: Vec<String> = (parts)
        .map(|p| p.as_ref().trim().replace(['/', '\\'], "-"))
        .filter(|p| !p.is_empty())
        .collect();
    parts.join("/")
}

/// What the plugin tells of itself, as presets.
fn told(mut own: Vec<Own>) -> Vec<(Named, Load)> {
    // A long list without any category is still to be had in parts: those of MIDI's banks.
    if own.len() > BANK && own.iter().all(|o| o.category.is_empty()) {
        for (i, own) in own.iter_mut().enumerate() {
            own.category = vec![format!("Banco {}", i / BANK + 1)];
        }
    }
    let mut numbers: HashMap<String, usize> = HashMap::new();
    (own.into_iter())
        .map(|own| {
            let category = plain_folder(own.category.iter());
            let number = numbers.entry(category.clone()).or_default();
            *number += 1;
            let preset = Named {
                number: *number - 1,
                category,
                name: own.name,
            };
            (preset, own.load)
        })
        .collect()
}

/// Whether the plugin takes the files of `list` as its presets: a few of them are tried, and each leaves it in another
/// state.
fn takes(remote: &mut Remote, list: &[(Named, Load)]) -> bool {
    let tried = [0, list.len() / 2, list.len() - 1];
    let mut states: Vec<Vec<u8>> = Vec::new();
    for (i, at) in tried.iter().enumerate() {
        if tried[..i].contains(at) {
            continue;
        }
        match remote.load(&list[*at].1) {
            Ok(state) if !states.contains(&state) => states.push(state),
            _ => {}
        }
        if states.len() > 1 {
            return true;
        }
        // The first two of three told nothing.
        if i == 1 && states.is_empty() {
            return false;
        }
    }
    false
}

/// Goes on with a plugin's presets: `done` says what became of each before. `ended` is told of each preset, with its
/// recording when there is one; `false` from it stops.
pub fn record(
    remote: &mut Remote,
    source: &Source,
    done: &[Entry],
    plan: &Plan<'_>,
    ended: &mut dyn FnMut(Entry, Option<Recorded>) -> bool,
) -> Result<(), String> {
    // One that failed is tried again, and one left out that is wanted now recorded.
    let known = done.iter().filter(|e| match e.status {
        Status::Recorded => true,
        Status::LeftOut => !plan.wants(&e.preset),
        Status::Failed => false,
    });
    let mut run = Run {
        remote,
        known: known.map(|e| e.preset.clone()).collect(),
        plan,
        most: plan.trial.map_or(usize::MAX, |most| source.each(most)),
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
            let list: Vec<_> = (list.iter())
                .filter(|(p, _)| plan.takes(&p.category))
                .collect();
            plan.counted(list.len());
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

/// The sound the plugin is in as it was opened, whatever it is called: its SFZ and [`SAMPLE`], as [`Recorded`] has them.
pub fn sound(remote: &mut Remote) -> Result<(String, Vec<u8>), String> {
    let take = play(remote, &PLAYED)?;
    zoned(&take, &PLAYED).ok_or_else(|| "no suena".into())
}

/// Every note in turn, of the preset the plugin is in.
fn play(remote: &mut Remote, manner: &Manner) -> Result<[Vec<f32>; 2], &'static str> {
    let mut out = [Vec::new(), Vec::new()];
    for note in manner.notes() {
        let ask = Ask {
            state: 0,
            feed: Feed::Voice,
            clean: Clean::Knobs,
            manner: automap_make::Manner::default(),
            moved: Vec::new(),
            key: note.key,
            velocity: note.velocity,
            hold: manner.hold,
            length: manner.length,
        };
        let take = remote.heard(&ask).map_err(|_| "el plugin se cerró")?;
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

/// What [`play`] gave as an instrument; `None` when no note of it sounds.
fn zoned(take: &[Vec<f32>; 2], manner: &Manner) -> Option<(String, Vec<u8>)> {
    let slots = Slots {
        length: manner.length as f64,
        hold: manner.hold as f64,
        rate: RATE,
    };
    let zones = cut([&take[0], &take[1]], &manner.notes(), slots);
    (!zones.is_empty()).then(|| instrument_in_one(&format!("{FOLDER}/{SAMPLE}"), &zones, RATE))
}

struct Run<'a> {
    remote: &'a mut Remote,
    known: HashSet<Named>,
    plan: &'a Plan<'a>,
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
        self.plan.trial.is_some_and(|most| self.recorded >= most)
    }

    /// Whether `preset` is not to be recorded now; one that is left out is told of.
    fn passes(&mut self, preset: &Named) -> bool {
        let had = |p| self.plan.had.is_some_and(|had| had(p));
        if self.known.contains(preset) || self.over() || had(preset) {
            return true;
        }
        if let Some(reason) = left_out(&preset.category)
            && !self.plan.wants(preset)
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
        let manner = manner(&preset.category);
        let take = if loaded {
            play(self.remote, &manner)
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
        let Some((text, sample)) = zoned(&take, &manner) else {
            return Ok((self.ended)(entry(Status::Failed, "no suena"), None));
        };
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

    /// The name of the preset Purity is in after `program` of `bank`.
    fn purity_at(&mut self, bank: u8, program: u8) -> Option<String> {
        let state = self.remote.load(&Load::Midi([127, bank, program])).ok()?;
        text(state.get(PURITY_NAME..)?.get(..PTH_NAME)?)
    }

    fn purity(&mut self, banks: &[Bank]) -> Result<(), String> {
        let mut left: Vec<&Bank> = (banks.iter())
            .filter(|b| self.plan.takes(&b.name))
            .collect();
        // Where the others are, should a number not be a category's own: its own ones are high up.
        let mut others: Vec<u8> = (48..128).chain(0..48).collect();
        let mut count = 0;
        while !left.is_empty() && !self.over() && !self.remote.stopped() {
            // By its number; what is not there is looked for among the others.
            let numbered = left
                .iter()
                .find_map(|b| b.number.filter(|n| others.contains(n)));
            let Some(number) = numbered.or_else(|| others.first().copied()) else {
                break;
            };
            others.retain(|n| *n != number);
            let first = self.purity_at(number, 0).unwrap_or_default();
            let second = self.purity_at(number, 1).unwrap_or_default();
            let own = |b: &&Bank| b.number == Some(number);
            let found = (left.iter().filter(|b| own(b)))
                .chain(left.iter().filter(|b| !own(b)))
                .find_map(|b| Some((*b, b.starts(&first, &second)?)));
            let Some((bank, shift)) = found else {
                continue;
            };
            left.retain(|b| *b != bank);
            let mut presets: Vec<Named> = (bank.names.iter().enumerate())
                .map(|(number, name)| bank.preset(number, name.clone()))
                .collect();
            if presets.iter().all(|p| self.passes(p)) && presets.len() > 1 {
                count += presets.len();
                self.plan.counted(count);
                continue;
            }
            if presets.len() == 1 {
                let names = asked(|program| self.purity_at(number, program), shift);
                presets = (names.into_iter())
                    .map(|(i, name)| bank.preset(i, name))
                    .collect();
            }
            count += presets.len();
            self.plan.counted(count);
            for preset in &presets {
                if self.passes(preset) {
                    continue;
                }
                let program = u8::try_from(preset.number + shift)
                    .ok()
                    .filter(|p| *p < 128);
                let name = program.and_then(|program| self.purity_at(number, program));
                if !self.one(preset, name.as_ref() == Some(&preset.name))? {
                    return Ok(());
                }
            }
        }
        if self.over() || self.remote.stopped() {
            return Ok(());
        }
        // None is lost without a word.
        for bank in left {
            for (number, name) in bank.names.iter().enumerate() {
                let preset = bank.preset(number, name.clone());
                if self.passes(&preset) {
                    continue;
                }
                let entry = Entry {
                    preset,
                    status: Status::Failed,
                    reason: "no se encontró su categoría".into(),
                };
                if !(self.ended)(entry, None) {
                    return Ok(());
                }
            }
        }
        Ok(())
    }
}

/// The names of the presets of a category that is asked for them one by one, each with its place: a program that is not
/// there leaves the plugin in the preset it was in.
fn asked(mut at: impl FnMut(u8) -> Option<String>, shift: usize) -> Vec<(usize, String)> {
    let mut names: Vec<(usize, String)> = Vec::new();
    let mut again = 0;
    for program in shift..128 {
        let Some(name) = at(program as u8) else {
            break;
        };
        // Two in a row of one name could be two.
        if names.last().is_some_and(|(_, last)| *last == name) {
            again += 1;
            if again > 1 {
                break;
            }
            continue;
        }
        again = 0;
        names.push((program - shift, name));
    }
    names
}

impl Bank {
    fn preset(&self, number: usize, name: String) -> Named {
        Named {
            category: self.name.clone(),
            number,
            name,
        }
    }
}

/// How the presets of `category` are played.
fn manner(category: &str) -> Manner {
    match left_out(category) {
        Some("drums") => KIT,
        Some(_) => PHRASE,
        None => PLAYED,
    }
}

impl Manner {
    fn notes(&self) -> Vec<Note> {
        let note = |key| Note {
            key,
            velocity: VELOCITY,
        };
        self.keys.clone().step_by(self.step).map(note).collect()
    }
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
        let bank = |file: &str, names: &[&str]| {
            Bank::new(file, names.iter().map(|n| (*n).to_owned()).collect())
        };
        let piano = bank("050 Piano", &["Soft", "Grand", "Bright"]);
        assert_eq!((piano.number, piano.name.as_str()), (Some(50), "Piano"));
        assert_eq!(piano.starts("Soft", "Grand"), Some(0));
        assert_eq!(piano.starts("Soft", "Warm"), None);
        // Counted from one, after a preset of another category.
        assert_eq!(piano.starts("Other", "Soft"), Some(1));
        // The file told only of its first.
        let organ = bank("Organ", &["Accordion 1"]);
        assert_eq!((organ.number, organ.name.as_str()), (None, "Organ"));
        assert_eq!(organ.starts("Accordion 1", "Any"), Some(0));
        assert_eq!(organ.starts("Other", "Else"), None);
        let list = ["Accordion 1", "Church", "Church", "Rock"];
        let at = |p: u8| Some(list[usize::from(p).min(3)].to_owned());
        let names = asked(at, 0);
        assert_eq!(names.iter().map(|n| n.0).collect::<Vec<_>>(), [0, 1, 3]);
        assert_eq!(asked(at, 1)[0], (0, "Church".into()));

        let lead = bank("060 Lead Synth", &["60's Lead"]);
        let drum = bank("040 Drum", &["Kicks", "Snares"]);
        let of = Source::Purity(vec![drum, piano, lead]).categories();
        assert_eq!(of[2].within, ["Synth"]);
        assert_eq!(
            [of[0].count, of[1].count, of[2].count],
            [Some(2), Some(3), None]
        );
        assert_eq!([of[0].out, of[1].out], [Some("drums"), None]);
    }

    #[test]
    fn puritys_state_says_the_preset_it_is_in() {
        let banks = [Bank::new("052 Bell & Perc", vec!["4U FM Vibe".into()])];
        let mut state = vec![0; PURITY_STATE];
        state[PURITY_NAME..][..14].copy_from_slice(b"Vibra HandBell");
        state[PURITY_CATEGORY] = 52;
        let said = |category: Option<&str>| {
            Some(("Vibra HandBell".to_owned(), category.map(str::to_owned)))
        };
        assert_eq!(purity_in(&state, &banks), said(Some("Bell & Perc")));
        state[PURITY_CATEGORY] = 50;
        assert_eq!(purity_in(&state, &banks), said(None));
        // Another version's: only its name is where it was.
        state[PURITY_CATEGORY] = 52;
        assert_eq!(purity_in(&state[..PURITY_STATE - 1], &banks), said(None));
        assert_eq!(purity_in(&[0; 200], &banks), None);
        assert_eq!(preset_in("other", &state), None);
    }

    #[test]
    fn a_category_in_a_folder_of_another_is_within_it() {
        let preset = |category: &str, number| {
            let (category, name) = (category.into(), format!("P{number}"));
            let named = Named {
                category,
                number,
                name,
            };
            (named, Load::Midi([0, 0, 0]))
        };
        let list = [("Bass/Sub", 0), ("Bass/Sub", 1), ("Bass", 0), ("", 0)];
        let of = Source::List(list.map(|(c, n)| preset(c, n)).into()).categories();
        let sub = &of[0];
        assert_eq!((sub.name.as_str(), sub.count), ("Sub", Some(2)));
        assert_eq!(sub.within, ["Bass"]);
        assert_eq!((of[1].id.as_str(), of[1].within.len()), ("Bass", 0));
        assert_eq!(of[2].name, "Sin categoría");
        let plan = Plan {
            categories: ["Bass/Sub".to_owned()].into(),
            ..Plan::default()
        };
        assert!(plan.takes("Bass/Sub") && !plan.takes("Bass"));
        assert!(Plan::default().takes("Bass"));
        assert_eq!(manner("Drum").notes().len(), 49);
        assert_eq!(manner("Piano").notes().len(), 13);
    }
}
