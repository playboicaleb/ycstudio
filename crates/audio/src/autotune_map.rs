//! Another pitch corrector's knobs as our Autotune's (YC Studio's own): [`make`] turns each of its knobs by itself on a
//! sung melody, finds which of ours does the same and where it must stand at each of its positions, and [`Map::params`]
//! then gives our settings for any of its own. So a song made with that corrector plays, and its knobs turn, where it
//! cannot run.
//!
//! Key and Scale are read from the texts the corrector shows; every other knob is known by how it sounds.
//! The corrector is reached through a function that sends the melody through it, so [`make`] runs on a worker while the
//! plugin's own calls stay on the app's thread.

use serde::{Deserialize, Serialize};

use crate::automap_make::{Fail, take};
use crate::autotune::{
    AMOUNT, AutotuneState, DEFAULTS, DETUNE, FLEX, FORMANT, HUMANIZE, KEEP_VIBRATO, KEY,
    MADE_DELAY, MADE_DEPTH, MADE_HZ, MADE_RAMP, MADE_RATE, MODE, NOTES, PARAMS, RETUNE, SCALE,
    SCALES, TRACKING, TRANSPOSE, VIBRATO, VOICE,
};
use crate::autotune_fit::{Target, fit, lag, mono, pitches, share};
use crate::multisample::bands;
use crate::{ExternalEffect, ProcessContext};

/// Starts a map's bytes in a module's data; JSON follows.
pub const MAGIC: &[u8] = b"YCTUNE1\0";
pub const RATE: u32 = 48_000;

/// A knob as the corrector lists it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Listed {
    pub name: String,
    /// Where it stands now.
    pub value: f32,
    /// How many steps it has; 0 turns freely.
    pub steps: u32,
    /// What it shows at each step, or along its turn, evenly spread.
    pub texts: Vec<String>,
    /// It is no part of the sound (a bypass, a meter).
    pub skip: bool,
}

impl Listed {
    /// Finds a list that the plugin does not say is one, by the names it shows along its turn.
    pub fn list(&mut self) {
        let mut names: Vec<String> = Vec::new();
        for text in &self.texts {
            if names.last() != Some(text) {
                names.push(text.clone());
            }
        }
        let word =
            |s: &String| s.chars().any(char::is_alphabetic) && !s.starts_with(char::is_numeric);
        // A few of a knob's texts may be words (`Off`, `-inf dB`).
        let list = (2..=40).contains(&names.len())
            && names.iter().filter(|n| word(n)).count() * 4 >= names.len() * 3;
        if self.steps == 0 && list {
            self.steps = names.len() as u32 - 1;
            self.texts = names;
        }
    }
}

/// One of its knobs, and what it moves of ours.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Link {
    /// Its index among the corrector's knobs.
    pub knob: usize,
    pub name: String,
    pub ours: usize,
    pub stepped: bool,
    /// Where it stands, and where ours does then, in order.
    pub points: Vec<[f32; 2]>,
    /// What it shows along its turn, evenly spread.
    pub texts: Vec<String>,
    /// How alike the two sounded over the points.
    pub likeness: f32,
    /// Where ours stands with the knob where it was as this was measured; [`Map::base`]'s without.
    #[serde(default)]
    pub home: Option<f32>,
    /// The knob that lets this one be heard (a vibrato's shape, a formant switch), and its values that do.
    #[serde(default)]
    pub behind: Option<(usize, Vec<f32>)>,
    /// The switches that take this knob away, and the value of each that does.
    #[serde(default)]
    pub shut: Vec<(usize, f32)>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Map {
    pub plugin: String,
    /// Ours where the corrector stood when it was mapped.
    #[serde(deserialize_with = "padded")]
    pub base: [f32; PARAMS],
    pub links: Vec<Link>,
    /// Its knobs that are heard and that none of ours does.
    pub missing: Vec<String>,
    /// How much of what the corrector does the copy does, with its knobs at positions not measured, 0 to 1: a copy that
    /// lets the voice through is 0 ([`share`]). In an older map ([`Map::strict`]), how alike the two sound.
    pub likeness: f32,
    /// Whether [`Map::likeness`] is a share. The other kind says little: a voice that nothing was done to is 0.85 alike.
    #[serde(default)]
    pub strict: bool,
}

/// Ours of a map made when our Autotune had fewer params: the ones it had not are at their defaults.
fn padded<'de, D: serde::Deserializer<'de>>(from: D) -> Result<[f32; PARAMS], D::Error> {
    let mut params = DEFAULTS;
    for (param, value) in params.iter_mut().zip(Vec::<f32>::deserialize(from)?) {
        *param = value;
    }
    Ok(params)
}

impl Link {
    fn at(&self, value: f32) -> f32 {
        let after =
            (self.points.iter().position(|p| p[0] >= value)).unwrap_or(self.points.len() - 1);
        let ([a, x], [b, y]) = (self.points[after.saturating_sub(1)], self.points[after]);
        let t = if b > a {
            ((value - a) / (b - a)).clamp(0.0, 1.0)
        } else {
            1.0
        };
        x + (y - x) * if self.stepped { t.round() } else { t }
    }

    /// Whether it transposes by whole semitones only, as what it shows along its turn says.
    fn whole(&self) -> bool {
        self.ours == TRANSPOSE
            && self.texts.len() > 2
            && (self.texts.iter()).all(|t| t.contains(char::is_numeric) && !t.contains(['.', ',']))
    }
}

impl Map {
    /// Ours for the corrector's knobs at `values`. Allocates nothing.
    pub fn params(&self, values: &[f32]) -> [f32; PARAMS] {
        Self::with(&self.base, &self.links, values)
    }

