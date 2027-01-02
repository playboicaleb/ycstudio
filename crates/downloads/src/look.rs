//! What a download holds: installers, plugins, programs, and the texts that come with them, and who signed each. An
//! archive is taken out and a disk image attached in the work folder, out of sight; what is inside another is looked at
//! when the user asks.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};

use crate::{Shelf, run, run_in_room};

/// The most that is told of a download.
const MOST: usize = 400;
const DEEP: usize = 8;

/// A kind of plugin, by the end of its name: what it is called and where the user's own are kept.
pub const PLUGINS: [(&str, &str, &str); 4] = [
    ("vst3", "VST3", "VST3"),
    ("vst", "VST", "VST"),
    ("clap", "CLAP", "CLAP"),
    ("component", "AU", "Components"),
];

fn end(path: &Path) -> String {
    path.extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

/// What a file is to the user; `None` for what only is part of something.
fn kind(path: &Path) -> Option<&'static str> {
    let end = end(path);
    if let Some((_, called, _)) = PLUGINS.iter().find(|p| p.0 == end) {
        // A Windows one is a file here, and no Mac plays it.
        return match path.is_dir() || *called == "CLAP" {
            true => Some("plugin"),
            false => Some("windows"),
        };
    }
    Some(match end.as_str() {
        "pkg" | "mpkg" => "pkg",
        "app" => "app",
        "zip" | "rar" | "7z" | "tar" | "gz" | "tgz" | "bz2" | "xz" => "archive",
        "dmg" | "iso" => "image",
        "exe" | "msi" | "dll" => "windows",
        "txt" | "nfo" | "rtf" | "md" | "diz" => "text",
        _ => return None,
    })
}

/// One that the system takes for a whole: what is in it is its own.
fn whole(path: &Path) -> bool {
    matches!(kind(path), Some("plugin" | "app" | "pkg"))
}

/// Where the download `name` is open, when it had to be.
fn place(shelf: &Shelf, name: &str) -> PathBuf {
    let plain: String = (name.chars())
        .map(|c| if c.is_alphanumeric() { c } else { '_' })
        .collect();
    shelf.work.join(plain)
}

/// Lets go of what was opened of `name`.
pub fn close(shelf: &Shelf, name: &str) {
    let at = place(shelf, name);
    detach(&at);
    let _ = std::fs::remove_dir_all(at);
}

/// Every image attached under `at`, those inside others first. Until then nothing under it is removed.
fn detach(at: &Path) {
    let all = std::fs::read_dir(at).into_iter().flatten().flatten();
    for entry in all {
        let path = entry.path();
        let mounted = path.join("imagen");
        if path.is_dir() && mounted.exists() {
            run(Command::new("/usr/bin/hdiutil")
                .args(["detach", "-force"])
                .arg(mounted));
        }
    }
}

/// `inside` of the download `name`: a path within what it holds, or nothing for all of it.
pub fn find(shelf: &Shelf, name: &str, inside: &str) -> Result<PathBuf, String> {
    const GONE: &str = "Esa descarga ya no está";
    let of = shelf.of(name).ok_or(GONE)?;
    if inside.is_empty() {
        return Ok(of);
    }
    let roots = [of, place(shelf, name)];
    let real = |p: PathBuf| p.canonicalize().ok();
    (roots.into_iter().filter_map(real))
        .find_map(|root| real(root.join(inside)).filter(|p| p.starts_with(&root)))
        .ok_or_else(|| GONE.into())
}

