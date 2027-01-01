//! The recorded copy of a plugin an `.flp` asks for: a channel whose plugin does not run here plays a stand-in
//! ([`crate::smf::gm::stand_in`]), and the instrument the user recorded from that plugin, once the cloud library lists
//! it, plays in its place.

use std::path::{Path, PathBuf};

use super::ProjectFiles;
use crate::flp::import::Replaced;
use crate::song::plugin::PluginRef;
use crate::song::{Channel, Song, capture};

/// A channel that plays a stand-in for a plugin.
#[derive(Clone, Debug)]
pub(super) struct Wanted {
    /// The channel, by id and name.
    channel: i32,
    name: String,
    plugin: String,
    /// It before the stand-in, whose notes a drum stand-in turned into hits.
    before: Channel,
    state: Option<PluginRef>,
}

/// A recorded instrument the cloud library lists.
#[derive(Clone, Debug)]
pub(super) struct Recorded {
    /// The plugin it was recorded from.
    pub source: String,
    pub path: PathBuf,
    /// The sounds it is the recording of ([`capture::key`]).
    pub sounds: Vec<String>,
}

/// The copy that takes a stand-in's place.
pub(crate) struct Swap {
    pub channel: usize,
    pub plugin: String,
    pub path: PathBuf,
    /// The channel before the stand-in.
    pub before: Channel,
    /// The plugin with its state, for where it is installed.
    pub state: Option<PluginRef>,
}

impl ProjectFiles {
    /// The last FLP open's `replaced` plugins of `song`, to look for among the recorded ones.
    pub(super) fn want_copies(&mut self, song: &Song, replaced: Vec<Replaced>) {
        self.wanted = (replaced.into_iter())
            .map(|r| Wanted {
                channel: song.channels[r.channel].id,
                name: song.channels[r.channel].name.clone(),
                plugin: r.plugin,
                before: r.before,
                state: r.state,
            })
            .collect();
    }

    /// The copy of the instrument `plugin` for a module or a channel with one of the `names`, else any preset of it: a
    /// song saved with the plugin has no stand-in. `None` until it is all here.
    pub(crate) fn copy_of(&mut self, plugin: &str, names: [&str; 2]) -> Option<PathBuf> {
        let named = (names.iter()).find_map(|name| best(&self.recorded, plugin, name));
        let any = || (self.recorded.iter()).find(|r| same_plugin(&r.source, plugin));
        let path = (named.or_else(|| any().map(|r| r.path.as_path())))?.to_owned();
        (!self.fetch(&path)).then_some(path)
    }

    /// The recording of the very preset `channel`'s plugin is in, with its effects: by its state, else by the name its
    /// state says, last that preset without the effects.
    pub(crate) fn recording_of(&self, channel: &Channel) -> Option<PathBuf> {
        let all = || self.recorded.iter().filter(|r| !is_preset(&r.path));
        let key = capture::key(channel)?;
        if let Some(found) = all().find(|r| r.sounds.contains(&key)) {
            return Some(found.path.clone());
        }
        let plugin = capture::instrument(channel)?.file.plugin.as_deref()?;
        let preset = plugin.preset()?;
        let named = |name: &str| {
            all().find(|r| {
                let stem = r.path.file_stem().unwrap_or_default().to_string_lossy();
                same_plugin(&r.source, &plugin.name) && words(&stem) == words(name)
            })
        };
        let whole = format!("{preset}{}", capture::effects_name(channel));
        let found = named(&whole).or_else(|| named(&preset));
        found.map(|r| r.path.clone())
    }

    /// The next channel of `song` whose plugin has a recorded copy, once all of the copy is here. Each is given once;
    /// nothing is until the cloud library is listed.
    pub(crate) fn take_copy(&mut self, song: &Song) -> Option<Swap> {
        if self.recorded.is_empty() {
            return None;
        }
        let mut at = 0;
        while let Some(wanted) = self.wanted.get(at) {
            let channel = (song.channels.iter())
                .position(|c| c.id == wanted.channel && c.name == wanted.name);
            let copy = best(&self.recorded, &wanted.plugin, &wanted.name).map(Path::to_owned);
            let (Some(channel), Some(path)) = (channel, copy) else {
                self.wanted.remove(at);
                continue;
            };
            if self.fetch(&path) {
                at += 1;
                continue;
            }
            let wanted = self.wanted.remove(at);
            return Some(Swap {
                channel,
                plugin: wanted.plugin,
                path,
                before: wanted.before,
                state: wanted.state,
            });
        }
        None
    }
}

