//! The track menu's instrument recording: the SFZ it leaves, what the SoundFont Player makes of it, and an instrument
//! that makes no sound.

use super::*;
use crate::project_files::mem::MemFiles;
use crate::song::ModuleInstance;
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
    let path = files
        .soundfonts_dir()
        .unwrap()
        .join("Grabados/MiniSynth/Mi pad.sfz");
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

/// A preset picked for a player while its sounds are still in the cloud goes in by itself once all of it is here; of two
/// picked, the last.
#[test]
fn a_picked_preset_goes_in_once_its_sounds_are_here() {
    let mem = MemFiles::default();
    for name in ["Vibra", "Glass"] {
        let at = format!("\u{1}plugins/Purity/{name}/{name}");
        let text = format!("<region> sample={name}/notas.ogg pitch_keycenter=60");
        let mut cloud = mem.0.borrow_mut();
        cloud.cloud.insert(format!("{at}.sfz"), text.into_bytes());
        (cloud.cloud).insert(format!("{at}/notas.ogg"), b"ogg".to_vec());
    }
    let mut rig = Rig::new();
    rig.app.files = ProjectFiles::with_provider(Box::new(mem.clone()));
    rig.app.song = Song::default();
    let kind = ChannelKind::Synth(SynthKind::SoundFontPlayer);
    let index = rig.app.song.insert_channel(1, kind).unwrap();
    mem.list_cloud();
    rig.frame(vec![]);
    let dir = rig.app.files.soundfonts_dir().unwrap();
    let at = |name: &str| dir.join(format!("Grabados/Purity/{name}/{name}.sfz"));
    let channel = &rig.app.song.channels[index];
    let (id, module) = (channel.id, channel.rack.modules[0].instance_id);
    for name in ["Glass", "Vibra"] {
        assert!(rig.app.files.fetch(&at(name)));
        crate::plugins::cloud::wait(id, module, at(name));
    }
    rig.frame(vec![]);
    let plays = |rig: &Rig| {
        let module = &rig.app.song.channels[index].rack.modules[0];
        let sf2d = crate::flm::sf2d::Sf2d::read(module.file.custom_data.as_deref()?)?;
        rig.app.files.library_path(&sf2d.path)
    };
    assert_ne!(plays(&rig), Some(at("Vibra")), "not before it is here");
    mem.deliver();
    rig.frame(vec![]);
    rig.frame(vec![]);
    assert_eq!(plays(&rig), Some(at("Vibra")));
}

/// The web: "Usar en una canción" adds the instrument to the song the page opens, however late it comes, and leaves what
/// it has. Before, it went on the empty song, which was then saved over that one.
#[test]
fn a_plugin_for_a_song_waits_for_it_and_keeps_it() {
    let mem = MemFiles::default();
    let sfz = "\u{1}plugins/Pad/Pad/Pad.sfz";
    {
        let mut cloud = mem.0.borrow_mut();
        let text = b"<region> sample=C3.ogg pitch_keycenter=60".to_vec();
        cloud.cloud.insert(sfz.into(), text);
        (cloud.cloud).insert("\u{1}plugins/Pad/Pad/C3.ogg".into(), b"ogg".to_vec());
        (cloud.cloud).insert(format!("\u{1}use/{sfz}"), Vec::new());
        cloud.cloud.insert("\u{1}into".into(), Vec::new());
    }
    let mut rig = Rig::new();
    rig.app.files = ProjectFiles::with_provider(Box::new(mem.clone()));
    rig.app.song = Song::default();
    mem.list_cloud();
    rig.frame(vec![]);
    mem.deliver();
    for _ in 0..3 {
        rig.frame(vec![]);
    }
    assert_eq!(rig.app.song.channels.len(), 1, "not on the empty song");

    let mut song = Song::default();
    song.insert_channel(1, ChannelKind::Drums).unwrap();
    song.channels[1].name = "Mis drums".into();
    let bytes = crate::flm::write(&song).unwrap();
    let opened = (rig.app.files).replace(Replace::Dropped("Milan.flm".into(), bytes));
    rig.app.song = opened.unwrap();
    rig.frame(vec![]);
    let names: Vec<_> = (rig.app.song.channels.iter())
        .map(|c| c.name.as_str())
        .collect();
    assert_eq!(names[1..], ["Mis drums", "Pad"]);
}

