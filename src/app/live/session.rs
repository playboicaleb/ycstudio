//! Several studios with the same cloud song open: each change shows in the others at once, as do their pointers. The
//! song travels as checkpoints ([`checkpoint`]) and the differences between them, in an order the room's relay gives
//! (`cloud/live-relay`): a change is taken only on top of the newest one, else it is made again on top of what came
//! first. Alone in the room nothing travels, and everything is as it always was.
//!
//! What carries the messages is the platform's: the page on the web (`cloud/site/live.js`), a thread on the desktop
//! (`app/cloud/room.rs`). Both share the [`Wire`]. Each message is a JSON header after its length (u32, little endian),
//! then bytes:
//!
//! - `hello {client, name, device}` → `hi {id, session, rev, state}`; `here {here: [{id, name, device, color}]}`, the
//!   ones who have the song, the longest there first, each time it changes (`coming`: how many wait for it);
//! - `want {to, rev}` asks one of them for the song as of `rev`; `state {to, rev, part, parts}` + bytes is it; then the
//!   new one says `ready`. `again` asks once more. `alone`: nobody is left who has it;
//! - `op {base, n, about}` + a [`delta`] → `ack {n, rev}` or `no {n}`; the others get `op {rev, by, about}`;
//! - `at {state}`: a pointer ([`Presence`]);
//! - `need {ids}`: files the sender lacks; `have {files: [{id, hash}]}`: where they are in the cloud;
//! - `bye` → `bye {alone}`: whether nobody stays.

use super::*;
use miniz_oxide::deflate::compress_to_vec;
use miniz_oxide::inflate::decompress_to_vec_with_limit;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};

/// How often a moving pointer is told, in seconds.
const POINTER_SECS: f64 = 0.1;
/// Without an answer, the song or a file is asked for again.
const ASK_SECS: f64 = 8.0;
/// The size of a message's bytes; the song goes in several.
const PART: usize = 400 * 1024;
const UNDO_STEPS: usize = 60;
/// The folder of the files that came into the song while together, each in one named by its bytes.
const FOLDER: &str = "En vivo";

/// Between the session and what carries its messages.
#[derive(Default)]
pub(crate) struct Wire {
    pub events: VecDeque<Event>,
    /// Messages to send, in order.
    pub out: Vec<Vec<u8>>,
    pub tasks: Vec<Task>,
    /// What the page shows and asks ([`Status`]).
    pub status: Status,
    /// Words for the user, once.
    pub notices: Vec<String>,
    pub ctx: Option<egui::Context>,
}

pub(crate) enum Event {
    /// The song is open and its room is known: who this is.
    Start {
        client: String,
        name: String,
        device: String,
    },
    Opened,
    Message(Vec<u8>),
    Closed,
    /// The song as last autosaved is in the cloud.
    Saved,
    /// A shared file is in the cloud under `hash`.
    Shared {
        id: String,
        hash: String,
    },
    Arrived {
        id: String,
        bytes: Vec<u8>,
    },
    /// The user leaves: what is unsaved goes now, and `bye`.
    Leave,
    /// Out of the room for good: another song opens.
    End,
}

