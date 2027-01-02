//! Ready-made beats dropped on the editor (`app/beats.rs`), and a song's drums handed out as one.

use super::*;
use crate::history::Step;

/// A frame in which a beat file drops: `json`, and one sample when `sample` names it.
fn drop_beat(rig: &mut Rig, json: &str, sample: Option<&str>) {
    let wav = crate::sample_cache::tests::wav(&[0; 4_410]);
    let mut files = vec![("beat.json".to_owned(), json.as_bytes().to_vec())];
    files.extend(sample.map(|name| (name.to_owned(), wav)));
    let bytes = crate::zip::write(&files).unwrap();
    rig.time += 0.1;
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, vec2(1170.0, 540.0))),
        dropped_files: vec![egui::DroppedFile {
            name: "x.ycbeat".into(),
            bytes: Some(bytes.into()),
            ..Default::default()
        }],
        time: Some(rig.time),
        ..Default::default()
    };
    let Rig { ctx, app, out, .. } = rig;
    *out = ctx.run(input, |ctx| app.frame(ctx, |_, _| None));
    rig.frame(vec![]);
}

const BEAT: &str = r#""name":"Trap general","bars":2,"rows":[
  {"name":"808","file":"808 aa.wav","builtin":"Kick","tone":3,"hits":[[0,0,1],[7,0,0.5],[16,0,1]]},
  {"name":"Hat","builtin":"Closed Hat","hits":[[2,0,1],[2,0.5,1]]}]"#;

fn drums(rig: &Rig) -> usize {
    (rig.app.song.channels.iter())
        .filter(|c| c.kind == ChannelKind::Drums)
        .count()
}

