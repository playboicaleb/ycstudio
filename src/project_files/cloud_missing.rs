//! The samples an `.flp` asks for that are not on this device, looked for in the user's cloud library: one found there
//! by its name comes by itself, one that could be several (or is only like some) waits for the user to choose
//! ([`crate::app`]'s window). On the web the library is listed in the user folder ([`ProjectFiles::remote`]); on the
//! desktop the app hands its list over ([`ProjectFiles::set_cloud_sounds`]) and brings the bytes.

use std::collections::{BTreeMap, BTreeSet};

use super::ProjectFiles;
use crate::song::Song;

/// How many files a missing one is offered at first.
const OFFERED: usize = 6;

/// What is known of a missing sample.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) enum Search {
    /// Not found, or not looked for yet.
    #[default]
    Open,
    /// This file of the cloud library is on its way.
    Coming(String),
    /// The user said to leave it.
    Left,
}

/// A missing sample, for the window.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Lost {
    pub name: String,
    pub coming: bool,
    /// The cloud's files most like it, by path, the likeliest first.
    pub like: Vec<String>,
}

/// The file's name at the end of `path`.
fn base(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// `name` without its extension.
fn stem(name: &str) -> &str {
    name.rsplit_once('.').map_or(name, |(stem, _)| stem)
}

/// `name`'s letters and digits, lower case: a file saved twice or renamed by a site keeps them.
fn plain(name: &str) -> String {
    (name.chars().filter(|c| c.is_alphanumeric()))
        .flat_map(char::to_lowercase)
        .collect()
}

/// How alike two plain names are, 0 to 1: the pairs of letters they share.
fn alike(a: &str, b: &str) -> f32 {
    let pairs = |s: &str| -> Vec<(char, char)> { s.chars().zip(s.chars().skip(1)).collect() };
    let (a, mut b) = (pairs(a), pairs(b));
    let whole = a.len() + b.len();
    if whole == 0 {
        return 0.0;
    }
    let shared = (a.iter())
        .filter(|p| {
            let at = b.iter().position(|q| q == *p);
            at.map(|i| b.swap_remove(i)).is_some()
        })
        .count();
    2.0 * shared as f32 / whole as f32
}

/// The one of `files` that is surely `name`, a sample of `project`: the only one of that name, or the only one of them
/// in a folder called like the project; else the only one with its letters.
fn sure<'a>(files: &'a [String], name: &str, project: &str) -> Option<&'a String> {
    let only = |found: Vec<&'a String>| -> Option<&'a String> {
        if let [one] = found[..] {
            return Some(one);
        }
        let project = plain(project);
        let inside = |f: &&&String| !project.is_empty() && plain(folder(f)).contains(&project);
        let inside: Vec<_> = found.iter().filter(inside).collect();
        match inside[..] {
            [one] => Some(*one),
            _ => None,
        }
    };
    let named: Vec<_> = (files.iter())
        .filter(|f| base(f).eq_ignore_ascii_case(name))
        .collect();
    if !named.is_empty() {
        return only(named);
    }
    let wanted = plain(stem(name));
    only(
        (files.iter())
            .filter(|f| !wanted.is_empty() && plain(stem(base(f))) == wanted)
            .collect(),
    )
}

/// `f`'s folder, empty at the top.
fn folder(f: &str) -> &str {
    f.rsplit_once('/').map_or("", |(folder, _)| folder)
}

/// The folder of `files` that holds the most of `names` (two at least), if no other holds as many: where a song's
/// samples are together, whatever the song is called now.
fn together<'a>(files: &'a [String], names: &[String]) -> Option<&'a str> {
    let mut held: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    for f in files {
        if names.iter().any(|n| base(f).eq_ignore_ascii_case(n)) {
            let names = held.entry(folder(f)).or_default();
            names.insert(base(f).to_ascii_lowercase());
        }
    }
    let most = held.values().map(BTreeSet::len).max()?;
    let mut best = held.iter().filter(|h| h.1.len() == most);
    let first = best.next()?;
    (most > 1 && best.next().is_none()).then_some(*first.0)
}