    fn with(base: &[f32; PARAMS], links: &[Link], values: &[f32]) -> [f32; PARAMS] {
        let mut params = *base;
        for link in links {
            let Some(&value) = values.get(link.knob) else {
                continue;
            };
            let open = link.behind.as_ref().is_none_or(|(gate, open)| {
                (values.get(*gate)).is_some_and(|v| open.iter().any(|o| (o - v).abs() < 1e-3))
            });
            let shut = (link.shut.iter())
                .any(|(by, v)| values.get(*by).is_some_and(|at| (at - v).abs() < 1e-3));
            if !open || shut {
                continue;
            }
            let at = link.at(value);
            let at = if link.whole() {
                (24.0 * at).round() / 24.0
            } else {
                at
            };
            params[link.ours] = match link.ours {
                KEY | SCALE | MODE | VOICE | KEEP_VIBRATO | NOTES => at,
                // Two knobs of it that move one of ours add up.
                ours => {
                    let home = link.home.unwrap_or(base[ours]);
                    (params[ours] + at - home).clamp(0.0, 1.0)
                }
            };
        }
        params
    }

    /// Whether what a file held can be played.
    pub fn sound(&self) -> bool {
        self.links
            .iter()
            .all(|l| l.ours > 0 && l.ours < PARAMS && !l.points.is_empty())
    }
}

/// The corrector where it cannot run: our Autotune, turned by the corrector's own knobs through their [`Map`].
pub struct Tuned {
    map: Map,
    values: Vec<f32>,
    moved: bool,
    rate: f32,
    state: AutotuneState,
}

impl Tuned {
    pub fn new(map: Map, values: &[f32], rate: f32) -> Self {
        Self {
            state: AutotuneState::new(&map.params(values), rate),
            values: values.to_vec(),
            moved: false,
            rate,
            map,
        }
    }
}

impl ExternalEffect for Tuned {
    fn set_parameter(&mut self, index: usize, value: f32) {
        if let Some(v) = index.checked_sub(1).and_then(|i| self.values.get_mut(i))
            && *v != value
        {
            (*v, self.moved) = (value, true);
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], _context: ProcessContext) {
        if std::mem::take(&mut self.moved) {
            self.state
                .refresh(&self.map.params(&self.values), self.rate);
        }
        self.state.prepare_block(left, right);
        for (l, r) in left.iter_mut().zip(right) {
            (*l, *r) = self.state.process_frame(*l, *r);
        }
    }

    fn reset(&mut self) {
        self.state.reset();
    }
}

/// How alike the check settings were, the corrector with those knobs left alone, and the voice that never went through
/// it. `itself` is the corrector twice.
#[derive(Clone, Debug, Default)]
pub struct Report {
    pub map: Vec<f32>,
    pub untouched: Vec<f32>,
    pub dry: Vec<f32>,
    pub itself: f32,
    pub notes: Vec<String>,
}

type Audio = [Vec<f32>; 2];
/// What came out of the corrector, on time, and what is compared with it.
type Heard<'a> = (Audio, Target<'a>);
/// Sends the melody through the corrector with these knobs (index, value) moved.
type Play<'a> = dyn FnMut(&[(usize, f32)]) -> Result<Audio, Fail> + 'a;

/// A singer for the corrector to correct: off-key notes, slides, a vibrato that grows, a long note that drifts, breath
/// between them.
pub fn melody() -> Vec<f32> {
    use std::f64::consts::TAU;
    let hz = f64::from(RATE);
    // Note, seconds, vibrato in semitones.
    let sung = [
        (57.3, 0.45, 0.1),
        (59.4, 0.4, 0.0),
        (60.62, 0.45, 0.2),
        (62.3, 0.3, 0.0),
        (64.27, 1.3, 0.45),
        (61.4, 0.4, 0.1),
        (65.35, 0.45, 0.2),
        (66.4, 0.35, 0.0),
        (63.55, 1.1, 0.05),
        (57.7, 0.4, 0.1),
        (56.4, 0.4, 0.0),
        (60.2, 0.9, 0.35),
    ];
    let mut out = Vec::new();
    let (mut phase, mut note, mut seed) = (0.0f64, 57.3f64, 1u32);
    for (to, length, depth) in sung {
        let frames = (length * hz) as usize;
        for n in 0..frames {
            let t = n as f64 / hz;
            note += (to - note) / (0.035 * hz);
            let tremble = depth * (TAU * 5.4 * t).sin() * (t / 0.4).min(1.0);
            let drift = 0.18 * (TAU * 0.9 * t + to).sin();
            let f = 440.0 * 2f64.powf((note + tremble + drift - 69.0) / 12.0);
            phase = (phase + f / hz).fract();
            let formant = |at: f64, c: f64, w: f64| 1.0 / (1.0 + ((at - c) / w).powi(2));
            let mut x = 0.0;
            for k in 1..=(9_000.0 / f) as i32 {
                let at = f * f64::from(k);
                let a = 0.04
                    + formant(at, 620.0, 110.0)
                    + 0.6 * formant(at, 1_250.0, 160.0)
                    + 0.3 * formant(at, 2_700.0, 250.0);
                x += (TAU * phase * f64::from(k)).sin() * a / f64::from(k).powf(0.8);
            }
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let breath = 0.02 * (f64::from(seed) / 2_147_483_648.0 - 1.0);
            let gap = (t / 0.025).min((length - t) / 0.05).min(1.0);
            out.push((0.14 * gap * (x + breath)) as f32);
        }
        out.extend(std::iter::repeat_n(0.0, (0.06 * hz) as usize));
    }
    out
}

