//! What the user's phone downloads to this computer. Everything is in one folder of the user's, which is the list: what
//! it holds is told by opening it ([`look`]), and its plugins are put where the computer keeps them ([`install`]).
//! Nothing of it runs or is opened by itself.
#![cfg(unix)]

pub mod install;
pub mod look;
pub mod torrent;

use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::{Value, json};

/// First of all in the program: which cryptography its secure connections use. Since the torrents there are two, and
/// without a choice every connection of the relay's and the bot's panics.
pub fn start() {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
}

/// The folder of the downloads, and where what is in one is taken out to be seen.
#[derive(Clone)]
pub struct Shelf {
    pub folder: PathBuf,
    pub work: PathBuf,
}

/// What is still coming is called so, and is no part of the list.
pub const COMING: &str = ".bajando";

impl Shelf {
    pub fn new(folder: PathBuf, work: PathBuf) -> Result<Self, String> {
        for at in [&folder, &work] {
            std::fs::create_dir_all(at).map_err(|e| format!("{}: {e}", at.display()))?;
        }
        Ok(Self { folder, work })
    }

    /// The whole ones, the newest first.
    pub fn list(&self) -> Vec<Value> {
        let all = std::fs::read_dir(&self.folder).into_iter().flatten();
        let mut all: Vec<_> = (all.flatten())
            .filter_map(|entry| {
                let name = entry.file_name().into_string().ok()?;
                let about = entry.metadata().ok()?;
                let when = about.modified().ok()?;
                let hidden = name.starts_with('.') || name.ends_with(COMING);
                let size = match about.is_dir() {
                    true => size_of(&entry.path()),
                    false => about.len(),
                };
                (!hidden).then(|| {
                    (
                        when,
                        json!({ "name": name, "size": size, "folder": about.is_dir() }),
                    )
                })
            })
            .collect();
        all.sort_by_key(|(when, _)| std::cmp::Reverse(*when));
        all.into_iter().take(200).map(|(_, file)| file).collect()
    }

    /// Where the download `name` is. `None` for what is not one of them.
    pub fn of(&self, name: &str) -> Option<PathBuf> {
        let one = Path::new(name).components().collect::<Vec<_>>();
        let plain = matches!(one[..], [Component::Normal(_)]) && !name.starts_with('.');
        let path = self.folder.join(name);
        (plain && path.exists()).then_some(path)
    }

    /// Puts the file at `from` among the downloads as `name`, or as the first free name like it.
    pub fn take(&self, from: &Path, name: &str) -> Result<String, String> {
        let name = self.free(name);
        let to = self.folder.join(&name);
        let moved = std::fs::rename(from, &to).or_else(|_| {
            std::fs::copy(from, &to)?;
            std::fs::remove_file(from)
        });
        moved.map_err(|e| format!("No se pudo guardar «{name}»: {e}"))?;
        Ok(name)
    }

    pub fn free(&self, name: &str) -> String {
        let path = Path::new(name);
        let part = |p: Option<&std::ffi::OsStr>| p.map(|p| p.to_string_lossy().into_owned());
        let (stem, end) = (
            part(path.file_stem()).unwrap_or_default(),
            part(path.extension()).map_or_else(String::new, |e| format!(".{e}")),
        );
        (1..)
            .map(|n| match n {
                1 => name.to_owned(),
                n => format!("{stem} {n}{end}"),
            })
            .find(|n| !self.folder.join(n).exists())
            .unwrap_or_else(|| name.to_owned())
    }

    /// In the Trash, where the user can still get it back.
    pub fn drop(&self, name: &str) -> Result<(), String> {
        let path = self.of(name).ok_or("Esa descarga ya no está")?;
        look::close(self, name);
        to_trash(&path)
    }
}

pub(crate) fn to_trash(path: &Path) -> Result<(), String> {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    let trash = home.join(".Trash");
    std::fs::create_dir_all(&trash).map_err(|e| e.to_string())?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let to = (1..)
        .map(|n| match n {
            1 => trash.join(&*name),
            n => trash.join(format!("{n} {name}")),
        })
        .find(|p| !p.exists())
        .unwrap_or_default();
    std::fs::rename(path, to).map_err(|e| format!("No se pudo mover a la Papelera: {e}"))
}

fn size_of(folder: &Path) -> u64 {
    let all = std::fs::read_dir(folder).into_iter().flatten().flatten();
    all.take(20_000)
        .filter_map(|e| Some((e.path(), e.metadata().ok()?)))
        .map(|(path, about)| match about.is_dir() {
            true => size_of(&path),
            false => about.len(),
        })
        .sum()
}

/// What a command of the system said, and whether it was happy.
pub(crate) fn run(command: &mut Command) -> (bool, String) {
    match command.stdin(Stdio::null()).output() {
        Ok(out) => {
            let mut said = String::from_utf8_lossy(&out.stdout).into_owned();
            said += &String::from_utf8_lossy(&out.stderr);
            (out.status.success(), said)
        }
        Err(e) => (false, e.to_string()),
    }
}

#[cfg(test)]
mod tests;