/// The web: an `.flp` whose plugin does not run here plays the user's recorded copy of it, its notes as they were.
#[test]
fn an_flp_plays_the_recorded_copy_of_its_plugin() {
    use crate::flp::tests::{ev, flp, note, utf16};
    use crate::flp::{Value, id};
    // "Kick" asks for a drum stand-in, which turns the notes into hits.
    let wrapper = {
        let mut state = 10u32.to_le_bytes().to_vec();
        state.extend(54u32.to_le_bytes());
        state.extend(16u64.to_le_bytes());
        state.extend(b"FabFilter Twin 2");
        Value::var(state)
    };
    let project = flp(
        96,
        vec![
            ev(id::VERSION, Value::var(b"24.2.2.4597\0".to_vec())),
            ev(id::PAT_NEW, Value::U16(1)),
            ev(id::PAT_NOTES, Value::var(note(0, 0, 96, 67, 100))),
            ev(id::CH_NEW, Value::U16(0)),
            ev(id::CH_TYPE, Value::U8(2)),
            ev(id::PLUGIN_NAME, utf16("Fruity Wrapper")),
            ev(id::DISPLAY_NAME, utf16("Kick Lead")),
            ev(id::PLUGIN_STATE, wrapper),
        ],
    );
    let mem = MemFiles::with_file("Song.flp", &project);
    let sfz = "\u{1}plugins/Kick Lead/Kick Lead.sfz";
    {
        let mut cloud = mem.0.borrow_mut();
        let text = b"<region> sample=Kick Lead/C3.ogg pitch_keycenter=60".to_vec();
        cloud.cloud.insert(sfz.into(), text);
        cloud
            .cloud
            .insert(format!("\u{1}source/Twin 2{sfz}"), b"not a file".to_vec());
    }
    let mut rig = Rig::new();
    rig.app.files = ProjectFiles::with_provider(Box::new(mem.clone()));
    rig.app.song = Song::default();
    rig.app.files.open();
    rig.frame(vec![]);
    rig.frame(vec![]);
    let kind = |rig: &Rig| rig.app.song.channels[1].kind;
    assert_eq!(kind(&rig), ChannelKind::Drums, "the stand-in");
    mem.list_cloud();
    rig.frame(vec![]);
    assert_eq!(mem.0.borrow().fetches, [sfz]);
    assert_eq!(kind(&rig), ChannelKind::Drums, "not before it is here");
    mem.deliver();
    rig.frame(vec![]);
    rig.frame(vec![]);
    // The plugin itself with the copy in it: where it is installed, it plays.
    let channel = &rig.app.song.channels[1];
    let module = &channel.rack.modules[0];
    assert_eq!(module.type_id, crate::song::plugin::PLUGIN_INSTRUMENT);
    assert_eq!(module.title(), "FabFilter Twin 2");
    let data = module.file.custom_data.as_deref();
    let sf2d = crate::flm::sf2d::Sf2d::read(data.unwrap()).unwrap();
    let dir = rig.app.files.soundfonts_dir().unwrap().join("Grabados");
    let path = dir.join("Kick Lead/Kick Lead.sfz");
    assert_eq!(rig.app.files.library_path(&sf2d.path), Some(path));
    let clips = &channel.lanes[0].clips;
    assert!(
        clips
            .iter()
            .flat_map(|c| &c.events)
            .all(|e| matches!(e, crate::song::Event::Note { key: 67, .. }))
    );
    assert!(clips.iter().any(|c| !c.events.is_empty()));
    // The SoundFont Player's picker lists the copy's folder.
    let library = rig.app.files.preset_library(&["sfz"]);
    let listed = library.list(Some(&dir)).unwrap();
    assert!(listed.iter().any(|e| e.is_folder && e.name == "Kick Lead"));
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
    // Its knobs are what the user sees.
    assert_eq!(rig.overlays(), [Overlay::Rack(1)]);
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
    assert_eq!(
        lines[0], "«Copia de mi Autotune» quedó imitado",
        "{lines:?}"
    );
    let files = &rig.app.files;
    let path = files
        .captured_presets()
        .unwrap()
        .join("Copia de mi Autotune.flmpst");
    let preset = files.read_user_file(&path).unwrap();
    let found = crate::flm::read_preset(&preset, Some(AUTOTUNE)).unwrap();
    assert!((found.params[TRANSPOSE] - 0.625).abs() < 0.01, "{found:?}");
    assert!((found.params[SCALE] - 1.0 / 23.0).abs() < 0.01, "{found:?}");
    assert_eq!(rig.app.song.channels.len(), 2, "the song is as it was");
}

