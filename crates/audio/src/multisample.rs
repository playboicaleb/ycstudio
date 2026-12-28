//! An instrument's sound from a recording of its notes (YC Studio's own): each note cut out of one long render, its
//! sustain looped, its level and release measured, and all of them written as an SFZ of Ogg Vorbis samples, which the
//! SoundFont Player plays wherever the instrument itself cannot run. [`likeness`] says how close two sounds are.
//!
//! The render plays every [`Layer`] of every key in turn, one a slot ([`Slots`]): held for `hold`, then let go for
//! `tail`.

use std::fmt::Write;

use crate::ogg_writer::OggEncoder;
use crate::slicer::fft;

/// How the notes lie in the render, in frames.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slots {
    /// From one note's start to the next one's.
    pub length: f64,
    /// From a note's start to its end.
    pub hold: f64,
    pub rate: u32,
}

/// One note of the render: its key and MIDI velocity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Note {
    pub key: u8,
    pub velocity: u8,
}

/// One note cut out and ready to play.
#[derive(Clone, Debug, PartialEq)]
pub struct Zone {
    pub note: Note,
    /// Its audio, left and right, its peak at [`PEAK`].
    pub audio: [Vec<f32>; 2],
    /// What brings `audio` back to its own level.
    pub level: f32,
    /// The loop's first frame and the one after its last, where the sound holds.
    pub looped: Option<(usize, usize)>,
    /// The release's length, s, as `ampeg_release` counts it.
    pub release: f32,
}

/// The peak a zone's audio is stored at.
const PEAK: f32 = 0.9;
/// Quieter than this a slot is silent, and a zone's end is reached.
const SILENCE: f32 = 2e-4;
/// `ampeg_release` counts to −78 dB.
const RELEASE_DB: f32 = 78.0;

fn rms(x: &[f32]) -> f32 {
    let sum: f64 = x.iter().map(|&x| f64::from(x) * f64::from(x)).sum();
    (sum / x.len().max(1) as f64).sqrt() as f32
}

fn peak(audio: [&[f32]; 2]) -> f32 {
    let all = audio.into_iter().flatten();
    all.fold(0.0, |peak, x| peak.max(x.abs()))
}

/// The notes `notes` cut out of `render` (left, right), in their order; a silent one is left out.
pub fn cut(render: [&[f32]; 2], notes: &[Note], slots: Slots) -> Vec<Zone> {
    let frames = render[0].len().min(render[1].len());
    let slot = |i: usize| {
        let at = |i: usize| ((i as f64 * slots.length).round() as usize).min(frames);
        render.map(|side| &side[at(i)..at(i + 1)])
    };
    // What every note starts late by, the plugin's own latency, goes; what one starts later than another stays.
    let onset = |i: usize| {
        let [l, r] = slot(i);
        (l.iter().zip(r)).position(|(l, r)| l.abs().max(r.abs()) > SILENCE)
    };
    let late = (0..notes.len()).filter_map(onset).min().unwrap_or(0);
    let hold = slots.hold.round() as usize;
    (notes.iter().enumerate())
        .filter_map(|(i, &note)| {
            onset(i)?;
            let audio = slot(i).map(|side| side[late.min(side.len())..].to_vec());
            Some(zone(note, audio, hold, slots.rate))
        })
        .collect()
}

fn zone(note: Note, mut audio: [Vec<f32>; 2], hold: usize, rate: u32) -> Zone {
    let hold = hold.min(audio[0].len());
    let release = release([&audio[0], &audio[1]], hold, rate);
    let looped = find_loop(&mut audio, hold, rate);
    let end = match looped {
        Some((_, end)) => end + 64,
        None => {
            let loud = |side: &Vec<f32>| side.iter().rposition(|x| x.abs() > SILENCE);
            audio.iter().filter_map(loud).max().map_or(0, |at| at + 1)
        }
    };
    let fade = (rate as usize / 100).min(end);
    for side in &mut audio {
        side.truncate(end);
        if looped.is_none() {
            let from = side.len().saturating_sub(fade);
            for (i, x) in side[from..].iter_mut().enumerate() {
                *x *= 1.0 - (i + 1) as f32 / fade as f32;
            }
        }
    }
    let level = peak([&audio[0], &audio[1]]).max(f32::MIN_POSITIVE) / PEAK;
    audio.iter_mut().flatten().for_each(|x| *x /= level);
    Zone {
        note,
        audio,
        level,
        looped,
        release,
    }
}