/// The key, 0 = C, `text` names ("C#", "Db", "A Minor").
fn key_named(text: &str) -> Option<usize> {
    let mut letters = text.trim().chars();
    let note = match letters.next()?.to_ascii_uppercase() {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    };
    match letters.next() {
        Some('#' | '♯') => Some((note + 1) % 12),
        Some('b' | '♭') => Some((note + 11) % 12),
        None => Some(note),
        Some(c) if !c.is_alphanumeric() => Some(note),
        _ => None,
    }
}

/// The scale `text` names, of [`SCALES`].
fn scale_named(text: &str) -> Option<usize> {
    let plain = |s: &str| -> String {
        s.to_lowercase()
            .chars()
            .filter(|c| c.is_alphanumeric())
            .collect()
    };
    let text = plain(text);
    if text.is_empty() {
        return None;
    }
    (SCALES.iter().position(|s| plain(s) == text)).or(match text.as_str() {
        "minor" => SCALES
            .iter()
            .position(|s| plain(s).contains("naturalminor") || plain(s) == "minor"),
        _ => None,
    })
}

/// The one of ours a knob called `name` is likely to be.
fn hint(name: &str) -> Option<usize> {
    let name = name.to_lowercase();
    let known = [
        ("retune", RETUNE),
        ("speed", RETUNE),
        ("flex", FLEX),
        ("humanize", HUMANIZE),
        ("detune", DETUNE),
        ("vibrato rate", MADE_RATE),
        ("vibrato delay", MADE_DELAY),
        ("onset delay", MADE_DELAY),
        ("onset rate", MADE_RAMP),
        ("vibrato shape", MADE_DEPTH),
        ("pitch amount", MADE_DEPTH),
        ("vibrato pitch", MADE_DEPTH),
        ("vibrato", VIBRATO),
        ("formant", FORMANT),
        ("throat", FORMANT),
        ("transpose", TRANSPOSE),
        ("classic", MODE),
        ("input type", VOICE),
        ("tracking", TRACKING),
        ("mix", AMOUNT),
    ];
    (known.iter())
        .find(|(word, _)| name.contains(word))
        .map(|k| k.1)
}

/// Whether a plugin with these knobs corrects a voice's pitch, by what they are called and list: any other effect would
/// come out as an autotune that does nothing.
pub fn corrects(listed: &[Listed]) -> bool {
    let lists = |of: fn(&str) -> Option<usize>, least: usize| {
        listed.iter().filter(|k| !k.skip && k.steps > 0).any(|k| {
            let named = k.texts.iter().filter_map(|t| of(t));
            let named: std::collections::BTreeSet<usize> = named.collect();
            named.len() >= least && named.len() * 3 >= k.texts.len()
        })
    };
    let called = |words: &[&str]| {
        (listed.iter().filter(|k| !k.skip)).any(|k| {
            let name = k.name.to_lowercase();
            words.iter().any(|w| name.contains(w))
        })
    };
    called(&["retune", "autotune", "auto-tune", "pitch correct"])
        || lists(key_named, 12) && (lists(scale_named, 2) || called(&["scale", "speed"]))
}

/// The values one of ours is tried at.
fn grid(ours: usize) -> &'static [f32] {
    match ours {
        MODE | KEEP_VIBRATO | NOTES => &[0.0, 1.0],
        SCALE => &GRID_SCALE,
        TRANSPOSE => &GRID_TRANSPOSE,
        VOICE => &[0.0, 1.0 / 3.0, 2.0 / 3.0, 1.0],
        RETUNE => &[0.0, 0.08, 0.14, 0.2, 0.27, 0.35, 0.45, 0.6, 0.8, 1.0],
        _ => &[0.0, 0.125, 0.25, 0.375, 0.5, 0.625, 0.75, 0.875, 1.0],
    }
}

/// Each of [`SCALES`].
const GRID_SCALE: [f32; SCALES.len()] = {
    let mut all = [0.0; SCALES.len()];
    let mut i = 0;
    while i < all.len() {
        all[i] = i as f32 / (all.len() - 1) as f32;
        i += 1;
    }
    all
};

/// Each semitone: a voice transposed by half of one too much is as far off as any.
const GRID_TRANSPOSE: [f32; 25] = {
    let mut all = [0.0; 25];
    let mut i = 0;
    while i < all.len() {
        all[i] = i as f32 / 24.0;
        i += 1;
    }
    all
};

fn listed_at(steps: u32, step: usize) -> f32 {
    step as f32 / steps.max(1) as f32
}

/// The best of `tries` by `hear`, a thread for each core.
fn best(tries: &[[f32; PARAMS]], hear: &(dyn Fn(&[f32; PARAMS]) -> f32 + Sync)) -> Vec<f32> {
    let threads = std::thread::available_parallelism()
        .map_or(2, |n| n.get())
        .min(8);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let heard = std::sync::Mutex::new(vec![0.0; tries.len()]);
    std::thread::scope(|scope| {
        for _ in 0..threads.min(tries.len()) {
            scope.spawn(|| {
                loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some(params) = tries.get(i) else { break };
                    let alike = hear(params);
                    if let Ok(mut heard) = heard.lock() {
                        heard[i] = alike;
                    }
                }
            });
        }
    });
    heard.into_inner().unwrap_or_default()
}

/// How much it must be heard for a knob to count, and how much closer one of ours must bring it.
const HEARD: f32 = 0.002;
const CLOSER: f32 = 0.0015;
/// Two settings this close sound the same.
const ALIKE: f32 = 5e-4;
const CHECKS: usize = 24;
/// Off by this many frames, a take is not late as the others are.
const OTHERWISE_LATE: usize = RATE as usize / 40;