/// What `inside` of the download `name` holds. `password`: of an archive that asks for one.
pub fn look(shelf: &Shelf, name: &str, inside: &str, password: &str) -> Result<Value, String> {
    let path = find(shelf, name, inside)?;
    let base = place(shelf, name);
    let (root, prefix) =
        match kind(&path).filter(|k| path.is_file() && matches!(*k, "archive" | "image")) {
            None if path.is_dir() && !whole(&path) => {
                let prefix = if inside.is_empty() {
                    String::new()
                } else {
                    format!("{inside}/")
                };
                (path, prefix)
            }
            // It is the thing itself.
            None => return Ok(json!({ "items": [item(&path, inside)] })),
            Some(kind) => {
                let key: u64 = inside
                    .bytes()
                    .fold(7, |h: u64, b| h.wrapping_mul(31) + u64::from(b));
                let at = base.join(format!("{key:x}"));
                let out = at.join(if kind == "image" { "imagen" } else { "archivo" });
                if !out.exists() {
                    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
                    let opened = match kind {
                        "image" => attach(&path, &out),
                        _ => unpack(&path, &out, password),
                    };
                    if let Err(why) = opened {
                        let _ = std::fs::remove_dir_all(&at);
                        return Err(why);
                    }
                }
                let prefix = out.strip_prefix(&base).unwrap_or(&out).to_string_lossy();
                let prefix = format!("{prefix}/");
                (out, prefix)
            }
        };
    let mut items = Vec::new();
    walk(&root, &prefix, 0, &mut items);
    let order = |kind: &Value| match kind.as_str().unwrap_or_default() {
        "pkg" => 0,
        "plugin" => 1,
        "app" => 2,
        "image" | "archive" => 3,
        "text" => 4,
        _ => 5,
    };
    items.sort_by_key(|i| order(&i["kind"]));
    Ok(json!({ "items": items }))
}

fn walk(at: &Path, prefix: &str, deep: usize, items: &mut Vec<Value>) {
    let all = std::fs::read_dir(at).into_iter().flatten().flatten();
    let mut all: Vec<_> = all.map(|e| e.path()).collect();
    all.sort();
    for path in all {
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        // The link to Applications that images have, and what macOS keeps for itself.
        if items.len() >= MOST || path.is_symlink() || name.starts_with('.') || name == "__MACOSX" {
            continue;
        }
        let inside = format!("{prefix}{name}");
        if kind(&path).is_some() && (path.is_file() || whole(&path)) {
            items.push(item(&path, &inside));
        } else if path.is_dir() && deep < DEEP {
            walk(&path, &format!("{inside}/"), deep + 1, items);
        }
    }
}

fn item(path: &Path, inside: &str) -> Value {
    let kind = kind(path).unwrap_or("other");
    let mut item = json!({
        "at": inside,
        "name": path.file_name().unwrap_or_default().to_string_lossy(),
        "kind": kind,
    });
    if let Some((_, called, _)) = PLUGINS.iter().find(|p| p.0 == end(path)) {
        item["format"] = (*called).into();
    }
    if matches!(kind, "pkg" | "app" | "plugin") {
        let (signed, by) = signature(path, kind);
        item["signed"] = signed.into();
        item["by"] = by.into();
        item["checked"] = (signed && checked(path, kind)).into();
    }
    item
}

/// Whether Apple knows who made it and nobody changed it since, and who that is.
fn signature(path: &Path, kind: &str) -> (bool, String) {
    if !cfg!(target_os = "macos") {
        return (false, String::new());
    }
    let line = |said: &str, start: &str| {
        (said.lines().map(str::trim))
            .find_map(|l| l.split_once(start).map(|(_, by)| by.trim().to_owned()))
    };
    if kind == "pkg" {
        let (fine, said) = run(Command::new("/usr/sbin/pkgutil")
            .arg("--check-signature")
            .arg(path));
        let by = line(&said, "Developer ID Installer: ");
        return (fine && by.is_some(), by.unwrap_or_default());
    }
    let (whole, _) = run(Command::new("/usr/bin/codesign")
        .args(["--verify", "--strict"])
        .arg(path));
    let (_, said) = run(Command::new("/usr/bin/codesign")
        .args(["-dv", "--verbose=2"])
        .arg(path));
    let by = line(&said, "Authority=Developer ID Application: ");
    (whole && by.is_some(), by.unwrap_or_default())
}

/// Whether Apple looked at it too, and has not taken its word back since.
fn checked(path: &Path, kind: &str) -> bool {
    let as_what = match kind {
        "pkg" => "install",
        "app" => "execute",
        // macOS only tells this of what opens by itself.
        _ => return true,
    };
    let mut ask = Command::new("/usr/sbin/spctl");
    run(ask.args(["--assess", "--type", as_what]).arg(path)).0
}

