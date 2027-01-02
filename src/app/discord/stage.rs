//! A plugin's own window on the phone: the window's process (`crates/stage`) draws and plays, and the bridge carries it
//! to the browser and the fingers back. One window at a time. The process ends with the page, or when the phone is gone.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::{Engine as _, engine::general_purpose::STANDARD};
use honeydew_stage::host::Window;
use honeydew_stage::wire::{self, Said};
use serde_json::{Value, json};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::time::Instant;
use tokio_tungstenite::tungstenite::Message;

use super::lock;

/// A phone that changes networks, or whose page was covered a moment, finds its window as it was.
const GONE: Duration = Duration::from_secs(30);

/// The relay takes no message over 64 KB: longer text goes in parts of this.
const PART: usize = 40 * 1024;
/// No plugin's state is near it.
const MOST: usize = 64 * 1024 * 1024;

/// A part of the recording that the page asked for, beside the window's own kinds of bytes (`honeydew_stage::wire`).
const SAMPLE: u8 = 3;
/// A part of a preset recorded for a friend (`app/cloud/bank.rs`, [`Lent`](crate::app::cloud::bank::Lent)).
const LENT: u8 = 4;
/// Between two of them, so that a window goes on beside.
const PACE: Duration = Duration::from_millis(25);

/// What goes to the phone.
pub(super) type Out = UnboundedReceiver<Message>;

/// What the phone looks at.
enum Shown {
    Plugin(Window),
    #[cfg(target_os = "macos")]
    Installer(honeydew_stage::outside::Installer),
}

pub(super) struct Stage {
    window: Mutex<Option<Shown>>,
    out: UnboundedSender<Message>,
    /// The state of a song's plugin, in base64, as it comes ([`PART`]).
    parts: Mutex<String>,
    /// Ends the recording under way, which a newer one takes the place of.
    recording: Mutex<Arc<AtomicBool>>,
}

fn said(what: &Value) -> Message {
    json!({ "stage": what }).to_string().into()
}

/// What the window's process says, in messages the relay takes.
fn spoken(bytes: &[u8]) -> Vec<Message> {
    let text = String::from_utf8_lossy(bytes);
    if text.len() < PART {
        return vec![said(&serde_json::from_str(&text).unwrap_or_default())];
    }
    // ASCII but for what a plugin is called, which is short.
    let all: Vec<char> = text.chars().collect();
    let part = |p: &[char]| said(&json!({ "part": p.iter().collect::<String>() }));
    let parts = all.chunks(PART).map(part);
    parts.chain([said(&json!({ "whole": true }))]).collect()
}

/// What a window shows and says, on its way to the phone.
fn through(out: UnboundedSender<Message>) -> impl FnMut(u8, Vec<u8>) -> bool + Send + 'static {
    move |kind, bytes| {
        let messages = match kind {
            wire::JSON => spoken(&bytes),
            _ => {
                let mut message = vec![kind];
                message.extend(bytes);
                vec![message.into()]
            }
        };
        messages.into_iter().all(|m| out.send(m).is_ok())
    }
}

/// Whether the Mac already slows itself down for its heat: whoever is at it has enough with that.
fn hot() -> bool {
    #[cfg(target_os = "macos")]
    unsafe {
        use objc2::{class, msg_send, rc::Retained, runtime::AnyObject};
        let info: Retained<AnyObject> = msg_send![class!(NSProcessInfo), processInfo];
        // NSProcessInfoThermalStateSerious, and critical
        let state: isize = msg_send![&info, thermalState];
        state >= 2
    }
    #[cfg(not(target_os = "macos"))]
    false
}

impl Stage {
    pub(super) fn new() -> (Arc<Self>, Out) {
        let (out, go) = unbounded_channel();
        let stage = Self {
            window: Mutex::default(),
            out,
            parts: Mutex::default(),
            recording: Mutex::default(),
        };
        (Arc::new(stage), go)
    }

    /// Opens the plugin the page asked for in place of the last one.
    pub(super) fn open(self: &Arc<Self>, plugin: Result<crate::plugins::mapping::Open, String>) {
        self.close();
        let stage = self.clone();
        // It waits for the process to answer.
        std::thread::spawn(move || {
            let out = stage.out.clone();
            let opened = plugin.and_then(|open| {
                if !cfg!(target_os = "macos") {
                    return Err("Por ahora solo en la Mac".into());
                }
                if hot() {
                    return Err("Tu Mac está muy caliente ahora. Déjala descansar unos minutos e intenta otra vez.".into());
                }
                let program = std::env::current_exe().map_err(|e| e.to_string())?;
                let open = wire::Open {
                    format: open.format,
                    path: open.path,
                    id: open.id,
                    state: open.state,
                };
                Window::open(&program, &open, through(out)).map(Shown::Plugin)
            });
            match opened {
                Ok(window) => *lock(&stage.window) = Some(window),
                Err(why) => {
                    let _ = stage.out.send(said(&json!(Said::Failed(why))));
                }
            }
        });
    }

    /// Opens an installer on the Mac's screen, shown on the phone as a plugin's window is. Somebody at the Mac is not
    /// interrupted, unless `anyway`.
    #[cfg(target_os = "macos")]
    pub(super) fn install(self: &Arc<Self>, path: std::path::PathBuf, anyway: bool) {
        use honeydew_stage::outside::{self, Installer};
        self.close();
        let stage = self.clone();
        std::thread::spawn(move || {
            let opened = match outside::missing() {
                Some(why) => Err(json!(Said::Failed(why))),
                None if !anyway && outside::somebody() => Err(json!({ "busy": true })),
                None => Installer::open(&path, through(stage.out.clone()))
                    .map_err(|why| json!(Said::Failed(why))),
            };
            match opened {
                Ok(window) => *lock(&stage.window) = Some(Shown::Installer(window)),
                Err(why) => drop(stage.out.send(said(&why))),
            }
        });
    }

