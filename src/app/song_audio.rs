//! A song's file as audio, for the library's page to play a version without the studio (cloud/site/projects.js): the
//! project and the user files it plays go in, an MP3 comes out. It runs in a Worker of the page, in one go.

use crate::flm::chunk::{ContentPath, ContentRoot};
use crate::project_files::ProjectFiles;
use crate::project_files::export::{Done, Export, Job, Split};
use crate::render::RenderError;
use crate::sample_cache::SampleCache;
use crate::song::Song;
use crate::ui::save_dialog::{ExportFormat, RenderPage};
use crate::zip::Entry;

const RATE: u32 = 44_100;

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn render_song(
    project: &[u8],
    paths: Vec<String>,
    files: Vec<web_sys::js_sys::Uint8Array>,
    progress: &web_sys::js_sys::Function,
) -> Result<Vec<u8>, String> {
    let files: Vec<_> = (paths.into_iter().zip(files))
        .map(|(path, data)| Entry {
            path,
            data: data.to_vec(),
        })
        .collect();
    render(project, &files, &mut |done| {
        let _ = progress.call1(&wasm_bindgen::JsValue::NULL, &f64::from(done).into());
    })
}

/// The instruments of the project that only play where they are installed and have no copy in it, by name: its audio made
/// here would be without them.
#[cfg_attr(target_arch = "wasm32", wasm_bindgen::prelude::wasm_bindgen)]
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub fn lacks_plugins(project: &[u8]) -> String {
    let Ok(song) = crate::flm::read(project) else {
        return String::new();
    };
    let names: std::collections::BTreeSet<&str> = (song.channels.iter())
        .flat_map(|c| &c.rack.modules)
        .filter(|m| m.type_id == crate::song::plugin::PLUGIN_INSTRUMENT)
        .filter(|m| crate::song::freeze::third_party(m) && m.file.custom_data.is_none())
        .filter_map(|m| m.file.plugin.as_deref())
        .map(|p| p.name.as_str())
        .collect();
    names.into_iter().collect::<Vec<_>>().join(", ")
}

/// The song of `project` with its samples. `files` by their path in the user folder, as the song has them.
pub(super) fn prepare(project: &[u8], files: &[Entry]) -> Result<(Song, SampleCache), String> {
    let mut song = crate::flm::read(project).map_err(|e| e.to_string())?;
    let library = ProjectFiles::default();
    let bundled = crate::sample_cache::reader(&library);
    let read = |path: &ContentPath| match path {
        ContentPath::Shorthand {
            root: ContentRoot::User,
            relative,
        } => (files.iter())
            .find(|f| f.path == *relative)
            .map(|f| f.data.clone()),
        _ => bundled(path),
    };
    for module in song.channels.iter_mut().flat_map(|c| &mut c.rack.modules) {
        crate::panels::cstm::load_dw_program(module, &read);
    }
    let mut samples = SampleCache::default();
    samples.load(&song, &read);
    Ok((song, samples))
}

/// The render of `song` to an MP3.
pub(super) fn job(song: &Song, samples: &SampleCache) -> Result<Job, RenderError> {
    let export = Export {
        format: ExportFormat::Mp3,
        path: "song.mp3".into(),
        split: Split::Off,
        send: false,
    };
    Job::new(song, samples, export, RenderPage::default(), RATE)
}

#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
fn render(
    project: &[u8],
    files: &[Entry],
    progress: &mut dyn FnMut(f32),
) -> Result<Vec<u8>, String> {
    let (song, samples) = prepare(project, files)?;
    let failed = |e| match e {
        RenderError::Silent => "silent".to_owned(),
        e => format!("{e:?}"),
    };
    let mut job = job(&song, &samples).map_err(failed)?;
    loop {
        // About a second of the song between two reports.
        let mut blocks = 0;
        let done = job.step(&mut || {
            blocks += 1;
            blocks >= 40
        });
        progress(job.progress().done);
        match done {
            Some(Done::File(bytes)) => return Ok(bytes),
            Some(Done::Failed(e)) => return Err(failed(e)),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::{ChannelKind, Event};

    #[test]
    fn a_song_renders_from_its_file() {
        let mut song = Song::default();
        song.add_channel(ChannelKind::Drums);
        assert_eq!(
            render(&crate::flm::write(&song).unwrap(), &[], &mut |_| {}),
            Err("silent".into())
        );
        let clip = song.channels[1].lanes[0].add_clip(0, 4.0);
        clip.events = vec![Event::Drum {
            pos: 0,
            len_beats: 0.25,
            pad: 0,
            velocity: 200,
            pan: 127,
            value: 0x7FFF,
            repeat: 0,
        }];
        let mut last = 0.;
        let mp3 = render(&crate::flm::write(&song).unwrap(), &[], &mut |p| last = p).unwrap();
        assert!(mp3.len() > 4_000 && last > 0.9, "{} {last}", mp3.len());
        assert!(render(b"no", &[], &mut |_| {}).is_err());
    }
}
