//! The track menu's freeze: the render as a muted channel's audio channel, its strip, what makes it out of date, and
//! its way back.

use honeydew_audio::sample::decode;

use super::*;
use crate::project_files::mem::MemFiles;
use crate::render::{Remainder, Render, RenderRange, RenderSpec};
use crate::sample_cache::{SampleCache, reader};
use crate::song::freeze::{frozen_of, stale};
use crate::song::{AutomationTarget, Event, PPQ, SendState};
use crate::ui::track_menu::TrackOp;

/// Two synths playing a note each, the first at 0.6 and panned with a reverb send, and a level automation.
fn rig() -> Rig {
    let mut rig = Rig::new();
    rig.app.files = ProjectFiles::with_provider(Box::new(MemFiles::default()));
    let mut song = Song {
        title: "Mi tema".into(),
        tempo_bpm: 120.0,
        ..Song::default()
    };
    for key in [69, 57] {
        song.add_channel(ChannelKind::Synth(SynthKind::MiniSynth));
        let at = song.channels.len() - 1;
        let note = Event::Note {
            pos: 0,
            len_beats: 1.0,
            key,
            velocity: 204,
            pan: 127,
            slide: false,
        };
        song.channels[at].lanes[0]
            .add_clip(PPQ, 2.0)
            .events
            .push(note);
    }
    song.add_channel(ChannelKind::EffectTrack);
    let send = song.channels[3].id;
    (song.channels[1].params.0[0], song.channels[1].params.0[1]) = (0.6, 0.3);
    song.channels[1].file.sends.push(SendState {
        target_channel_id: send,
        level: 0.5,
        ..SendState::default()
    });
    song.channels[1].add_automation_lane(AutomationTarget {
        instance_id: 0,
        param: 0,
    });
    rig.app.song = song;
    rig.app.song_edited(SongEdit::Replaced, 0);
    rig.app.files.saved();
    rig.frame(vec![]);
    rig
}

fn freeze(rig: &mut Rig, channel: usize) {
    rig.app.track_op(channel, 0, TrackOp::Freeze, 0);
    assert!(rig.app.freezing.is_some(), "it starts");
    for _ in 0..100_000 {
        if rig.app.freezing.is_none() {
            break;
        }
        rig.frame(vec![]);
    }
    rig.frame(vec![]);
    assert!(
        rig.app.freezing.is_none() && rig.overlays().is_empty(),
        "{:?}",
        rig.overlays()
    );
}

fn mix(rig: &mut Rig) -> [Vec<f32>; 2] {
    let mut samples = SampleCache::default();
    samples.load(&rig.app.song, &reader(&rig.app.files));
    let spec = RenderSpec {
        range: RenderRange::Full,
        remainder: Remainder::Cut,
        normalize: false,
        high_quality: true,
        rate: 44_100,
        solo: None,
        master_effects: true,
    };
    let mut stream = Render::new(&rig.app.song, &samples, spec)
        .unwrap()
        .finish()
        .unwrap();
    let mut out = [Vec::new(), Vec::new()];
    while !stream.done() {
        if let Some([l, r]) = stream.step() {
            out[0].extend_from_slice(l);
            out[1].extend_from_slice(r);
        }
    }
    out
}

/// The RMS of the difference over the RMS of `a`.
fn off(a: &[Vec<f32>; 2], b: &[Vec<f32>; 2]) -> f64 {
    let n = a[0].len().min(b[0].len());
    assert!(n > 44_100);
    let (mut d, mut s) = (0.0, 0.0);
    for c in 0..2 {
        for i in 0..n {
            d += f64::from(a[c][i] - b[c][i]).powi(2);
            s += f64::from(a[c][i]).powi(2);
        }
    }
    (d / s).sqrt()
}