/// A plugin that is not installed here plays the copy its module carries, which a save keeps and the song's sounds have.
#[test]
fn a_missing_plugin_plays_the_copy_it_carries() {
    use crate::song::plugin::{PLUGIN_INSTRUMENT, PluginRef};
    let mut rig = capture(SynthKind::MiniSynth);
    let dir = rig.app.files.soundfonts_dir().unwrap();
    let path = dir.join("Grabados/MiniSynth/Mi pad.sfz");
    let data = crate::flm::sf2d::Sf2d {
        path: rig.app.files.shorthand(&path).unwrap(),
        patch: 0,
    };
    let mut module = crate::song::ModuleInstance::new(PLUGIN_INSTRUMENT, 7);
    module.file.plugin = Some(Box::new(PluginRef {
        format: "vst3".into(),
        id: "00".into(),
        name: "Not Here".into(),
        state: b"knobs".as_slice().into(),
        ..PluginRef::default()
    }));
    module.file.custom_data = Some(data.write(None).unwrap());
    let song = &mut rig.app.song;
    song.channels[1].kind = ChannelKind::Instrument;
    song.channels[1].rack.modules = vec![module];
    let clip = song.channels[1].lanes[0].add_clip(0, 4.0);
    clip.events.push(crate::song::Event::Note {
        pos: 0,
        len_beats: 2.0,
        key: 60,
        velocity: 200,
        pan: 127,
        slide: false,
    });
    rig.frame(vec![]);
    let told = crate::plugins::take_notices();
    assert!(told.is_empty(), "it plays: {told:?}");
    let bytes = crate::flm::write(&rig.app.song).unwrap();
    let song = crate::flm::read(&bytes).unwrap();
    let kept = &song.channels[1].rack.modules[0].file;
    assert_eq!(&*kept.plugin.as_ref().unwrap().state, b"knobs");
    let mut samples = crate::sample_cache::SampleCache::default();
    samples.load(&song, &crate::sample_cache::reader(&rig.app.files));
    let spec = crate::render::RenderSpec {
        range: crate::render::RenderRange::Full,
        remainder: crate::render::Remainder::Cut,
        normalize: false,
        high_quality: false,
        rate: 44_100,
        solo: None,
        master_effects: true,
    };
    let render = crate::render::Render::new(&song, &samples, spec).unwrap();
    let mut stream = render.finish().unwrap();
    let mut loud = 0.0f32;
    while !stream.done() {
        for x in stream.step().into_iter().flatten().flatten() {
            loud = loud.max(x.abs());
        }
    }
    assert!(loud > 0.01, "{loud}");
}

/// A mapped plugin's card: its presets load, are heard, saved and deleted; `General` is not.
#[cfg(desktop)]
#[test]
fn a_mapped_plugin_keeps_its_presets() {
    use crate::plugins::cloud;
    use crate::song::plugin::{PLUGIN_INSTRUMENT, PluginRef};
    use crate::ui::rack::PresetAsk;
    let map = honeydew_audio::automap::Map {
        plugin: "Hybrid Test".into(),
        ..Default::default()
    };
    let mut rig = Rig::new();
    let user = std::env::temp_dir().join(format!("yc-presets-{}", std::process::id()));
    rig.app.files = ProjectFiles::on_disk(&user);
    let mut module = crate::song::ModuleInstance::new(PLUGIN_INSTRUMENT, 0);
    module.params = vec![0.0, 0.25];
    module.file.custom_data = Some(map.write());
    module.file.plugin = Some(Box::new(PluginRef {
        name: "Hybrid Test".into(),
        ..PluginRef::default()
    }));
    for (name, value) in [("Whistle", 0.75), ("General", 0.25)] {
        module.params[1] = value;
        module.file.preset_name = name.into();
        (rig.app.keep_preset("Hybrid Test", name, None, &module)).unwrap();
    }
    let names = || -> Vec<String> { cloud::of("Hybrid Test").into_iter().map(|p| p.1).collect() };
    assert_eq!(names(), ["General", "Whistle"]);
    let listed: Vec<_> = (cloud::list().iter())
        .filter(|p| p.name.contains("Hybrid Test"))
        .map(|p| p.name)
        .collect();
    assert_eq!(listed, ["Hybrid Test"], "one plugin in the menus");

    let kind = crate::song::ChannelKind::Synth(SynthKind::SoundFontPlayer);
    let index = (rig.app.song).insert_channel(1, kind).unwrap();
    let channel = &mut rig.app.song.channels[index];
    channel.rack.modules.clear();
    let id = channel.rack.add(PLUGIN_INSTRUMENT);
    channel.rack.get_mut(id).unwrap().load_preset(module);
    let channel = channel.id;
    let uid = |name: &str| {
        (cloud::of("Hybrid Test").iter())
            .find(|p| p.1 == name)
            .unwrap()
            .0
    };
    let of = |rig: &Rig| {
        let module = rig.app.song.channels[index].rack.get(id).unwrap();
        (module.file.preset_name.clone(), module.params[1])
    };
    rig.app.files.preset_asked = Some((channel, id, PresetAsk::Hear(uid("Whistle"))));
    rig.frame(vec![]);
    assert!(rig.app.gated.iter().any(|g| (g.1, g.2) == (index, 60)));
    assert_eq!(
        of(&rig),
        ("General".into(), 0.25),
        "audition leaves the project untouched"
    );
    rig.app.files.preset_asked = Some((channel, id, PresetAsk::Load(uid("Whistle"))));
    rig.frame(vec![]);
    assert_eq!(of(&rig), ("Whistle".into(), 0.75));

    let source = rig.app.song.channels[index].rack.get(id).unwrap().clone();
    let source = crate::project_files::PresetSource::Module(source);
    rig.app.files.ask_preset(source, channel);
    assert!(!rig.app.files.save_preset("general"), "it stays as it was");
    rig.app.files.message = None;
    assert!(rig.app.files.save_preset("Mi lead"));
    rig.frame(vec![]);
    assert_eq!(names(), ["General", "Mi lead", "Whistle"]);
    assert_eq!(of(&rig).0, "Mi lead");

    for name in ["General", "Whistle"] {
        rig.app.files.preset_asked = Some((channel, id, PresetAsk::Delete(uid(name))));
        rig.frame(vec![]);
    }
    assert_eq!(names(), ["General", "Mi lead"]);
    // The next start finds them on disk.
    for (uid, _) in cloud::of("Hybrid Test") {
        cloud::remove(uid);
    }
    rig.app.files.list_mapped();
    assert_eq!(names(), ["General", "Mi lead"]);
    let _ = std::fs::remove_dir_all(user);
}

