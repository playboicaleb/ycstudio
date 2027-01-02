//! A plugin's own window on the phone: the window's process (`crates/stage`) draws and plays, and the bridge carries it
//! to the browser and the fingers back. One window at a time. The process ends with the page, or when the phone is gone.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use honeydew_stage::host::Window;
use honeydew_stage::wire::{self, Said};
use serde_json::{Value, json};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::time::Instant;
use tokio_tungstenite::tungstenite::Message;

use super::lock;

/// A phone that changes networks, or whose page was covered a moment, finds its window as it was.
const GONE: Duration = Duration::from_secs(30);

/// What goes to the phone.
pub(super) type Out = UnboundedReceiver<Message>;

pub(super) struct Stage {
    window: Mutex<Option<Window>>,
    out: UnboundedSender<Message>,
}

fn said(what: &Value) -> Message {
    json!({ "stage": what }).to_string().into()
}

impl Stage {
    pub(super) fn new() -> (Arc<Self>, Out) {
        let (out, go) = unbounded_channel();
        let stage = Self {
            window: Mutex::default(),
            out,
        };
        (Arc::new(stage), go)
    }

    /// Opens the plugin the page asked for in place of the last one.
    pub(super) fn open(
        self: &Arc<Self>,
        plugin: Result<(crate::plugins::mapping::Open, String, String), String>,
    ) {
        self.close();
        let stage = self.clone();
        // It waits for the process to answer.
        std::thread::spawn(move || {
            let out = stage.out.clone();
            let opened = plugin.and_then(|(open, ..)| {
                if !cfg!(target_os = "macos") {
                    return Err("Por ahora solo en la Mac".into());
                }
                let program = std::env::current_exe().map_err(|e| e.to_string())?;
                let open = wire::Open {
                    format: open.format,
                    path: open.path,
                    id: open.id,
                    state: open.state,
                };
                Window::open(&program, &open, move |kind, bytes| {
                    let message = match kind {
                        wire::JSON => said(&serde_json::from_slice(&bytes).unwrap_or_default()),
                        _ => {
                            let mut message = vec![kind];
                            message.extend(bytes);
                            message.into()
                        }
                    };
                    out.send(message).is_ok()
                })
            });
            match opened {
                Ok(window) => *lock(&stage.window) = Some(window),
                Err(why) => {
                    let _ = stage.out.send(said(&json!(Said::Failed(why))));
                }
            }
        });
    }

    pub(super) fn orders(&self, orders: &[Value]) {
        if let Some(window) = &*lock(&self.window) {
            for order in orders {
                window.order(order.to_string().into_bytes());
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
        }
    }
}
