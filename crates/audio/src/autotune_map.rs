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
    AMOUNT, AutotuneState, DEFAULTS, FLEX, FORMANT, HUMANIZE, KEEP_VIBRATO, KEY, MODE, PARAMS,
    RETUNE, SCALE, SCALES, TRACKING, TRANSPOSE, VIBRATO, VOICE,
};
use crate::autotune_fit::{Target, fit, lag, mono, pitches};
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
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Map {
    pub plugin: String,
    /// Ours where the corrector stood when it was mapped.
    pub base: [f32; PARAMS],
    pub links: Vec<Link>,
    /// Its knobs that are heard and that none of ours does.
    pub missing: Vec<String>,
    /// How alike the two sound with its knobs at positions not measured, 0 to 1.
    pub likeness: f32,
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
}

impl Map {
    /// Ours for the corrector's knobs at `values`. Allocates nothing.
    pub fn params(&self, values: &[f32]) -> [f32; PARAMS] {
        let mut params = self.base;
        for link in &self.links {
            let Some(&value) = values.get(link.knob) else {
                continue;
            };
            let at = link.at(value);
            params[link.ours] = match link.ours {
                KEY | SCALE | MODE | VOICE | KEEP_VIBRATO => at,
                // Two knobs of it that move one of ours add up.
                ours => (params[ours] + at - self.base[ours]).clamp(0.0, 1.0),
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

/// How alike the check settings were, and the corrector with those knobs left alone.
#[derive(Clone, Debug, Default)]
pub struct Report {
    pub map: Vec<f32>,
    pub untouched: Vec<f32>,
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
        MODE | KEEP_VIBRATO => &[0.0, 1.0],
        VOICE => &[0.0, 1.0 / 3.0, 2.0 / 3.0, 1.0],
        RETUNE => &[0.0, 0.08, 0.14, 0.2, 0.27, 0.35, 0.45, 0.6, 0.8, 1.0],
        _ => &[0.0, 0.125, 0.25, 0.375, 0.5, 0.625, 0.75, 0.875, 1.0],
    }
}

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
const HEARD: f32 = 0.005;
const CLOSER: f32 = 0.006;
const CHECKS: usize = 16;

/// The map of the corrector `play` reaches, whose knobs are `listed`. `None` when it lets no voice through, or `play`
/// gave up. `progress` is told what it does and how far it is, 0 to 1.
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
    // The plugin itself does not repeat a sound to the sample.
    let again = target(&play(&[]).ok()?);
    let steady = alike(&anchor, &again);

    // Key and Scale as they are written.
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
            let points: Vec<[f32; 2]> = (knob.texts.iter().enumerate())
                .filter_map(|(s, text)| {
                    Some([listed_at(knob.steps, s), read(text)? as f32 / last as f32])
                })
                .collect();
            let enough = if of == KEY { 12 } else { 2 };
            let mut kinds: Vec<u32> = points.iter().map(|p| p[1].to_bits()).collect();
            kinds.sort_unstable();
            kinds.dedup();
            if kinds.len() >= enough && points.len() * 3 >= knob.texts.len() {
                named.push(i);
                links.push(Link {
                    knob: i,
                    name: knob.name.clone(),
                    ours: of,
                    stepped: true,
                    points,
                    texts: knob.texts.clone(),
                    likeness: 1.0,
                });
            }
        }
    }
    let found = fit(sung, [&anchor.0[0], &anchor.0[1]], RATE, &mut |p| {
        progress("Ajuste actual", 0.15 * p)
    });
    let mut base = found.map_or(DEFAULTS, |f| f.params);
    for link in &links {
        base[link.ours] = link.at(listed[link.knob].value);
    }
    // Its own switch says which engine it is on; what the fit heard of that is slight.
    let classic = listed
        .iter()
        .find(|k| k.steps > 0 && hint(&k.name) == Some(MODE));
    base[MODE] = classic.map_or(0.0, |k| k.value.round());
    // The key and scale it shows may be another's than the ones that fit; hear once more around them.
    let mut score = ours(&anchor, &base);
    let search = |wet: &Heard, from: &[f32; PARAMS], of: usize| {
        let with = |v: f32| {
            let mut params = *from;
            params[of] = v.clamp(0.0, 1.0);
            // Its vibrato knob only counts while the vibrato is kept.
            if of == VIBRATO {
                params[KEEP_VIBRATO] = 1.0;
            }
            params
        };
        let hear = |params: &[f32; PARAMS]| ours(wet, params);
        let mut tries: Vec<_> = grid(of).iter().map(|&v| with(v)).collect();
        tries.push(*from);
        let heard = best(&tries, &hear);
        let top = |tries: &[[f32; PARAMS]], heard: &[f32]| {
            (heard.iter().zip(tries))
                .max_by(|a, b| a.0.total_cmp(b.0))
                .map_or((0.0, *from), |(h, p)| (*h, *p))
        };
        let (mut alike, mut params) = top(&tries, &heard);
        if grid(of).len() > 4 {
            for step in [0.06, 0.03, 0.015] {
                let at = params[of];
                let tries = [with(at - step), with(at + step)];
                let heard = best(&tries, &hear);
                let (a, p) = top(&tries, &heard);
                if a > alike {
                    (alike, params) = (a, p);
                }
            }
        }
        (alike, params)
    };
    for of in [RETUNE, HUMANIZE, FLEX, FORMANT, RETUNE] {
        let (alike, params) = search(&anchor, &base, of);
        if alike > score + 5e-4 {
            (score, base) = (alike, params);
        }
    }