/// A song's instrument plugin takes the user's map of it by itself, and a better one once it is mapped again; never a
/// worse one.
#[test]
fn a_songs_plugin_takes_its_map_and_a_better_one() {
    use crate::plugins::{cloud, maps};
    use crate::song::plugin::{PLUGIN_INSTRUMENT, PluginRef};
    let mapped = |likeness: f32| {
        let map = honeydew_audio::automap::Map {
            plugin: "Link Test".into(),
            likeness,
            ..Default::default()
        };
        let mut module = crate::song::ModuleInstance::new(PLUGIN_INSTRUMENT, 0);
        module.params = vec![0.0, 0.25];
        module.file.preset_name = "General".into();
        module.file.custom_data = Some(map.write());
        module.file.plugin = Some(Box::new(PluginRef {
            name: "Link Test".into(),
            params: [Default::default()].into(),
            ..PluginRef::default()
        }));
        module
    };
    let list = |likeness| {
        let module = mapped(likeness);
        let data = module.file.custom_data.clone();
        let path = "\u{1}plugins/Link Test/General/General.flmpst";
        let kind = cloud::Kind::Preset(std::sync::Arc::new(module));
        cloud::register(path, "Link Test: General", true, kind);
        data
    };
    let mut song = Song::default();
    let kind = ChannelKind::Synth(SynthKind::SoundFontPlayer);
    let index = song.insert_channel(1, kind).unwrap();
    let rack = &mut song.channels[index].rack;
    rack.modules.clear();
    let id = rack.add(PLUGIN_INSTRUMENT);
    let mut plain = mapped(0.0);
    plain.file.custom_data = None;
    plain.params[1] = 0.6;
    rack.get_mut(id).unwrap().load_preset(plain);
    assert!(!maps::link(&mut song), "not mapped yet");
    let of = |song: &Song| {
        let module = song.channels[index].rack.get(id).unwrap();
        (module.file.custom_data.clone(), module.params[1])
    };
    let first = list(0.3);
    assert!(maps::link(&mut song) && !maps::link(&mut song));
    assert_eq!(of(&song), (first, 0.6), "its knobs stay");
    let better = list(0.8);
    assert!(maps::link(&mut song));
    assert_eq!(of(&song), (better.clone(), 0.6));
    list(0.5);
    assert!(!maps::link(&mut song));
    assert_eq!(of(&song).0, better);
}

/// An equalizer that is not here plays by its map, its card shows its knobs, and a song keeps it.
#[test]
fn a_mapped_equalizer_plays_without_the_plugin() {
    use crate::plugins::maps;
    use crate::song::plugin::{PLUGIN_EFFECT, PluginRef};
    use honeydew_audio::eqmap::{Knob, Map, POINTS};
    let map = Map {
        plugin: "Eq Test".into(),
        stands: vec![0.5, 0.25],
        base: vec![0.0; POINTS],
        knobs: vec![Knob {
            param: 1,
            name: "Gain".into(),
            texts: vec!["-18 dB".into(), "0 dB".into(), "18 dB".into()],
        }],
        likeness: 0.9,
        ..Map::default()
    };
    let mut song = Song::default();
    let rack = &mut song.channels[0].rack;
    rack.modules.clear();
    let id = rack.add(PLUGIN_EFFECT);
    let module = rack.get_mut(id).unwrap();
    module.params = vec![1.0, 0.5, 1.0];
    module.file.custom_data = map.write();
    module.file.plugin = Some(Box::new(PluginRef {
        name: "Eq Test".into(),
        ..PluginRef::default()
    }));
    assert!(maps::has(module) && maps::corrector(module).is_none());
    let knobs = maps::knobs(module).unwrap();
    assert_eq!((knobs.len(), knobs[0].param), (1, 2));
    assert_eq!(knobs[0].text(1.0), "18 dB");
    assert!(crate::audio_bridge::SongAudioBridge::new(&song, 48_000.0).is_ok());

    let read = crate::flm::read(&crate::flm::write(&song).unwrap()).unwrap();
    let kept = maps::equalizer(&read.channels[0].rack.modules[0]).unwrap();
    assert_eq!(kept, map);
}

