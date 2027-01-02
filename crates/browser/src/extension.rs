//! Extensions of the Chrome Web Store for the hidden browser: fetched from the store as Chrome does, unpacked with the
//! key that makes each be itself, and loaded as it starts.

use std::path::{Path, PathBuf};
use std::process::Command;

use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::Value;

/// An extension's id: 32 letters, a to p.
fn id_in(link: &str) -> Option<String> {
    let is = |part: &&str| part.len() == 32 && part.bytes().all(|b| (b'a'..=b'p').contains(&b));
    (link.split(['/', '?', '#', '&', '=']))
        .find(is)
        .map(str::to_owned)
}

fn folder(home: &Path) -> PathBuf {
    home.join("extensions")
}

pub fn installed(home: &Path) -> Vec<PathBuf> {
    let all = std::fs::read_dir(folder(home)).into_iter().flatten();
    let mut all: Vec<_> = (all.flatten().map(|e| e.path()))
        .filter(|p| p.join("manifest.json").exists())
        .collect();
    all.sort();
    all
}

pub fn remove(folder: &Path) {
    let _ = std::fs::remove_dir_all(folder);
}

fn manifest(folder: &Path) -> Value {
    let text = std::fs::read_to_string(folder.join("manifest.json")).unwrap_or_default();
    serde_json::from_str(text.trim_start_matches('\u{feff}')).unwrap_or_default()
}

/// What it is called, which may be in its texts.
pub fn name(folder: &Path) -> String {
    let manifest = manifest(folder);
    let name = manifest["name"].as_str().unwrap_or("Extensión").to_owned();
    let Some(key) = (name.strip_prefix("__MSG_")).and_then(|n| n.strip_suffix("__")) else {
        return name;
    };
    let own = manifest["default_locale"].as_str().unwrap_or("en");
    for locale in ["es_419", "es", own] {
        let path = folder.join("_locales").join(locale).join("messages.json");
        let text = std::fs::read_to_string(path).unwrap_or_default();
        let texts: Value =
            serde_json::from_str(text.trim_start_matches('\u{feff}')).unwrap_or_default();
        let found = (texts.as_object().into_iter().flatten())
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .and_then(|(_, v)| v["message"].as_str());
        if let Some(found) = found {
            return found.to_owned();
        }
    }
    "Extensión".into()
}

/// The page its button opens, as an address.
pub fn popup(folder: &Path) -> Option<String> {
    let manifest = manifest(folder);
    let page = ["action", "browser_action"]
        .iter()
        .find_map(|k| manifest[k]["default_popup"].as_str())
        .or_else(|| manifest["options_ui"]["page"].as_str())
        .or_else(|| manifest["options_page"].as_str())?;
    let id = folder.file_name()?.to_string_lossy();
    Some(format!(
        "chrome-extension://{id}/{}",
        page.trim_start_matches('/')
    ))
}

/// Puts the extension that `link` names, a page of the store or its id, in the browser's home. Its folder, called as its
/// id.
pub fn fetch(link: &str, home: &Path, version: &str) -> Result<PathBuf, String> {
    let id = id_in(link).ok_or("Ese link no es de una extensión de Chrome Web Store")?;
    let all = folder(home);
    std::fs::create_dir_all(&all).map_err(|e| e.to_string())?;
    let packed = all.join(format!("{id}.crx"));
    let from = format!(
        "https://clients2.google.com/service/update2/crx?response=redirect&prodversion={version}&acceptformat=crx2,crx3&x=id%3D{id}%26uc"
    );
    let fetched = Command::new("curl")
        .args(["-fsSL", "--max-time", "60", "-o"])
        .arg(&packed)
        .arg(from)
        .status();
    let bytes = std::fs::read(&packed).unwrap_or_default();
    let _ = std::fs::remove_file(&packed);
    if !fetched.is_ok_and(|s| s.success()) || bytes.is_empty() {
        return Err("No se pudo bajar esa extensión de Chrome Web Store".into());
    }
    let at = all.join(&id);
    unpack(&bytes, &id, &at).inspect_err(|_| remove(&at))?;
    Ok(at)
}

/// Unpacks a `.crx` in `at`, with the key of `id` in its manifest: without it, it would be another extension for the
/// pages and the servers that know it.
pub fn unpack(crx: &[u8], id: &str, at: &Path) -> Result<(), String> {
    const NOT: &str = "Chrome Web Store no dio una extensión que se pueda abrir";
    let word = |i: usize| {
        let bytes = crx.get(i..i + 4)?;
        Some(u32::from_le_bytes(bytes.try_into().ok()?) as usize)
    };
    if crx.get(..4) != Some(b"Cr24") || word(4) != Some(3) {
        return Err(NOT.into());
    }
    let length = word(8).ok_or(NOT)?;
    let header = crx.get(12..12 + length).ok_or(NOT)?;
    let key = key_of(header, id).ok_or("Esa extensión no es la que dice ser")?;
    remove(at);
    std::fs::create_dir_all(at).map_err(|e| e.to_string())?;
    let zip = at.with_extension("zip");
    std::fs::write(&zip, &crx[12 + length..]).map_err(|e| e.to_string())?;
    let done = Command::new(if cfg!(target_os = "macos") {
        "/usr/bin/unzip"
    } else {
        "unzip"
    })
    .arg("-qqo")
    .arg(&zip)
    .arg("-d")
    .arg(at)
    .status();
    let _ = std::fs::remove_file(&zip);
    if !done.is_ok_and(|s| s.success()) {
        return Err(NOT.into());
    }
    // The store's own, which Chrome does not take in an unpacked one.
    let _ = std::fs::remove_dir_all(at.join("_metadata"));
    let mut manifest = manifest(at);
    if !manifest.is_object() {
        return Err(NOT.into());
    }
    manifest["key"] = STANDARD.encode(key).into();
    std::fs::write(at.join("manifest.json"), manifest.to_string()).map_err(|e| e.to_string())
}

/// The fields of a protocol buffer that hold bytes: their number, and them.
fn fields(mut of: &[u8]) -> Vec<(u64, &[u8])> {
    fn number(of: &mut &[u8]) -> Option<u64> {
        let mut value = 0;
        for shift in (0..64).step_by(7) {
            let (byte, rest) = of.split_first()?;
            *of = rest;
            value |= u64::from(byte & 127) << shift;
            if byte & 128 == 0 {
                return Some(value);
            }
        }
        None
    }
    let mut all = Vec::new();
    while let Some(tag) = number(&mut of) {
        if tag & 7 != 2 {
            break;
        }
        let Some(length) = number(&mut of) else { break };
        let Some((bytes, rest)) = of.split_at_checked(length as usize) else {
            break;
        };
        all.push((tag >> 3, bytes));
        of = rest;
    }
    all
}

/// The public key whose hash is `id`, among those the package is signed with.
fn key_of<'a>(header: &'a [u8], id: &str) -> Option<&'a [u8]> {
    let wanted: Vec<u8> = (id.as_bytes().chunks(2))
        .map(|two| (two[0] - b'a') << 4 | (two[1] - b'a'))
        .collect();
    // sha256_with_rsa = 2, sha256_with_ecdsa = 3; public_key = 1
    (fields(header).into_iter())
        .filter(|(number, _)| matches!(number, 2 | 3))
        .filter_map(|(_, proof)| (fields(proof).into_iter()).find(|(number, _)| *number == 1))
        .map(|(_, key)| key)
        .find(|key| sha256(key)[..16] == wanted[..])
}

fn sha256(bytes: &[u8]) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes).into()
}