/// The release from frame `hold` on, by when it has fallen 60 dB; 0.3 s for a note that was over by then.
fn release(audio: [&[f32]; 2], hold: usize, rate: u32) -> f32 {
    let step = rate as usize / 100;
    let level = |from: usize| -> f32 {
        let to = (from + step).min(audio[0].len());
        rms(&audio[0][from.min(to)..to]).max(rms(&audio[1][from.min(to)..to]))
    };
    let start = level(hold.saturating_sub(step));
    if start < SILENCE {
        return 0.3;
    }
    let blocks = (audio[0].len() - hold) / step;
    let fell = (0..blocks).find(|b| level(hold + b * step) < start * 1e-3);
    // Still sounding at the end of the slot: on at the pace it fell so far.
    let (blocks, db) = match fell {
        Some(b) => (b + 1, 60.0),
        None if blocks > 1 => {
            let last = level(hold + (blocks - 1) * step).max(SILENCE * 1e-2);
            (blocks, (20.0 * (start / last).log10()).max(6.0))
        }
        None => (1, 60.0),
    };
    (blocks as f32 * 0.01 * RELEASE_DB / db).clamp(0.01, 20.0)
}

/// Where a note that holds its level loops, its end crossfaded into its start; `None` for one that dies away.
pub(crate) fn find_loop(
    audio: &mut [Vec<f32>; 2],
    hold: usize,
    rate: u32,
) -> Option<(usize, usize)> {
    let window = rate as usize / 25;
    // Too short a hold to tell.
    if hold < 12 * window {
        return None;
    }
    let level = |from: usize, to: usize| rms(&audio[0][from..to]).max(rms(&audio[1][from..to]));
    let (middle, last) = (level(hold / 2, hold * 5 / 8), level(hold * 7 / 8, hold));
    if last < SILENCE || last < 0.7 * middle {
        return None;
    }
    let end = hold - window / 8;
    let (first, latest) = (hold / 3, end - 5 * window);
    // How alike the audio before `at` and before the end are, every `skip`th frame of it.
    let alike = |at: usize, skip: usize| -> f64 {
        let (mut ab, mut aa, mut bb) = (0.0f64, 0.0f64, 0.0f64);
        for side in audio.iter() {
            for i in (0..window).step_by(skip) {
                let (a, b) = (side[at - 1 - i], side[end - 1 - i]);
                ab += f64::from(a) * f64::from(b);
                aa += f64::from(a) * f64::from(a);
                bb += f64::from(b) * f64::from(b);
            }
        }
        ab / (aa * bb).sqrt().max(f64::MIN_POSITIVE)
    };
    let best = |range: std::ops::RangeInclusive<usize>, step: usize, skip: usize| {
        (range.step_by(step))
            .map(|at| (alike(at, skip), at))
            .max_by(|a, b| a.0.total_cmp(&b.0))
    };
    let (_, coarse) = best(first..=latest, 6, 8)?;
    let (likeness, start) = best(coarse - 6..=coarse + 6, 1, 1)?;
    // Alike sounds add up as they are; unlike ones by their power.
    let fade = window / 2;
    for side in audio.iter_mut() {
        for i in 0..fade {
            let t = (i + 1) as f32 / fade as f32;
            let (a, b) = match likeness > 0.6 {
                true => (1.0 - t, t),
                false => ((1.0 - t).sqrt(), t.sqrt()),
            };
            side[end - fade + i] = a * side[end - fade + i] + b * side[start - fade + i];
        }
        // What an interpolator reads past the end.
        for i in 0..64.min(side.len() - end) {
            side[end + i] = side[start + i];
        }
    }
    Some((start, end))
}

