//! Puts what a download holds where the Mac keeps it: a plugin among the user's own, which needs no password, and a
//! package with the system's installer, which does. The password is the user's for this one time: it goes to `sudo` and
//! nowhere else, and is not kept.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::{Value, json};

use crate::look::PLUGINS;
use crate::{run, to_trash};

/// What the phone is told of a password that is not the one.
pub const WRONG: &str = "Esa no es la contraseña de la Mac";

/// At least what it takes once it is in its place.
fn weighs(path: &Path) -> u64 {
    match path.is_dir() {
        true => crate::size_of(path),
        false => path.metadata().map_or(0, |m| m.len()),
    }
}

/// Copies the plugin at `path` to the user's folder of its kind. One of the same name goes to the Trash first.
pub fn plugin(path: &Path) -> Result<PathBuf, String> {
    let end = path
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase();
    let (.., folder) = PLUGINS
        .iter()
        .find(|p| p.0 == end)
        .ok_or("Eso no es un plugin")?;
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    let folder = home.join("Library/Audio/Plug-Ins").join(folder);
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    crate::fits(&folder, weighs(path))?;
    let to = folder.join(path.file_name().unwrap_or_default());
    // Beside it first: a copy that stops halfway takes nothing's place.
    let half = folder.join(format!(
        ".yc-{}",
        path.file_name().unwrap_or_default().to_string_lossy()
    ));
    let _ = std::fs::remove_dir_all(&half).or_else(|_| std::fs::remove_file(&half));
    let (fine, said) = match cfg!(target_os = "macos") {
        true => run(Command::new("/usr/bin/ditto").arg(path).arg(&half)),
        false => run(Command::new("cp").arg("-R").arg(path).arg(&half)),
    };
    if !fine {
        let _ = std::fs::remove_dir_all(&half);
        return Err(format!("No se pudo copiar: {}", said.trim()));
    }
    if to.exists() {
        to_trash(&to)?;
    }
    std::fs::rename(&half, &to).map_err(|e| e.to_string())?;
    // The user was told who signed it, or that nobody did, and said yes: macOS does not ask again.
    if cfg!(target_os = "macos") {
        run(Command::new("/usr/bin/xattr")
            .args(["-dr", "com.apple.quarantine"])
            .arg(&to));
    }
    Ok(to)
}

/// The parts of a package that can be left out: each with what it is called and whether it is in by itself.
pub fn choices(package: &Path) -> Vec<Value> {
    let asked = Command::new("/usr/sbin/installer")
        .arg("-showChoicesXML")
        .arg("-pkg")
        .arg(package)
        .args(["-target", "/"])
        .stderr(Stdio::null())
        .output();
    let Ok(asked) = asked else { return Vec::new() };
    // It may say other things before.
    let from = asked
        .stdout
        .windows(5)
        .position(|w| w == b"<?xml")
        .unwrap_or(0);
    let Some(said) = convert(&asked.stdout[from..], "json") else {
        return Vec::new();
    };
    let said: Value = serde_json::from_slice(&said).unwrap_or_default();
    let mut all = Vec::new();
    parts(&said, &mut all);
    all
}

fn parts(of: &Value, all: &mut Vec<Value>) {
    for choice in of.as_array().into_iter().flatten() {
        let yes = |key: &str| choice[key] == 1 || choice[key] == true;
        let title = choice["choiceTitle"].as_str().unwrap_or_default();
        if yes("choiceIsVisible")
            && yes("choiceIsEnabled")
            && !title.is_empty()
            && choice["childItems"].as_array().is_none_or(Vec::is_empty)
        {
            all.push(json!({ "id": choice["choiceIdentifier"], "title": title, "on": yes("choiceIsSelected") }));
        }
        parts(&choice["childItems"], all);
    }
}

fn convert(plist: &[u8], to: &str) -> Option<Vec<u8>> {
    let mut plutil = Command::new("/usr/bin/plutil")
        .args(["-convert", to, "-o", "-", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut given = plutil.stdin.take()?;
    let plist = plist.to_vec();
    std::thread::spawn(move || given.write_all(&plist));
    let out = plutil.wait_with_output().ok()?;
    out.status.success().then_some(out.stdout)
}

/// Installs `package` for the whole Mac, without the parts `out`. `told` hears how far it is, 0 to 100.
pub fn package(
    package: &Path,
    out: &[String],
    password: &str,
    work: &Path,
    told: &mut dyn FnMut(f64),
) -> Result<(), String> {
    crate::fits(Path::new("/"), weighs(package))?;
    let mut args: Vec<std::ffi::OsString> = vec![
        "/usr/sbin/installer".into(),
        "-verboseR".into(),
        "-pkg".into(),
        package.into(),
        "-target".into(),
        "/".into(),
    ];
    if !out.is_empty() {
        let plain = |text: &str| text.replace('&', "&amp;").replace('<', "&lt;");
        let all: String = (out.iter())
            .map(|id| {
                format!(
                    "<dict><key>choiceIdentifier</key><string>{}</string><key>choiceAttribute</key><string>selected</string><key>attributeSetting</key><integer>0</integer></dict>",
                    plain(id)
                )
            })
            .collect();
        let file = work.join("partes.plist");
        let text = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?><plist version=\"1.0\"><array>{all}</array></plist>"
        );
        std::fs::write(&file, text).map_err(|e| e.to_string())?;
        args.extend(["-applyChoiceChangesXML".into(), file.into()]);
    }
    let mut sudo = Command::new("/usr/bin/sudo")
        // Not what it may remember: each time is asked for.
        .args(["-k", "-S", "-p", "", "--"])
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    if let Some(mut asks) = sudo.stdin.take() {
        // Once: a wrong one gets no more tries than that.
        let _ = asks.write_all(format!("{password}\n").as_bytes());
    }
    let errors = sudo.stderr.take();
    let errors = std::thread::spawn(move || {
        let mut all = String::new();
        if let Some(mut errors) = errors {
            let _ = std::io::Read::read_to_string(&mut errors, &mut all);
        }
        all
    });
    let mut last = String::new();
    for line in sudo
        .stdout
        .take()
        .into_iter()
        .flat_map(|o| BufReader::new(o).lines())
    {
        let Ok(line) = line else { break };
        if let Some(done) = line
            .strip_prefix("installer:%")
            .and_then(|n| n.parse().ok())
        {
            told(done);
        } else if let Some(said) = line.strip_prefix("installer: ")
            && !said.starts_with("PHASE")
            && !said.starts_with("STATUS")
            && !said.is_empty()
        {
            last = said.to_owned();
        }
    }
    let done = sudo.wait().map_err(|e| e.to_string())?;
    let errors = errors.join().unwrap_or_default();
    if done.success() {
        return Ok(());
    }
    Err(match errors.to_lowercase() {
        e if e.contains("incorrect password")
            || e.contains("sorry, try again")
            || e.contains("no password was provided")
            || e.contains("a password is required") =>
        {
            WRONG.into()
        }
        e if e.contains("not in the sudoers") || e.contains("not allowed") => {
            "Ese usuario de la Mac no es administrador, así que no puede instalar paquetes".into()
        }
        _ => format!(
            "El instalador dijo: {}",
            if last.is_empty() {
                errors.trim()
            } else {
                &last
            }
        ),
    })
}
