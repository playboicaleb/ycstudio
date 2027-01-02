//! Torrents, by librqbit. What is done stops there: nothing stays giving it out from the user's computer.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use librqbit::dht::Id20;
use librqbit::{
    AddTorrent, AddTorrentOptions, AddTorrentResponse, ManagedTorrent, Session, SessionOptions,
};
use serde_json::{Value, json};
use tokio::runtime::Runtime;

use crate::{COMING, Shelf};

/// Where a torrent is from.
pub enum From {
    Magnet(String),
    File(Vec<u8>),
}

struct One {
    id: u32,
    name: String,
    state: State,
}

enum State {
    /// Nobody was found yet who tells what it is.
    Looking,
    Coming(Arc<ManagedTorrent>),
    Failed(String),
}

/// The torrents on their way; dropped, they stop.
pub struct Torrents {
    runtime: Runtime,
    shelf: Shelf,
    session: Arc<tokio::sync::Mutex<Option<Arc<Session>>>>,
    all: Arc<Mutex<Vec<One>>>,
    last: u32,
}

/// Other people's computers that one talks to at a time.
const PEERS: usize = 60;

async fn session(
    kept: &tokio::sync::Mutex<Option<Arc<Session>>>,
    folder: PathBuf,
) -> Result<Arc<Session>, String> {
    let mut kept = kept.lock().await;
    if let Some(session) = &*kept {
        return Ok(session.clone());
    }
    let options = SessionOptions {
        dht: Some(Default::default()),
        peer_limit: Some(PEERS),
        ..Default::default()
    };
    let session = Session::new_with_opts(folder, options).await;
    let session = session.map_err(|e| format!("{e:#}"))?;
    *kept = Some(session.clone());
    Ok(session)
}

impl Torrents {
    pub fn new(shelf: Shelf) -> Result<Self, String> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("torrents")
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self {
            runtime,
            shelf,
            session: Arc::default(),
            all: Arc::default(),
            last: 0,
        })
    }

    /// Starts on one; `done` is told the name it has among the downloads once it is whole.
    pub fn add(&mut self, from: From, done: impl FnOnce(String) + Send + 'static) {
        self.last += 1;
        let (id, all, kept, shelf) = (
            self.last,
            self.all.clone(),
            self.session.clone(),
            self.shelf.clone(),
        );
        let name = match &from {
            From::Magnet(link) => called(link).unwrap_or_else(|| "Torrent".into()),
            From::File(_) => "Torrent".into(),
        };
        let one = One {
            id,
            name,
            state: State::Looking,
        };
        lock(&all).push(one);
        self.runtime.spawn(async move {
            let got = bring(id, from, &all, &kept, &shelf).await;
            let mut all = lock(&all);
            match got {
                Ok(name) => {
                    all.retain(|o| o.id != id);
                    drop(all);
                    done(name);
                }
                Err(why) => {
                    // One that was stopped for room says so already.
                    if let Some(one) = (all.iter_mut())
                        .find(|o| o.id == id && !matches!(o.state, State::Failed(_)))
                    {
                        one.state = State::Failed(why);
                    }
                }
            }
        });
    }

    /// Given up, with what came of it.
    pub fn stop(&mut self, id: u32) {
        let one = {
            let mut all = lock(&self.all);
            let Some(at) = all.iter().position(|o| o.id == id) else {
                return;
            };
            all.remove(at)
        };
        let State::Coming(torrent) = one.state else {
            return;
        };
        self.clear(id, torrent.info_hash());
    }

    /// Whether any is still on its way.
    pub fn busy(&self) -> bool {
        (lock(&self.all).iter()).any(|o| !matches!(o.state, State::Failed(_)))
    }

    /// Ends those on their way, which then say `why`; what came of them goes, and the disk has its room again.
    pub fn give_up(&mut self, why: &str) {
        for one in lock(&self.all).iter_mut() {
            if let State::Coming(torrent) = &one.state {
                self.clear(one.id, torrent.info_hash());
                one.state = State::Failed(why.to_owned());
            }
        }
    }

    fn clear(&self, id: u32, hash: Id20) {
        let (kept, folder) = (self.session.clone(), coming(&self.shelf, id));
        self.runtime.spawn(async move {
            forget(&kept, hash).await;
            let _ = std::fs::remove_dir_all(folder);
        });
    }

    /// How each is, as the browser's own downloads are told.
    pub fn list(&self) -> Vec<Value> {
        (lock(&self.all).iter())
            .map(|one| {
                let (got, of, state, people) = match &one.state {
                    State::Looking => (0, 0, "looking".to_owned(), 0),
                    State::Failed(why) => (0, 0, why.clone(), 0),
                    State::Coming(torrent) => {
                        let stats = torrent.stats();
                        let people = stats.live.as_ref().map_or(0, |l| l.snapshot.peer_stats.live);
                        (stats.progress_bytes, stats.total_bytes, "inProgress".into(), people)
                    }
                };
                json!({ "id": format!("t{}", one.id), "name": one.name, "got": got, "of": of, "state": state,
                    "people": people, "torrent": true })
            })
            .collect()
    }
}