/// The map of the corrector `play` reaches, whose knobs are `listed`. `None` when it lets no voice through or does
/// nothing to it, or `play` gave up. `progress` is told what it does and how far it is, 0 to 1.
pub fn make(
    plugin: &str,
    listed: &[Listed],
    play: &mut Play,
    progress: &mut dyn FnMut(&str, f32),
) -> Option<(Map, Report)> {
    let dry = melody();
    let dry = [&dry[..], &dry[..]];
    let still = play(&[]).ok()?;
    let late = lag(
        &mono(dry, dry[0].len()),
        &mono([&still[0], &still[1]], dry[0].len()),
        f64::from(RATE),
    );
    let length = dry[0].len() - late;
    let sung = dry.map(|side| &side[..length]);
    let target = |wet: &Audio| -> Heard {
        // A mode of it may be later or earlier than the rest.
        let own = lag(
            &mono(dry, dry[0].len()),
            &mono([&wet[0], &wet[1]], dry[0].len()),
            f64::from(RATE),
        );
        let late = if own.abs_diff(late) > OTHERWISE_LATE {
            own
        } else {
            late
        };
        let mut wet = wet.clone();
        for side in &mut wet {
            side.resize(late + length, 0.0);
        }
        let wet = wet.each_ref().map(|side| &side[late..]);
        let target = Target {
            dry: sung,
            heard: pitches(wet, f64::from(RATE)),
            rate: RATE,
            bands: bands(wet, RATE),
        };
        (wet.map(<[f32]>::to_vec), target)
    };
    let alike = |wet: &Heard, out: &Heard| wet.1.against([&out.0[0], &out.0[1]]);
    let ours = |wet: &Heard, params: &[f32; PARAMS]| wet.1.likeness(params);

    progress("Ajuste actual", 0.0);
    let anchor = target(&still);
    let untouched = anchor.1.against(sung);
    // The plugin itself does not repeat a sound to the sample.
    let again = target(&play(&[]).ok()?);
    let steady = alike(&anchor, &again);

    let found = fit(sung, [&anchor.0[0], &anchor.0[1]], RATE, &mut |p| {
        progress("Ajuste actual", 0.15 * p)
    });
    let mut base = found.map_or(DEFAULTS, |f| f.params);
    let search = |wet: &Heard, from: &[f32; PARAMS], of: usize| {
        let hear = |params: &[f32; PARAMS]| wet.1.likeness(params);
        // The first as good as any: a vibrato that starts too late to be heard is no vibrato.
        let top = |tries: &[[f32; PARAMS]]| {
            let heard = best(tries, &hear);
            let most = heard.iter().copied().fold(0.0, f32::max);
            (heard.into_iter().zip(tries))
                .find(|(h, _)| *h > most - ALIKE)
                .map_or((0.0, *from), |(h, p)| (h, *p))
        };
        let mut tries = vec![*from];
        tries.extend(tried(from, of, 1));
        let (mut alike, mut params) = top(&tries);
        if finely(of) {
            for step in [0.06, 0.03, 0.015] {
                for of in std::iter::once(of).chain(along(of)).filter(|&i| finely(i)) {
                    let near = [-step, step].map(|by| {
                        let mut params = params;
                        params[of] = (params[of] + by).clamp(0.0, 1.0);
                        params
                    });
                    let (a, p) = top(&near);
                    if a > alike + 0.2 * ALIKE {
                        (alike, params) = (a, p);
                    }
                }
            }
        }
        (alike, params)
    };

    // Key and Scale as they are written; a scale whose name says nothing here, as it sounds.
    let mut links = Vec::new();
    let mut named = Vec::new();
    for (i, knob) in listed.iter().enumerate() {
        let read = [
            (KEY, 11, key_named as fn(&str) -> Option<usize>),
            (SCALE, SCALES.len() - 1, scale_named),
        ];
        for (of, last, read) in read {
            if links.iter().any(|l: &Link| l.ours == of)
                || knob.skip
                || knob.steps == 0
                || !(2..64).contains(&knob.texts.len())
            {
                continue;
            }
            let read = |text: &String| read(text).map(|n| n as f32 / last as f32);
            let mut points: Vec<[f32; 2]> = (knob.texts.iter().enumerate())
                .filter_map(|(s, text)| Some([listed_at(knob.steps, s), read(text)?]))
                .collect();
            let enough = if of == KEY { 12 } else { 2 };
            let mut kinds: Vec<u32> = points.iter().map(|p| p[1].to_bits()).collect();
            kinds.sort_unstable();
            kinds.dedup();
            let called = of == SCALE && knob.name.to_lowercase().contains("scale");
            if kinds.len() < enough || points.len() * 3 < knob.texts.len() && !called {
                continue;
            }
            // Heard from the key that stands there, which the fit may have told as another's.
            let mut from = base;
            for link in &links {
                from[link.ours] = link.at(listed[link.knob].value);
            }
            // Where none of ours is nearer than the voice as it was sung, it is left so.
            let mut amounts: Vec<[f32; 2]> =
                (points.iter()).map(|p| [p[0], base[AMOUNT]]).collect();
            for (s, text) in knob.texts.iter().enumerate() {
                if of == SCALE && read(text).is_none() {
                    progress(text, 0.15 + 0.05 * s as f32 / knob.texts.len() as f32);
                    let at = listed_at(knob.steps, s);
                    let wet = target(&take!(play(&[(i, at)]), continue));
                    let (alike, params) = search(&wet, &from, SCALE);
                    points.push([at, params[SCALE]]);
                    let sung = alike < wet.1.against(sung);
                    amounts.push([at, if sung { 0.0 } else { base[AMOUNT] }]);
                }
            }
            named.push(i);
            let home = base[AMOUNT];
            let left =
                amounts
                    .iter()
                    .any(|a| a[1] != home)
                    .then_some((AMOUNT, amounts, Some(home)));
            for (ours, mut points, home) in [(of, points, None)].into_iter().chain(left) {
                points.sort_by(|a, b| a[0].total_cmp(&b[0]));
                links.push(Link {
                    knob: i,
                    name: knob.name.clone(),
                    ours,
                    stepped: true,
                    points,
                    texts: knob.texts.clone(),
                    likeness: 1.0,
                    home,
                    behind: None,
                    shut: Vec::new(),
                });
            }
        }
    }
    for link in links.iter().filter(|l| l.ours != AMOUNT) {
        base[link.ours] = link.at(listed[link.knob].value);
    }
    // The key and scale it shows may be another's than the ones that fit; hear once more around them.
    let mut score = ours(&anchor, &base);
    for of in [
        NOTES, RETUNE, HUMANIZE, FLEX, FORMANT, DETUNE, MADE_DEPTH, MODE, RETUNE,
    ] {
        let (alike, params) = search(&anchor, &base, of);
        if alike > score + 5e-4 {
            (score, base) = (alike, params);
        }
    }

    let least = HEARD.max(2.0 * (1.0 - steady));
    let positions = |knob: &Listed| -> Vec<f32> {
        match knob.steps {
            0 => (0..=6).map(|s| s as f32 / 6.0).collect(),
            n @ 1..=6 => (0..=n as usize).map(|s| listed_at(n, s)).collect(),
            n => (0..=6)
                .map(|s| (s as f32 / 6.0 * n as f32).round() / n as f32)
                .collect(),
        }
    };
    // What ours makes of knob `i`, whose takes are `takes` (where it stood, what was heard, how far that is from
    // `still`), with ours at `from` where the knob is at home.
    let learn = |i: usize, takes: &[(f32, Heard, f32)], from: &[f32; PARAMS], score: f32| {
        let knob = &listed[i];
        let voiced = |t: &&(f32, Heard, f32)| {
            t.1.1.heard.iter().flatten().count() * 3 > anchor.1.heard.iter().flatten().count()
        };
        // The position that is heard the most, but for one that lets no voice through.
        let far = (takes.iter().filter(voiced)).max_by(|a, b| a.2.total_cmp(&b.2));
        let mut made: Vec<Link> = Vec::new();
        let Some(far) = far.and_then(|f| takes.iter().position(|t| t.0 == f.0)) else {
            return made;
        };
        let likely = hint(&knob.name);
        // Ours at each take, as far as it was learned.
        let mut at = vec![*from; takes.len()];
        for round in 0..3 {
            let wet = &takes[far].1;
            let now = ours(wet, &at[far]);
            let short = score - now;
            if short < CLOSER {
                break;
            }
            let trial = |of: usize| {
                // Every other position is enough to tell which one it is.
                let heard = best(&tried(&at[far], of, 2), &|params| ours(wet, params));
                let closer = heard.into_iter().fold(0.0, f32::max) - now;
                // What it is called breaks a near tie.
                (
                    closer,
                    closer + if likely == Some(of) { 0.02 } else { 0.0 },
                    of,
                )
            };
            let free = |of: &usize| made.iter().all(|l| l.ours != *of);
            let first = likely.filter(|of| round == 0 && free(of)).map(trial);
            // The one it is called after, where that brings it most of the way; else whichever of ours does best.
            let pick = match first.filter(|n| n.0 > 0.6 * short.max(0.02)) {
                None => {
                    (MOVED.into_iter().filter(free).map(trial)).max_by(|a, b| a.1.total_cmp(&b.1))
                }
                sure => sure,
            };
            // One that goes by its name need not bring it far.
            let part = |of: usize| match round {
                _ if likely == Some(of) => 0.12,
                // Its name says it is something else.
                _ if likely.is_some() => 0.6,
                0 => 0.35,
                _ => 0.25,
            };
            let Some((_, _, of)) = pick.filter(|p| p.0 > CLOSER.max(part(p.2) * short)) else {
                break;
            };
            let mut sum = 0.0;
            for (at, (_, wet, off)) in at.iter_mut().zip(takes) {
                let (alike, params) = match *off < 0.5 * least {
                    true => (ours(wet, at), *at),
                    false => search(wet, at, of),
                };
                (sum, *at) = (sum + alike, params);
            }
            for of in std::iter::once(of).chain(along(of)) {
                if made.iter().any(|l| l.ours == of) || at.iter().all(|p| p[of] == from[of]) {
                    continue;
                }
                made.push(Link {
                    knob: i,
                    name: knob.name.clone(),
                    ours: of,
                    // One with more steps than were heard goes straight from one to the next.
                    stepped: (1..=6).contains(&knob.steps),
                    points: Vec::new(),
                    texts: knob.texts.clone(),
                    likeness: sum / takes.len() as f32,
                    home: Some(from[of]),
                    behind: None,
                    shut: Vec::new(),
                });
            }
        }
        for link in &mut made {
            if link.ours == DETUNE && from[SCALE] == 0.0 {
                let turns = (takes.iter().zip(&mut at)).map(|(t, p)| (t.0, &mut p[DETUNE]));
                straighten(&mut turns.collect::<Vec<_>>(), knob.value, from[DETUNE]);
            }
            link.points = (takes.iter().zip(&at))
                .map(|(take, params)| [take.0, params[link.ours]])
                .collect();
        }
        made
    };

    // Which knobs are heard, and what each of ours makes of it.
    let mut missing = Vec::new();
    let mut heard: Vec<(usize, Option<(usize, f32)>)> = named.iter().map(|&i| (i, None)).collect();
    let mut silent = Vec::new();
    let count = listed.len() as f32;
    for (i, knob) in listed.iter().enumerate() {
        progress(&knob.name, 0.2 + 0.5 * i as f32 / count);
        if knob.skip || named.contains(&i) {
            continue;
        }
        let all = positions(knob);
        // Its ends and one between first (a detune a semitone up or down is on the same notes): a knob nobody hears is
        // left at that.
        let last = all.len() - 1;
        let first = 3.min(last + 1);
        let order = [0, last].into_iter().chain(1..last);
        let mut takes = Vec::new();
        for (n, at) in order.enumerate() {
            let wet = target(&take!(play(&[(i, all[at])]), continue));
            let off = steady - alike(&anchor, &wet);
            takes.push((all[at], wet, off));
            if n + 1 == first && takes.iter().all(|t| t.2 < least) {
                break;
            }
        }
        // One that ends the plugin, or that nobody hears.
        if takes.len() < 2 || takes.iter().all(|t| t.2 < least) {
            if takes.len() >= 2 {
                silent.push(i);
            }
            continue;
        }
        takes.sort_by(|a, b| a.0.total_cmp(&b.0));
        heard.push((i, None));
        let made = learn(i, &takes, &base, score);
        // One whose every place ours does as it stands is no loss: another way to the same sound.
        let lost = |t: &(f32, Heard, f32)| ours(&t.1, &base) < score - 2.0 * least;
        if made.is_empty() && takes.iter().any(lost) {
            missing.push(knob.name.clone());
        }
        links.extend(made);
    }

    // Ours that a knob puts at the same place wherever it stands but at home, where that place does as well: there it
    // stands. (A voice that is hardly moved keeps its formants either way.)
    for of in [MODE, NOTES] {
        for i in 0..links.len() {
            let link: &Link = &links[i];
            let home = listed[link.knob].value;
            let mut away = link.points.iter().filter(|p| (p[0] - home).abs() > 1e-3);
            let Some(place) = away.next().map(|p| p[1]) else {
                continue;
            };
            let mut params = base;
            params[of] = place;
            if link.ours != of
                || link.points.len() < 3
                || place == base[of]
                || away.any(|p| p[1] != place)
                || ours(&anchor, &params) < score - CLOSER
            {
                continue;
            }
            base = params;
            links.remove(i);
            break;
        }
    }

    // A switch may take another knob away, or be heard only once that one is moved.
    let turned: Vec<usize> = (0..listed.len())
        .filter(|&i| {
            listed[i].steps == 0 && links.iter().any(|l| l.knob == i && l.behind.is_none())
        })
        .collect();
    let switches = |i: &usize| listed[*i].steps == 1 && !listed[*i].skip && !named.contains(i);
    let mut alone: Vec<(usize, f32, Heard)> = Vec::new();
    for gate in (0..listed.len()).filter(switches) {
        let on = if listed[gate].value < 0.5 { 1.0 } else { 0.0 };
        alone.push((gate, on, target(&take!(play(&[(gate, on)]), continue))));
    }
    // One that lets the voice through takes everything away, which its own link says already.
    alone.retain(|(_, _, wet)| wet.1.against(sung) < steady - least);
    let mut told: Vec<usize> = Vec::new();
    for (n, &i) in turned.iter().enumerate() {
        progress(
            &listed[i].name,
            0.88 + 0.02 * n as f32 / turned.len() as f32,
        );
        // Where it is well heard, and still lets the others be.
        let at = if listed[i].value < 0.5 { 2.0 } else { 1.0 } / 3.0;
        let moved = target(&take!(play(&[(i, at)]), continue));
        if steady - alike(&anchor, &moved) < 3.0 * least {
            continue;
        }
        for (gate, on, wet) in &alone {
            let both = target(&take!(play(&[(*gate, *on), (i, at)]), continue));
            if steady - alike(wet, &both) < least {
                for link in links.iter_mut().filter(|l| l.knob == i) {
                    link.shut.push((*gate, *on));
                }
                continue;
            }
            let known = |links: &[Link]| links.iter().any(|l| l.knob == *gate);
            if told.contains(gate) || known(&links) || steady - alike(&moved, &both) < 2.0 * least {
                continue;
            }
            told.push(*gate);
            let mut values: Vec<f32> = listed.iter().map(|k| k.value).collect();
            values[i] = at;
            let from = Map::with(&base, &links, &values);
            let takes = [(listed[*gate].value, moved.clone(), 0.0), (*on, both, 1.0)];
            let made = learn(*gate, &takes, &from, ours(&moved, &from));
            missing.retain(|name| made.is_empty() || *name != listed[*gate].name);
            heard.push((*gate, None));
            links.extend(made);
        }
    }
    silent.retain(|i| !told.contains(i));

    // A knob nobody heard may be waiting for another to let it: a vibrato's depth for its shape.
    let gates: Vec<usize> = (0..listed.len())
        .filter(|i| !listed[*i].skip && !named.contains(i) && (1..=12).contains(&listed[*i].steps))
        .collect();
    let far = |i: usize| if listed[i].value < 0.5 { 1.0 } else { 0.0 };
    let ways = gates.len() as f32;
    for (n, &gate) in gates.iter().enumerate() {
        progress(&listed[gate].name, 0.78 + 0.12 * n as f32 / ways);
        let steps = listed[gate].steps;
        let mut opened: Vec<(f32, Heard)> = Vec::new();
        for value in (0..=steps as usize).map(|s| listed_at(steps, s)) {
            let waiting: Vec<usize> = (silent.iter().copied()).filter(|&i| i != gate).collect();
            if (value - listed[gate].value).abs() < 1e-3 || waiting.is_empty() {
                continue;
            }
            // All of them at once first.
            let still = target(&take!(play(&[(gate, value)]), continue));
            let mut all: Vec<(usize, f32)> = waiting.iter().map(|&i| (i, far(i))).collect();
            all.push((gate, value));
            // Where that ends the plugin, each by itself tells.
            let moved = match play(&all) {
                Ok(moved) => steady - alike(&still, &target(&moved)) >= least,
                Err(Fail::Skip) => true,
                Err(Fail::Stop) => return None,
            };
            if moved {
                opened.push((value, still));
            }
        }
        let mut found = Vec::new();
        for &i in silent.iter().filter(|&&i| i != gate) {
            let mut open: Vec<usize> = Vec::new();
            for (k, (value, still)) in opened.iter().enumerate() {
                let wet = target(&take!(play(&[(gate, *value), (i, far(i))]), continue));
                if steady - alike(still, &wet) >= least {
                    open.push(k);
                }
            }
            let Some(&k) = open.first() else { continue };
            let (value, still) = &opened[k];
            let mut takes = Vec::new();
            for at in positions(&listed[i]) {
                let wet = target(&take!(play(&[(gate, *value), (i, at)]), continue));
                let off = steady - alike(still, &wet);
                takes.push((at, wet, off));
            }
            let mut values: Vec<f32> = listed.iter().map(|k| k.value).collect();
            values[gate] = *value;
            let from = Map::with(&base, &links, &values);
            let mut made = learn(i, &takes, &from, ours(still, &from));
            if made.is_empty() {
                missing.push(listed[i].name.clone());
            }
            for link in &mut made {
                let values = open.iter().map(|&k| opened[k].0).collect();
                link.behind = Some((gate, values));
            }
            links.extend(made);
            heard.push((i, Some((gate, *value))));
            found.push(i);
        }
        silent.retain(|i| !found.contains(i));
    }
    heard.sort_unstable_by_key(|h| h.0);
    heard.dedup_by_key(|h| h.0);
    let mut map = Map {
        plugin: plugin.to_owned(),
        base,
        links,
        missing,
        likeness: 0.0,
        strict: true,
    };

    // Several knobs at once, where none was measured; those that nothing of ours does with the rest, or a map of a few
    // easy knobs would pass for the whole plugin's.
    let mut report = Report {
        itself: steady,
        ..Report::default()
    };
    let mut seed = 0x1234_5677u32;
    let mut random = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as f32 / u32::MAX as f32
    };
    let mut shares: Vec<f32> = share(score, untouched, steady).into_iter().collect();
    for n in 0..CHECKS {
        progress("Prueba", 0.9 + 0.1 * n as f32 / CHECKS as f32);
        if heard.is_empty() {
            break;
        }
        let mut moved: Vec<(usize, f32)> = Vec::new();
        for _ in 0..1 + n % 4 {
            let (i, gate) = heard[(random() * (heard.len() - 1) as f32).round() as usize];
            let turned = |i: usize, moved: &[(usize, f32)]| moved.iter().any(|m| m.0 == i);
            if turned(i, &moved) || gate.is_some_and(|(gate, _)| turned(gate, &moved)) {
                continue;
            }
            let value = match listed[i].steps {
                0 => random(),
                n => (random() * n as f32).round() / n as f32,
            };
            moved.push((i, value));
            moved.extend(gate);
        }
        let wet = target(&take!(play(&moved), continue));
        let mut values: Vec<f32> = listed.iter().map(|k| k.value).collect();
        for &(i, value) in &moved {
            values[i] = value;
        }
        let made = ours(&wet, &map.params(&values));
        let dry = wet.1.against(sung);
        let part = share(made, dry, steady);
        shares.extend(part);
        report.map.push(made);
        report.untouched.push(alike(&wet, &anchor));
        report.dry.push(dry);
        let names: Vec<String> = (moved.iter())
            .map(|(i, v)| format!("{} {v:.2}", listed[*i].name))
            .collect();
        let part = part.map_or("-".into(), |p| format!("{:.0}%", 100.0 * p));
        let names = names.join(", ");
        (report.notes).push(format!("{part} ({made:.3}, dry {dry:.3}) {names}"));
    }
    // Only its key and scale are known, by their names: it does nothing to the voice that ours does.
    if shares.is_empty()
        || (map.links.iter()).all(|l| matches!(l.ours, KEY | SCALE) || named.contains(&l.knob))
    {
        return None;
    }
    map.likeness = shares.iter().sum::<f32>() / shares.len() as f32;
    Some((map, report))
}

