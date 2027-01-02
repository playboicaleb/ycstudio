//! The preset files of an instrument: in the folder its maker puts them in, each in the category its folder names. How
//! a maker names that folder and its files is not known beforehand, so what is found is only what looks like it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::bank::{Named, plain_folder};
use crate::wire::Load;

/// How far down a plugin's folder its presets are, and more files than one has.
const DEEP: usize = 8;
const MOST: usize = 60_000;
/// What a preset file ends in when it is of a kind many plugins have.
const KNOWN: [&str; 3] = ["vstpreset", "fxp", "aupreset"];
/// What is beside presets and is none.
const OTHER: [&str; 52] = [
    "wav",
    "aif",
    "aiff",
    "flac",
    "ogg",
    "mp3",
    "m4a",
    "caf",
    "rex",
    "rx2",
    "mid",
    "midi",
    "png",
    "jpg",
    "jpeg",
    "gif",
    "svg",
    "bmp",
    "ico",
    "icns",
    "pdf",
    "txt",
    "md",
    "rtf",
    "html",
    "htm",
    "css",
    "js",
    "json",
    "xml",
    "plist",
    "strings",
    "nib",
    "ttf",
    "otf",
    "dylib",
    "so",
    "dll",
    "exe",
    "vst",
    "vst3",
    "clap",
    "component",
    "log",
    "db",
    "sqlite",
    "ini",
    "cfg",
    "lic",
    "zip",
    "pkg",
    "fxb",
];

fn home() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
}

/// Where a VST3 plugin's presets go, as Steinberg has it.
pub(crate) fn steinberg(name: &str, vendor: &str) -> Vec<PathBuf> {
    let (shared, own) = if cfg!(target_os = "macos") {
        ("/Library/Audio/Presets", "Library/Audio/Presets")
    } else if cfg!(windows) {
        ("C:/ProgramData/VST3 Presets", "Documents/VST3 Presets")
    } else {
        ("/usr/share/vst3/presets", ".vst3/presets")
    };
    std::iter::once(PathBuf::from(shared))
        .chain(home().map(|h| h.join(own)))
        .map(|root| root.join(vendor).join(name))
        .collect()
}

/// Where makers put the folders of their plugins.
pub(crate) fn roots() -> Vec<PathBuf> {
    let (shared, own): (&[&str], &[&str]) = if cfg!(target_os = "macos") {
        (
            &[
                "/Library/Audio/Presets",
                "/Library/Application Support",
                "/Applications",
                "/Users/Shared",
            ],
            &[
                "Library/Audio/Presets",
                "Library/Application Support",
                "Documents",
                "Music",
            ],
        )
    } else if cfg!(windows) {
        (
            &["C:/ProgramData", "C:/Program Files"],
            &["Documents", "AppData/Roaming"],
        )
    } else {
        (
            &["/usr/share", "/usr/local/share"],
            &[".local/share", "Documents"],
        )
    };
    let home = home();
    (shared.iter().map(PathBuf::from))
        .chain(own.iter().filter_map(|p| Some(home.as_ref()?.join(p))))
        .collect()
}

fn list(folder: &Path) -> impl Iterator<Item = PathBuf> {
    let list = std::fs::read_dir(folder).into_iter().flatten().flatten();
    list.map(|e| e.path())
}

/// Letters and digits alone: makers don't write a name alike everywhere.
fn plain(name: &str) -> String {
    (name.chars().filter(|c| c.is_alphanumeric()))
        .flat_map(char::to_lowercase)
        .collect()
}

/// The folders under `roots` that are named after the plugin, in a folder of its maker or not.
fn folders(roots: &[PathBuf], name: &str, vendor: &str) -> Vec<PathBuf> {
    let (name, vendor) = (plain(name), plain(vendor));
    if name.is_empty() {
        return Vec::new();
    }
    let short = |s: &str| s.strip_prefix(&vendor).unwrap_or(s).to_owned();
    let own = short(&name);
    let own = if own.is_empty() { name } else { own };
    let is = |p: &Path| {
        p.file_name()
            .is_some_and(|f| short(&plain(&f.to_string_lossy())) == own)
    };
    let mut found = Vec::new();
    for folder in roots.iter().flat_map(|r| list(r)).filter(|p| p.is_dir()) {
        if is(&folder) {
            found.push(folder);
        } else {
            found.extend(list(&folder).filter(|p| is(p) && p.is_dir()));
        }
    }
    found
}

/// Every file under `root`, without what is hidden.
fn files(root: &Path) -> Vec<PathBuf> {
    let (mut found, mut open) = (Vec::new(), vec![(root.to_owned(), 0)]);
    while let Some((folder, deep)) = open.pop() {
        for path in list(&folder) {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            if name.starts_with('.') || found.len() >= MOST {
                continue;
            }
            if !path.is_dir() {
                found.push(path);
            } else if deep < DEEP && path.extension().is_none_or(|e| e.len() > 9) {
                open.push((path, deep + 1));
            }
        }
    }
    found
}