    let least = HEARD.max(2.0 * (1.0 - steady));

    // Which knobs are heard, and what each of ours makes of it.
    let mut missing = Vec::new();
    let count = listed.len() as f32;
    for (i, knob) in listed.iter().enumerate() {
        progress(&knob.name, 0.2 + 0.7 * i as f32 / count);
        if knob.skip || named.contains(&i) {
            continue;
        }
        let positions: Vec<f32> = match knob.steps {
            0 => vec![0.0, 0.125, 0.25, 0.375, 0.5, 0.75, 1.0],
            n @ 1..=6 => (0..=n as usize).map(|s| listed_at(n, s)).collect(),
            n => (0..=6)
                .map(|s| (s as f32 / 6.0 * n as f32).round() / n as f32)
                .collect(),
        };
        // Its ends first: a knob nobody hears is left at that.
        let (first, last) = (0, positions.len() - 1);
        let mut takes = Vec::new();
        for at in [first, last] {
            let wet = target(&take!(play(&[(i, positions[at])]), break));
            let off = steady - alike(&anchor, &wet);
            takes.push((at, wet, off));
        }
        // One that ends the plugin, or that nobody hears.
        if takes.len() < 2 || takes.iter().all(|t| t.2 < least) {
            continue;
        }
        for (at, value) in positions.iter().enumerate().take(last).skip(1) {
            let wet = target(&take!(play(&[(i, *value)]), continue));
            let off = steady - alike(&anchor, &wet);
            takes.push((at, wet, off));
        }
        takes.sort_by_key(|t| t.0);
        // The position that is heard the most, but for one that lets no voice through.
        let voiced = |t: &&(usize, Heard, f32)| {
            t.1.1.heard.iter().flatten().count() * 3 > anchor.1.heard.iter().flatten().count()
        };
        let far = (takes.iter().filter(voiced)).max_by(|a, b| a.2.total_cmp(&b.2));
        let Some((_, wet, _)) = far else {
            missing.push(knob.name.clone());
            continue;
        };
        let alone = ours(wet, &base);
        let likely = hint(&knob.name);
        let all = [
            RETUNE,
            FLEX,
            HUMANIZE,
            VIBRATO,
            KEEP_VIBRATO,
            FORMANT,
            TRANSPOSE,
            MODE,
            VOICE,
            AMOUNT,
            TRACKING,
        ];
        let trial = |of: usize| {
            // Every other position is enough to tell which one it is.
            let few = if grid(of).len() > 4 { 2 } else { 1 };
            let tries: Vec<_> = (grid(of).iter().step_by(few))
                .map(|&v| {
                    let mut params = base;
                    params[of] = v;
                    if of == VIBRATO {
                        params[KEEP_VIBRATO] = 1.0;
                    }
                    params
                })
                .collect();
            let heard = best(&tries, &|params| ours(wet, params));
            let closer = heard.into_iter().fold(0.0, f32::max) - alone;
            // What it is called breaks a near tie.
            (
                closer,
                closer + if likely == Some(of) { 0.02 } else { 0.0 },
                of,
            )
        };
        let named = likely.map(trial);
        // The one it is called after, where that brings it most of the way; else whichever of ours does best.
        let pick = match named.filter(|n| n.0 > 0.6 * (score - alone).max(0.02)) {
            None => (all.into_iter().map(trial)).max_by(|a, b| a.1.total_cmp(&b.1)),
            sure => sure,
        };
        let Some((_, _, of)) = pick.filter(|p| p.0 > CLOSER.max(0.35 * (score - alone))) else {
            missing.push(knob.name.clone());
            continue;
        };
        let mut points = Vec::new();
        let mut kept = Vec::new();
        let mut sum = 0.0;
        for (at, wet, off) in &takes {
            let (alike, params) = match *off < 0.5 * least {
                true => (ours(wet, &base), base),
                false => search(wet, &base, of),
            };
            sum += alike;
            points.push([positions[*at], params[of]]);
            kept.push([positions[*at], params[KEEP_VIBRATO]]);
        }
        let link = |ours: usize, points: Vec<[f32; 2]>| Link {
            knob: i,
            name: knob.name.clone(),
            ours,
            // One with more steps than were heard goes straight from one to the next.
            stepped: (1..=6).contains(&knob.steps),
            points,
            texts: knob.texts.clone(),
            likeness: sum / takes.len() as f32,
        };
        links.push(link(of, points));
        if of == VIBRATO && kept.iter().any(|k| k[1] != base[KEEP_VIBRATO]) {
            links.push(link(KEEP_VIBRATO, kept));
        }
    }
    let mut map = Map {
        plugin: plugin.to_owned(),
        base,
        links,
        missing,
        likeness: 0.0,
    };

