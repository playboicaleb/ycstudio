//! A corrector with knobs of its own kind, mapped: which of ours each is, and an honest percentage.

use honeydew_audio::autotune::*;
use honeydew_audio::autotune_fit::corrected;
use honeydew_audio::autotune_map::{Listed, Map, RATE, make, melody};

fn knob(name: &str, value: f32, texts: &[&str]) -> Listed {
    Listed {
        name: name.into(),
        value,
        steps: texts.len().saturating_sub(1) as u32,
        texts: texts.iter().map(|t| (*t).to_owned()).collect(),
        skip: false,
    }
}

const NOTES_12: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

fn listed() -> Vec<Listed> {
    vec![
        knob("Key", 0.0, &NOTES_12),
        // One whose name says nothing here: it is the major pentatonic.
        knob("Scale", 0.5, &["Major", "Chromatic", "Five Tones"]),
        knob("Retune Speed", 0.75, &[]),
        knob("Humanize", 0.0, &[]),
        knob("Detune", 0.5, &[]),
        knob("Shape", 0.0, &["None", "Sine"]),
        knob("Depth", 0.4, &[]),
        knob("Warmth", 0.0, &[]),
        knob("Transpose", 0.5, &[]),
        // Takes Transpose away, and is earlier.
        knob("Old Engine", 0.0, &["Off", "On"]),
    ]
}

/// The corrector itself: how it takes its notes is Auto-Tune's.
fn ours(values: &[f32]) -> [f32; PARAMS] {
    let five = SCALES.iter().position(|s| *s == "Major Pentatonic");
    let scale = [1, 0, five.unwrap()][(2.0 * values[1]).round() as usize];
    let mut p = DEFAULTS;
    p[NOTES] = 1.0;
    p[KEY] = values[0];
    p[SCALE] = scale as f32 / 23.0;
    p[RETUNE] = 0.8 * (1.0 - values[2]);
    p[HUMANIZE] = values[3];
    p[DETUNE] = values[4];
    p[MADE_DEPTH] = values[5] * values[6];
    p[TRANSPOSE] = if values[9] > 0.5 { 0.5 } else { values[8] };
    (p[MADE_DELAY], p[MADE_RAMP]) = (0.2, 0.2);
    p
}

fn mapped(works: bool) -> Option<(Map, honeydew_audio::autotune_map::Report)> {
    let voice = melody();
    let listed = listed();
    let mut play = |moved: &[(usize, f32)]| {
        let mut values: Vec<f32> = listed.iter().map(|k| k.value).collect();
        for &(i, value) in moved {
            values[i] = value;
        }
        let mut out = match works {
            true => corrected([&voice, &voice], &ours(&values), RATE),
            false => [voice.clone(), voice.clone()],
        };
        // None of ours does this one, and it is late.
        let late = if values[9] > 0.5 { 40 } else { 2_640 };
        for side in &mut out {
            let drive = 1.0 + 30.0 * values[7];
            side.iter_mut()
                .for_each(|x| *x = (*x * drive).tanh() / drive);
            side.splice(0..0, std::iter::repeat_n(0.0, late));
            side.truncate(voice.len());
        }
        Ok(out)
    };
    make("Tuner", &listed, &mut play, &mut |_, _| {})
}

#[test]
fn each_knob_is_told_and_what_it_cannot_do_counts() {
    let (map, report) = mapped(true).unwrap();
    for link in &map.links {
        println!(
            "{} -> {} {:?} {:?}",
            link.name, link.ours, link.points, link.behind
        );
    }
    println!(
        "{:?} {}\n{}",
        map.missing,
        map.likeness,
        report.notes.join("\n")
    );
    let of = |name: &str| -> Vec<usize> {
        (map.links.iter().filter(|l| l.name == name))
            .map(|l| l.ours)
            .collect()
    };
    assert_eq!(of("Key"), [KEY]);
    assert_eq!(of("Scale"), [SCALE]);
    assert_eq!(of("Retune Speed")[0], RETUNE);
    assert_eq!(of("Detune")[0], DETUNE);
    assert!(of("Depth").contains(&MADE_DEPTH), "behind Shape");
    assert_eq!(map.base[NOTES], 1.0);
    let transpose = map.links.iter().find(|l| l.ours == TRANSPOSE).unwrap();
    assert_eq!((transpose.knob, &transpose.shut[..]), (8, &[(9, 1.0)][..]));
    assert!(
        map.strict && (0.6..1.0).contains(&map.likeness),
        "{}",
        map.likeness
    );
    // An unnamed scale is told by its notes.
    let mut values: Vec<f32> = listed().iter().map(|k| k.value).collect();
    values[1] = 1.0;
    assert_eq!(map.params(&values)[SCALE], ours(&values)[SCALE]);
}

#[test]
fn a_corrector_that_lets_the_voice_through_has_no_map() {
    assert!(mapped(false).is_none());
}