fn kind(path: &Path) -> String {
    let kind = path.extension().unwrap_or_default();
    kind.to_string_lossy().to_lowercase()
}

/// `files` as presets, in the categories their folders under `root` name.
fn named(root: &Path, mut files: Vec<PathBuf>) -> Vec<(Named, Load)> {
    files.sort();
    let mut numbers: HashMap<String, usize> = HashMap::new();
    (files.into_iter())
        .map(|path| {
            let folder = path.parent().and_then(|p| p.strip_prefix(root).ok());
            let parts = folder.into_iter().flat_map(Path::iter);
            let category = plain_folder(parts.map(|p| p.to_string_lossy()));
            let number = numbers.entry(category.clone()).or_default();
            *number += 1;
            let preset = Named {
                number: *number - 1,
                category,
                name: (path.file_stem().unwrap_or_default())
                    .to_string_lossy()
                    .into_owned(),
            };
            (preset, Load::File(path))
        })
        .collect()
}

/// The `.vstpreset` files under `folders`.
pub(crate) fn vstpresets(folders: &[PathBuf]) -> Vec<(Named, Load)> {
    let of = |root: &PathBuf| {
        let mut files = files(root);
        files.retain(|p| kind(p) == "vstpreset");
        named(root, files)
    };
    folders.iter().flat_map(of).collect()
}

/// What looks like the presets of the plugin, likeliest first: the files of one kind in a folder of its name, where
/// there are some.
pub(crate) fn likely(roots: &[PathBuf], name: &str, vendor: &str) -> Vec<Vec<(Named, Load)>> {
    let mut kinds: HashMap<String, Vec<(PathBuf, Vec<PathBuf>)>> = HashMap::new();
    for folder in folders(roots, name, vendor) {
        let mut here: HashMap<String, Vec<PathBuf>> = HashMap::new();
        for file in files(&folder) {
            let kind = kind(&file);
            if !kind.is_empty() && !OTHER.contains(&kind.as_str()) {
                here.entry(kind).or_default().push(file);
            }
        }
        for (kind, files) in here {
            let common = common(&files).unwrap_or_else(|| folder.clone());
            kinds.entry(kind).or_default().push((common, files));
        }
    }
    let mut found: Vec<_> = (kinds.into_iter())
        .map(|(kind, at)| {
            let presets: Vec<_> = (at.into_iter())
                .flat_map(|(root, files)| named(&root, files))
                .collect();
            (!KNOWN.contains(&kind.as_str()), presets)
        })
        .filter(|(_, presets)| presets.len() > 1)
        .collect();
    found.sort_by_key(|(unknown, presets)| (*unknown, std::cmp::Reverse(presets.len())));
    found.into_iter().map(|(_, presets)| presets).collect()
}

/// The folder all of `files` are in.
fn common(files: &[PathBuf]) -> Option<PathBuf> {
    let mut folder = files.first()?.parent()?.to_owned();
    while !files.iter().all(|f| f.starts_with(&folder)) {
        folder = folder.parent()?.to_owned();
    }
    Some(folder)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plugins_presets_are_found_in_a_folder_of_its_name() {
        let root = std::env::temp_dir().join(format!("yc-files-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for file in [
            "FabFilter/Twin 3/Bass/Deep.ffp",
            "FabFilter/Twin 3/Bass/Sub/Low.ffp",
            "FabFilter/Twin 3/Lead/Hot.ffp",
            "FabFilter/Twin 3/Lead/.hidden.ffp",
            "FabFilter/Twin 3/Read me.txt",
            "FabFilter/Twin 2/Bass/Old.ffp",
            "Else/Presets/A.fxp",
            "AIR Music Technology/Xpand!2/Presets/01 Pads/Air.tfx",
            "AIR Music Technology/Xpand!2/Presets/02 Keys/EP.tfx",
            "AIR Music Technology/Xpand!2/Content/Waves/x.wav",
        ] {
            let path = root.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, file).unwrap();
        }
        let of = |name: &str, vendor: &str| -> Vec<Vec<String>> {
            let found = likely(std::slice::from_ref(&root), name, vendor);
            let line = |p: &(Named, Load)| format!("{}: {}", p.0.category, p.0.name);
            found.iter().map(|f| f.iter().map(line).collect()).collect()
        };
        let twin = [["Bass: Deep", "Bass/Sub: Low", "Lead: Hot"]];
        assert_eq!(of("FabFilter Twin 3", "FabFilter"), twin);
        assert_eq!(of("Twin 3", "FabFilter"), twin);
        let xpand = [["01 Pads: Air", "02 Keys: EP"]];
        assert_eq!(of("Xpand!2", "AIR Music Technology"), xpand);
        assert!(of("Hybrid", "AIR Music Technology").is_empty());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