/// Attached for reading only, and not shown in Finder.
fn attach(image: &Path, at: &Path) -> Result<(), String> {
    use std::io::Write;
    use std::process::Stdio;
    let open = Command::new("/usr/bin/hdiutil")
        .args([
            "attach",
            "-nobrowse",
            "-readonly",
            "-noautoopen",
            "-noverify",
            "-mountpoint",
        ])
        .arg(at)
        .arg(image)
        // Some ask for their licence to be read and agreed to: installing says so on the phone.
        .env("PAGER", "cat")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn();
    let mut open = open.map_err(|e| e.to_string())?;
    if let Some(mut answer) = open.stdin.take() {
        let _ = answer.write_all(b"Y\n");
    }
    match open.wait_with_output() {
        Ok(out) if out.status.success() => Ok(()),
        Ok(out) => Err(format!(
            "No se pudo abrir ese .dmg: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        )),
        Err(e) => Err(e.to_string()),
    }
}

/// What the phone is told of an archive that needs its password.
pub const LOCKED: &str = "Ese archivo tiene contraseña";

fn unpack(archive: &Path, at: &Path, password: &str) -> Result<(), String> {
    // At least what it weighs; what it grows to is watched.
    crate::fits(at, archive.metadata().map_or(0, |m| m.len()))?;
    let mac = cfg!(target_os = "macos");
    let zip = end(archive) == "zip";
    // ditto keeps what a Mac's programs need; it takes no password.
    if zip && mac && password.is_empty() {
        let (fine, _) = run_in_room(
            Command::new("/usr/bin/ditto")
                .args(["-x", "-k"])
                .arg(archive)
                .arg(at),
            at,
        )?;
        if fine {
            return Ok(());
        }
    }
    let (fine, said) = match zip {
        true => run_in_room(
            Command::new("unzip")
                .args([
                    "-qo",
                    "-P",
                    if password.is_empty() { "no" } else { password },
                ])
                .arg(archive)
                .arg("-d")
                .arg(at),
            at,
        )?,
        // macOS's reads .rar and .7z too.
        false => {
            let mut tar = Command::new("tar");
            if mac && !password.is_empty() {
                tar.args(["--passphrase", password]);
            }
            run_in_room(tar.arg("-xf").arg(archive).arg("-C").arg(at), at)?
        }
    };
    if fine {
        return Ok(());
    }
    let said = said.to_lowercase();
    let asks = ["password", "passphrase", "encrypt"]
        .iter()
        .any(|w| said.contains(w));
    Err(match asks || zip && locked(archive) {
        true => LOCKED.into(),
        false => "Ese archivo está dañado o incompleto".into(),
    })
}

/// Whether anything in the .zip is under a password: its list, at its end, says so of each file.
fn locked(zip: &Path) -> bool {
    use std::io::{Read, Seek, SeekFrom};
    let mut end = Vec::new();
    let read = std::fs::File::open(zip).and_then(|mut file| {
        let size = file.metadata()?.len();
        file.seek(SeekFrom::Start(size.saturating_sub(4 << 20)))?;
        file.read_to_end(&mut end)
    });
    read.is_ok() && (end.windows(10)).any(|w| w.starts_with(b"PK\x01\x02") && w[8] & 1 == 1)
}

/// A text that came with it, as a phone shows it.
pub fn read(shelf: &Shelf, name: &str, inside: &str) -> Result<String, String> {
    let path = find(shelf, name, inside)?;
    if kind(&path) != Some("text") || !path.is_file() {
        return Err("Eso no es un texto".into());
    }
    if end(&path) == "rtf" && cfg!(target_os = "macos") {
        let (fine, said) = run(Command::new("/usr/bin/textutil")
            .args(["-convert", "txt", "-stdout"])
            .arg(&path));
        if fine {
            return Ok(said.chars().take(20_000).collect());
        }
    }
    let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
    let bytes = &bytes[..bytes.len().min(30_000)];
    // The older ones are in Windows' letters.
    Ok(match std::str::from_utf8(bytes) {
        Ok(text) => text.into(),
        Err(_) => bytes.iter().map(|b| char::from(*b)).collect(),
    })
}
