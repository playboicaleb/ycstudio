//! The map of a plugin, by what it is: an instrument's is [`honeydew_audio::automap`]'s, a pitch corrector's our
//! Autotune's settings for each of its own ([`honeydew_audio::autotune_map`]).

use std::collections::BTreeSet;

use honeydew_audio::automap::Map;
use honeydew_audio::automap_make::{
    self, Ask, Audio, Clean, Fail, Listed, Manner, Preset, Report, Stage,
};
use honeydew_audio::autotune_map;
use honeydew_audio::echomap;
use honeydew_audio::eqmap::{self, Feed};
use honeydew_audio::levelmap;

use crate::remote::{About, Remote};

/// What a finished map is.
#[derive(Clone, Debug)]
pub struct Mapped {
    /// The module's data.
    pub data: Vec<u8>,
    /// How alike it is at settings that were not measured, 0 to 1.
    pub likeness: f32,
    /// How alike the plugin is to itself there: no map gets over it.
    pub itself: f32,
    /// How alike it would be with no knob mapped.
    pub untouched: f32,
    /// How many knobs it has, and what the user is told besides.
    pub knobs: usize,
    /// How alike each preset it was given is ([`Report::presets`]).
    pub presets: Vec<Option<(f32, f32)>>,
    /// It is the map there was, that learned more.
    pub trained: bool,
    pub notes: Vec<String>,
    /// What was tried, for who works on this.
    pub log: Vec<String>,
}

/// What there is to learn besides the plugin itself.
#[derive(Clone, Debug, Default)]
pub struct Lesson {
    /// The keys each of [`Open::presets`](crate::remote::Open::presets) is played on, the most played first.
    pub keys: Vec<Vec<u8>>,
    /// The map there is, which the plugin was opened to stand as: it learns the presets and goes on practising.
    pub known: Option<Vec<u8>>,
}

/// Maps the plugin `remote` plays. The error is for the user.
pub fn map(
    name: &str,
    lesson: &Lesson,
    remote: &mut Remote,
    about: &About,
    tell: &dyn Fn(&str, f32),
) -> Result<Mapped, String> {
    let listed = &about.listed;
    let mapped = match about.instrument {
        true => {
            let mut keys = lesson.keys.iter().cloned();
            let presets = about.presets.iter().map(|values| Preset {
                values: values.clone(),
                keys: keys.next().unwrap_or_default(),
            });
            let presets: Vec<Preset> = presets.collect();
            let known = lesson.known.as_deref().and_then(teachable);
            instrument(
                name,
                (listed, &presets, known),
                &mut |ask| remote.take(ask),
                tell,
            )
        }
        false if autotune_map::corrects(listed) => {
            let made = corrector(name, listed, &mut |ask| remote.take(ask), tell);
            Some(made.ok_or(
                "No le está haciendo nada a la voz. Ponle una corrección que se note y prueba otra vez.",
            )?)
        }
        false => {
            let play = &mut |ask| remote.take(ask);
            // An equalizer's bands may move with the level too, and it maps them as such.
            let levels = !eqmap::has_bands(listed) && levelmap::levels(&mut through(play));
            // One that stands idle (a threshold all the way up) shows what it is only when turned.
            let first = match levels {
                true => leveler(name, listed, play, tell),
                false => equalizer(name, listed, play, tell),
            };
            // A tail or a curve looks like something else too, and the copy that is most alike tells what it is.
            let made = match first {
                Ok(made) if !levels || made.likeness >= SURE => Ok(made),
                Err(why) if why.is_empty() => Err(why),
                first => {
                    let echo = echoer(name, listed, play, tell);
                    let idle = !levels && levelmap::may_level(listed, &mut through(play));
                    let first = match idle {
                        true => leveler(name, listed, play, tell).or(first),
                        false => first,
                    };
                    match (echo, first) {
                        (Ok(a), Ok(b)) if b.likeness > a.likeness => Ok(b),
                        (Ok(a), _) | (_, Ok(a)) => Ok(a),
                        // It is one, though the copy is no good.
                        (Err(own), _) if !levels && own.starts_with("Es ") => Err(own),
                        (_, Err(why)) => Err(why),
                    }
                }
            };
            Some(made.map_err(|why| match why.is_empty() {
                true => "El plugin se cierra al mover sus perillas".to_owned(),
                false => format!(
                    "{}{why}. Por ahora solo sé mapear instrumentos, correctores de voz, ecualizadores, compresores, reverbs, delays y saturadores, así que no hice una copia que sonaría mal.",
                    match why.starts_with("Es ") {
                        true => String::new(),
                        false => format!("{}. ", sort(&about.features)),
                    }
                ),
            })?)
        }
    };
    let mut mapped =
        mapped.ok_or("No suena, o su voz no se oye. Ponlo como te gusta y prueba otra vez.")?;
    if !remote.harmful.is_empty() {
        let names: Vec<&str> = (remote.harmful.iter())
            .map(|&i| listed[i].name.as_str())
            .collect();
        (mapped.notes).push(format!("Sin {}: cierra el plugin", names.join(", ")));
    }
    Ok(mapped)
}

