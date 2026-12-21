//! The track menu's instrument recording: the SFZ it leaves, what the SoundFont Player makes of it, and an instrument
//! that makes no sound.

use super::*;
use crate::project_files::mem::MemFiles;
use crate::ui::track_menu::TrackOp;

fn capture(kind: SynthKind) -> Rig {
    let mut rig = Rig::new();
    rig.app.files = ProjectFiles::with_provider(Box::new(MemFiles::default()));
    let mut song = Song::default();
    song.add_channel(ChannelKind::Synth(kind));
    song.channels[1].name = "Mi pad".into();
    rig.app.song = song;
    rig.app.song_edited(SongEdit::Replaced, 0);
    rig.app.files.saved();
    rig.frame(vec![]);
    rig.app.track_op(1, 0, TrackOp::Capture, 0);
    for _ in 0..1_000_000 {
        if rig.app.recording.is_none() {
            break;
        }
        rig.frame(vec![]);
    }
    assert!(rig.app.recording.is_none(), "it ends");
    rig.frame(vec![]);
    rig
}

fn message(rig: &Rig) -> Vec<String> {
    match rig.overlays().last() {
        Some(Overlay::Message { lines, .. }) => lines.clone(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_recorded_synth_plays_like_itself_in_the_soundfont_player() {
    let rig = capture(SynthKind::MiniSynth);
    let lines = message(&rig);
    assert_eq!(lines[0], "«Mi pad» quedó grabado", "{lines:?}");
    let files = &rig.app.files;
    let path = files.soundfonts_dir().unwrap().join("Grabados/Mi pad.sfz");
    let text = files.read_user_file(&path).unwrap();
    let percent = ProjectFiles::captured_likeness(&text).expect("measured");
    assert!(percent >= 85, "{percent}% {lines:?}");
    // The song is as it was: the recording adds a sound to the library, not an edit.
    assert_eq!(rig.app.song.channels.len(), 2);
    assert!(rig.app.song.channels[1].lanes[0].clips.is_empty());
}

#[test]
fn an_instrument_without_sound_leaves_nothing() {
    let rig = capture(SynthKind::SoundFontPlayer);
    assert!(message(&rig)[0].contains("no suena"), "{:?}", message(&rig));
    let dir = rig.app.files.soundfonts_dir().unwrap();
    assert!(
        rig.app
            .files
            .read_user_file(&dir.join("Grabados/Mi pad.sfz"))
            .is_err()
    );
}

/// The web: the library's page opens the editor to play a recorded instrument, whose files come one by one.
#[test]
fn a_plugin_from_the_cloud_comes_whole_and_gets_a_channel() {
    let mem = MemFiles::default();
    let sfz = "\u{1}plugins/Pad (@ana)/Pad.sfz";
    {
        let mut cloud = mem.0.borrow_mut();
        let text = b"<region> sample=Pad/C3.ogg pitch_keycenter=60".to_vec();
        cloud.cloud.insert(sfz.into(), text);
        (cloud.cloud).insert("\u{1}plugins/Pad (@ana)/Pad/C3.ogg".into(), b"ogg".to_vec());
        cloud.cloud.insert("Kit/kick.wav".into(), b"wav".to_vec());
        cloud
            .cloud
            .insert("\u{1}plugins/../out.sfz".into(), b"no".to_vec());
        cloud
            .cloud
            .insert(format!("\u{1}use/{sfz}"), b"not a file".to_vec());
    }
    let mut rig = Rig::new();
    rig.app.files = ProjectFiles::with_provider(Box::new(mem.clone()));
    rig.app.song = Song::default();
    mem.list_cloud();
    rig.frame(vec![]);
    let dir = rig.app.files.soundfonts_dir().unwrap();
    let path = dir.join("Grabados/Pad (@ana)/Pad.sfz");
    assert!(rig.app.files.fetching(&path));
    assert_eq!(rig.app.song.channels.len(), 1, "not before it is here");
    let mut asked = mem.0.borrow().fetches.clone();
    asked.sort();
    assert_eq!(
        asked,
        [
            "\u{1}plugins/Pad (@ana)/Pad.sfz",
            "\u{1}plugins/Pad (@ana)/Pad/C3.ogg"
        ]
    );
    mem.deliver();
    rig.frame(vec![]);
    rig.frame(vec![]);
    assert_eq!(rig.app.song.channels.len(), 2);
    let channel = &rig.app.song.channels[1];
    assert_eq!(channel.name, "Pad");
    let data = channel.rack.modules[0].file.custom_data.as_deref();
    let sf2d = crate::flm::sf2d::Sf2d::read(data.unwrap()).unwrap();
    assert_eq!(rig.app.files.library_path(&sf2d.path), Some(path));
    rig.frame(vec![]);
    assert_eq!(rig.app.song.channels.len(), 2, "once");
}

/// An imitated corrector from the cloud: its preset is read at once, for the Autotune's picker, and opens on a voice's
/// channel.
#[test]
fn an_imitated_corrector_from_the_cloud_gets_a_voice_channel() {
    use honeydew_audio::autotune::{AUTOTUNE, RETUNE};
    let mut module = crate::song::ModuleInstance::new(AUTOTUNE, 0);
    module.params[RETUNE] = 0.4;
    let preset = "\u{1}plugins/Auto (@ana)/Auto.flmpst";
    let mem = MemFiles::default();
    {
        let mut cloud = mem.0.borrow_mut();
        let bytes = crate::flm::write_preset(&module).unwrap();
        cloud.cloud.insert(preset.into(), bytes);
        (cloud.cloud).insert(format!("\u{1}use/{preset}"), b"not a file".to_vec());
    }
    let mut rig = Rig::new();
    rig.app.files = ProjectFiles::with_provider(Box::new(mem.clone()));
    rig.app.song = Song::default();
    mem.list_cloud();
    rig.frame(vec![]);
    assert_eq!(mem.0.borrow().fetches, [preset]);
    mem.deliver();
    rig.frame(vec![]);
    rig.frame(vec![]);
    let files = &rig.app.files;
    let path = (files.captured_presets().unwrap()).join("Auto (@ana)/Auto.flmpst");
    assert!(files.read_user_file(&path).is_ok_and(|b| !b.is_empty()));
    assert_eq!(rig.app.song.channels.len(), 2);
    let channel = &rig.app.song.channels[1];
    assert!(channel.kind == ChannelKind::AudioClip && channel.name == "Auto");
    let ours = &channel.rack.modules[0];
    assert_eq!((ours.type_id, ours.params[RETUNE]), (AUTOTUNE, 0.4));
}

/// A sound is recorded by itself once: what tells one from another is where its instrument's knobs are, not its notes
/// or its strip.
#[cfg(desktop)]
#[test]
fn a_sound_is_told_by_its_rack_alone() {
    use crate::song::capture::sound;
    let mut song = Song::default();
    song.add_channel(ChannelKind::Synth(SynthKind::MiniSynth));
    let first = sound(&song.channels[1]);
    song.channels[1].params.0[0] = 0.2;
    song.channels[1].name = "Otro".into();
    song.channels[1].lanes[0].add_clip(0, 4.0);
    assert_eq!(sound(&song.channels[1]), first);
    song.channels[1].rack.modules[0].params[3] = 0.123;
    assert_ne!(sound(&song.channels[1]), first);
}

/// `Imitar autotune` on the effect module `effect` of a channel that sings a melody, to its end.
#[cfg(desktop)]
fn imitate(effect: impl FnOnce(&mut crate::song::Channel) -> i32) -> Rig {
    let mut rig = Rig::new();
    rig.app.files = ProjectFiles::with_provider(Box::new(MemFiles::default()));
    let mut song = Song::default();
    song.add_channel(ChannelKind::Synth(SynthKind::MiniSynth));
    let channel = &mut song.channels[1];
    let mut lane = crate::song::Lane::new(crate::song::LaneKind::Notes);
    let clip = lane.add_clip(0, 6.0);
    clip.events = ([57u8, 60, 58, 64, 61, 62].into_iter().zip(0..))
        .map(|(key, i)| crate::song::Event::Note {
            pos: i * crate::song::PPQ,
            len_beats: 0.9,
            key,
            velocity: 200,
            pan: 127,
            slide: false,
        })
        .collect();
    channel.lanes = vec![lane];
    let module = effect(channel);
    let id = channel.id;
    rig.app.song = song;
    rig.app.song_edited(SongEdit::Replaced, 0);
    rig.app.files.saved();
    rig.frame(vec![]);
    rig.app.files.imitate = Some((id, module));
    let from = std::time::Instant::now();
    rig.frame(vec![]);
    while rig.app.recording.is_some() && from.elapsed().as_secs() < 300 {
        std::thread::sleep(std::time::Duration::from_millis(2));
        rig.frame(vec![]);
    }
    assert!(rig.app.recording.is_none(), "it ends");
    rig.frame(vec![]);
    rig
}

#[cfg(desktop)]
#[test]
fn an_imitated_corrector_is_a_preset_of_our_autotune() {
    use honeydew_audio::autotune::{AUTOTUNE, KEY, SCALE, TRANSPOSE};
    let rig = imitate(|channel| {
        let id = channel.rack.add(AUTOTUNE);
        let params = &mut channel.rack.get_mut(id).unwrap().params;
        (params[KEY], params[SCALE], params[TRANSPOSE]) = (0.0, 1.0 / 23.0, 0.5 + 3.0 / 24.0);
        id
    });
    let lines = message(&rig);
    assert_eq!(lines[0], "«Autotune» quedó imitado", "{lines:?}");
    let files = &rig.app.files;
    let path = files.captured_presets().unwrap().join("Autotune.flmpst");
    let preset = files.read_user_file(&path).unwrap();
    let found = crate::flm::read_preset(&preset, Some(AUTOTUNE)).unwrap();
    assert!((found.params[TRANSPOSE] - 0.625).abs() < 0.01, "{found:?}");
    assert!((found.params[SCALE] - 1.0 / 23.0).abs() < 0.01, "{found:?}");
    assert_eq!(rig.app.song.channels.len(), 2, "the song is as it was");
}
