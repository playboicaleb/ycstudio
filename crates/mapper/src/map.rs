//! The map of a plugin, by what it is: an instrument's is [`honeydew_audio::automap`]'s, a pitch corrector's our
//! Autotune's settings for each of its own ([`honeydew_audio::autotune_map`]).

use std::collections::BTreeSet;

use honeydew_audio::automap_make::{self, Ask, Audio, Clean, Fail, Listed, Manner, Stage};
use honeydew_audio::autotune_map;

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
    pub notes: Vec<String>,
    /// What was tried, for who works on this.
    pub log: Vec<String>,
}

/// Maps the plugin `remote` plays. The error is for the user.
pub fn map(
    name: &str,
    remote: &mut Remote,
    about: &About,
    tell: &dyn Fn(&str, f32),
) -> Result<Mapped, String> {
    let listed = &about.listed;
    if !about.instrument && !autotune_map::corrects(listed) {
        return Err(format!(
            "{}. Por ahora solo sé mapear instrumentos y correctores de voz, así que no hice una copia que sonaría mal.",
            sort(&about.features)
        ));
    }
    let mapped = match about.instrument {
        true => instrument(name, listed, &mut |ask| remote.take(ask), tell),
        false => corrector(name, listed, &mut |ask| remote.take(ask), tell),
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

type Play<'a> = dyn FnMut(Ask) -> Result<Audio, Fail> + 'a;

fn instrument(
    name: &str,
    listed: &[Listed],
    play: &mut Play,
    tell: &dyn Fn(&str, f32),
) -> Option<Mapped> {
    let (map, report) = automap_make::make(name, listed, play, &mut |stage, done| match stage {
        Stage::Listening => tell("buscando qué perillas suenan", 0.3 * done),
        Stage::Measuring => tell("grabando cada perilla", 0.3 + 0.6 * done),
        Stage::Checking => tell("comprobando el parecido", 0.9 + 0.1 * done),
    })?;
    let log = (report.notes.iter().zip(&report.map))
        .zip(report.itself.iter().zip(&report.untouched))
        .map(|((note, ours), (itself, still))| {
            format!("{ours:.2} (itself {itself:.2}, untouched {still:.2}) {note}")
        });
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
        log: log.collect(),
    })
}

fn corrector(
    name: &str,
    listed: &[Listed],
    play: &mut Play,
    tell: &dyn Fn(&str, f32),
) -> Option<Mapped> {
    let mut through = |moved: &[(usize, f32)]| {
        play(Ask {
            clean: Clean::Knobs,
            manner: Manner::default(),
            moved: moved.iter().map(|&(i, v)| (i, f64::from(v))).collect(),
            key: 0,
            velocity: 0,
            hold: 0,
            length: 0,
        })
    };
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
        itself: 1.0,
        untouched: automap_make::mean(&report.untouched),
        knobs: knobs.len(),
        notes,
        data: [autotune_map::MAGIC, &serde_json::to_vec(&map).ok()?].concat(),
        log: report.notes,
    })
}
