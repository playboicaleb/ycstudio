//! Freeze (YC Studio's own): a channel rendered with its plugins to an audio file, played by an Audio Clip channel right
//! below it while the channel itself is muted. A song with third-party plugins then sounds the same where they cannot
//! run (the web, a computer without them). The channel keeps its notes, its rack and its plugins' states untouched.
//!
//! The render is taken before the channel's strip, and the frozen channel takes the strip over (level, pan, mute, solo,
//! sends and their automation), so its fader and its sends' effects still work, on the phone too. Where a send it
//! reaches hosts a third-party plugin itself, the whole path is rendered instead, strip and sends included
//! ([`Frozen::strip`] off). The master's rack is never in it: it plays the frozen channel as it played the channel.
//!
//! [`Frozen::hash`] is what the render was made from ([`hash`]): once it differs the freeze is out of date
//! ([`stale`]). The `.flm` keeps a [`Frozen`] in an `HDFz` chunk other readers skip.

use std::hash::{Hash, Hasher};

use super::file::{Raw, SendState};
use super::{
    AutomationTarget, Channel, ChannelKind, ChannelParams, Event, LaneKind, ModuleInstance, Song,
    TEMPO_TARGET,
};

/// What a frozen channel plays the render of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frozen {
    /// The id of the channel it was rendered from.
    pub source: i32,
    /// The render is from before that channel's strip, which this channel has taken over.
    pub strip: bool,
    /// [`hash`] at the render.
    pub hash: u64,
}

/// The channel with id `id`, by its index.
pub(super) fn index_of(song: &Song, id: i32) -> Option<usize> {
    song.channels.iter().position(|c| c.id == id)
}

/// The frozen channel that plays the render of the channel with id `source`.
pub fn frozen_of(song: &Song, source: i32) -> Option<usize> {
    (song.channels.iter()).position(|c| c.file.frozen.is_some_and(|f| f.source == source))
}

/// The id of the channel a freeze of channel `index` is about: a frozen channel's source while it is in the song, else
/// the channel itself. `None` for the master and a send, which do not freeze.
pub fn source_of(song: &Song, index: usize) -> Option<i32> {
    let channel = song.channels.get(index)?;
    if matches!(channel.kind, ChannelKind::Master | ChannelKind::EffectTrack) {
        return None;
    }
    let source = channel.file.frozen.map(|f| f.source);
    Some(source.filter(|&id| index_of(song, id).is_some())).map(|s| s.unwrap_or(channel.id))
}

/// Whether the channel has something to render: a clip with an event, or an audio clip.
pub fn has_content(channel: &Channel) -> bool {
    (channel.lanes.iter()).any(|l| match l.kind {
        LaneKind::Audio => !l.clips.is_empty(),
        LaneKind::Automation => false,
        _ => l.clips.iter().any(|clip| !clip.events.is_empty()),
    })
}

/// Whether `target` is the channel strip's: Level, Pan, Mute, Solo or a send, which the frozen channel takes over.
fn of_strip(target: Option<AutomationTarget>) -> bool {
    target.is_some_and(|t| t.instance_id == 0 && (matches!(t.param, 0..=3) || t.param >= 0x1000))
}

/// The module hosts a third-party plugin, which only a desktop with it installed plays.
pub fn third_party(module: &ModuleInstance) -> bool {
    (module.file.plugin.as_deref()).is_some_and(|p| crate::plugins::builtin::of(p).is_none())
}

/// The sends channel `index` plays through, on down to the master, by index.
fn path(song: &Song, index: usize) -> Vec<usize> {
    let (mut found, mut next) = (Vec::new(), vec![index]);
    while let Some(at) = next.pop() {
        let channel = &song.channels[at];
        let sends = (channel.file.sends.iter()).map(|s| s.target_channel_id);
        let pads = (channel.drum_kit.iter().flat_map(|kit| &kit.slots)).map(|s| s.file.send_target);
        for id in sends.chain(pads) {
            if let Some(to) = index_of(song, id)
                && to != 0
                && to != index
                && !found.contains(&to)
            {
                found.push(to);
                next.push(to);
            }
        }
    }
    found
}

/// Whether a freeze of channel `index` leaves its strip to the frozen channel ([`Frozen::strip`]).
fn keeps_strip(song: &Song, index: usize) -> bool {
    !(path(song, index).into_iter())
        .any(|send| song.channels[send].rack.modules.iter().any(third_party))
}

/// The song to render for a freeze of the channel with id `source`, its mix only that channel at the master's input, and
/// the [`Frozen`] of the render. `None` without that channel.
pub fn render_song(song: &Song, source: i32) -> Option<(Song, Frozen)> {
    let mut song = song.clone();
    unfreeze(&mut song, source);
    let index = index_of(&song, source)?;
    let strip = keeps_strip(&song, index);
    let frozen = Frozen {
        source,
        strip,
        hash: hash(&song, index, strip),
    };
    isolate(&mut song, index, strip);
    Some((song, frozen))
}

