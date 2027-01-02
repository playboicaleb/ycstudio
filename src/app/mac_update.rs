//! YC Studio's own updates on the Mac: the app replaces itself with the newest build of the `mac-latest` release, so
//! the owner never downloads it by hand again.
//!
//! The Mac workflow publishes `YC-Studio-Mac.zip` and, beside it, `YC-Studio-Mac.txt`: the build's run number, the
//! zip's SHA-256 and its size, one per line. At start, and every quarter of an hour while open, a worker reads that file; a run
//! newer than this build's (`GITHUB_RUN_NUMBER` at compile time) downloads the zip, checks its size and hash, and
//! unpacks it next to nothing the user owns (a temporary folder). The swap waits for the user: a small notice offers
//! `Reiniciar para actualizar`, and quitting installs it too. A download the app makes itself carries no quarantine,
//! so the new build opens without macOS's warning. `~/Documents/YC Studio` is never touched. Any failure keeps the
//! running version and tries again at the next check.
use super::HoneydewApp;
use eframe::egui;
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

const BASE: &str = "https://github.com/playboicaleb/ycstudio/releases/download/mac-latest";
/// Between two checks while the app stays open.
const EVERY: f64 = 15. * 60.;
/// The room the notice takes at the window's foot: the library's page, which covers all that the app draws, leaves it
/// free ([`foot`]).
const FOOT: f32 = 92.;
/// The same once macOS refused an update, which takes more words.
const FOOT_REFUSED: f32 = 190.;
/// Where the user lets an app change others: an update that is not signed by a known developer is one of those.
const SETTINGS: &str = "x-apple.systempreferences:com.apple.preference.security?Privacy_AppBundles";
/// A sane bound on the download.
const LIMIT: u64 = 512 << 20;

/// This build's run number of the Mac workflow; a local build has none and never updates itself.
fn this_run() -> Option<u64> {
    option_env!("GITHUB_RUN_NUMBER")?.parse().ok()
}

enum State {
    Idle,
    Checking,
    /// A newer build, unpacked: the `.app` inside this folder.
    Ready(PathBuf),
    Installing,
}

static STATE: Mutex<State> = Mutex::new(State::Idle);

/// There while macOS did not let the last update in.
fn refused() -> Option<PathBuf> {
    Some(crate::settings::mcp_token_path()?.with_file_name("update-refused"))
}

#[derive(Default)]
pub(super) struct MacUpdate {
    /// Whether the last update was refused, once looked at.
    refused: Option<bool>,
    next_check: f64,
}

/// The bundle this process runs from: `…/YC Studio.app` from `…/YC Studio.app/Contents/MacOS/<exe>`.
pub(super) fn running_bundle() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?.canonicalize().ok()?;
    let bundle = exe.parent()?.parent()?.parent()?.to_path_buf();
    (bundle.extension()? == "app").then_some(bundle)
}

fn get(client: &reqwest::blocking::Client, url: &str, limit: u64) -> Result<Vec<u8>, String> {
    let response = client.get(url).send().map_err(|e| e.to_string())?;
    if !response.status().is_success() {
        return Err(format!("{} {url}", response.status()));
    }
    let mut data = Vec::new();
    response
        .take(limit + 1)
        .read_to_end(&mut data)
        .map_err(|e| e.to_string())?;
    if data.len() as u64 > limit {
        return Err("too large".into());
    }
    Ok(data)
}

/// Downloads and unpacks a newer build, if there is one: the folder holding its `.app`.
fn fetch(own: u64) -> Result<Option<PathBuf>, String> {
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(600))
        .user_agent("YC-Studio-updater")
        .build()
        .map_err(|e| e.to_string())?;
    let info = String::from_utf8(get(&client, &format!("{BASE}/YC-Studio-Mac.txt"), 4096)?)
        .map_err(|e| e.to_string())?;
    let mut lines = info.lines().map(str::trim);
    let run: u64 = lines
        .next()
        .and_then(|l| l.parse().ok())
        .ok_or("bad info")?;
    let hash = lines
        .next()
        .filter(|h| h.len() == 64)
        .ok_or("bad hash")?
        .to_lowercase();
    let size: u64 = lines
        .next()
        .and_then(|l| l.parse().ok())
        .ok_or("bad size")?;
    if run <= own {
        return Ok(None);
    }
    let zip = get(&client, &format!("{BASE}/YC-Studio-Mac.zip"), LIMIT)?;
    if zip.len() as u64 != size || format!("{:x}", Sha256::digest(&zip)) != hash {
        return Err("the download does not match its hash".into());
    }
    let dir = std::env::temp_dir().join(format!("yc-studio-update-{run}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let archive = dir.join("YC-Studio-Mac.zip");
    std::fs::write(&archive, zip).map_err(|e| e.to_string())?;
    let unpacked = dir.join("app");
    let status = std::process::Command::new("/usr/bin/ditto")
        .args(["-x", "-k"])
        .arg(&archive)
        .arg(&unpacked)
        .status()
        .map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(&archive);
    if !status.success() || !unpacked.join("YC Studio.app/Contents/MacOS").is_dir() {
        return Err("the download did not unpack".into());
    }
    Ok(Some(unpacked))
}

fn check(ctx: &egui::Context) {
    let Some(own) = this_run() else { return };
    {
        let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
        if !matches!(*state, State::Idle) {
            return;
        }
        *state = State::Checking;
    }
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let result = fetch(own);
        let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
        *state = match result {
            Ok(Some(dir)) => State::Ready(dir),
            Ok(None) => State::Idle,
            Err(err) => {
                eprintln!("update: {err}");
                State::Idle
            }
        };
        ctx.request_repaint();
    });
}