/// The files most like `name`, the likeliest first.
fn like(files: &[String], name: &str) -> Vec<String> {
    let wanted = plain(stem(name));
    let mut scored: Vec<(f32, &String)> = (files.iter())
        .map(|f| (alike(&plain(stem(base(f))), &wanted), f))
        .filter(|s| s.0 > 0.3)
        .collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(b.1)));
    (scored.into_iter().take(OFFERED))
        .map(|s| s.1.clone())
        .collect()
}

impl ProjectFiles {
    /// The cloud library's sounds, by path; none where it is not listed.
    pub(crate) fn cloud_sounds_listed(&self) -> Vec<String> {
        if !self.cloud_list.is_empty() {
            return self.cloud_list.clone();
        }
        let Some(dir) = self.cloud_dir() else {
            return Vec::new();
        };
        let mut all: Vec<String> = (self.remote.keys())
            .filter_map(|p| {
                Some(
                    p.strip_prefix(&dir)
                        .ok()?
                        .to_string_lossy()
                        .replace('\\', "/"),
                )
            })
            .collect();
        all.sort();
        all
    }

    /// The desktop's list of the account's sounds, by path.
    #[cfg(desktop)]
    pub(crate) fn set_cloud_sounds(&mut self, list: Vec<String>) {
        self.cloud_list = list;
        self.library_changes += 1;
    }

    /// Whether the open song misses samples that nobody brought yet.
    #[cfg(desktop)]
    pub(crate) fn misses_samples(&self) -> bool {
        !self.missing.is_empty()
    }

    /// Asks the cloud library for the missing samples it surely has. Whether it has any not asked for before.
    pub(super) fn seek_in_cloud(&mut self) -> bool {
        let open = |m: &super::flp::Missing| m.search == Search::Open;
        if !self.missing.iter().any(open) {
            return false;
        }
        let files = self.cloud_sounds_listed();
        let names: Vec<String> = self.missing.iter().map(|m| m.name.clone()).collect();
        let home = together(&files, &names);
        let at_home = |name: &str| {
            (files.iter()).find(|f| Some(folder(f)) == home && base(f).eq_ignore_ascii_case(name))
        };
        let mut found = false;
        for m in self.missing.iter_mut().filter(|m| open(m)) {
            if let Some(file) = sure(&files, &m.name, m.project()).or_else(|| at_home(&m.name)) {
                m.search = Search::Coming(file.clone());
                found = true;
            }
        }
        found
    }

    /// The missing samples as the window shows them.
    pub(crate) fn lost(&self) -> Vec<Lost> {
        let files = self.cloud_sounds_listed();
        let mut lost: Vec<Lost> = Vec::new();
        for m in self.missing.iter().filter(|m| m.search != Search::Left) {
            if lost.iter().any(|l| l.name == m.name) {
                continue;
            }
            lost.push(Lost {
                name: m.name.clone(),
                coming: matches!(m.search, Search::Coming(_)),
                like: like(&files, &m.name),
            });
        }
        lost
    }

    /// The user chose `file` of the cloud library for the missing sample `name`, or (`None`) to leave it.
    pub(crate) fn choose_lost(&mut self, name: &str, file: Option<&str>) {
        for m in self.missing.iter_mut().filter(|m| m.name == name) {
            m.search = match file {
                Some(file) => Search::Coming(file.to_owned()),
                None => Search::Left,
            };
        }
    }

    /// The cloud library's files the missing samples wait for.
    #[cfg(desktop)]
    pub(crate) fn awaited(&self) -> Vec<String> {
        let mut all: Vec<String> = (self.missing.iter())
            .filter_map(|m| match &m.search {
                Search::Coming(file) => Some(file.clone()),
                _ => None,
            })
            .collect();
        all.sort();
        all.dedup();
        all
    }