/// The instrument of `zones`, its samples in the folder `folder` beside it: the SFZ's text, and each sample's file name
/// and Ogg Vorbis bytes. Each zone plays up to halfway to its neighbours in key and velocity, at the level it was
/// recorded at.
pub fn instrument(folder: &str, zones: &[Zone], rate: u32) -> (String, Vec<(String, Vec<u8>)>) {
    let mut files = Vec::new();
    let text = regions(zones, |zone| {
        let name = format!("{:03} v{:03}.ogg", zone.note.key, zone.note.velocity);
        let mut ogg = OggEncoder::new(rate, true);
        ogg.push(&zone.audio);
        files.push((name.clone(), ogg.finish()));
        (None, format!("{folder}/{name}"))
    });
    (text, files)
}

/// The instrument of `zones` with all its samples in one Ogg Vorbis file, `sample` in its SFZ: the SFZ's text and the
/// file. A bank's presets are one file to upload and to fetch each.
pub fn instrument_in_one(sample: &str, zones: &[Zone], rate: u32) -> (String, Vec<u8>) {
    let mut ogg = OggEncoder::new(rate, true);
    let mut at = 0;
    let text = regions(zones, |zone| {
        let from = at;
        ogg.push(&zone.audio);
        ogg.push(&[vec![0.0; BETWEEN], vec![0.0; BETWEEN]]);
        at += zone.audio[0].len() + BETWEEN;
        (Some(from), sample.to_owned())
    });
    (text, ogg.finish())
}

/// The silence between two samples of one file, so that the codec spreads none into the next.
const BETWEEN: usize = 4096;

/// The SFZ of `zones`; `place` keeps each one's sample and says where it is: its first frame, when others share its
/// file, and the file.
fn regions(zones: &[Zone], mut place: impl FnMut(&Zone) -> (Option<usize>, String)) -> String {
    let mut text = String::from("// YC Studio: an instrument recorded key by key.\n");
    let mut keys: Vec<u8> = zones.iter().map(|z| z.note.key).collect();
    keys.sort_unstable();
    keys.dedup();
    for (i, &key) in keys.iter().enumerate() {
        let halfway = |a: u8, b: u8| ((u16::from(a) + u16::from(b)) / 2) as u8;
        let low = if i == 0 {
            0
        } else {
            halfway(keys[i - 1], key) + 1
        };
        let high = keys.get(i + 1).map_or(127, |&next| halfway(key, next));
        let mut layers: Vec<&Zone> = zones.iter().filter(|z| z.note.key == key).collect();
        layers.sort_by_key(|z| z.note.velocity);
        let (soft, loud) = (layers[0], layers[layers.len() - 1]);
        // How much the velocity moves the level, from the softest layer against the loudest: the player's own
        // velocity curve then goes on between the layers.
        let square = |z: &Zone| (f32::from(z.note.velocity) / 127.0).powi(2);
        let track = match layers.len() {
            1 => 1.0,
            _ => {
                let ratio = soft.level / loud.level;
                ((square(loud) - ratio * square(loud)) / (square(loud) - square(soft)).max(1e-3))
                    .clamp(0.0, 1.0)
            }
        };
        for (l, zone) in layers.iter().enumerate() {
            let velocity = zone.note.velocity;
            let from = match l {
                0 => 1,
                _ => halfway(layers[l - 1].note.velocity, velocity) + 1,
            };
            let to = (layers.get(l + 1)).map_or(127, |n| halfway(velocity, n.note.velocity));
            let played = 1.0 - track * (1.0 - square(zone));
            let volume = 20.0 * (zone.level / played.max(1e-3)).log10();
            let (shared, sample) = place(zone);
            let first = shared.unwrap_or(0);
            let _ = write!(
                text,
                "<region> lokey={low} hikey={high} pitch_keycenter={key} lovel={from} hivel={to} \
                 amp_veltrack={:.1} volume={:.2} ampeg_release={:.3}",
                100.0 * track,
                volume.clamp(-144.0, 6.0),
                zone.release
            );
            if shared.is_some() {
                let last = first + zone.audio[0].len() - 1;
                let _ = write!(text, " offset={first} end={last}");
            }
            if let Some((start, end)) = zone.looped {
                let _ = write!(
                    text,
                    " loop_mode=loop_continuous loop_start={} loop_end={}",
                    first + start,
                    first + end - 1
                );
            }
            let _ = writeln!(text, " sample={sample}");
        }
    }
    text
}

