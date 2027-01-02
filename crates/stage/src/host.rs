//! The app's end: starts the plugin's process, which one that crashes or hangs ends with nothing of the app's.

use std::io::ErrorKind;
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};

use crate::wire::{self, JSON, Open, Said};

/// The command-line switch that makes this program a window's process (`mac::main`).
pub const ARG: &str = "--plugin-window";
pub(crate) const TOKEN: &str = "YCSTAGE_TOKEN";

/// A plugin's window. Dropped, its process ends.
pub struct Window {
    child: Child,
    orders: Sender<Vec<u8>>,
}

impl Window {
    /// Opens `open` in a process of `program`; `show` gets what it says ([`JSON`]), shows and plays, from a thread, and
    /// whether it wants more.
    pub fn open(
        program: &Path,
        open: &Open,
        mut show: impl FnMut(u8, Vec<u8>) -> bool + Send + 'static,
    ) -> Result<Self, String> {
        let failed = |e: std::io::Error| e.to_string();
        let door = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(failed)?;
        door.set_nonblocking(true).map_err(failed)?;
        let port = door.local_addr().map_err(failed)?.port();
        let token = {
            use std::hash::BuildHasher;
            let random = || std::collections::hash_map::RandomState::new().hash_one(port);
            format!("{:016x}{:016x}", random(), random())
        };
        let mut child = Command::new(program)
            .args([ARG, &port.to_string()])
            .env(TOKEN, &token)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(match std::env::var_os("OS_DEBUG") {
                Some(_) => Stdio::inherit(),
                None => Stdio::null(),
            })
            .spawn()
            .map_err(failed)?;
        let link = match knock(&door, &token, &mut child) {
            Ok(link) => link,
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(failed(e));
            }
        };
        let (mut read, mut write) = (link.try_clone().map_err(failed)?, link);
        let open = serde_json::to_vec(open).map_err(|e| e.to_string())?;
        let (orders, ordered) = channel::<Vec<u8>>();
        let _ = orders.send(open);
        std::thread::spawn(move || {
            while let Ok(order) = ordered.recv() {
                if wire::send(&mut write, JSON, &order).is_err() {
                    break;
                }
            }
        });
        std::thread::spawn(move || {
            while let Ok((kind, bytes)) = wire::receive(&mut read) {
                if !show(kind, bytes) {
                    return;
                }
            }
            let ended = Said::Failed("El plugin se cerró en la Mac".into());
            show(JSON, serde_json::to_vec(&ended).unwrap_or_default());
        });
        Ok(Self { child, orders })
    }

    /// An order of the phone's, as it came ([`wire::Order`]).
    pub fn order(&self, order: Vec<u8>) {
        let _ = self.orders.send(order);
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The child's connection; another program's is not taken.
fn knock(door: &TcpListener, token: &str, child: &mut Child) -> std::io::Result<TcpStream> {
    let since = Instant::now();
    loop {
        match door.accept() {
            Ok((mut link, _)) => {
                link.set_nonblocking(false)?;
                link.set_nodelay(true)?;
                link.set_read_timeout(Some(Duration::from_secs(5)))?;
                if wire::receive(&mut link).is_ok_and(|(_, said)| said == token.as_bytes()) {
                    link.set_read_timeout(None)?;
                    return Ok(link);
                }
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(e) => return Err(e),
        }
        if child.try_wait()?.is_some() || since.elapsed() > Duration::from_secs(20) {
            return Err(ErrorKind::ConnectionAborted.into());
        }
    }
}