    // Several knobs at once, where none was measured.
    let mut report = Report::default();
    let mut seed = 0x1234_5677u32;
    let mut random = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as f32 / u32::MAX as f32
    };
    let mut turned: Vec<usize> = map.links.iter().map(|l| l.knob).collect();
    turned.sort_unstable();
    turned.dedup();
    for n in 0..CHECKS {
        progress("Prueba", 0.9 + 0.1 * n as f32 / CHECKS as f32);
        if turned.is_empty() {
            break;
        }
        let mut moved: Vec<(usize, f32)> = Vec::new();
        for _ in 0..1 + n % 4 {
            let i = turned[(random() * (turned.len() - 1) as f32).round() as usize];
            if moved.iter().all(|m| m.0 != i) {
                let steps = listed[i].steps;
                let value = match steps {
                    0 => random(),
                    n => (random() * n as f32).round() / n as f32,
                };
                moved.push((i, value));
            }
        }
        let wet = target(&take!(play(&moved), continue));
        let mut values: Vec<f32> = listed.iter().map(|k| k.value).collect();
        for &(i, value) in &moved {
            values[i] = value;
        }
        report.map.push(ours(&wet, &map.params(&values)));
        report.untouched.push(alike(&wet, &anchor));
        let names: Vec<String> = (moved.iter())
            .map(|(i, v)| format!("{} {v:.2}", listed[*i].name))
            .collect();
        report.notes.push(names.join(", "));
    }
    map.likeness = match report.map.len() {
        0 => score,
        n => report.map.iter().sum::<f32>() / n as f32,
    };
    Some((map, report))
}

#[cfg(test)]
mod tests {
    use super::*;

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