/// Swaps the running bundle for the unpacked one once this process has quit, and opens it again if `relaunch`. A
/// detached shell does it: it waits for this process to end, moves the old bundle aside, moves the new one in, and
/// puts the old one back if that fails. macOS may refuse it (`App Management`): the app that is there opens all the same,
/// and the next notice says what to do.
fn install(relaunch: bool) -> bool {
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let State::Ready(dir) = &*state else {
        return false;
    };
    let (Some(bundle), new) = (running_bundle(), dir.join("YC Studio.app")) else {
        return false;
    };
    let script = r#"
        while kill -0 "$1" 2>/dev/null; do sleep 0.2; done
        old="$4/before.app"
        rm -f "$6"
        if mv "$2" "$old" && mv "$3" "$2"; then
            rm -rf "$4"
        else
            [ -e "$2" ] || mv "$old" "$2"
            : > "$6"
        fi
        [ "$5" = 1 ] && open "$2"
    "#;
    let started = std::process::Command::new("/bin/sh")
        .args(["-c", script, "yc-update"])
        .arg(std::process::id().to_string())
        .arg(&bundle)
        .arg(&new)
        .arg(dir)
        .arg(if relaunch { "1" } else { "0" })
        .arg(refused().unwrap_or_default())
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .is_ok();
    if started {
        *state = State::Installing;
    }
    started
}

/// At quit: a downloaded update goes in, without opening the app again.
pub(super) fn at_exit() {
    install(false);
}

/// What the library's page leaves free at the window's foot: the notice's room while there is one.
pub(super) fn foot() -> f32 {
    match is_ready() {
        true if refused().is_some_and(|f| f.exists()) => FOOT_REFUSED,
        true => FOOT,
        false => 0.,
    }
}

fn is_ready() -> bool {
    matches!(
        *STATE.lock().unwrap_or_else(|e| e.into_inner()),
        State::Ready(_)
    )
}

impl HoneydewApp {
    /// Each frame: the periodic check, and the notice once an update is ready.
    pub(super) fn mac_update_ui(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        if now >= self.mac_update.next_check {
            self.mac_update.next_check = now + EVERY;
            check(ctx);
        }
        // An app left alone draws no frames, and the check is one's.
        ctx.request_repaint_after(Duration::from_secs_f64(self.mac_update.next_check - now));
        if !is_ready() {
            return;
        }
        let refused =
            *(self.mac_update.refused).get_or_insert_with(|| refused().is_some_and(|f| f.exists()));
        egui::Area::new("mac update notice".into())
            .anchor(egui::Align2::RIGHT_BOTTOM, [-12., -12.])
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.label("Hay una versión nueva de YC Studio.");
                    if refused {
                        ui.set_max_width(340.);
                        ui.label("La última vez macOS no la dejó entrar. Activa YC Studio en Ajustes, Privacidad y seguridad, Gestión de apps (App Management) y reinicia, o arrastra tú la nueva a Aplicaciones.");
                        ui.horizontal(|ui| {
                            if ui.button("Abrir Ajustes").clicked() {
                                let _ = std::process::Command::new("/usr/bin/open").arg(SETTINGS).spawn();
                            }
                            if ui.button("Ver la nueva").clicked()
                                && let State::Ready(dir) = &*STATE.lock().unwrap_or_else(|e| e.into_inner())
                            {
                                let _ = std::process::Command::new("/usr/bin/open")
                                    .arg("-R")
                                    .arg(dir.join("YC Studio.app"))
                                    .spawn();
                            }
                        });
                    }
                    if ui.button("Reiniciar para actualizar").clicked() && install(true) {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                });
            });
    }
}