/// The copy of `plugin` among `recorded` for the channel `name`: the one recorded on a channel of that name. Another
/// is another preset of it, whose sound is not the song's.
fn best<'a>(recorded: &'a [Recorded], plugin: &str, name: &str) -> Option<&'a Path> {
    let same = |r: &&Recorded| {
        let stem = r.path.file_stem().unwrap_or_default().to_string_lossy();
        same_plugin(&r.source, plugin) && words(&stem) == words(name)
    };
    // A recording of the preset sounds nearer than its mapped knobs.
    let exact = (recorded.iter().filter(|r| same(r))).min_by_key(|r| is_preset(&r.path));
    let found = exact.or_else(|| {
        // A mapped plugin's knobs also serve a second channel of the preset (`Sine Lead 2`): they can be turned.
        let base = name.trim_end_matches(|c: char| c.is_ascii_digit() || c == ' ');
        recorded.iter().find(|r| {
            let stem = r.path.file_stem().unwrap_or_default().to_string_lossy();
            is_preset(&r.path) && same_plugin(&r.source, plugin) && words(&stem) == words(base)
        })
    });
    // The plugin as it was mapped is nearer to it than another instrument.
    let general = |r: &&Recorded| {
        let stem = r.path.file_stem().unwrap_or_default();
        is_preset(&r.path)
            && same_plugin(&r.source, plugin)
            && stem == crate::plugins::cloud::GENERAL
    };
    let found = found.or_else(|| recorded.iter().find(general));
    found.map(|r| r.path.as_path())
}

/// A module preset (a mapped plugin's knobs), not a recording.
pub(crate) fn is_preset(path: &Path) -> bool {
    path.extension().is_some_and(|e| e == "flmpst")
}

/// `name`'s words, lower case.
fn words(name: &str) -> Vec<String> {
    (name.split(|c: char| !c.is_alphanumeric()))
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// Whether two names are one plugin's: the same words, or one with its maker's name in front (`FabFilter Twin 2`,
/// `Twin 2`).
fn same_plugin(a: &str, b: &str) -> bool {
    let (a, b) = (words(a), words(b));
    let (long, short) = if a.len() < b.len() { (b, a) } else { (a, b) };
    // A bare number is no name.
    let named = short.iter().any(|w| w.chars().any(char::is_alphabetic));
    named && long.ends_with(&short)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plugin_is_told_by_its_words() {
        assert!(same_plugin("FabFilter Twin 2", "Twin 2"));
        assert!(same_plugin("serum", "Serum"));
        assert!(!same_plugin("Serum 2", "Serum"));
        assert!(!same_plugin("Twin 3", "FabFilter Twin 2"));
        assert!(!same_plugin("", "Serum"));
        assert!(!same_plugin("2", "Twin 2"));
        let copy = |source: &str, path: &str| Recorded {
            source: source.into(),
            path: path.into(),
            sounds: Vec::new(),
        };
        let all = [
            copy("Twin 2", "a/Bass.sfz"),
            copy("Twin 2", "a/Sine Lead.sfz"),
            copy("Serum", "a/Pluck.sfz"),
        ];
        let best = |plugin, name| best(&all, plugin, name).map(|p| p.to_str().unwrap());
        assert_eq!(
            best("FabFilter Twin 2", "sine lead"),
            Some("a/Sine Lead.sfz")
        );
        assert_eq!(
            best("FabFilter Twin 2", "Sine Lead 2"),
            None,
            "another preset"
        );
        assert_eq!(best("Sylenth1", "Pluck"), None);
        let knobs = [copy("FabFilter Twin 2", "a/Sine Lead.flmpst")];
        let best = |name| super::best(&knobs, "Twin 2", name).is_some();
        assert!(best("Sine Lead") && best("Sine Lead 2") && !best("Pad"));
        let general = [copy("Hybrid", "a/General.flmpst")];
        assert!(super::best(&general, "Hybrid", "Pad").is_some());
    }
}