/// A compressor that is not here plays by its map: loud comes out softer, its card shows its knobs, a song keeps it.
#[test]
fn a_mapped_compressor_plays_without_the_plugin() {
    use crate::plugins::maps;
    use crate::song::plugin::{PLUGIN_EFFECT, PluginRef};
    use honeydew_audio::levelmap::{self, Ear, Link, Map, NOTHING};
    let mut base = NOTHING;
    (base[levelmap::THRESHOLD], base[levelmap::SLOPE]) = (-20.0, 0.5);
    let mut turned = [0.0; levelmap::LAWS];
    turned[levelmap::THRESHOLD] = -20.0;
    let map = Map {
        plugin: "Comp Test".into(),
        base,
        ear: Ear::default(),
        links: vec![Link {
            knob: 1,
            name: "Threshold".into(),
            texts: vec!["-20 dB".into(), "-40 dB".into()],
            stepped: false,
            points: vec![(0.0, [0.0; levelmap::LAWS]), (1.0, turned)],
        }],
        stands: vec![0.5, 0.0],
        missing: Vec::new(),
        likeness: 0.8,
    };
    let mut song = Song::default();
    let rack = &mut song.channels[0].rack;
    rack.modules.clear();
    let id = rack.add(PLUGIN_EFFECT);
    let module = rack.get_mut(id).unwrap();
    module.params = vec![1.0, 0.5, 0.0];
    module.file.custom_data = map.write();
    module.file.plugin = Some(Box::new(PluginRef {
        name: "Comp Test".into(),
        ..PluginRef::default()
    }));
    assert!(maps::has(module) && maps::equalizer(module).is_none());
    assert_eq!(maps::likeness(module), Some(0.8));
    let knobs = maps::knobs(module).unwrap();
    assert_eq!((knobs.len(), knobs[0].param), (1, 2));
    assert_eq!(knobs[0].text(1.0), "-40 dB");
    assert!(crate::audio_bridge::SongAudioBridge::new(&song, 48_000.0).is_ok());

    let read = crate::flm::read(&crate::flm::write(&song).unwrap()).unwrap();
    assert_eq!(
        maps::leveler(&read.channels[0].rack.modules[0]),
        Some(map.clone())
    );

    // A tone at 0 dB is 20 over the threshold, and half of that is taken away; 20 more with the knob up.
    use honeydew_audio::{ExternalEffect, ProcessContext, levelmap::Leveled};
    let mut copy = Leveled::new(map, &[0.5, 0.0], 48_000.0);
    let context = ProcessContext {
        sample_rate: 48_000.0,
        tempo_bpm: 120.0,
        start_beat: 0.0,
        playing: true,
    };
    for (value, db) in [(0.0, -10.0), (1.0, -20.0)] {
        copy.set_parameter(2, value);
        let tone = |i: usize| (std::f32::consts::TAU * i as f32 / 48.0).sin();
        let mut left: Vec<f32> = (0..48_000).map(tone).collect();
        let mut right = left.clone();
        copy.process(&mut left, &mut right, context);
        let peak = left[40_000..].iter().fold(0.0f32, |m, x| m.max(x.abs()));
        let heard = 20.0 * peak.log10();
        assert!((heard - db).abs() < 0.5, "{heard} dB, not {db}");
    }
}

/// A map is in a song's file once, whatever number of its modules play it, and in its plugin's general preset once.
#[test]
fn a_map_is_kept_once() {
    use crate::plugins::{cloud, maps};
    use crate::song::plugin::{PLUGIN_INSTRUMENT, PluginRef};
    let map = honeydew_audio::automap::Map {
        plugin: "Once Test".into(),
        others: vec![(0, 0.5); 5000],
        ..Default::default()
    };
    let module = |preset: &str| {
        let mut module = ModuleInstance::new(PLUGIN_INSTRUMENT, 0);
        module.file.preset_name = preset.into();
        module.file.custom_data = Some(map.write());
        module.file.plugin = Some(Box::new(PluginRef {
            name: "Once Test".into(),
            ..PluginRef::default()
        }));
        module
    };
    let mut song = Song::default();
    let kind = ChannelKind::Synth(SynthKind::SoundFontPlayer);
    for at in 1..4 {
        let index = song.insert_channel(at, kind).unwrap();
        let rack = &mut song.channels[index].rack;
        rack.modules.clear();
        let id = rack.add(PLUGIN_INSTRUMENT);
        rack.get_mut(id).unwrap().load_preset(module("Bass"));
    }
    let bytes = crate::flm::write(&song).unwrap();
    assert!(bytes.len() < 2 * map.write().len(), "{}", bytes.len());
    let read = crate::flm::read(&bytes).unwrap();
    for channel in &read.channels[1..4] {
        let data = &channel.rack.modules[0].file.custom_data;
        assert_eq!(data.as_deref(), Some(&map.write()[..]));
    }

    let list = |preset: ModuleInstance| {
        let name = preset.file.preset_name.clone();
        let path = format!("\u{1}plugins/Once Test/{name}/{name}.flmpst");
        let kind = cloud::Kind::Preset(std::sync::Arc::new(preset));
        cloud::register(&path, "Once Test", true, kind);
    };
    let mut lead = module("Lead");
    lead.file.custom_data = Some(maps::SHARED.to_vec());
    list(lead);
    let (uid, _) = cloud::of("Once Test")[0].clone();
    assert!(cloud::get(uid).is_none(), "nothing to play yet");
    list(module("General"));
    assert_eq!(cloud::of("Once Test").len(), 2);
    let cloud::Kind::Preset(lead) = cloud::get(uid).unwrap().kind else {
        panic!("a preset");
    };
    assert!(maps::has(&lead) && lead.file.preset_name == "Lead");
}

