//! An instrument channel recorded key by key (YC Studio's own): the song that plays its notes one after another, which
//! [`honeydew_audio::multisample`] cuts into an instrument that plays anywhere, a plugin's sound on the phone too.

use honeydew_audio::multisample::{Note, Slots};

use super::freeze::{index_of, isolate, third_party};
use super::{Channel, ChannelKind, Event, Lane, LaneKind, ModuleInstance, PPQ, Song};
use crate::params::{Role, module_spec};

/// How long each note is held, and the time after it for its release, s.
const HOLD: f64 = 4.0;
const TAIL: f64 = 2.0;
/// The keys recorded: C1 to C7, three semitones apart, so that none plays more than one and a half away from its pitch.
const KEYS: std::ops::RangeInclusive<u8> = 24..=96;
const KEY_STEP: usize = 3;
const VELOCITIES: [u8; 3] = [40, 85, 127];
/// The notes the recording is measured by: none is a recorded one.
const CHECKS: [(u8, u8); 4] = [(38, 100), (53, 64), (65, 110), (77, 85)];

/// The notes to record of the whole keyboard.
pub fn notes() -> Vec<Note> {
    (KEYS.step_by(KEY_STEP))
        .flat_map(|key| VELOCITIES.map(|velocity| Note { key, velocity }))
        .collect()
}

/// The notes played on the instrument and on its recording to compare them.
pub fn checks() -> Vec<Note> {
    let note = |(key, velocity)| Note { key, velocity };
    CHECKS.map(note).to_vec()
}

/// How the notes of [`song`] lie in its render at `rate`.
pub fn slots(song: &Song, rate: u32) -> Slots {
    let beat = 60.0 / song.tempo_bpm;
    let seconds = |ticks: u32| f64::from(ticks) / f64::from(PPQ) * beat;
    let [hold, length] = ticks(song);
    Slots {
        length: seconds(length) * f64::from(rate),
        hold: seconds(hold) * f64::from(rate),
        rate,
    }
}

/// A note's length and a slot's, in ticks.
fn ticks(song: &Song) -> [u32; 2] {
    let ticks = |seconds: f64| (seconds * song.tempo_bpm / 60.0 * f64::from(PPQ)).round() as u32;
    [ticks(HOLD), ticks(HOLD + TAIL)]
}

/// The channel's instrument: the first in its rack.
pub fn instrument(channel: &Channel) -> Option<&ModuleInstance> {
    let instrument = |id| module_spec(id).is_some_and(|m| m.role == Role::Instrument);
    (channel.rack.modules.iter()).find(|m| instrument(m.type_id))
}

/// Whether channel `index` has an instrument whose notes can be recorded, a plugin's too.
pub fn records(song: &Song, index: usize) -> bool {
    (song.channels.get(index)).is_some_and(|c| {
        !matches!(c.kind, ChannelKind::Master | ChannelKind::Drums) && instrument(c).is_some()
    })
}

/// How many of the channel's modules a recording of it has in it. A third-party instrument's: up to the last third-party
/// effect that is on, which plays nowhere else, with ours between; our own effects after it go on playing after the
/// copy. All of them for one of ours.
fn recorded(channel: &Channel) -> usize {
    let modules = &channel.rack.modules;
    let theirs = instrument(channel).filter(|m| third_party(m));
    let Some(at) = theirs.and_then(|m| channel.rack.index_of(m.instance_id)) else {
        return modules.len();
    };
    let last = modules[at + 1..]
        .iter()
        .rposition(|m| third_party(m) && on(m));
    at + 1 + last.map_or(0, |i| i + 1)
}

fn on(module: &ModuleInstance) -> bool {
    module.params.first().is_none_or(|v| *v > 0.5)
}

/// What the name of a recording of the channel's third-party instrument says of the effects in it: ` + Pro-Q 4`, empty
/// without one. A player of it leaves those out ([`within`]).
pub fn effects_name(channel: &Channel) -> String {
    const LONG: usize = 40;
    if !instrument(channel).is_some_and(third_party) {
        return String::new();
    }
    let of = &channel.rack.modules[..recorded(channel)];
    let theirs: Vec<_> = (of.iter().skip_while(|m| !third_party(m)).skip(1))
        .filter(|m| third_party(m) && on(m))
        .collect();
    let clean = |c: char| c.is_control() || "/\\:*?\"<>|".contains(c);
    let said: String = (theirs.iter())
        .map(|m| format!(" + {}", m.title().trim().replace(clean, "_")))
        .collect();
    match said.chars().count() {
        ..=LONG => said,
        _ => format!(" + {} efectos", theirs.len()),
    }
}

/// The modules that the copy the channel's third-party instrument plays has in it: none where the plugin itself plays,
/// or for a copy of the instrument alone.
pub fn within(channel: &Channel) -> std::ops::Range<usize> {
    let none = 0..0;
    let Some(module) = instrument(channel).filter(|m| third_party(m)) else {
        return none;
    };
    let said = effects_name(channel);
    let Some(at) = channel.rack.index_of(module.instance_id) else {
        return none;
    };
    let data = module.file.custom_data.as_deref().unwrap_or_default();
    if said.is_empty() || !crate::flm::sf2d::Sf2d::stem(data).is_some_and(|s| s.contains(&said)) {
        return none;
    }
    let runs = module
        .file
        .plugin
        .as_deref()
        .is_some_and(crate::plugins::installed);
    if runs {
        none
    } else {
        at + 1..recorded(channel)
    }
}