/// A file to put in the cloud's store, or to bring from it.
#[derive(Debug, PartialEq)]
pub(crate) enum Task {
    Share { id: String, bytes: Vec<u8> },
    Fetch { id: String, hash: String },
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub(crate) struct Status {
    pub online: bool,
    pub me: u32,
    pub here: Vec<Guest>,
    /// This studio saves the song for all.
    pub saves: bool,
    /// Everything done here is with the others.
    pub settled: bool,
    /// `session:rev`, what a save says of itself (`x-live`).
    pub live: String,
    /// The answer to leaving: whether nobody stays.
    pub alone: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Guest {
    pub id: u32,
    pub name: String,
    pub device: String,
    pub color: String,
}

pub(crate) fn lock(wire: &Mutex<Wire>) -> MutexGuard<'_, Wire> {
    wire.lock().unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn frame(head: &Value, body: &[u8]) -> Vec<u8> {
    let head = head.to_string();
    let mut out = (head.len() as u32).to_le_bytes().to_vec();
    out.extend_from_slice(head.as_bytes());
    out.extend_from_slice(body);
    out
}

pub(crate) fn unframe(message: &[u8]) -> Option<(Value, &[u8])> {
    let (len, rest) = message.split_first_chunk::<4>()?;
    let (head, body) = rest.split_at_checked(u32::from_le_bytes(*len) as usize)?;
    Some((serde_json::from_slice(head).ok()?, body))
}

const BLOCK: usize = 32;

/// `new` as copies of `old`'s ranges and its own bytes, deflated: a run is (offset, length, bytes of its own after
/// it), three u32. Ends with `new`'s CRC-32.
pub(crate) fn delta(old: &[u8], new: &[u8]) -> Vec<u8> {
    let mut blocks: BTreeMap<&[u8], usize> = BTreeMap::new();
    for (i, block) in old.chunks_exact(BLOCK).enumerate().rev() {
        blocks.insert(block, i * BLOCK);
    }
    let mut out = Vec::new();
    let mut run = |from: usize, len: usize, own: &[u8]| {
        for v in [from, len, own.len()] {
            out.extend_from_slice(&(v as u32).to_le_bytes());
        }
        out.extend_from_slice(own);
    };
    // The copy under way and where the bytes after it start.
    let same = |a: &[u8], b: &[u8]| a.iter().zip(b).take_while(|(a, b)| a == b).count();
    let (mut copy, mut own) = ((0, same(old, new)), 0);
    own += copy.1;
    let mut at = own;
    while at + BLOCK <= new.len() {
        let Some(&from) = blocks.get(&new[at..at + BLOCK]) else {
            at += 1;
            continue;
        };
        let back = (new[own..at].iter().rev())
            .zip(old[..from].iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        run(copy.0, copy.1, &new[own..at - back]);
        let len = back + same(&old[from..], &new[at..]);
        copy = (from - back, len);
        own = at - back + len;
        at = own;
    }
    run(copy.0, copy.1, &new[own..]);
    out.extend_from_slice(&crc32fast::hash(new).to_le_bytes());
    compress_to_vec(&out, 6)
}

pub(crate) fn patch(old: &[u8], delta: &[u8]) -> Option<Vec<u8>> {
    let raw = decompress_to_vec_with_limit(delta, checkpoint::MAX_BYTES).ok()?;
    let (mut runs, crc) = raw.split_last_chunk::<4>()?;
    let mut new = Vec::with_capacity(old.len());
    while !runs.is_empty() {
        let mut n = [0; 3];
        for v in &mut n {
            let (head, rest) = runs.split_first_chunk::<4>()?;
            (*v, runs) = (u32::from_le_bytes(*head) as usize, rest);
        }
        let (own, rest) = runs.split_at_checked(n[2])?;
        new.extend_from_slice(old.get(n[0]..n[0].checked_add(n[1])?)?);
        new.extend_from_slice(own);
        if new.len() > checkpoint::MAX_BYTES {
            return None;
        }
        runs = rest;
    }
    (crc32fast::hash(&new) == u32::from_le_bytes(*crc)).then_some(new)
}

type Bytes = Arc<Vec<u8>>;

#[derive(Clone, Copy, Default, PartialEq)]
enum Kind {
    #[default]
    Edit,
    Undo,
    Redo,
}

/// A change on its way to be taken.
struct Sent {
    n: u64,
    edited: Bytes,
    kind: Kind,
}

#[derive(Default)]
pub(crate) struct Session {
    pub(in crate::app) wire: Option<Arc<Mutex<Wire>>>,
    me: (String, String, String),
    /// In a room, reachable or not.
    on: bool,
    online: bool,
    id: u32,
    session: String,
    rev: u64,
    here: Vec<Guest>,
    /// The song all have at `rev`; none while alone.
    base: Option<Bytes>,
    /// The song as this studio and the cloud last had it both: what a song that comes whole is merged over.
    common: Option<Bytes>,
    /// The song is on its way from another one: since when it is asked for, its parts, and the changes after it.
    waiting: Option<f64>,
    parts: Vec<Option<Vec<u8>>>,
    held: Vec<(Value, Vec<u8>)>,
    sent: Option<Sent>,
    n: u64,
    /// The song as last looked at, and whether it may differ from `base`.
    seen: Option<Song>,
    dirty: bool,
    kind: Kind,
    undo: Vec<(Bytes, Bytes)>,
    redo: Vec<(Bytes, Bytes)>,
    /// Undo (false) and Redo asked for.
    steps: VecDeque<bool>,
    told: (f64, Presence),
    /// Where the others point.
    at: BTreeMap<u32, Value>,
    /// Files asked for, and when.
    asked: BTreeMap<String, f64>,
    leaving: bool,
    alone: Option<bool>,
}

impl Session {
    /// Where the platform leaves and takes what the session says.
    #[cfg(any(target_arch = "wasm32", test))]
    pub fn wire(&mut self) -> Arc<Mutex<Wire>> {
        self.wire.get_or_insert_default().clone()
    }

    pub fn together(&self) -> bool {
        self.base.is_some()
    }

    /// What tells this studio's takes from the others': two never write one file name.
    pub fn take_tag(&self) -> Option<String> {
        (self.together()).then(|| format!("{} {}", self.me.1, self.id))
    }

    /// Whether this studio is who saves the song: the one that has been there the longest.
    fn saves(&self) -> bool {
        !self.on || !self.online || self.here.first().is_none_or(|first| first.id == self.id)
    }

    fn send(&self, head: Value, body: &[u8]) {
        if let Some(wire) = &self.wire {
            lock(wire).out.push(frame(&head, body));
        }
    }

    fn notice(&self, text: String) {
        if let Some(wire) = &self.wire {
            lock(wire).notices.push(text);
        }
    }

    fn name_of(&self, id: u64) -> String {
        let who = self.here.iter().find(|g| u64::from(g.id) == id);
        who.map_or("Alguien".into(), |g| format!("@{}", g.name))
    }

    /// On its own again: what follows is not shared.
    fn part(&mut self) {
        (self.base, self.sent, self.waiting) = (None, None, None);
        self.held.clear();
        self.parts.clear();
        self.undo.clear();
        self.redo.clear();
        self.steps.clear();
        self.at.clear();
        show_presence(&json!([]));
    }

    fn show_others(&self) {
        let list: Vec<Value> = (self.here.iter())
            .filter(|g| g.id != self.id)
            .filter_map(|g| {
                // This user's other devices are told apart by what they are.
                let name = match g.name == self.me.1 {
                    true => format!("Tú · {}", g.device),
                    false => format!("@{}", g.name),
                };
                let state = self.at.get(&g.id)?;
                Some(
                    json!({"id": g.id.to_string(), "name": name, "color": g.color, "state": state}),
                )
            })
            .collect();
        show_presence(&Value::from(list));
    }
}

/// What a change is about, in the user's words: `cambió «Coro»`.
fn about(from: &Song, to: &Song) -> String {
    let named = |c: &crate::song::Channel| format!("«{}»", c.name.trim());
    if let Some(new) = (to.channels.iter()).find(|c| !from.channels.iter().any(|o| o.id == c.id)) {
        return format!("agregó {}", named(new));
    }
    if let Some(gone) = (from.channels.iter()).find(|c| !to.channels.iter().any(|o| o.id == c.id)) {
        return format!("borró {}", named(gone));
    }
    let changed = (to.channels.iter())
        .find(|c| (from.channels.iter()).any(|o| o.id == c.id && o != *c))
        .filter(|c| !c.name.trim().is_empty());
    match changed {
        Some(c) => format!("cambió {}", named(c)),
        None if from.tempo_bpm != to.tempo_bpm => format!("puso el tempo en {}", to.tempo_bpm),
        None => "cambió la canción".into(),
    }
}

impl HoneydewApp {
    /// Undo or Redo while together is only of this user's changes: whether it was taken.
    pub(in crate::app) fn session_step(&mut self, redo: bool) -> bool {
        let taken = self.session.together();
        if taken {
            self.session.steps.push_back(redo);
        }
        taken
    }

    /// The end of a frame, after the others' older way ([`HoneydewApp::live_frame`]).
    pub(super) fn session_frame(&mut self, ctx: &egui::Context, tick: u64, quiet: bool) {
        let Some(wire) = self.session.wire.clone() else {
            return;
        };
        let now = ctx.input(|i| i.time);
        let events = {
            let mut wire = lock(&wire);
            wire.ctx.get_or_insert_with(|| ctx.clone());
            // A gesture under way is not cut short: what comes waits.
            match quiet {
                true => std::mem::take(&mut wire.events),
                false => VecDeque::new(),
            }
        };
        for event in events {
            self.session_event(event, tick, now);
        }
        if !self.session.on {
            LIVE.with_borrow_mut(|live| live.together = false);
            self.session_status(&wire);
            return;
        }
        if quiet && self.session.seen.as_ref() != Some(&self.song) {
            self.session.seen = Some(self.song.clone());
            self.session.dirty = true;
        }
        if quiet && self.session.online {
            self.session_undo(tick);
            self.session_propose(tick);
            self.session_needs(now);
            if self.session.waiting.is_some_and(|at| now - at > ASK_SECS) {
                self.session.waiting = Some(now);
                self.session.send(json!({"t": "again"}), &[]);
            }
        }
        let others = self.session.here.len() > 1 && self.session.online;
        LIVE.with_borrow_mut(|live| live.together = others);
        if others {
            self.session_pointer(now);
        }
        self.session_status(&wire);
        // The timers, and a gesture's end.
        if self.session.here.len() > 1 || self.session.waiting.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(500));
        }
    }

    fn session_status(&self, wire: &Mutex<Wire>) {
        let s = &self.session;
        let status = Status {
            online: s.online,
            me: s.id,
            here: s.here.clone(),
            saves: s.saves(),
            settled: !s.together() || !s.dirty && s.sent.is_none() && s.steps.is_empty(),
            live: match s.together() {
                true => format!("{}:{}", s.session, s.rev),
                false => String::new(),
            },
            alone: s.alone,
        };
        let mut wire = lock(wire);
        if wire.status != status {
            wire.status = status;
        }
    }

    fn session_event(&mut self, event: Event, tick: u64, now: f64) {
        let s = &mut self.session;
        match event {
            Event::Start {
                client,
                name,
                device,
            } => {
                s.part();
                *s = Session {
                    wire: s.wire.take(),
                    me: (client, name, device),
                    on: true,
                    common: checkpoint::encode(&self.song).ok().map(Arc::new),
                    ..Session::default()
                };
            }
            Event::Opened if s.on => {
                let (client, name, device) = &s.me;
                let hello = json!({"t": "hello", "client": client, "name": name, "device": device});
                s.send(hello, &[]);
            }
            Event::Closed => {
                (s.online, s.sent, s.waiting) = (false, None, None);
                s.held.clear();
                s.here.clear();
                s.at.clear();
                s.show_others();
                s.dirty = true;
            }
            Event::Saved if s.on && !s.together() => {
                s.common = checkpoint::encode(&self.song).ok().map(Arc::new);
            }
            Event::Shared { id, hash } => {
                s.send(
                    json!({"t": "have", "files": [{"id": id, "hash": hash}]}),
                    &[],
                );
            }
            Event::Arrived { id, bytes } => {
                s.asked.remove(&id);
                self.live_write_asset(&id, bytes);
            }
            Event::Leave => {
                self.files.save_now = true;
                (s.leaving, s.alone) = (true, None);
                if !s.on || !s.online {
                    s.alone = Some(true);
                }
            }
            Event::End => {
                s.part();
                *s = Session {
                    wire: s.wire.take(),
                    ..Session::default()
                };
            }
            Event::Message(message) => {
                if s.on
                    && let Some((head, body)) = unframe(&message)
                {
                    self.session_message(head, body, tick, now);
                }
            }
            Event::Opened | Event::Saved => {}
        }
    }

    fn session_message(&mut self, head: Value, body: &[u8], tick: u64, now: f64) {
        let s = &mut self.session;
        let number = |key: &str| head[key].as_u64().unwrap_or_default();
        match head["t"].as_str().unwrap_or_default() {
            "hi" => {
                let session = head["session"].as_str().unwrap_or_default();
                if s.session != session {
                    // Another gathering: what this one agreed on is only what the song is merged over.
                    s.common = s.base.take().or(s.common.take());
                    s.session = session.into();
                }
                (s.online, s.id) = (true, number("id") as u32);
                if head["state"] == true {
                    s.waiting = Some(now);
                } else {
                    s.rev = number("rev");
                    self.session_part();
                }
            }
            "alone" => {
                s.rev = number("rev");
                s.send(json!({"t": "ready"}), &[]);
                self.session_part();
            }
            "here" => {
                let here: Vec<Guest> =
                    serde_json::from_value(head["here"].clone()).unwrap_or_default();
                let known = std::mem::replace(&mut s.here, here);
                for new in &s.here {
                    if new.id != s.id && !known.is_empty() && !known.iter().any(|g| g.id == new.id)
                    {
                        s.notice(format!("@{} entró", new.name));
                    }
                }
                for gone in &known {
                    if gone.id != s.id && !s.here.iter().any(|g| g.id == gone.id) {
                        s.at.remove(&gone.id);
                        s.notice(format!("@{} salió", gone.name));
                    }
                }
                s.show_others();
                // Who just came in knows nobody's place yet.
                s.told.0 = 0.0;
                let first = |g: &[Guest]| g.first().is_some_and(|g| g.id == s.id);
                // Who saved the song left: from now on it is this one, with what may not have been saved yet.
                if s.together() && first(&s.here) && !first(&known) {
                    self.files.song_changed();
                }
                if s.together()
                    && s.waiting.is_none()
                    && s.here.len() == 1
                    && first(&s.here)
                    && number("coming") == 0
                {
                    self.session_part();
                }
            }
            "want" => self.session_state(number("to"), tick),
            "state" => {
                let (part, parts) = (number("part") as usize, number("parts") as usize);
                if s.waiting.is_none() || part >= parts || parts > checkpoint::MAX_BYTES / PART {
                    return;
                }
                if part == 0 || s.parts.len() != parts {
                    s.parts = vec![None; parts];
                }
                s.parts[part] = Some(body.to_vec());
                s.waiting = Some(now);
                if s.parts.iter().all(Option::is_some) {
                    let all: Vec<u8> = std::mem::take(&mut s.parts)
                        .into_iter()
                        .flatten()
                        .flatten()
                        .collect();
                    let state = decompress_to_vec_with_limit(&all, checkpoint::MAX_BYTES).ok();
                    self.session_adopt(state.unwrap_or_default(), number("rev"), tick, now);
                }
            }
            "op" if s.waiting.is_some() => s.held.push((head, body.to_vec())),
            "op" => self.session_op(&head, body, tick, now),
            "ack" => {
                if let Some(sent) = s.sent.take_if(|sent| sent.n == number("n"))
                    && let Some(before) = s.base.replace(sent.edited.clone())
                {
                    s.rev = number("rev");
                    let step = (before, sent.edited);
                    match sent.kind {
                        Kind::Undo => s.redo.push(step),
                        _ => s.undo.push(step),
                    }
                    if sent.kind == Kind::Edit {
                        s.redo.clear();
                    }
                    if s.undo.len() > UNDO_STEPS {
                        s.undo.remove(0);
                    }
                }
            }
            "no" if s.sent.as_ref().is_some_and(|sent| sent.n == number("n")) => {
                // What came first was here before this answer, unless it was missed.
                (s.sent, s.dirty, s.waiting) = (None, true, Some(now));
                s.send(json!({"t": "again"}), &[]);
            }
            "at" => {
                s.at.insert(number("by") as u32, head["state"].clone());
                s.show_others();
            }
            "need" => {
                let ids = head["ids"].as_array().cloned().unwrap_or_default();
                // Only the song's own: nobody reads another file of this device.
                let mine: Vec<String> = user_media(&self.song);
                for id in ids
                    .iter()
                    .filter_map(Value::as_str)
                    .filter(|id| mine.iter().any(|m| m == id))
                {
                    if let Some(bytes) = self.live_read_asset(id).filter(|b| !b.is_empty())
                        && let Some(wire) = &self.session.wire
                    {
                        let id = id.to_owned();
                        lock(wire).tasks.push(Task::Share { id, bytes });
                    }
                }
            }
            "have" => {
                let missing = self.session_missing();
                for file in head["files"].as_array().into_iter().flatten() {
                    let (Some(id), Some(hash)) = (file["id"].as_str(), file["hash"].as_str())
                    else {
                        continue;
                    };
                    if missing.iter().any(|m| m == id)
                        && let Some(wire) = &self.session.wire
                    {
                        let (id, hash) = (id.to_owned(), hash.to_owned());
                        lock(wire).tasks.push(Task::Fetch { id, hash });
                    }
                }
            }
            "bye" => s.alone = Some(head["alone"] == true),
            _ => {}
        }
    }

    /// Nobody else is here any more.
    fn session_part(&mut self) {
        let base = self.session.base.take();
        if let Some(base) = base {
            self.session.common = Some(base);
            // Undo is the app's own again: its steps would take back the others' changes too.
            self.history = crate::history::History::new(&self.song);
        }
        self.session.part();
    }

    /// Gives the song to who just came in: from now on all changes are shared.
    fn session_state(&mut self, to: u64, tick: u64) {
        if !self.session.together() {
            self.session_own_files(tick);
            match checkpoint::encode(&self.song) {
                Ok(state) => self.session.base = Some(Arc::new(state)),
                Err(why) => {
                    let text = format!("No se puede editar en vivo esta canción: {}", why.0);
                    return self.session.notice(text);
                }
            }
        }
        let s = &self.session;
        let Some(base) = &s.base else { return };
        let packed = compress_to_vec(base, 6);
        let parts = packed.len().div_ceil(PART);
        for (part, bytes) in packed.chunks(PART).enumerate() {
            let head = json!({"t": "state", "to": to, "rev": s.rev, "part": part, "parts": parts});
            s.send(head, bytes);
        }
    }

    /// The whole song came: this one's own changes since both had the same go on top of it.
    fn session_adopt(&mut self, state: Vec<u8>, rev: u64, tick: u64, now: f64) {
        let over = (self.session.base.take()).or_else(|| self.session.common.clone());
        let merged = (over.as_ref()).map(|over| self.live_apply(tick, Some(over), &state));
        let done = match merged {
            Some(Ok(_)) => true,
            merged => {
                let whole = self.live_apply(tick, None, &state).is_ok();
                if whole && merged.is_some() {
                    self.session
                        .notice("Tu canción se puso al día con la de los demás".into());
                }
                whole
            }
        };
        let s = &mut self.session;
        if !done {
            // Damaged on the way, or not read here: it is asked for again.
            s.waiting = Some(now);
            return s.send(json!({"t": "again"}), &[]);
        }
        (s.base, s.rev, s.waiting) = (Some(Arc::new(state)), rev, None);
        (s.sent, s.dirty) = (None, true);
        s.undo.clear();
        s.redo.clear();
        s.send(json!({"t": "ready"}), &[]);
        for (head, body) in std::mem::take(&mut s.held) {
            if self.session.waiting.is_some() {
                self.session.held.push((head, body));
            } else if head["rev"].as_u64() > Some(self.session.rev) {
                self.session_op(&head, &body, tick, now);
            }
        }
    }

    /// Another one's change.
    fn session_op(&mut self, head: &Value, body: &[u8], tick: u64, now: f64) {
        let s = &mut self.session;
        let Some(base) = s.base.clone() else { return };
        let rev = head["rev"].as_u64().unwrap_or_default();
        let new = (rev == s.rev + 1).then(|| patch(&base, body)).flatten();
        let Some(new) = new else {
            // Something was missed: the whole song again.
            s.waiting = Some(now);
            return s.send(json!({"t": "again"}), &[]);
        };
        let who = s.name_of(head["by"].as_u64().unwrap_or_default());
        if self.live_apply(tick, Some(&base), &new).is_err() {
            // Both changed one thing at once: the first stays.
            if self.live_apply(tick, None, &new).is_err() {
                self.session.waiting = Some(now);
                return self.session.send(json!({"t": "again"}), &[]);
            }
            let text = format!("{who} cambió lo mismo a la vez: quedó lo suyo");
            self.session.notice(text);
        } else if let Some(about) = head["about"].as_str() {
            let about: String = about.chars().take(60).collect();
            self.session.notice(format!("{who} {about}"));
        }
        let s = &mut self.session;
        (s.base, s.rev, s.sent, s.dirty) = (Some(Arc::new(new)), rev, None, true);
    }

    fn session_undo(&mut self, tick: u64) {
        let s = &mut self.session;
        if !s.together() || s.waiting.is_some() || s.sent.is_some() || s.dirty {
            return;
        }
        let Some(redo) = s.steps.pop_front() else {
            return;
        };
        let step = if redo { s.redo.pop() } else { s.undo.pop() };
        let Some((before, after)) = step else { return };
        match self.live_apply(tick, Some(&after), &before) {
            Ok(_) => {
                self.session.kind = if redo { Kind::Redo } else { Kind::Undo };
                self.session.dirty = true;
            }
            Err(_) => {
                let what = if redo { "rehacer" } else { "deshacer" };
                self.session
                    .notice(format!("No se puede {what}: alguien ya cambió eso"));
            }
        }
    }

    /// This one's changes, when the last ones were taken.
    fn session_propose(&mut self, tick: u64) {
        let s = &self.session;
        if s.together() && s.waiting.is_none() && s.sent.is_none() && s.dirty {
            self.session_own_files(tick);
            self.session_send();
        }
        let s = &mut self.session;
        if s.leaving && (!s.together() || !s.dirty && s.sent.is_none()) {
            s.leaving = false;
            s.send(json!({"t": "bye"}), &[]);
        }
    }

    fn session_send(&mut self) {
        let edited = checkpoint::encode(&self.song);
        let s = &mut self.session;
        let Some(base) = &s.base else { return };
        s.dirty = false;
        let kind = std::mem::take(&mut s.kind);
        let edited = match edited {
            Ok(edited) if edited == **base => return,
            Ok(edited) => edited,
            Err(why) => {
                let text = format!("Tu último cambio no les llegó a los demás: {}", why.0);
                return s.notice(text);
            }
        };
        s.n += 1;
        let about = (checkpoint::decode(base).ok())
            .map(|from| about(&from, &shared(&self.song)))
            .unwrap_or_default();
        let head = json!({"t": "op", "base": s.rev, "n": s.n, "about": about});
        s.send(head, &delta(base, &edited));
        s.sent = Some(Sent {
            n: s.n,
            edited: Arc::new(edited),
            kind,
        });
    }

    /// The song's files that are this user's (a sound of their library, one they dropped) go by their bytes, in a
    /// folder of their own: the others may have another file with that name. What came with the song, and the takes
    /// recorded together, are nobody's twice.
    fn session_own_files(&mut self, tick: u64) {
        let mut moved = BTreeMap::new();
        let known: BTreeSet<String> = (self.session.base.iter())
            .filter_map(|base| assets_of(base).ok())
            .flatten()
            .collect();
        for id in user_media(&self.song) {
            let ours = [
                "Unzipped songs/",
                FOLDER,
                crate::project_files::RECORDINGS_FOLDER,
            ];
            if known.contains(&id) || ours.iter().any(|dir| id.starts_with(dir)) {
                continue;
            }
            // One that has files beside it (an SFZ's samples) is found by them.
            let sampled = Path::new(&id)
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("sfz"));
            let Some(bytes) = self
                .live_read_asset(&id)
                .filter(|b| !b.is_empty() && !sampled)
            else {
                continue;
            };
            let name = Path::new(&id).file_name().map(|n| n.to_string_lossy());
            let hash = crc32fast::hash(&bytes);
            let to = format!(
                "{FOLDER}/{hash:08x}{:x}/{}",
                bytes.len(),
                name.unwrap_or_default()
            );
            let kept = (self.media_file(&to)).is_some_and(|path| {
                self.files.user_file_exists(&path)
                    || self.files.write_user_file(&path, bytes).is_ok()
            });
            if kept {
                moved.insert(id, to);
            }
        }
        if moved.is_empty() {
            return;
        }
        crate::project_files::relink(&mut self.song, &|path| match path {
            ContentPath::Shorthand {
                root: ContentRoot::User,
                relative,
            } => moved.get(relative).map(|to| media_key(to)),
            _ => None,
        });
        self.files.song_changed();
        self.rebuild_as(tick, Handover::Undo);
        self.session.seen = Some(self.song.clone());
    }