/// A leveler's map this alike is one: nothing else is tried.
const SURE: f32 = 0.7;

/// What an effect of `features` is, for the user.
fn sort(features: &[String]) -> &'static str {
    let of = |word: &str| features.iter().any(|f| f.to_lowercase().contains(word));
    [
        ("eq", "Es un ecualizador"),
        ("dynamics", "Es un compresor o algo parecido"),
        ("compressor", "Es un compresor"),
        ("reverb", "Es una reverb"),
        ("delay", "Es un delay"),
        ("distortion", "Es una distorsión"),
        ("modulation", "Es un efecto de modulación"),
    ]
    .into_iter()
    .find(|(word, _)| of(word))
    .map_or("Es un efecto de otro tipo", |(_, what)| what)
}

/// How long an equalizer's knobs take to arrive, at most, and how long it is heard, in frames.
const SETTLE: usize = 4096;
const CLICK: usize = 16_384;

type Play<'a> = dyn FnMut(Ask) -> Result<Audio, Fail> + 'a;

/// The map in `data`, if it can go on learning: one made before that has not what it takes.
pub fn teachable(data: &[u8]) -> Option<Map> {
    Map::read(data).filter(|map| map.shift > 0.0)
}

fn instrument(
    name: &str,
    (listed, presets, known): (&[Listed], &[Preset], Option<Map>),
    play: &mut Play,
    tell: &dyn Fn(&str, f32),
) -> Option<Mapped> {
    let mut said = |stage, done| match stage {
        Stage::Listening => tell("buscando qué perillas suenan", 0.3 * done),
        Stage::Measuring => tell("grabando cada perilla", 0.3 + 0.2 * done),
        Stage::Presets => tell("grabando los presets de tu canción", 0.5 + 0.1 * done),
        Stage::Practicing => tell("practicando donde se parece menos", 0.6 + 0.3 * done),
        Stage::Checking => tell("comprobando el parecido", 0.9 + 0.1 * done),
    };
    // One whose sound is no longer the map's, or whose knobs are others now, is mapped anew.
    let known = known.filter(|map| {
        (map.knobs.iter())
            .all(|k| (listed.get(k.param as usize)).is_some_and(|now| now.name == k.name))
    });
    let more = known.and_then(|map| automap_make::train(map, presets, play, &mut said));
    let trained = more.is_some();
    let (map, report): (Map, Report) = match more {
        Some(more) => more,
        None => automap_make::make(name, listed, presets, play, &mut said)?,
    };
    let mut log: Vec<String> = (report.notes.iter().zip(&report.map))
        .zip(report.itself.iter().zip(&report.untouched))
        .map(|((note, ours), (itself, still))| {
            format!("{ours:.2} (itself {itself:.2}, untouched {still:.2}) {note}")
        })
        .collect();
    for of in &report.presets {
        log.push(match of {
            Some((knobs, now)) => format!("preset: {knobs:.2} by its knobs, {now:.2} recorded"),
            None => "preset: not learned".into(),
        });
    }
    Some(Mapped {
        data: map.write(),
        likeness: map.likeness,
        itself: automap_make::mean(&report.itself),
        untouched: automap_make::mean(&report.untouched),
        knobs: map.knobs.len(),
        notes: vec![match report.heard {
            (0, _) => {
                "No tiene perillas que se puedan mover desde aquí: la copia toca solo este sonido"
                    .into()
            }
            (heard, all) => format!("Suenan {heard} de sus {all} perillas"),
        }],
        log,
        presets: report.presets,
        trained,
    })
}