    #[cfg(not(target_os = "macos"))]
    pub(super) fn install(&self, _: std::path::PathBuf, _: bool) {
        let why = Said::Failed("Por ahora solo en la Mac".into());
        let _ = self.out.send(said(&json!(why)));
    }

    /// Where else what goes to the phone goes.
    pub(super) fn line(&self) -> UnboundedSender<Message> {
        self.out.clone()
    }

    /// Records the sound the plugin is in, in another process and as light as a bank's preset, and sends it: the page
    /// keeps it for where the Mac is not.
    pub(super) fn sound(self: &Arc<Self>, plugin: Result<crate::plugins::mapping::Open, String>) {
        use crate::plugins::mapping::{Remote, bank};
        let stop = Arc::new(AtomicBool::new(false));
        std::mem::replace(&mut *lock(&self.recording), stop.clone()).store(true, Ordering::Relaxed);
        let out = self.out.clone();
        std::thread::spawn(move || {
            let recorded = plugin.and_then(|open| {
                let program = std::env::current_exe().map_err(|e| e.to_string())?;
                let (mut remote, _) = Remote::open(program, open, stop.clone())?;
                bank::sound(&mut remote)
            });
            if stop.load(Ordering::Relaxed) {
                return;
            }
            let told = match recorded {
                Ok((text, sample)) => {
                    for (i, part) in sample.chunks(PART).enumerate() {
                        let first = u8::from(i == 0);
                        let message = [&[SAMPLE, first], part].concat();
                        if stop.load(Ordering::Relaxed) || out.send(message.into()).is_err() {
                            return;
                        }
                        std::thread::sleep(PACE);
                    }
                    json!({ "text": text, "folder": bank::FOLDER, "sample": bank::SAMPLE, "size": sample.len() })
                }
                Err(why) => json!({ "failed": why }),
            };
            let _ = out.send(said(&json!({ "sound": told })));
        });
    }

    /// Starts on the presets of `uid` that `pick` takes, for the account of who is at the other end.
    pub(super) fn lend(
        &self,
        ctx: &eframe::egui::Context,
        uid: &str,
        pick: crate::app::cloud::bank::Pick,
    ) -> Result<crate::app::cloud::bank::Lent, String> {
        use crate::app::cloud::bank::{Lent, Sent, packed};
        if hot() {
            return Err("Esa Mac está muy caliente ahora. Intenta en unos minutos.".into());
        }
        let out = self.out.clone();
        Lent::start(ctx, uid, pick, move |sent| match sent {
            Sent::Told(told) => out.send(told.to_string().into()).is_ok(),
            Sent::Preset(id, folder) => {
                let Some((what, bytes)) = packed(id, folder) else {
                    return false;
                };
                for (i, part) in bytes.chunks(PART).enumerate() {
                    let message = [&[LENT, u8::from(i == 0)], part].concat();
                    if out.send(message.into()).is_err() {
                        return false;
                    }
                    std::thread::sleep(PACE);
                }
                out.send(json!({ "lent": what }).to_string().into()).is_ok()
            }
        })
    }

    /// Whether a window is open.
    pub(super) fn used(&self) -> bool {
        lock(&self.window).is_some()
    }

    /// A part of the state that the next window opens in.
    pub(super) fn part(&self, part: &str, first: bool) {
        let mut parts = lock(&self.parts);
        if first {
            parts.clear();
        }
        if parts.len() + part.len() < MOST {
            parts.push_str(part);
        }
    }

    /// The state that came.
    pub(super) fn sent(&self) -> Vec<u8> {
        let parts = std::mem::take(&mut *lock(&self.parts));
        STANDARD.decode(parts).unwrap_or_default()
    }

    pub(super) fn orders(&self, orders: &[Value]) {
        let window = lock(&self.window);
        for order in orders {
            let order = order.to_string().into_bytes();
            match &*window {
                Some(Shown::Plugin(window)) => window.order(order),
                #[cfg(target_os = "macos")]
                Some(Shown::Installer(window)) => window.order(&order),
                None => {}
            }
        }
    }

    pub(super) fn close(&self) {
        let window = lock(&self.window).take();
        drop(window);
    }

    pub(super) fn close_if_gone(&self, away: Option<Instant>) {
        if away.is_some_and(|at| at.elapsed() > GONE) {
            self.close();
            lock(&self.recording).store(true, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a phone puts together of messages that the relay takes.
    fn heard(bytes: &[u8]) -> Value {
        let mut long = String::new();
        for message in spoken(bytes) {
            let text = message.into_text().unwrap();
            assert!(text.len() < 64 * 1024);
            let stage = serde_json::from_str::<Value>(&text).unwrap()["stage"].clone();
            match stage["part"].as_str() {
                Some(part) => long.push_str(part),
                None if stage["whole"] == true => return serde_json::from_str(&long).unwrap(),
                None => return stage,
            }
        }
        unreachable!()
    }

    #[test]
    fn a_state_of_any_size_goes_and_comes() {
        for size in [3, 300_000] {
            let state = STANDARD.encode(vec![7u8; size]);
            let kept = json!({ "kept": { "state": state, "params": [[1, 0.5]] } });
            assert_eq!(heard(kept.to_string().as_bytes()), kept);

            let (stage, _out) = Stage::new();
            // One that was cut short does not go in the next.
            stage.part("AAAA", true);
            for (i, part) in state.as_bytes().chunks(PART).enumerate() {
                stage.part(std::str::from_utf8(part).unwrap(), i == 0);
            }
            assert_eq!(stage.sent(), vec![7u8; size]);
            assert!(stage.sent().is_empty());
        }
    }
}