/// An `.flp`'s samples that are only in the cloud library come by themselves; one that could be two waits for a choice.
#[test]
fn an_flp_finds_its_samples_in_the_cloud() {
    use crate::flp::tests::{ev, flp, note, utf16};
    use crate::flp::{Value, id};
    let mut events = vec![
        ev(id::VERSION, Value::var(b"24.2.2.4597\0".to_vec())),
        ev(id::PAT_NEW, Value::U16(1)),
        ev(id::PAT_NOTES, Value::var(note(0, 0, 96, 60, 100))),
    ];
    for (i, name) in ["Bass", "Pluck"].into_iter().enumerate() {
        events.extend([
            ev(id::CH_NEW, Value::U16(i as u16)),
            ev(id::CH_TYPE, Value::U8(0)),
            ev(id::DISPLAY_NAME, utf16(name)),
            ev(id::SAMPLE_PATH, utf16(&format!("D:\\Kits\\{name}.wav"))),
        ]);
    }
    let mem = MemFiles::with_file("poles.flp", &flp(96, events));
    let wav = crate::sample_cache::tests::wav(&[0, 9000, -9000, 0]);
    for path in ["Kit/bass.WAV", "Uno/Pluck.wav", "Dos/Pluck.wav"] {
        (mem.0.borrow_mut().cloud).insert(path.into(), wav.clone());
    }
    let mut rig = Rig::new();
    rig.app.files = ProjectFiles::with_provider(Box::new(mem.clone()));
    rig.app.song = Song::default();
    mem.list_cloud();
    rig.frame(vec![]);
    rig.app.files.open();
    rig.frame(vec![]);
    rig.frame(vec![]);
    let lost = rig.app.files.lost();
    let of = |name: &str| lost.iter().find(|l| l.name == name).unwrap().clone();
    assert!(of("Bass.wav").coming && !of("Pluck.wav").coming);
    assert_eq!(
        of("Pluck.wav").like[..2],
        ["Dos/Pluck.wav", "Uno/Pluck.wav"]
    );
    rig.app
        .files
        .choose_lost("Pluck.wav", Some("Uno/Pluck.wav"));
    rig.frame(vec![]);
    let mut asked = mem.0.borrow().fetches.clone();
    asked.sort();
    assert_eq!(asked, ["Kit/bass.WAV", "Uno/Pluck.wav"]);
    mem.deliver();
    for _ in 0..3 {
        rig.frame(vec![]);
    }
    assert!(rig.app.files.lost().is_empty());
    for channel in &rig.app.song.channels[1..] {
        let data = channel.rack.modules.first().map(|m| m.type_id);
        assert_eq!(
            data,
            Some(SynthKind::DwSampler.type_id()),
            "{}",
            channel.name
        );
    }
}

/// A real effect whose plugin the user mapped takes its map in the song; one that was never mapped stays as it is.
#[test]
fn a_mapped_plugins_real_effect_carries_its_map() {
    use crate::plugins::cloud::{Kind, register, title};
    use crate::project_files::CLOUD_PLUGINS;
    use crate::song::ModuleInstance;
    use crate::song::plugin::{PLUGIN_EFFECT, PluginRef};

    let effect = |id: &str| {
        let mut module = ModuleInstance::new(PLUGIN_EFFECT, 9);
        module.file.plugin = Some(Box::new(PluginRef {
            format: "vst3".into(),
            id: id.into(),
            name: id.into(),
            ..Default::default()
        }));
        module
    };
    let mut map = effect("CARRY");
    map.file.preset_name = "General".into();
    map.file.custom_data = Some([honeydew_audio::eqmap::MAGIC, b"x"].concat());
    let path = format!("{CLOUD_PLUGINS}CARRY/General/General.flmpst");
    let kind = Kind::Preset(std::sync::Arc::new(map.clone()));
    register(&path, &title("CARRY", "General"), false, kind);
    let mut rig = Rig::with_synth();
    let modules = &mut rig.app.song.channels[1].rack.modules;
    modules.extend([effect("CARRY"), effect("OTHER")]);
    rig.app.carry_maps();
    let modules = &rig.app.song.channels[1].rack.modules;
    let data = |i: usize| modules[modules.len() - i].file.custom_data.clone();
    assert_eq!((data(2), data(1)), (map.file.custom_data, None));
}