/// Leaves only channel `index` in the mix, at the master's input: with `strip`, from before its own strip.
pub(super) fn isolate(song: &mut Song, index: usize, strip: bool) {
    for (at, channel) in song.channels.iter_mut().enumerate() {
        channel.params.0[3] = f32::from(u8::from(at == index));
    }
    let master = &mut song.channels[0];
    master.params = ChannelParams::default();
    master.rack.modules.clear();
    master.lanes.retain(|l| l.target == Some(TEMPO_TARGET));
    let channel = &mut song.channels[index];
    channel.params.0[2] = 0.0;
    if strip {
        let unity = ChannelParams::default();
        (channel.params.0[0], channel.params.0[1]) = (unity.level(), unity.pan());
        channel.file.sends = vec![SendState::default()];
        channel.output_bus = -1;
        channel.lanes.retain(|l| !of_strip(l.target));
    }
}

/// Adds the frozen channel of `frozen` right below its source, which it mutes: an Audio Clip channel, still without its
/// clip. Its index; `None`, the song as it was, without the source or once the channel ids are used up.
pub fn freeze(song: &mut Song, frozen: Frozen) -> Option<usize> {
    let source = index_of(song, frozen.source)?;
    let at = song.insert_channel(source + 1, ChannelKind::AudioClip)?;
    let id = song.channels[at].id;
    if song.master_below == Some(frozen.source) {
        song.master_below = Some(id);
    }
    let [from, to] = song.channels.get_disjoint_mut([source, at]).ok()?;
    to.name = format!("{} (congelado)", from.name);
    to.hue = from.hue;
    to.file.names = Raw::default();
    to.file.frozen = Some(frozen);
    (to.params.0[2], to.params.0[3]) = (from.params.0[2], from.params.0[3]);
    if frozen.strip {
        move_strip(from, to);
    }
    (from.params.0[2], from.params.0[3]) = (1.0, 0.0);
    // What its output keyed hears the render, the same sound.
    rekey(song, frozen.source, id);
    Some(at)
}

/// Takes the frozen channel of the channel with id `source` out, which plays itself again, with the strip as the frozen
/// one had it. False, the song as it was, when it is not frozen or gone.
pub fn unfreeze(song: &mut Song, source: i32) -> bool {
    let (Some(at), Some(to)) = (frozen_of(song, source), index_of(song, source)) else {
        return false;
    };
    let Ok([from, to]) = song.channels.get_disjoint_mut([at, to]) else {
        return false;
    };
    (to.params.0[2], to.params.0[3]) = (from.params.0[2], from.params.0[3]);
    if from.file.frozen.is_some_and(|f| f.strip) {
        move_strip(from, to);
    }
    let id = from.id;
    rekey(song, id, source);
    song.delete_channel(at);
    true
}

/// After an undo or redo from `before` to `song`, which leaves mute and solo as they are: where the step froze or
/// unfroze a channel, they move between it and its frozen one as [`freeze`] and [`unfreeze`] move them.
pub fn carry_mutes(before: &Song, song: &mut Song) {
    for source in 0..song.channels.len() {
        let id = song.channels[source].id;
        let (was, now) = (frozen_of(before, id), frozen_of(song, id));
        if was.map(|at| before.channels[at].id) == now.map(|at| song.channels[at].id) {
            continue;
        }
        let Some(heard) = was.or_else(|| index_of(before, id)) else {
            continue;
        };
        let heard = &before.channels[heard].params.0;
        let mutes = (heard[2], heard[3]);
        let mut put = |at: usize, to: (f32, f32)| {
            let params = &mut song.channels[at].params.0;
            (params[2], params[3]) = to;
        };
        if let Some(at) = now {
            put(at, mutes);
            put(source, (1.0, 0.0));
        } else {
            put(source, mutes);
        }
    }
}

/// `to` takes `from`'s level, pan, sends and their automation tracks.
fn move_strip(from: &mut Channel, to: &mut Channel) {
    (to.params.0[0], to.params.0[1]) = (from.params.0[0], from.params.0[1]);
    to.file.sends.clone_from(&from.file.sends);
    to.output_bus = from.output_bus;
    to.lanes.retain(|l| !of_strip(l.target));
    for lane in from.lanes.extract_if(.., |l| of_strip(l.target)) {
        let Some(target) = lane.target else { continue };
        *to.add_automation_lane(target) = lane;
    }
}

/// The sidechains keyed by the channel with id `from` take the one with id `to`.
fn rekey(song: &mut Song, from: i32, to: i32) {
    for module in song.channels.iter_mut().flat_map(|c| &mut c.rack.modules) {
        if module.sidechain == Some(from) {
            module.sidechain = Some(to);
        }
    }
}

