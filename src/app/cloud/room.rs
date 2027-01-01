//! The room of those who have the open cloud song (`cloud/live-relay`): carries the messages of the session
//! ([`session`]) as the page does on the web (`ycLive` in `cloud/site/studio-bar.js`), on a thread of its own.
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eframe::egui;
use futures_util::{SinkExt, StreamExt};
use tokio::sync::oneshot;
use tokio::time::Instant;
use tokio_tungstenite::tungstenite::{Error, Message};

use super::api::Api;
use crate::app::HoneydewApp;
use crate::app::live::session::{Event, Status, Task, Wire, lock};

/// The relay; a build with `YC_LIVE` set (`ws://127.0.0.1:8797`) tries another one.
const RELAY: &str = match option_env!("YC_LIVE") {
    Some(relay) => relay,
    None => "wss://yc-live.demenciaemail.workers.dev",
};
/// The relay takes a quiet studio for one that is gone.
const PING: Duration = Duration::from_secs(25);
/// How long leaving waits for the last changes to reach the others.
const LEAVE_SECS: f64 = 5.0;

/// This app in the room of a song. Dropped, it is out of it.
pub(super) struct Room {
    /// The cloud song's id.
    pub song: String,
    wire: Arc<Mutex<Wire>>,
    /// Since when it is being left.
    leaving: Option<f64>,
    _alive: oneshot::Sender<()>,
}

impl Drop for Room {
    fn drop(&mut self) {
        let mut wire = lock(&self.wire);
        wire.events.push_back(Event::End);
        wire.out.clear();
        wire.tasks.clear();
    }
}

impl Room {
    fn enter(api: Api, song: String, name: String, wire: Arc<Mutex<Wire>>) -> Self {
        let (alive, mut ended) = oneshot::channel();
        let (id, shared) = (song.clone(), wire.clone());
        std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build();
            let Ok(runtime) = runtime else { return };
            let mut wait = 5;
            let key = loop {
                match api.room(&id) {
                    Ok(key) => break key,
                    // Left meanwhile, or away: the cloud may come back.
                    Err(_) if ended.try_recv() == Err(oneshot::error::TryRecvError::Empty) => {
                        std::thread::sleep(Duration::from_secs(wait));
                        wait = (wait * 2).min(60);
                    }
                    Err(_) => return,
                }
            };
            runtime.block_on(async {
                tokio::select! {
                    () = keep(&key, &name, &api, &shared) => {}
                    _ = &mut ended => {}
                }
            });
        });
        Self {
            song,
            wire,
            leaving: None,
            _alive: alive,
        }
    }

    pub fn status(&self) -> Status {
        lock(&self.wire).status.clone()
    }
}

fn tell(wire: &Mutex<Wire>, event: Event) {
    let mut wire = lock(wire);
    wire.events.push_back(event);
    if let Some(ctx) = &wire.ctx {
        ctx.request_repaint();
    }
}

/// Stays in the room `key`, coming back whenever the connection drops.
async fn keep(key: &str, name: &str, api: &Api, wire: &Arc<Mutex<Wire>>) {
    let client = getrandom::u64().unwrap_or_default();
    tell(
        wire,
        Event::Start {
            client: format!("{client:016x}"),
            name: name.to_owned(),
            device: match () {
                () if cfg!(target_os = "macos") => "Mac",
                () if cfg!(windows) => "Windows",
                () => "Computadora",
            }
            .into(),
        },
    );
    let url = format!("{RELAY}/room/{key}");
    let mut wait = 1;
    loop {
        let start = Instant::now();
        let code = serve(&url, api, wire).await.ok().flatten();
        tell(wire, Event::Closed);
        match code {
            // This app is in the room on another connection.
            Some(4000) => return,
            Some(4001) => {
                let full = "Ya hay 8 personas en esta canción: tus cambios no salen en vivo";
                return lock(wire).notices.push(full.into());
            }
            _ => {}
        }
        wait = match start.elapsed() > Duration::from_secs(60) {
            true => 2,
            false => (wait * 2).min(60),
        };
        tokio::time::sleep(Duration::from_secs(wait)).await;
    }
}

/// One connection, until it ends: the code it was closed with.
async fn serve(url: &str, api: &Api, wire: &Arc<Mutex<Wire>>) -> Result<Option<u16>, Error> {
    let (socket, _) = tokio_tungstenite::connect_async(url).await?;
    let (mut send, mut receive) = socket.split();
    // What was said to a connection that is gone means nothing to this one.
    lock(wire).out.clear();
    tell(wire, Event::Opened);
    let mut tick = tokio::time::interval(Duration::from_millis(40));
    let (mut pinged, mut heard) = (Instant::now(), Instant::now());
    loop {
        tokio::select! {
            message = receive.next() => {
                heard = Instant::now();
                match message {
                    Some(Ok(Message::Binary(message))) => tell(wire, Event::Message(message.into())),
                    Some(Ok(Message::Close(why))) => return Ok(why.map(|w| w.code.into())),
                    Some(Ok(_)) => {}
                    Some(Err(e)) => return Err(e),
                    None => return Ok(None),
                }
            }
            _ = tick.tick() => {
                // A sleep or another network can leave a dead connection that never says so.
                if heard.elapsed() > 3 * PING {
                    return Ok(None);
                }
                let (out, tasks) = {
                    let mut wire = lock(wire);
                    (std::mem::take(&mut wire.out), std::mem::take(&mut wire.tasks))
                };
                for task in tasks {
                    let (api, wire) = (api.clone(), wire.clone());
                    std::thread::spawn(move || carry(task, &api, &wire));
                }
                for message in out {
                    send.send(Message::Binary(message.into())).await?;
                }
                if pinged.elapsed() > PING {
                    pinged = Instant::now();
                    send.send("ping".into()).await?;
                }
            }
        }
    }
}