/// Tells what the channel's third-party instrument sounds like, its effects with it ([`recorded`]), as the song has
/// them: what the account knows a recording of it by. `None` for any other, and for one without a state.
pub fn key(channel: &Channel) -> Option<String> {
    use sha2::{Digest, Sha256};
    let theirs = instrument(channel).filter(|m| third_party(m))?;
    let plugin = theirs.file.plugin.as_deref()?;
    if plugin.state.is_empty() {
        return None;
    }
    let mut h = Sha256::new();
    h.update(plugin.id.as_bytes());
    h.update(&plugin.state);
    let at = channel.rack.index_of(theirs.instance_id)?;
    for module in &channel.rack.modules[at + 1..recorded(channel)] {
        h.update(module.type_id.to_le_bytes());
        for v in &module.params {
            h.update(((v * 1000.0).round() as i32).to_le_bytes());
        }
        if let Some(plugin) = &module.file.plugin {
            h.update(plugin.id.as_bytes());
            h.update(&plugin.state);
        }
    }
    Some(format!("{:x}", h.finalize())[..24].to_owned())
}

/// The notes the channel plays, as (key, velocity); `None` when a note effect may turn them into others.
pub fn played(channel: &Channel) -> Option<Vec<(u8, u8)>> {
    let note_effect = |id| module_spec(id).is_some_and(|m| m.role == Role::NoteEffect);
    if (channel.rack.modules.iter()).any(|m| note_effect(m.type_id)) {
        return None;
    }
    let events = (channel.lanes.iter().flat_map(|l| &l.clips)).flat_map(|c| &c.events);
    let mut notes: Vec<_> = events
        .filter_map(|e| match e {
            Event::Note { key, velocity, .. } => Some((*key, velocity / 2)),
            _ => None,
        })
        .collect();
    notes.sort_unstable();
    notes.dedup();
    Some(notes)
}

/// The keys the channel plays, the most played first.
pub fn keys(channel: &Channel) -> Vec<u8> {
    let events = (channel.lanes.iter().flat_map(|l| &l.clips)).flat_map(|c| &c.events);
    let mut times = [0u32; 128];
    for event in events {
        if let Event::Note { key, .. } = event {
            times[usize::from(*key).min(127)] += 1;
        }
    }
    let mut keys: Vec<u8> = (0..128).filter(|&k| times[usize::from(k)] > 0).collect();
    keys.sort_by_key(|&k| std::cmp::Reverse(times[usize::from(k)]));
    keys
}

/// Names the sound of what is recorded of the channel ([`recorded`]): the same for the same modules with their knobs where they are, a plugin's as
/// its instance has them now.
#[cfg(desktop)]
pub fn sound(channel: &Channel) -> String {
    use sha2::{Digest, Sha256};
    let mut modules = channel.rack.modules[..recorded(channel)].to_vec();
    crate::plugins::store_copy_states(channel.id, &mut modules);
    let mut h = Sha256::new();
    for module in &modules {
        h.update(module.type_id.to_le_bytes());
        // To a thousandth: a plugin may report its own back a rounding off.
        for v in &module.params {
            h.update(((v * 1000.0).round() as i32).to_le_bytes());
        }
        // A plugin's is the copy recorded of it.
        let data = module.file.custom_data.as_deref();
        h.update(data.filter(|_| !third_party(module)).unwrap_or_default());
        if let Some(plugin) = &module.file.plugin {
            h.update(plugin.id.as_bytes());
            h.update(&plugin.state);
        }
    }
    format!("{:x}", h.finalize())
}

/// The song that plays channel `source` alone through its rack as far as the module with instance id `module`, before
/// its strip, and the module's place in the rack: with `through`, that module too. `None` when either is gone.
#[cfg(desktop)]
pub fn up_to(song: &Song, source: i32, module: i32, through: bool) -> Option<Song> {
    let index = index_of(song, source)?;
    let at = song.channels[index].rack.index_of(module)?;
    let mut song = song.clone();
    isolate(&mut song, index, true);
    let keep = at + usize::from(through);
    song.channels[index].rack.modules.truncate(keep);
    Some(song)
}

/// The song that plays `notes` in turn on the instrument with its effects ([`recorded`]) of the channel with id `source`, alone at the
/// master's input, before its strip: at the song's tempo, which a plugin's synced effects follow, without its
/// automation or its note effects. `None` for a channel that is gone or no instrument.
pub fn song(song: &Song, source: i32, notes: &[Note]) -> Option<Song> {
    let index = index_of(song, source).filter(|&at| records(song, at))?;
    let mut song = song.clone();
    isolate(&mut song, index, true);
    song.channels[0].lanes.clear();
    let [hold, length] = ticks(&song);
    let channel = &mut song.channels[index];
    channel.rack.modules.truncate(recorded(channel));
    let note_effect = |id| module_spec(id).is_some_and(|m| m.role == Role::NoteEffect);
    channel.rack.modules.retain(|m| !note_effect(m.type_id));
    let mut lane = Lane::new(LaneKind::Notes);
    let beats = |ticks: u32| f64::from(ticks) / f64::from(PPQ);
    let clip = lane.add_clip(0, beats(length) * notes.len() as f64);
    clip.events = (notes.iter().zip(0..))
        .map(|(note, i)| Event::Note {
            pos: i * length,
            len_beats: beats(hold),
            key: note.key,
            velocity: (f32::from(note.velocity) / 127.0 * 255.0).round() as u8,
            pan: 127,
            slide: false,
        })
        .collect();
    channel.lanes = vec![lane];
    Some(song)
}
