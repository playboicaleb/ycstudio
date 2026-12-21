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