fn lock<T>(of: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    of.lock().unwrap_or_else(|e| e.into_inner())
}

/// What a magnet link says it is called.
fn called(link: &str) -> Option<String> {
    let name = link.split(['?', '&']).find_map(|p| p.strip_prefix("dn="))?;
    let mut bytes = Vec::new();
    let mut all = name.bytes();
    while let Some(b) = all.next() {
        bytes.push(match b {
            b'+' => b' ',
            b'%' => {
                let two = [all.next()?, all.next()?];
                u8::from_str_radix(std::str::from_utf8(&two).ok()?, 16).ok()?
            }
            b => b,
        });
    }
    let name: String = String::from_utf8_lossy(&bytes).chars().take(150).collect();
    Some(name).filter(|n| !n.trim().is_empty())
}

fn coming(shelf: &Shelf, id: u32) -> PathBuf {
    shelf
        .folder
        .join(format!(".{}-{id}{COMING}", std::process::id()))
}

async fn forget(kept: &tokio::sync::Mutex<Option<Arc<Session>>>, hash: Id20) {
    if let Some(session) = &*kept.lock().await {
        let _ = session.delete(hash.into(), false).await;
    }
}

async fn bring(
    id: u32,
    from: From,
    all: &Mutex<Vec<One>>,
    kept: &tokio::sync::Mutex<Option<Arc<Session>>>,
    shelf: &Shelf,
) -> Result<String, String> {
    let session = session(kept, shelf.folder.clone()).await?;
    let folder = coming(shelf, id);
    let add = match from {
        From::Magnet(link) => AddTorrent::Url(link.into()),
        From::File(bytes) => AddTorrent::TorrentFileBytes(bytes.into()),
    };
    let options = AddTorrentOptions {
        output_folder: Some(folder.to_string_lossy().into_owned()),
        overwrite: true,
        ..Default::default()
    };
    let added = tokio::time::timeout(
        Duration::from_secs(300),
        session.add_torrent(add, Some(options)),
    );
    let added = added
        .await
        .map_err(|_| "Nadie está compartiendo ese torrent ahora".to_owned())?
        .map_err(|e| format!("No se pudo abrir ese torrent: {e:#}"))?;
    let torrent = match added {
        AddTorrentResponse::Added(_, torrent) => torrent,
        AddTorrentResponse::AlreadyManaged(..) => return Err("Ya lo estás bajando".into()),
        AddTorrentResponse::ListOnly(_) => return Err("No se pudo abrir ese torrent".into()),
    };
    // What it weighs is known now, and nothing of it has come.
    let ready = torrent.wait_until_initialized().await;
    let room = match ready {
        Ok(()) => crate::fits(&shelf.folder, torrent.stats().total_bytes),
        Err(e) => Err(format!("{e:#}")),
    };
    if let Err(why) = room {
        forget(kept, torrent.info_hash()).await;
        let _ = std::fs::remove_dir_all(&folder);
        return Err(why);
    }
    let name = torrent.name().unwrap_or_else(|| "Torrent".into());
    let wanted = match lock(all).iter_mut().find(|o| o.id == id) {
        Some(one) => {
            one.name.clone_from(&name);
            one.state = State::Coming(torrent.clone());
            true
        }
        None => false,
    };
    if !wanted {
        // Given up meanwhile.
        let _ = session.delete(torrent.info_hash().into(), false).await;
        let _ = std::fs::remove_dir_all(&folder);
        return Err(String::new());
    }
    torrent
        .wait_until_completed()
        .await
        .map_err(|e| format!("{e:#}"))?;
    forget(kept, torrent.info_hash()).await;
    // A lone file is itself; more are a folder with the torrent's name.
    let files: Vec<_> = (std::fs::read_dir(&folder).into_iter().flatten().flatten()).collect();
    let (from, called) = match &files[..] {
        [one] => (one.path(), one.file_name().to_string_lossy().into_owned()),
        _ => (folder.clone(), name.replace(['/', ':'], "_")),
    };
    let called = shelf.free(called.trim_start_matches('.'));
    std::fs::rename(from, shelf.folder.join(&called)).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_dir(&folder);
    Ok(called)
}