/// Records the synth, then it again by itself once `change` was made to it; the copies noted for the two.
#[cfg(desktop)]
fn recorded_twice(change: impl FnOnce(&mut ModuleInstance)) -> Vec<String> {
    use crate::app::capture::Whose;
    let mut rig = capture(SynthKind::MiniSynth);
    rig.app.song.channels[1].name = "Otro".into();
    change(&mut rig.app.song.channels[1].rack.modules[0]);
    rig.app.capture(1, Whose::Itself);
    while rig.app.recording.is_some() {
        rig.frame(vec![]);
    }
    let dir = rig.app.files.soundfonts_dir().unwrap();
    let list = dir.join("Grabados/ya-grabados.txt");
    let text = String::from_utf8(rig.app.files.read_user_file(&list).unwrap()).unwrap();
    let copies = text.lines().filter_map(|l| l.split_once('\t'));
    copies.map(|(_, copy)| copy.to_owned()).collect()
}

/// A plugin's state may differ each time with the same preset: what sounds the same is not kept twice.
#[cfg(desktop)]
#[test]
fn a_sound_recorded_before_is_not_kept_again() {
    // `Slide Time`, which no single note plays.
    let copies = recorded_twice(|synth| synth.params[3] = 0.1);
    assert_eq!(copies, ["MiniSynth/Mi pad.sfz"; 2]);
}

#[cfg(desktop)]
#[test]
fn another_sound_of_the_same_plugin_is_kept() {
    // `FLT Freq`.
    let copies = recorded_twice(|synth| synth.params[9] = 0.6);
    assert_eq!(copies, ["MiniSynth/Mi pad.sfz", "MiniSynth/Otro.sfz"]);
}

/// A track called by the plugin it had is called by the one that took its place; a name of the user's stays.
#[cfg(desktop)]
#[test]
fn a_replaced_plugins_name_does_not_stay() {
    use crate::plugins::cloud::{Kind, register, title};
    use crate::project_files::CLOUD_PLUGINS;
    use crate::song::plugin::{PLUGIN_INSTRUMENT, PluginRef};
    let mut module = ModuleInstance::new(PLUGIN_INSTRUMENT, 9);
    module.file.plugin = Some(Box::new(PluginRef {
        format: "vst2".into(),
        id: "1".into(),
        name: "Hybrid".into(),
        ..Default::default()
    }));
    let old = Kind::Preset(std::sync::Arc::new(module.clone()));
    let path = format!("{CLOUD_PLUGINS}Purity/FM EP/FM EP.flmpst");
    register(&path, &title("Purity", "FM EP"), true, old);
    let mut rig = Rig::with_synth();
    rig.app.song.channels[1].rack.modules = vec![module];
    for (was, is) in [
        ("Purity", "Hybrid"),
        ("Purity (2)", "Hybrid"),
        ("Hybrid 2", "Hybrid 2"),
        ("Campanas", "Campanas"),
        ("", ""),
    ] {
        rig.app.song.channels[1].name = was.into();
        rig.app.name_by_plugin();
        assert_eq!(rig.app.song.channels[1].name, is, "{was}");
    }
}

/// A third-party plugin in its preset `name`, as Purity keeps it, with the third-party effect `fx` after it.
#[cfg(desktop)]
fn in_preset(name: &str, fx: Option<&str>) -> crate::song::Channel {
    use crate::song::plugin::{PLUGIN_EFFECT, PLUGIN_INSTRUMENT, PluginRef};
    let plugin = |type_id, id: &str, called: &str, state: Vec<u8>| {
        let mut module = ModuleInstance::new(type_id, if type_id == PLUGIN_EFFECT { 2 } else { 1 });
        module.params = [1.0].into_iter().collect();
        module.file.plugin = Some(Box::new(PluginRef {
            format: "vst2".into(),
            id: id.into(),
            name: called.into(),
            state: state.into(),
            ..Default::default()
        }));
        module
    };
    let mut state = vec![0; 60];
    state[26..26 + name.len()].copy_from_slice(name.as_bytes());
    let mut channel = Rig::with_synth().app.song.channels[1].clone();
    channel.rack.modules = vec![plugin(PLUGIN_INSTRUMENT, "4C584352", "Purity", state)];
    (channel.rack.modules).extend(fx.map(|fx| plugin(PLUGIN_EFFECT, "9", fx, b"eq".to_vec())));
    channel
}