/// An effect's takes.
fn through<'a>(
    play: &'a mut Play,
) -> impl FnMut(&[(usize, f32)], Feed) -> Result<Audio, Fail> + 'a {
    |moved, feed| {
        play(Ask {
            state: 0,
            feed,
            clean: Clean::Knobs,
            manner: Manner::default(),
            moved: moved.iter().map(|&(i, v)| (i, f64::from(v))).collect(),
            key: 0,
            velocity: 0,
            hold: SETTLE,
            length: CLICK,
        })
    }
}

/// Names the folder where all that was heard is written, for who works on this: an effect that is only on the owner's
/// Mac is gone on with from there.
const KEEPS: &str = "YCMAP_KEEP";

type Kept = (Vec<(usize, f32)>, Feed, Result<Audio, Fail>);

/// Writes the takes (`takes.json`, and each side of each, 32 bit floats) and the notes.
fn keep(listed: &[Listed], report: &eqmap::Report, takes: &[Kept]) {
    let Some(folder) = std::env::var_os(KEEPS) else {
        return;
    };
    let folder = std::path::PathBuf::from(folder);
    let write = || -> std::io::Result<()> {
        std::fs::create_dir_all(&folder)?;
        let index: Vec<_> = takes.iter().map(|t| (&t.0, t.1, t.2.is_ok())).collect();
        std::fs::write(
            folder.join("takes.json"),
            serde_json::to_vec(&(listed, index))?,
        )?;
        let notes = [&report.notes[..], &report.left].concat().join("\n");
        std::fs::write(folder.join("notes.txt"), notes)?;
        for (i, take) in takes.iter().enumerate() {
            for (side, take) in take.2.iter().flat_map(|t| t.iter().enumerate()) {
                let bytes: Vec<u8> = take.iter().flat_map(|x| x.to_le_bytes()).collect();
                std::fs::write(folder.join(format!("{i}.{side}.f32")), bytes)?;
            }
        }
        Ok(())
    };
    if let Err(why) = write() {
        eprintln!("{}: {why}", folder.display());
    }
}

/// A compressor, a gate or a de-esser.
fn leveler(
    name: &str,
    listed: &[Listed],
    play: &mut Play,
    tell: &dyn Fn(&str, f32),
) -> Result<Mapped, String> {
    let mut report = eqmap::Report::default();
    let keeps = std::env::var_os(KEEPS).is_some();
    let mut takes = Vec::new();
    let mut play = through(play);
    let mut kept = |moved: &[(usize, f32)], feed: Feed| {
        let take = play(moved, feed);
        if keeps {
            takes.push((moved.to_vec(), feed, take.clone()));
        }
        take
    };
    let map = levelmap::make(
        name,
        listed,
        &mut kept,
        &mut |what, done| tell(what, done),
        &mut report,
    );
    keep(listed, &report, &takes);
    if keeps {
        eprintln!("{}\n{}", report.notes.join("\n"), report.left.join("\n"));
    }
    let map = map?;
    if map.likeness < levelmap::LEAST_ALIKE {
        return Err(format!(
            "Cambia con lo fuerte que entra, y la copia solo haría el {:.0}% de lo que hace",
            100.0 * map.likeness
        ));
    }
    Ok(Mapped {
        likeness: map.likeness,
        itself: 1.0,
        untouched: 0.0,
        knobs: map.links.len(),
        notes: std::iter::once("Compresor, puerta o de-esser".to_owned())
            .chain((!map.missing.is_empty()).then(|| format!("Sin {}", map.missing.join(", "))))
            .collect(),
        log: [report.notes, report.left].concat(),
        presets: Vec::new(),
        trained: false,
        data: map.write().ok_or_else(String::new)?,
    })
}