/// With every semitone in the scale a detune sounds as one a semitone away. `points`, a knob's positions and our
/// [`DETUNE`] at each, in order, take the one of the two that goes on from their neighbours, from `home` at `value` out.
fn straighten(points: &mut [(f32, &mut f32)], value: f32, home: f32) {
    const SEMITONE: f32 = 0.5;
    let middle = points.partition_point(|p| p.0 < value);
    let (before, after) = points.split_at_mut(middle);
    // How much ours turns with the knob, as far as it is known.
    let mut slope = 0.0;
    let mut walk = |points: &mut dyn Iterator<Item = &mut (f32, &mut f32)>| {
        let (mut x, mut y) = (value, home);
        for (at, ours) in points {
            let meant = y + slope * (*at - x);
            let near = |v: f32| (v - meant).abs();
            let whole = [0.0, SEMITONE, -SEMITONE].map(|by| **ours + by);
            let fits = whole.into_iter().filter(|v| (-0.02..=1.02).contains(v));
            **ours = (fits.min_by(|a, b| near(*a).total_cmp(&near(*b))))
                .unwrap_or(**ours)
                .clamp(0.0, 1.0);
            if *at != x {
                slope = (**ours - y) / (*at - x);
                (x, y) = (*at, **ours);
            }
        }
    };
    walk(&mut before.iter_mut().rev());
    walk(&mut after.iter_mut());
}