/// A file to the cloud for the others, or one of theirs from it.
fn carry(task: Task, api: &Api, wire: &Mutex<Wire>) {
    let done = match task {
        Task::Share { id, bytes } => api
            .share_sound(&id, bytes)
            .map(|hash| Event::Shared { id, hash }),
        Task::Fetch { id, hash } => api.sound(&hash).map(|bytes| Event::Arrived { id, bytes }),
    };
    match done {
        Ok(event) => tell(wire, event),
        // It is asked for again.
        Err(why) => eprintln!("live: {why}"),
    }
}

impl HoneydewApp {
    /// Each frame: in the room of the cloud song the editor shows, and out of it once it is left.
    pub(super) fn room_frame(&mut self, ctx: &egui::Context) {
        let song = (self.cloud.bound.as_ref())
            .filter(|s| !self.cloud.home && s.access != "read" && s.drive.is_none())
            .map(|s| s.id.clone());
        let here = self.cloud.room.as_ref().map(|r| r.song.clone());
        if let Some(room) = &self.cloud.room {
            let notices = std::mem::take(&mut lock(&room.wire).notices);
            for notice in notices {
                self.files.flash(notice);
            }
            let status = room.status();
            self.cloud.lived |= status.here.len() > 1;
        }
        // Leaving is `leave_room`'s, before the version; any other way out is at once.
        if here == song || (song.is_none() && self.cloud.closing.is_some()) {
            return;
        }
        self.cloud.room = None;
        if let Some(song) = song
            && let Some(api) = self.cloud.api.clone()
            && !cfg!(test)
        {
            // Its own wire, where nothing of the last room can still arrive.
            let wire = Arc::new(Mutex::new(Wire::default()));
            {
                let mut wire = lock(&wire);
                wire.ctx = Some(ctx.clone());
                wire.events.push_back(Event::End);
            }
            self.session.wire = Some(wire.clone());
            let name = self.cloud.account.clone();
            self.cloud.room = Some(Room::enter(api, song, name, wire));
        }
    }

    /// The song is left: its last changes go to the others first. Whether somebody stays, once that is known.
    pub(super) fn leave_room(&mut self, ctx: &egui::Context) -> Option<bool> {
        let Some(room) = &mut self.cloud.room else {
            return Some(false);
        };
        let now = ctx.input(|i| i.time);
        let since = *room.leaving.get_or_insert_with(|| {
            tell(&room.wire, Event::Leave);
            now
        });
        let status = room.status();
        // What an earlier leave was told is not this one's: the session clears it when it hears of this.
        let heard = !lock(&room.wire)
            .events
            .iter()
            .any(|e| matches!(e, Event::Leave));
        if heard && let Some(alone) = status.alone {
            return Some(!alone);
        }
        if now - since > LEAVE_SECS {
            return Some(status.here.len() > 1);
        }
        ctx.request_repaint_after(Duration::from_millis(60));
        None
    }

    /// Whether another studio in the room is the one that saves the song for all.
    pub(super) fn others_save(&self) -> bool {
        let Some(room) = &self.cloud.room else {
            return false;
        };
        let status = room.status();
        status.online && !status.saves && room.leaving.is_none()
    }

    /// What a save says of the session: `None` when nobody else has been in this song, else which change it is as of.
    pub(super) fn lived(&self) -> Option<String> {
        let status = self.cloud.room.as_ref()?.status();
        (self.cloud.lived && status.online).then_some(status.live)
    }

    /// The song was saved as it is.
    pub(super) fn room_saved(&self) {
        if let Some(room) = &self.cloud.room {
            tell(&room.wire, Event::Saved);
        }
    }

    /// Who else is in the song, for the window's title and the menu.
    pub(super) fn others_here(&self) -> Vec<(String, egui::Color32)> {
        let Some(room) = &self.cloud.room else {
            return Vec::new();
        };
        let status = room.status();
        let mine = |g: &&crate::app::live::session::Guest| g.id != status.me;
        (status.here.iter().filter(mine))
            .map(|g| {
                let color = egui::Color32::from_hex(&g.color).unwrap_or(egui::Color32::GRAY);
                match g.name == self.cloud.account {
                    true => (format!("Tú · {}", g.device), color),
                    false => (format!("@{}", g.name), color),
                }
            })
            .collect()
    }
}