    /// The song's files that are not here.
    fn session_missing(&self) -> Vec<String> {
        (self.live_assets().into_iter())
            .filter(|(.., have)| !have)
            .map(|(id, ..)| id)
            .collect()
    }

    fn session_needs(&mut self, now: f64) {
        if !self.session.together() || self.session.waiting.is_some() {
            return;
        }
        let mut ids = self.session_missing();
        self.session.asked.retain(|id, _| ids.contains(id));
        ids.retain(|id| (self.session.asked.get(id)).is_none_or(|at| now - at > 2.0 * ASK_SECS));
        if ids.is_empty() {
            return;
        }
        for id in &ids {
            self.session.asked.insert(id.clone(), now);
        }
        self.session.send(json!({"t": "need", "ids": ids}), &[]);
    }

    fn session_pointer(&mut self, now: f64) {
        if now - self.session.told.0 < POINTER_SECS {
            return;
        }
        let mut mine = self.live_presence();
        // A finger leaves its last place when it lifts; a mouse is somewhere else once it is off the song.
        if mine.pointer.is_none() && mine.view == self.session.told.1.view {
            mine.pointer = self.session.told.1.pointer;
        }
        if mine != self.session.told.1 || self.session.told.0 == 0. {
            if let Ok(state) = serde_json::to_value(&mine) {
                self.session.send(json!({"t": "at", "state": state}), &[]);
            }
            self.session.told = (now.max(1e-3), mine);
        }
    }
}