/// A reverb, a delay or a saturator.
fn echoer(
    name: &str,
    listed: &[Listed],
    play: &mut Play,
    tell: &dyn Fn(&str, f32),
) -> Result<Mapped, String> {
    let mut report = eqmap::Report::default();
    let made = echomap::make(
        name,
        listed,
        &mut through(play),
        &mut |what, done| tell(what, done),
        &mut report,
    );
    let log = [report.notes, report.left].concat();
    let map = made.inspect_err(|why| {
        if std::env::var_os(KEEPS).is_some() {
            eprintln!("{why}\n{}", log.join("\n"));
        }
    })?;
    Ok(Mapped {
        likeness: map.likeness,
        itself: 1.0,
        untouched: 0.0,
        knobs: map.turning().count(),
        notes: std::iter::once(match map.curve.is_empty() {
            true => "Reverb o delay".to_owned(),
            false => "Saturador".to_owned(),
        })
        .chain((!map.missing.is_empty()).then(|| format!("Sin {}", map.missing.join(", "))))
        .collect(),
        log,
        presets: Vec::new(),
        trained: false,
        data: map.write().ok_or_else(String::new)?,
    })
}

fn equalizer(
    name: &str,
    listed: &[Listed],
    play: &mut Play,
    tell: &dyn Fn(&str, f32),
) -> Result<Mapped, String> {
    let (map, report) = eqmap::make(name, listed, &mut through(play), &mut |what, done| {
        tell(what, done)
    })?;
    let log = (report.notes.iter().zip(&report.map).zip(&report.untouched))
        .map(|((note, ours), still)| {
            format!("{ours:.2} (itself 1.00, untouched {still:.2}) {note}")
        })
        .chain(report.left.iter().map(|why| format!("left out: {why}")));
    Ok(Mapped {
        likeness: map.likeness,
        itself: 1.0,
        untouched: automap_make::mean(&report.untouched),
        knobs: map.knobs.len(),
        notes: std::iter::once(match map.bands.len() {
            1 => "Ecualizador con 1 banda".to_owned(),
            n => format!("Ecualizador con {n} bandas"),
        })
        .chain((!map.missing.is_empty()).then(|| format!("Sin {}", map.missing.join(", "))))
        .collect(),
        log: log.collect(),
        presets: Vec::new(),
        trained: false,
        data: map.write().ok_or_else(String::new)?,
    })
}

fn corrector(
    name: &str,
    listed: &[Listed],
    play: &mut Play,
    tell: &dyn Fn(&str, f32),
) -> Option<Mapped> {
    let ask = |clean, moved: &[(usize, f32)]| Ask {
        state: 0,
        feed: Feed::Voice,
        clean,
        manner: Manner::default(),
        moved: moved.iter().map(|&(i, v)| (i, f64::from(v))).collect(),
        key: 0,
        velocity: 0,
        hold: 0,
        length: 0,
    };
    // A knob can leave it letting the voice through until its state is loaded again (Auto-Tune's "Target Notes via
    // MIDI"), and every take after it would say that the copy is perfect. One that even so is not the same twice is
    // opened anew for each take, if that is quick.
    let mut twice = |clean| -> Option<(bool, f64)> {
        let first = play(ask(clean, &[])).ok()?;
        let from = std::time::Instant::now();
        let second = play(ask(clean, &[])).ok()?;
        Some((first == second, from.elapsed().as_secs_f64()))
    };
    let clean = match twice(Clean::State)? {
        (true, _) => Clean::State,
        (false, _) => match twice(Clean::Instance) {
            Some((true, seconds)) if seconds < 4.0 => Clean::Instance,
            _ => Clean::State,
        },
    };
    let mut through = |moved: &[(usize, f32)]| play(ask(clean, moved));
    let (map, report) = autotune_map::make(name, listed, &mut through, &mut |what, done| {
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
        itself: report.itself,
        // A copy that lets the voice through is this share's zero.
        untouched: 0.0,
        knobs: knobs.len(),
        notes,
        data: [autotune_map::MAGIC, &serde_json::to_vec(&map).ok()?].concat(),
        log: report.notes,
        presets: Vec::new(),
        trained: false,
    })
}