/// Channel `index` is a frozen one whose source changed since its render.
pub fn stale(song: &Song, index: usize) -> bool {
    let Some(frozen) = song.channels.get(index).and_then(|c| c.file.frozen) else {
        return false;
    };
    index_of(song, frozen.source)
        .is_some_and(|source| hash(song, source, frozen.strip) != frozen.hash)
}

/// What a freeze of channel `index` renders, as a number: the tempo, its clips, its rack and, without `strip`, its strip
/// and the sends it plays through. Names, views and plugins' own states are left out (a plugin's parameters stand for
/// its state).
fn hash(song: &Song, index: usize, strip: bool) -> u64 {
    let mut h = Fnv(0xcbf2_9ce4_8422_2325);
    song.tempo_bpm.to_bits().hash(&mut h);
    song.time_sig.bar_beats().hash(&mut h);
    let master = song.channels.first().into_iter().flat_map(|c| &c.lanes);
    for lane in master.filter(|l| l.target == Some(TEMPO_TARGET)) {
        lane.clips.iter().for_each(|clip| hash_clip(clip, &mut h));
    }
    hash_channel(&song.channels[index], strip, &mut h);
    if !strip {
        for send in path(song, index) {
            hash_channel(&song.channels[send], false, &mut h);
        }
    }
    h.finish()
}

/// FNV-1a, 64 bits: the same number on every platform (std's hasher gives the web's 32-bit `usize` another), as the file
/// keeps it.
struct Fnv(u64);

impl Hasher for Fnv {
    fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 = (self.0 ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }

    fn write_usize(&mut self, value: usize) {
        self.write_u64(value as u64);
    }

    fn write_isize(&mut self, value: isize) {
        self.write_u64(value as u64);
    }

    fn finish(&self) -> u64 {
        self.0
    }
}

/// A normalised value to a thousandth: a plugin may report its own back a rounding off.
fn unit(v: f32, h: &mut impl Hasher) {
    ((v * 1000.0).round() as i32).hash(h);
}

fn hash_channel(channel: &Channel, strip: bool, h: &mut impl Hasher) {
    unit(channel.params.pitch_bend(), h);
    if !strip {
        unit(channel.params.level(), h);
        unit(channel.params.pan(), h);
        for send in &channel.file.sends {
            send.target_channel_id.hash(h);
            unit(send.enabled, h);
            unit(send.level, h);
        }
    }
    for lane in &channel.lanes {
        // The strip's own automation: the frozen channel has it, or it is no part of the render.
        let strips = of_strip(lane.target);
        let mutes = strips && lane.target.is_some_and(|t| matches!(t.param, 2 | 3));
        if lane.clips.is_empty() || mutes || (strip && strips) {
            continue;
        }
        (lane.kind as u8).hash(h);
        lane.target.map(|t| (t.instance_id, t.param)).hash(h);
        lane.clips.iter().for_each(|clip| hash_clip(clip, h));
    }
    for module in &channel.rack.modules {
        (module.type_id, module.instance_id, module.sidechain).hash(h);
        module.params.iter().for_each(|&v| unit(v, h));
        module.common.0.iter().for_each(|&v| unit(v, h));
        module.file.custom_data.hash(h);
        module.file.plugin.as_deref().map(|p| p.uid()).hash(h);
    }
    for slot in channel.drum_kit.iter().flat_map(|kit| &kit.slots) {
        hash_slot(slot, h);
    }
}

fn hash_slot(slot: &super::SamplerSlot, h: &mut impl Hasher) {
    slot.params.iter().for_each(|&v| unit(v, h));
    let f = &slot.file;
    (slot.cut_group, f.reverse, f.stretch_mode, f.send_target).hash(h);
    (f.stretch_ratio.to_bits(), f.pitch_semitones.to_bits()).hash(h);
    format!("{:?}", f.path).hash(h);
}

fn hash_clip(clip: &super::Clip, h: &mut impl Hasher) {
    (clip.start_tick, clip.muted, clip.events.len()).hash(h);
    for beats in [
        clip.visible_len_beats,
        clip.loop_len_beats,
        clip.offset_beats,
    ] {
        beats.to_bits().hash(h);
    }
    for event in &clip.events {
        event.pos().hash(h);
        match *event {
            Event::Note {
                len_beats,
                key,
                velocity,
                pan,
                slide,
                ..
            } => (len_beats.to_bits(), key, velocity, pan, slide).hash(h),
            Event::Drum {
                len_beats,
                pad,
                velocity,
                pan,
                value,
                repeat,
                ..
            } => (len_beats.to_bits(), pad, velocity, pan, value, repeat).hash(h),
            Event::Automation { value, .. } => value.to_bits().hash(h),
            Event::Envelope {
                env_param, value, ..
            } => (env_param, value.to_bits()).hash(h),
        }
    }
    if let Some(slot) = clip.file.sample.as_deref() {
        hash_slot(slot, h);
    }
}