/// How alike our Autotune at `params` makes of `dry` what the corrector made of it, `wet`, on time, and how alike they
/// are with nothing done.
pub fn check(dry: &[f32], wet: &[f32], params: &[f32; PARAMS]) -> (f32, f32) {
    let length = dry.len().min(wet.len());
    let [dry, wet] = [dry, wet].map(|x| [&x[..length]; 2]);
    let target = Target {
        dry,
        heard: pitches(wet, f64::from(RATE)),
        rate: RATE,
        bands: bands(wet, RATE),
    };
    (target.likeness(params), target.against(dry))
}

/// Those of ours a knob may be found to move.
const MOVED: [usize; 14] = [
    RETUNE,
    FLEX,
    HUMANIZE,
    VIBRATO,
    KEEP_VIBRATO,
    FORMANT,
    TRANSPOSE,
    DETUNE,
    MADE_DEPTH,
    MODE,
    VOICE,
    AMOUNT,
    TRACKING,
    NOTES,
];

/// Those of ours that are found with `of`, as it is not heard without them.
fn along(of: usize) -> std::ops::Range<usize> {
    match of {
        // Its vibrato knob only counts while the vibrato is kept.
        VIBRATO => KEEP_VIBRATO..KEEP_VIBRATO + 1,
        MADE_DEPTH => MADE_RATE..MADE_RAMP + 1,
        _ => 0..0,
    }
}