#[test]
fn a_tried_beat_comes_and_goes_and_a_kept_one_is_one_undo_step() {
    let mut rig = Rig::new();
    let before = rig.app.song.channels.len();
    let steps = rig.app.history.steps();
    let tried = format!(r#"{{"mode":"try","len":4,{BEAT}}}"#);
    drop_beat(&mut rig, &tried, Some("808 aa.wav"));
    drop_beat(&mut rig, &tried, Some("808 aa.wav"));
    assert_eq!(rig.app.song.channels.len(), before + 1);
    assert!(rig.app.main_screen.playing);
    drop_beat(&mut rig, r#"{"mode":"cancel"}"#, None);
    assert_eq!(rig.app.song.channels.len(), before);
    assert_eq!(rig.app.history.steps(), steps);

    drop_beat(&mut rig, &tried, Some("808 aa.wav"));
    drop_beat(&mut rig, r#"{"mode":"keep"}"#, None);
    assert_eq!(rig.app.history.steps(), steps + 1);
    let ch = rig.app.song.channels.last().unwrap();
    let kit = ch.drum_kit.as_ref().unwrap();
    assert_eq!((ch.name.as_str(), kit.slots.len()), ("Trap general", 2));
    let clip = &ch.lanes[0].clips[0];
    assert_eq!((clip.loop_len_beats, clip.visible_len_beats), (8.0, 16.0));
    assert_eq!(clip.events.len(), 5);
    // Kept as a beat again it is the same one.
    let (state, samples) = super::super::beats::export(&rig.app.song, &rig.app.files, (0, 2), true);
    let rows = &state["channels"][0]["rows"];
    assert_eq!(
        rows[0]["hits"],
        serde_json::json!([[0.0, 1.0], [7.0, 128.0 / 255.0], [16.0, 1.0]])
    );
    assert_eq!(
        (&rows[0]["tone"], &rows[1]["builtin"]),
        (&3.0.into(), &"Closed Hat".into())
    );
    assert_eq!(samples[0].0, "My Samples/Beats/808 aa.wav");
    rig.app.step(&rig.ctx.clone(), Step::Undo, 0);
    assert_eq!(rig.app.song.channels.len(), before);
}

#[test]
fn a_beat_in_the_place_of_others_leaves_what_they_play_around_it() {
    let mut rig = Rig::new();
    let count = drums(&rig);
    drop_beat(
        &mut rig,
        &format!(r#"{{"mode":"new","tempo":140,"len":8,{BEAT}}}"#),
        None,
    );
    assert_eq!(rig.app.song.tempo_bpm, 140.0);
    drop_beat(
        &mut rig,
        &format!(r#"{{"mode":"new","at":2,"len":2,"replace":true,{BEAT}}}"#),
        None,
    );
    assert_eq!(drums(&rig), count + 2);
    let mut ours = (rig.app.song.channels.iter()).filter(|c| c.name.starts_with("Trap general"));
    // The new one's rows are over those of the one it stands in for.
    assert_eq!(ours.next().unwrap().lanes[0].clips.len(), 1);
    let first = ours.next().unwrap();
    let mut spans: Vec<_> = (first.lanes[0].clips.iter())
        .map(|c| {
            (
                c.start_tick / (4 * crate::song::PPQ),
                c.visible_len_beats,
                c.offset_beats,
            )
        })
        .collect();
    spans.sort_by_key(|s| s.0);
    assert_eq!(spans, [(0, 8.0, 0.0), (4, 16.0, 0.0)]);
}

#[test]
fn a_melody_plays_on_a_synth_or_on_its_sample() {
    let mut rig = Rig::new();
    let notes = r#""notes":[[0,4,60,0.8],[4,2,63,0.8]],"bars":1"#;
    drop_beat(
        &mut rig,
        &format!(r#"{{"mode":"new","name":"Lead",{notes}}}"#),
        None,
    );
    let ch = rig.app.song.channels.last().unwrap();
    assert_eq!(ch.kind, ChannelKind::Synth(SynthKind::MiniSynth));
    assert_eq!(ch.lanes[0].clips[0].events.len(), 2);
    let json = format!(r#"{{"mode":"new","file":"b.wav","root":48,{notes}}}"#);
    drop_beat(&mut rig, &json, Some("b.wav"));
    let ch = rig.app.song.channels.last().unwrap();
    assert_eq!(ch.kind, ChannelKind::Synth(SynthKind::DwSampler));
}

#[test]
fn full_beat_trials_replace_every_layer_and_undo_together() {
    let mut rig = Rig::new();
    let before = rig.app.song.channels.len();
    let json = r#"{"mode":"try","name":"Kit","bars":2,"rows":[{"name":"Hat","builtin":"Closed Hat","hits":[[2,0,1],[2,0.5,1]]}],"layers":[{"mode":"try","name":"Lead","bars":2,"notes":[[0,4,60,0.8]]}]}"#;
    for _ in 0..2 {
        drop_beat(&mut rig, json, None);
        assert_eq!(rig.app.song.channels.len(), before + 2);
        assert_eq!(
            rig.app.song.channels[before].lanes[0].clips[0].events.len(),
            2
        );
        assert_eq!(
            rig.app.song.channels[before + 1].lanes[0].clips[0]
                .events
                .len(),
            1
        );
    }
    drop_beat(&mut rig, r#"{"mode":"keep"}"#, None);
    rig.app.step(&rig.ctx.clone(), Step::Undo, 0);
    assert_eq!(rig.app.song.channels.len(), before);
}

const KIT_AND_LEAD: &str = r#"{"mode":"new","bars":4,"len":4,"rows":[{"name":"Kick","builtin":"Kick","hits":[[0,0,1],[48,0,1]]},{"name":"Hat","builtin":"Closed Hat","hits":[[2,0,1]]}],"layers":[{"mode":"new","name":"Lead","bars":4,"len":4,"notes":[[0,4,60,0.8],[52,4,63,0.8]]}]}"#;

#[test]
fn the_bars_asked_for_are_told_with_only_what_is_picked() {
    let mut rig = Rig::new();
    drop_beat(&mut rig, KIT_AND_LEAD, None);
    let export = |rig: &Rig, span, sound| {
        super::super::beats::export(&rig.app.song, &rig.app.files, span, sound)
    };
    let (state, samples) = export(&rig, (0, 4), false);
    assert!(samples.is_empty());
    let channels = state["channels"].as_array().unwrap();
    assert_eq!(channels.len(), 2);
    let notes = |ch: &serde_json::Value| ch["notes"].as_array().map_or(0, Vec::len);
    assert_eq!(channels[0]["rows"].as_array().unwrap().len(), 2);
    assert_eq!(notes(&channels[1]), 2);
    assert!(channels[1]["hit"].is_null());
    // The last bar alone: its kick and the second note.
    let (state, _) = export(&rig, (3, 1), false);
    assert_eq!(state["channels"][0]["rows"].as_array().unwrap().len(), 1);
    assert_eq!(state["channels"][1]["notes"][0][0], 4.0);
}

#[test]
fn listening_to_a_part_leaves_the_song_as_it_is() {
    let mut rig = Rig::new();
    drop_beat(&mut rig, KIT_AND_LEAD, None);
    let steps = rig.app.history.steps();
    let song = rig.app.song.clone();
    let kit = song.channels.iter().find(|c| c.name == "Beat").unwrap().id;
    let listen = format!(r#"{{"mode":"listen","at":1,"bars":2,"picks":[[{kit},[1]]]}}"#);
    drop_beat(&mut rig, &listen, None);
    assert!(rig.app.main_screen.playing);
    let bar = 4 * crate::song::PPQ;
    assert_eq!(rig.app.engine_loop(), Some((bar, 3 * bar)));
    let heard = rig.app.listen.as_ref().unwrap().song(&rig.app.song);
    let events = |song: &crate::song::Song| -> usize {
        let clips = song
            .channels
            .iter()
            .flat_map(|c| &c.lanes)
            .flat_map(|l| &l.clips);
        clips.map(|c| c.events.len()).sum()
    };
    assert_eq!(events(&heard), 1);
    drop_beat(&mut rig, r#"{"mode":"hush"}"#, None);
    assert!(!rig.app.main_screen.playing && rig.app.listen.is_none());
    assert_eq!(events(&rig.app.song), events(&song));
    assert_eq!(rig.app.engine_loop(), song.play_loop);
    assert_eq!(rig.app.history.steps(), steps);
}

#[test]
fn sounds_picked_go_in_the_drums_there_are_and_change_nothing_else() {
    let mut rig = Rig::new();
    let add = |file: &str| {
        format!(
            r#"{{"mode":"add","rows":[{{"name":"Mi kick","file":"{file}","builtin":"Kick"}}]}}"#
        )
    };
    drop_beat(
        &mut rig,
        &format!(r#"{{"mode":"new","len":4,{BEAT}}}"#),
        None,
    );
    let (made, steps) = (rig.app.song.clone(), rig.app.history.steps());
    drop_beat(&mut rig, &add("kick bb.wav"), Some("kick bb.wav"));
    let index = made.channels.len() - 1;
    let pads = |rig: &Rig, c: usize| {
        rig.app.song.channels[c]
            .drum_kit
            .as_ref()
            .unwrap()
            .slots
            .len()
    };
    assert_eq!(
        (rig.app.song.channels.len(), pads(&rig, index)),
        (index + 1, 3)
    );
    assert_eq!(
        rig.app.song.channels[index].lanes,
        made.channels[index].lanes
    );
    assert_eq!(rig.app.history.steps(), steps + 1);
    let slot = &rig.app.song.channels[index]
        .drum_kit
        .as_ref()
        .unwrap()
        .slots[2];
    assert_eq!(slot.file.custom_pad_name, "Mi kick");
    assert!(slot.file.path.is_some());
    // A full kit: the next goes in new drums.
    for _ in 0..14 {
        drop_beat(&mut rig, &add("kick bb.wav"), Some("kick bb.wav"));
    }
    assert_eq!((pads(&rig, index), pads(&rig, index + 1)), (16, 1));
}