#[test]
fn a_frozen_channel_sounds_the_same_and_unfreezes_to_what_it_was() {
    let mut rig = rig();
    let before = rig.app.song.clone();
    let dry = mix(&mut rig);
    freeze(&mut rig, 1);
    let song = &rig.app.song;
    assert_eq!(song.channels.len(), 5);
    let (source, frozen) = (&song.channels[1], &song.channels[2]);
    assert_eq!(frozen_of(song, source.id), Some(2));
    assert_eq!(frozen.name, format!("{} (congelado)", source.name));
    assert_eq!(frozen.kind, ChannelKind::AudioClip);
    // The source is muted with its notes and rack as they were; the frozen channel has its strip.
    assert_eq!((source.params.0[2], source.lanes.len()), (1.0, 1));
    assert_eq!(source.lanes[0], before.channels[1].lanes[0]);
    assert_eq!(source.rack, before.channels[1].rack);
    assert_eq!(frozen.params.0[..4], [0.6, 0.3, 0.0, 0.0]);
    assert_eq!(frozen.file.sends, before.channels[1].file.sends);
    assert_eq!(frozen.lanes.len(), 2);
    assert_eq!(frozen.lanes[0].clips[0].start_tick, 0);
    assert!(!stale(song, 2));
    let files = &rig.app.files;
    let folder = files.user_dir().unwrap().join("My Recordings/Freeze");
    let kept = files.user_files(&folder, "ogg");
    let name = |path: &std::path::PathBuf| path.file_name().unwrap().to_string_lossy().into_owned();
    assert_eq!(
        kept.iter().map(name).collect::<Vec<_>>(),
        ["Mi tema - MiniSynth.ogg"]
    );
    let bytes = files.read_user_file(&kept[0]).unwrap();
    assert!(decode(&bytes).unwrap().right.is_some());
    let wet = mix(&mut rig);
    let off = off(&dry, &wet);
    assert!(off < 0.02, "{off}");
    // Again, over the freeze: still one frozen channel.
    freeze(&mut rig, 2);
    assert_eq!(rig.app.song.channels.len(), 5);
    // A fader moved on the frozen channel is the channel's once unfrozen.
    let at = frozen_of(&rig.app.song, before.channels[1].id).unwrap();
    rig.app.song.channels[at].params.0[0] = 0.4;
    rig.app.track_op(at, 0, TrackOp::Unfreeze, 0);
    let mut want = before.channels;
    want[1].params.0[0] = 0.4;
    assert_eq!(rig.app.song.channels, want);
}

#[test]
fn an_edit_makes_the_freeze_out_of_date_and_the_file_keeps_it() {
    let mut rig = rig();
    freeze(&mut rig, 1);
    let bytes = crate::flm::write(&rig.app.song).unwrap();
    let read = crate::flm::read(&bytes).unwrap();
    assert_eq!(
        read.channels[2].file.frozen,
        rig.app.song.channels[2].file.frozen
    );
    assert!(!stale(&read, 2));
    let mut song = rig.app.song.clone();
    // Its fader and other channels are no part of it.
    song.channels[2].params.0[0] = 0.1;
    song.channels[3].lanes[0].clips.clear();
    assert!(!stale(&song, 2));
    let cutoff = &mut song.channels[1].rack.modules[0].params[3];
    *cutoff = 1.0 - *cutoff + 0.01;
    assert!(stale(&song, 2));
    let mut song = rig.app.song.clone();
    song.channels[1].lanes[0].clips[0].start_tick += 1;
    assert!(stale(&song, 2));
    song = rig.app.song.clone();
    song.tempo_bpm = 90.0;
    assert!(stale(&song, 2));
}

#[test]
fn one_undo_takes_the_freeze_back_and_a_silent_channel_does_not_freeze() {
    let mut rig = rig();
    let before = rig.app.song.channels.clone();
    freeze(&mut rig, 1);
    rig.frame(key_tap(egui::Key::Z, egui::Modifiers::COMMAND));
    assert_eq!(rig.app.song.channels, before);
    // The redo mutes it again.
    rig.frame(key_tap(
        egui::Key::Z,
        egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
    ));
    let mute = |rig: &Rig, at: usize| rig.app.song.channels[at].params.0[2];
    assert_eq!((mute(&rig, 1), mute(&rig, 2)), (1.0, 0.0));
    rig.frame(key_tap(egui::Key::Z, egui::Modifiers::COMMAND));
    assert_eq!(rig.app.song.channels, before);
    rig.app.song.channels[1].rack.modules.clear();
    rig.app.track_op(1, 0, TrackOp::Freeze, 0);
    for _ in 0..1000 {
        rig.frame(vec![]);
    }
    assert!(rig.app.freezing.is_none() && rig.app.export.is_none());
    assert!(
        matches!(&rig.overlays()[..], [Overlay::Message { lines, .. }] if lines[0].contains("no suena"))
    );
    assert_eq!(rig.app.song.channels.len(), before.len());
}