/// Whether `of` turns freely, so that it is searched between its grid's values.
fn finely(of: usize) -> bool {
    !matches!(of, KEY | SCALE | MODE | VOICE | KEEP_VIBRATO | NOTES)
}

/// `from` with `of` at each `step`th value it is tried at.
fn tried(from: &[f32; PARAMS], of: usize, step: usize) -> Vec<[f32; PARAMS]> {
    let step = if grid(of).len() > 4 && !matches!(of, SCALE | TRANSPOSE) {
        step
    } else {
        1
    };
    let with = |v: f32| {
        let mut params = *from;
        params[of] = v;
        params
    };
    let each = grid(of).iter().step_by(step).map(|&v| with(v));
    match of {
        // Over a voice whose vibrato is corrected with the rest, and over one that keeps it.
        VIBRATO => each
            .flat_map(|params| {
                [0.0, 1.0].map(|keep| {
                    let mut params = params;
                    params[KEEP_VIBRATO] = keep;
                    params
                })
            })
            .collect(),
        // A vibrato at another speed than the voice's is as far off as none.
        MADE_DEPTH => [0.12, 0.25, 0.5, 0.9]
            .into_iter()
            .flat_map(|depth| [4.0, 4.7, 5.4, 6.1, 6.8].map(|hz: f32| (depth, hz)))
            .flat_map(|(depth, hz)| [0.0, 0.2, 0.3, 0.45].map(|delay| (depth, hz, delay)))
            .map(|(depth, hz, delay)| {
                let mut params = with(depth);
                params[MADE_RATE] = (hz - MADE_HZ[0]) / (MADE_HZ[1] - MADE_HZ[0]);
                params[MADE_DELAY] = delay;
                params
            })
            .chain([with(0.0)])
            .rev()
            .collect(),
        _ => each.collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_detune_goes_straight_over_the_semitone() {
        let mut ours = [0.5, 0.63, 0.74, 0.88, 0.5, 0.75, 0.5];
        let at = [0.0, 0.125, 0.25, 0.375, 0.5, 0.75, 1.0];
        let mut points: Vec<_> = at.into_iter().zip(&mut ours).collect();
        straighten(&mut points, 0.5, 0.5);
        for (at, ours) in points {
            assert!((*ours - at).abs() < 0.02, "{at} {ours}");
        }
    }

    #[test]
    fn a_list_is_told_from_a_knob() {
        let steps = |texts: &[&str]| {
            let mut knob = Listed {
                name: String::new(),
                value: 0.0,
                steps: 0,
                texts: texts.iter().map(|t| (*t).to_owned()).collect(),
                skip: false,
            };
            knob.list();
            (knob.steps, knob.texts.len())
        };
        assert_eq!(steps(&["C", "C", "D", "D"]), (1, 2));
        assert_eq!(steps(&["0 ms", "1 ms", "2 ms"]), (0, 3));
        assert_eq!(steps(&["Off"]), (0, 1));
    }

    #[test]
    fn keys_and_scales_are_read() {
        assert_eq!(
            ["C", "Db", "F# / Gb", "A Minor", "B"].map(key_named),
            [Some(0), Some(1), Some(6), Some(9), Some(11)]
        );
        assert_eq!(key_named("Chromatic"), None);
        assert_eq!(
            ["Major", "chromatic", "Hungarian"].map(scale_named),
            [Some(1), Some(0), None]
        );
        assert!(scale_named("Minor").is_some());
    }
}