/// The instrument `text` ([`instrument`]) with only the samples `notes` (key, velocity) play, over the whole keyboard
/// and every velocity, `from` put before each sample's path: what a song needs of it, light enough for a phone.
pub fn only(text: &str, notes: &[(u8, u8)], from: &str) -> String {
    let value = |line: &str, name: &str| -> Option<u8> {
        let rest = line.split_once(&format!(" {name}="))?.1;
        rest.split(' ').next()?.parse().ok()
    };
    let region = |line| {
        let [low, high, key] = ["lokey", "hikey", "pitch_keycenter"].map(|n| value(line, n));
        let [soft, loud] = ["lovel", "hivel"].map(|n| value(line, n));
        Some((line, key?, low?..=high?, soft?..=loud?))
    };
    let mut kept: Vec<_> = (text.lines())
        .filter(|l| l.starts_with("<region>"))
        .filter_map(region)
        .collect();
    if !notes.is_empty() {
        kept.retain(|(_, _, keys, velocities)| {
            (notes.iter()).any(|(k, v)| keys.contains(k) && velocities.contains(&(*v).max(1)))
        });
    }
    let mut keys: Vec<u8> = kept.iter().map(|r| r.1).collect();
    keys.dedup();
    let halfway = |a: u8, b: u8| ((u16::from(a) + u16::from(b)) / 2) as u8;
    let mut out = String::from("// YC Studio: what a song plays of a recorded instrument.\n");
    for (i, (line, key, ..)) in kept.iter().enumerate() {
        let at = keys.iter().position(|k| k == key).unwrap_or(0);
        let low = at.checked_sub(1).map_or(0, |b| halfway(keys[b], *key) + 1);
        let high = keys.get(at + 1).map_or(127, |&next| halfway(*key, next));
        // The layers of a key are in a row, the softest first.
        let first = i == 0 || kept[i - 1].1 != *key;
        let last = kept.get(i + 1).is_none_or(|next| next.1 != *key);
        let soft = match first {
            true => 1,
            false => kept[i - 1].3.end() + 1,
        };
        let loud = if last { 127 } else { *kept[i].3.end() };
        let rest = line
            .split_once(" amp_veltrack=")
            .map_or("", |(_, rest)| rest);
        let rest = rest.replacen(" sample=", &format!(" sample={from}"), 1);
        let _ = writeln!(
            out,
            "<region> lokey={low} hikey={high} pitch_keycenter={key} lovel={soft} hivel={loud} \
             amp_veltrack={rest}"
        );
    }
    out
}

/// The bands [`likeness`] hears in, and its frame.
pub(crate) const BANDS: usize = 32;
const FRAME: usize = 4096;
/// The difference in a band, dB, at which nothing is alike.
const UNLIKE_DB: f64 = 24.0;

/// How alike `a` and `b` sound, 0 to 1: the level of 32 bands from 40 Hz to 16 kHz over time, each frame's difference
/// weighed by how loud the band is in it. Phase, and what is 60 dB under the loudest, does not count.
pub fn likeness(a: [&[f32]; 2], b: [&[f32]; 2], rate: u32) -> f32 {
    bands_alike(&bands(a, rate), &bands(b, rate))
}