    /// `file` of the cloud library came, or could not: what waits for it takes its sound in `song`.
    pub(crate) fn lost_came(&mut self, song: &mut Song, file: &str, data: Option<Vec<u8>>) {
        let waits = |m: &super::flp::Missing| m.search == Search::Coming(file.to_owned());
        match data {
            None => {
                for m in self.missing.iter_mut().filter(|m| waits(m)) {
                    m.search = Search::Left;
                }
                self.flash(format!("No se pudo bajar «{}» de tu nube", base(file)));
            }
            Some(data) => {
                let (coming, others) = std::mem::take(&mut self.missing)
                    .into_iter()
                    .partition(waits);
                self.missing = others;
                self.from_cloud += self.relink(song, coming, |_| Some(data.clone()));
            }
        }
        let waiting = |m: &super::flp::Missing| matches!(m.search, Search::Coming(_));
        if self.from_cloud > 0 && !self.missing.iter().any(waiting) {
            let n = std::mem::take(&mut self.from_cloud);
            self.flash(match n {
                1 => "1 archivo que faltaba vino de tu nube".to_owned(),
                n => format!("{n} archivos que faltaban vinieron de tu nube"),
            });
        }
    }

    /// Each frame: looks in the cloud library once it is listed (or changed), and takes the files that came. Whether
    /// the window should ask about the rest.
    pub(crate) fn bring_lost(&mut self, song: &mut Song) -> bool {
        if self.missing.is_empty() {
            return false;
        }
        let mut ask = false;
        if self.sought != self.library_changes {
            self.sought = self.library_changes;
            self.seek_in_cloud();
            let open = |m: &super::flp::Missing| m.search == Search::Open;
            ask = !self.cloud_sounds_listed().is_empty() && self.missing.iter().any(open);
        }
        // The desktop's come through the app ([`Self::awaited`]).
        let listed_here = self.cloud_list.is_empty();
        for file in self
            .missing
            .iter()
            .filter(|_| listed_here)
            .filter_map(|m| match &m.search {
                Search::Coming(file) => Some(file.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
        {
            let Some(path) = self.cloud_target(&file) else {
                continue;
            };
            if !self.fetch(&path) {
                let data = self.read_user_file(&path).ok().filter(|d| !d.is_empty());
                self.lost_came(song, &file, data);
            }
        }
        ask
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_songs_samples_are_found_together() {
        let files = [
            "A/song/808.wav",
            "A/song/Clap.wav",
            "A/song/fx.wav",
            "B/808.wav",
            "B/clap.wav",
        ]
        .map(str::to_owned);
        let names = ["808.wav", "clap.WAV", "fx.wav"].map(str::to_owned);
        assert_eq!(together(&files, &names), Some("A/song"));
        // As many in each, or one alone: not sure.
        assert_eq!(together(&files, &names[..2]), None);
        assert_eq!(together(&files, &names[2..]), None);
        assert_eq!(together(&files, &[]), None);
    }

    #[test]
    fn a_missing_file_is_told_by_its_name_and_its_song() {
        let files: Vec<String> = [
            "Kit/kick.wav",
            "poles1469 - trippie redd/kick.wav",
            "Kit/Snare (Hard).wav",
            "Kit/hat 1.wav",
            "Otros/hat 1.wav",
            "Vocals/lead_vox.wav",
        ]
        .map(str::to_owned)
        .into();
        let sure = |name| sure(&files, name, "poles1469").map(String::as_str);
        assert_eq!(sure("KICK.wav"), Some("poles1469 - trippie redd/kick.wav"));
        assert_eq!(sure("snare_hard.wav"), Some("Kit/Snare (Hard).wav"));
        assert_eq!(sure("hat 1.wav"), None, "two of them: the user chooses");
        assert_eq!(sure("808.wav"), None);
        assert_eq!(like(&files, "lead vox 2.wav")[0], "Vocals/lead_vox.wav");
        assert_eq!(like(&files, "hat 1.wav").len(), 2);
    }
}