#[cfg(desktop)]
#[test]
fn hybrid_says_the_preset_it_is_in() {
    let told = |id: &str, said: &[u8]| {
        let plugin = crate::song::plugin::PluginRef {
            id: id.into(),
            state: [b"VST3/x \xff\xff".as_slice(), said, b"\0\xd9q\x0b"]
                .concat()
                .into(),
            ..Default::default()
        };
        plugin.preset()
    };
    let name = Some("13 Soft Sine Pad".to_owned());
    let said = b"05 Soft Pads/13 Soft Sine Pad";
    assert_eq!(told("64726248", said), name);
    assert_eq!(told("97FF2B90447FA3BCC58A588BC331712B", said), name);
    assert_eq!(told("64726248", b"Soft Pads/Sine"), None);
    assert_eq!(told("ABCDEF019182FAEB726546584E455855", said), None);
}

#[cfg(desktop)]
#[test]
fn a_recording_is_of_the_preset_with_its_effects() {
    use crate::song::capture::{effects_name, key, within};
    let plain = in_preset("Breath Bell 2", None);
    let mut with = in_preset("Breath Bell 2", Some("Pro-Q 4"));
    let preset = |c: &crate::song::Channel| c.rack.modules[0].file.plugin.as_ref()?.preset();
    assert_eq!(preset(&with).as_deref(), Some("Breath Bell 2"));
    assert_eq!(
        (effects_name(&plain), effects_name(&with)),
        (String::new(), " + Pro-Q 4".into())
    );
    assert!(key(&plain).is_some());
    assert_ne!(key(&plain), key(&with));
    assert_ne!(key(&plain), key(&in_preset("Vintage EP 2", None)));
    // The effect plays once: it is in the recording that says so, and only there.
    let play = |c: &mut crate::song::Channel, file: &str| {
        let path = crate::flm::chunk::ContentPath::Plain(format!("/x/{file}"));
        let data = crate::flm::sf2d::Sf2d { path, patch: 0 }.write(None);
        c.rack.modules[0].file.custom_data = data.ok();
        within(c)
    };
    assert_eq!(play(&mut with, "Breath Bell 2 + Pro-Q 4.sfz"), 1..2);
    assert!(play(&mut with, "Breath Bell 2.sfz").is_empty());
    // Turned off, it is not in it.
    with.rack.modules[1].params[0] = 0.0;
    assert_eq!(key(&with), key(&plain));
}

/// What a phone leaves Purity at, in its window on the Mac, sounds in the song without the Mac once it is recorded.
#[cfg(desktop)]
#[test]
fn what_the_phone_picked_is_recorded_and_plays_without_the_plugin() {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use serde_json::json;
    let mem = MemFiles::default();
    let mut rig = Rig::with_synth();
    rig.app.files = ProjectFiles::with_provider(Box::new(mem.clone()));
    let mut channel = in_preset("Breath Bell 2", None);
    channel.id = rig.app.song.channels[1].id;
    rig.app.song.channels[1] = channel;
    let picked = in_preset("Vintage EP 2", None);
    let state = &picked.rack.modules[0].file.plugin.as_ref().unwrap().state;
    let mut window = json!({ "do": "window", "channel": rig.app.song.channels[1].id, "module": 1,
        "state": STANDARD.encode(state), "params": [] });
    let told = rig.app.asked_by_page(window.clone()).unwrap();
    let sound = &told["sound"];
    assert_eq!(sound["name"], "Vintage EP 2");
    assert_eq!(sound["effects"], false);
    let key = crate::song::capture::key(&picked).unwrap();
    assert_eq!(sound["state"], key.as_str());
    // As cloud/site/studio-cloud.js lists what it kept (`recorded`).
    let at = "\u{1}plugins/Purity/Vintage EP 2/Vintage EP 2";
    for (path, bytes) in [
        (
            format!("{at}.sfz"),
            &b"<region> sample=Vintage EP 2/notas.ogg"[..],
        ),
        (format!("{at}/notas.ogg"), b"ogg"),
    ] {
        mem.0.borrow_mut().cloud.insert(path, bytes.to_vec());
    }
    let list = json!([
        format!("{at}.sfz"),
        format!("{at}/notas.ogg"),
        format!("\u{1}source/Purity{at}.sfz"),
        format!("\u{1}sounds/{key}{at}.sfz"),
    ]);
    (rig.app
        .asked_by_page(json!({ "do": "recorded", "modules": list })))
    .unwrap();
    for _ in 0..200 {
        rig.frame(vec![]);
        mem.deliver();
    }
    let module = &rig.app.song.channels[1].rack.modules[0];
    let plays = crate::flm::sf2d::Sf2d::read(module.file.custom_data.as_deref().unwrap()).unwrap();
    let path = rig.app.files.library_path(&plays.path).unwrap();
    assert!(
        path.ends_with("Purity/Vintage EP 2/Vintage EP 2.sfz"),
        "{path:?}"
    );
    // The account has it now.
    window["state"] = STANDARD.encode(&state[..]).into();
    assert_eq!(rig.app.asked_by_page(window).unwrap(), json!({}));
}