/// [`likeness`] of two sounds' [`bands`].
pub(crate) fn bands_alike(a: &[[f64; BANDS]], b: &[[f64; BANDS]]) -> f32 {
    let loudest = (a.iter().chain(b).flatten()).fold(0.0f64, |m, &x| m.max(x));
    if loudest <= 0.0 {
        return 1.0;
    }
    let floor = loudest * 1e-6;
    let (mut off, mut weight) = (0.0, 0.0);
    let quiet = [0.0; BANDS];
    for i in 0..a.len().max(b.len()) {
        let (a, b) = (a.get(i).unwrap_or(&quiet), b.get(i).unwrap_or(&quiet));
        for (&a, &b) in a.iter().zip(b) {
            let (a, b) = (a.max(floor), b.max(floor));
            let loud = 10.0 * (a.max(b) / floor).log10();
            off += loud * ((10.0 * (a / b).log10()).abs() / UNLIKE_DB).min(1.0);
            weight += loud;
        }
    }
    if weight == 0.0 {
        return 1.0;
    }
    (1.0 - off / weight) as f32
}

/// The power of each band, a frame each [`FRAME`] / 2.
pub(crate) fn bands([left, right]: [&[f32]; 2], rate: u32) -> Vec<[f64; BANDS]> {
    let n = left.len().min(right.len());
    let edge = |band: usize| 40.0 * 400f64.powf(band as f64 / BANDS as f64);
    let bin = |hz: f64| hz * FRAME as f64 / f64::from(rate);
    let window = |i: usize| 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / FRAME as f64).cos();
    (0..n.div_ceil(FRAME / 2))
        .map(|frame| {
            let from = frame * FRAME / 2;
            // The left as the real part, the right as the imaginary: the bins k and −k together hold both's power.
            let take = |side: &[f32]| -> Vec<f64> {
                (0..FRAME)
                    .map(|i| side.get(from + i).map_or(0.0, |&x| f64::from(x)) * window(i))
                    .collect()
            };
            let (mut re, mut im) = (take(&left[..n]), take(&right[..n]));
            fft(&mut re, &mut im);
            let power = |k: usize| re[k] * re[k] + im[k] * im[k];
            std::array::from_fn(|band| {
                let low = (bin(edge(band)).round() as usize).max(1);
                let high = (bin(edge(band + 1)).round() as usize).clamp(low + 1, FRAME / 2);
                (low.min(high - 1)..high)
                    .map(|k| power(k) + power(FRAME - k))
                    .sum()
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    const RATE: u32 = 48_000;

    fn slots() -> Slots {
        Slots {
            length: 72_000.0,
            hold: 48_000.0,
            rate: RATE,
        }
    }

    /// A render of `notes`, 100 frames late: a tone at each key's pitch times `level(velocity)`, falling by `decay` a
    /// second and by 60 dB in 0.2 s once let go.
    fn render(notes: &[Note], decay: f64, level: impl Fn(u8) -> f64) -> Vec<f32> {
        let mut out = vec![0.0; notes.len() * 72_000];
        for (note, slot) in notes.iter().zip(out.chunks_mut(72_000)) {
            let hz = 440.0 * 2f64.powf((f64::from(note.key) - 69.0) / 12.0);
            for (i, x) in slot[100..].iter_mut().enumerate() {
                let t = i as f64 / f64::from(RATE);
                let held = decay.powf(t) * 1e-3f64.powf((t - 1.0).max(0.0) / 0.2);
                let tone = (TAU * hz * t).sin() + 0.3 * (TAU * 2.0 * hz * t).sin();
                *x = (0.3 * level(note.velocity) * held * tone) as f32;
            }
        }
        out
    }

    fn note(key: u8, velocity: u8) -> Note {
        Note { key, velocity }
    }

    #[test]
    fn an_instrument_in_one_file_plays_each_note_from_its_place() {
        let notes = [note(57, 100), note(60, 100), note(72, 100)];
        // The last one dies away.
        let mut audio = render(&notes, 1.0, |_| 1.0);
        let dying = render(&notes, 0.05, |_| 1.0);
        audio[144_000..].copy_from_slice(&dying[144_000..]);
        let zones = cut([&audio, &audio], &notes, slots());
        let (text, file) = instrument_in_one("Pad/notas.ogg", &zones, RATE);
        let file = crate::sample::decode_with_limit(&file, usize::MAX).unwrap();
        let regions: Vec<_> = (text.lines().filter(|l| l.starts_with("<region>"))).collect();
        assert_eq!(regions.len(), 3);
        for (line, zone) in regions.iter().zip(&zones) {
            let value = |name: &str| -> Option<usize> {
                let rest = line.split_once(&format!(" {name}="))?.1;
                rest.split(' ').next()?.parse().ok()
            };
            let (from, last) = (value("offset").unwrap(), value("end").unwrap());
            assert_eq!(last + 1 - from, zone.audio[0].len());
            let looped = value("loop_start").zip(value("loop_end"));
            let looped = looped.map(|(start, end)| (start - from, end + 1 - from));
            assert_eq!(looped, zone.looped);
            let off = (file.left[from..=last].iter().zip(&zone.audio[0]))
                .fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
            assert!(off < 0.1, "{off}");
            assert!(line.ends_with(" sample=Pad/notas.ogg"));
        }
    }

    #[test]
    fn a_held_note_loops_without_a_step_and_a_dying_one_does_not() {
        let notes = [note(57, 127), note(60, 127)];
        let audio = render(&notes, 1.0, |_| 1.0);
        let zones = cut([&audio, &audio], &notes, slots());
        assert_eq!(zones.len(), 2);
        for zone in &zones {
            let (start, end) = zone.looped.unwrap();
            assert!(end - start > 4_800 && zone.audio[0].len() == end + 64);
            // Around the loop's seam it goes on as fast as anywhere.
            let x = &zone.audio[0];
            let steepest =
                (x[1_000..end].windows(2)).fold(0.0f32, |m, w| m.max((w[1] - w[0]).abs()));
            assert!((x[start] - x[end - 1]).abs() <= 1.05 * steepest);
            // The attack starts at once, and −60 dB in 0.2 s is a release of 0.26 s.
            assert!(x[..20].iter().any(|x| x.abs() > 0.01));
            assert!((zone.release - 0.26).abs() < 0.03, "{}", zone.release);
        }
        let dying = render(&notes, 0.05, |_| 1.0);
        let zones = cut([&dying, &dying], &notes, slots());
        assert!(zones.iter().all(|z| z.looped.is_none()));
        // A silent note is no zone.
        let silent = vec![0.0; 144_000];
        assert!(cut([&silent, &silent], &notes, slots()).is_empty());
    }

    #[test]
    fn the_sfz_covers_every_key_and_velocity_at_the_level_recorded() {
        let notes = [note(48, 64), note(48, 127), note(54, 64), note(54, 127)];
        // A soft note at half the level, where the square would give a quarter.
        let audio = render(&notes, 1.0, |v| if v == 64 { 0.5 } else { 1.0 });
        let zones = cut([&audio, &audio], &notes, slots());
        let (text, files) = instrument("Pad", &zones, RATE);
        assert_eq!(files.len(), 4);
        let regions = crate::sfz::parse(&text, &|_| None).regions;
        for key in 0..=127u8 {
            for velocity in 1..=127u8 {
                let plays = |line: &&str| {
                    let field = |name: &str| -> u8 {
                        let at = line.find(name).unwrap() + name.len();
                        line[at..].split(' ').next().unwrap().parse().unwrap()
                    };
                    (field("lokey=")..=field("hikey=")).contains(&key)
                        && (field("lovel=")..=field("hivel=")).contains(&velocity)
                };
                let lines = text.lines().filter(|l| l.starts_with("<region>"));
                assert_eq!(lines.filter(plays).count(), 1, "{key} {velocity}");
            }
        }
        for (region, zone) in regions.iter().zip(&zones) {
            let curve = (f32::from(zone.note.velocity) / 127.0).powi(2);
            let track = region.amp_veltrack / 100.0;
            let gain = 10f32.powf(region.volume / 20.0) * (1.0 - track * (1.0 - curve));
            assert!(
                (gain / zone.level - 1.0).abs() < 0.02,
                "{gain} {}",
                zone.level
            );
            assert_eq!(
                region.sample,
                format!("Pad/{:03} v{:03}.ogg", zone.note.key, zone.note.velocity)
            );
            let sample = files
                .iter()
                .find(|(n, _)| region.sample.ends_with(n))
                .unwrap();
            let decoded = crate::sample::decode(&sample.1).unwrap();
            assert_eq!(decoded.frames(), zone.audio[0].len());
        }
    }

    #[test]
    fn likeness_is_one_for_the_same_sound_and_falls_with_what_differs() {
        let tone = |key: u8, bright: f64| -> Vec<f32> {
            let hz = 440.0 * 2f64.powf((f64::from(key) - 69.0) / 12.0);
            (0..48_000)
                .map(|i| {
                    let t = i as f64 / f64::from(RATE);
                    let part = |k: i32| bright.powi(k) * (TAU * hz * f64::from(k) * t).sin();
                    (0.3 * (1..20).map(part).sum::<f64>()) as f32
                })
                .collect()
        };
        let of = |a: &[f32], b: &[f32]| likeness([a, a], [b, b], RATE);
        let a = tone(57, 0.8);
        assert_eq!(of(&a, &a), 1.0);
        // The same sound a little later is still it.
        let later = of(&a[..40_000], &a[333..40_333]);
        let (duller, other) = (of(&a, &tone(57, 0.6)), of(&a, &tone(62, 0.3)));
        assert!(
            later > 0.97 && duller < 0.95 && other < duller - 0.1,
            "{later} {duller} {other}"
        );
        assert!(of(&a, &vec![0.0; 48_000]) < 0.1);
    }

    #[test]
    fn a_song_takes_only_the_samples_it_plays_over_the_whole_keyboard() {
        let line = |key: u8, (soft, loud): (u8, u8)| {
            let (low, high) = (key - 1, key + 1);
            format!(
                "<region> lokey={low} hikey={high} pitch_keycenter={key} lovel={soft} hivel={loud} \
                 amp_veltrack=80.0 volume=-3.00 ampeg_release=0.100 sample=Lead/{key} {loud}.ogg\n"
            )
        };
        let text: String =
            (std::iter::once("// a comment\n".to_owned()))
                .chain([60, 63, 66].iter().flat_map(|&key| {
                    [(1, 62), (63, 106), (107, 127)].map(|layer| line(key, layer))
                }))
                .collect();
        let kept = only(&text, &[(61, 100), (66, 0), (66, 127)], "../Twin 2/");
        let regions: Vec<_> = kept.lines().skip(1).collect();
        let starts = [
            "<region> lokey=0 hikey=63 pitch_keycenter=60 lovel=1 hivel=127 amp_veltrack=80.0",
            "<region> lokey=64 hikey=127 pitch_keycenter=66 lovel=1 hivel=62 amp_veltrack=80.0",
            "<region> lokey=64 hikey=127 pitch_keycenter=66 lovel=63 hivel=127 amp_veltrack=80.0",
        ];
        assert_eq!(regions.len(), 3, "{kept}");
        for (region, start) in regions.iter().zip(starts) {
            assert!(region.starts_with(start), "{region}");
        }
        assert!(regions[0].ends_with("sample=../Twin 2/Lead/60 106.ogg"));
        assert_eq!(
            only(&text, &[], "").lines().count(),
            10,
            "all without notes"
        );
    }
}
