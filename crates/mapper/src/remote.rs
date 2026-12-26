//! The app's end of a plugin's process ([`crate::child`]): starts it, asks it for takes, and starts another when it
//! crashes or hangs.

use std::collections::BTreeSet;
use std::io::{Error, ErrorKind, Result};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use honeydew_audio::automap_make::{Ask, Audio, Clean, Fail, Listed};

pub use crate::wire::Open;
use crate::wire::{Opened, receive, receive_take, send};

/// A plugin may read its sounds from a slow disk while it opens.
const TO_OPEN: Duration = Duration::from_secs(90);
/// A take plays faster than it lasts; one still not here is a plugin that hangs or shows an error box.
const TO_PLAY: Duration = Duration::from_secs(30);
/// Processes lost before the plugin is given up.
const MOST_LOST: usize = 12;

struct Process {
    child: Child,
    link: TcpStream,
}

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// What a plugin says of itself.
pub struct About {
    pub instrument: bool,
    pub features: Vec<String>,
    pub listed: Vec<Listed>,
    /// What each param stands at in each of [`Open::presets`].
    pub presets: Vec<Vec<f32>>,
}

pub struct Remote {
    program: PathBuf,
    open: Open,
    process: Option<Process>,
    lost: usize,
    /// The knobs whose turning ended the plugin.
    pub harmful: BTreeSet<usize>,
    /// Set by the app when it no longer wants the map.
    stop: Arc<AtomicBool>,
}

impl Remote {
    /// Opens a plugin in a process of `program`, which runs [`crate::child::main`] at [`crate::ARG`]. The error is for
    /// the user.
    pub fn open(
        program: PathBuf,
        open: Open,
        stop: Arc<AtomicBool>,
    ) -> std::result::Result<(Self, About), String> {
        let mut remote = Self {
            program,
            open,
            process: None,
            lost: 0,
            harmful: BTreeSet::new(),
            stop,
        };
        // Some only fail the first time, while they look for their sounds or their licence.
        let mut why = String::new();
        for _ in 0..2 {
            match remote.start() {
                Ok(Ok(about)) => return Ok((remote, about)),
                Ok(Err(failed)) => why = failed,
                Err(e) if e.kind() == ErrorKind::TimedOut => {
                    return Err("El plugin no terminó de abrir: puede estar mostrando un aviso, o pedir su licencia".into());
                }
                Err(_) => why = "El plugin se cierra al abrirlo".into(),
            }
        }
        Err(why)
    }

    fn start(&mut self) -> Result<std::result::Result<About, String>> {
        self.process = None;
        let door = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        door.set_nonblocking(true)?;
        let token = format!(
            "{:x}",
            std::hash::BuildHasher::hash_one(
                &std::collections::hash_map::RandomState::new(),
                door.local_addr()?.port()
            )
        );
        let mut child = Command::new(&self.program)
            .arg(crate::ARG)
            .arg(door.local_addr()?.port().to_string())
            .env(crate::child::TOKEN, &token)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(match std::env::var_os("OS_DEBUG") {
                Some(_) => Stdio::inherit(),
                None => Stdio::null(),
            })
            .spawn()?;
        let since = Instant::now();
        let link = loop {
            match door.accept() {
                Ok((mut link, _)) => {
                    link.set_nonblocking(false)?;
                    link.set_read_timeout(Some(Duration::from_secs(5)))?;
                    // Another program's knock is not answered.
                    if receive::<String>(&mut link).is_ok_and(|said| said == token) {
                        break link;
                    }
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(e) => return Err(e),
            }
            if child.try_wait()?.is_some() || since.elapsed() > TO_OPEN {
                let _ = child.kill();
                let _ = child.wait();
                return Err(ErrorKind::ConnectionAborted.into());
            }
        };
        link.set_nodelay(true)?;
        let process = self.process.insert(Process { child, link });
        send(&mut process.link, &self.open)?;
        process.link.set_read_timeout(Some(TO_OPEN))?;
        let opened = receive(&mut process.link).map_err(timed)?;
        process.link.set_read_timeout(Some(TO_PLAY))?;
        Ok(match opened {
            Opened::Ready {
                instrument,
                features,
                listed,
                presets,
            } => Ok(About {
                instrument,
                features,
                listed,
                presets,
            }),
            Opened::Failed(why) => Err(why),
        })
    }

    fn try_take(&mut self, ask: &Ask) -> Result<Audio> {
        if self.process.is_none() || ask.clean == Clean::Instance {
            self.start()?.map_err(Error::other)?;
        }
        let process = self.process.as_mut().ok_or(ErrorKind::NotConnected)?;
        send(&mut process.link, ask)?;
        receive_take(&mut process.link)
    }

    /// The take `ask` asks for. A knob that ends the plugin is not turned again.
    pub fn take(&mut self, ask: Ask) -> std::result::Result<Audio, Fail> {
        if ask.moved.iter().any(|(i, _)| self.harmful.contains(i)) {
            return Err(Fail::Skip);
        }
        loop {
            if self.stop.load(Ordering::Relaxed) {
                return Err(Fail::Stop);
            }
            match self.try_take(&ask) {
                Ok(take) => return Ok(take),
                Err(_) => {
                    self.process = None;
                    self.lost += 1;
                    if self.lost > MOST_LOST {
                        return Err(Fail::Stop);
                    }
                    if let [(knob, _)] = ask.moved[..] {
                        self.harmful.insert(knob);
                    }
                    if !ask.moved.is_empty() {
                        return Err(Fail::Skip);
                    }
                }
            }
        }
    }
}

fn timed(e: Error) -> Error {
    match e.kind() {
        // What a read timeout is called differs between systems.
        ErrorKind::WouldBlock | ErrorKind::TimedOut => ErrorKind::TimedOut.into(),
        _ => e,
    }
}
