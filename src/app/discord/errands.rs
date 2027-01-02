//! What the user does on their Mac from their phone besides plugins: its own hidden Chrome (`crates/browser`), and what
//! they download, see what it holds and install (`crates/downloads`). Only the user's own phone has it: a friend that
//! the Mac is shared with never gets here (`bridge.rs`).
//!
//! It all goes on in threads of its own and begins with the first order. The browser closes a while after nobody looks at
//! it and nothing comes down; downloads go on with the phone put away.

use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use honeydew_browser::{Browser, CHROME, Out, Places};
use honeydew_downloads::torrent::{From, Torrents};
use honeydew_downloads::{KEEP, Shelf, fits, install, look, room};
use serde_json::{Value, json};
use tokio::sync::mpsc::UnboundedSender;
use tokio_tungstenite::tungstenite::Message;

use super::bridge::Desk;
use super::lock;
use super::stage::Stage;
use crate::app::cloud::Ask;

/// A part of a picture of the browser, beside the windows' kinds (`honeydew_stage::wire`) and the recording's.
const PAGE: u8 = 4;
/// The relay takes no message over 64 KB.
const PART: usize = 16 * 1024;
/// A phone that looks says so more often.
const LOOKS: Duration = Duration::from_secs(25);
/// The browser with nobody to see it and nothing to bring.
const IDLE: Duration = Duration::from_secs(180);
/// A file from the phone.
const MOST: u64 = 2 << 30;

enum In {
    /// `browse` and `shelf` as the phone says them.
    Said(Value),
    Downloaded(PathBuf, String),
    /// Something of the list changed.
    Changed,
    /// The bridge ended.
    End,
}

pub(super) struct Errands {
    orders: Mutex<Option<Sender<In>>>,
    desk: Arc<Mutex<Desk>>,
    stage: Arc<Stage>,
    ctx: eframe::egui::Context,
}

impl Errands {
    pub fn new(desk: Arc<Mutex<Desk>>, stage: Arc<Stage>, ctx: eframe::egui::Context) -> Self {
        Self {
            orders: Mutex::default(),
            desk,
            stage,
            ctx,
        }
    }

    /// What the user's phone asks, in `browse` or in `shelf`.
    pub fn order(&self, said: &Value) {
        let mut orders = lock(&self.orders);
        let mut said = In::Said(said.clone());
        if let Some(orders) = &*orders {
            match orders.send(said) {
                Ok(()) => return,
                // It ended: again.
                Err(back) => said = back.0,
            }
        }
        let (send, receive) = channel();
        let _ = send.send(said);
        let (me, desk, stage, ctx) = (
            send.clone(),
            self.desk.clone(),
            self.stage.clone(),
            self.ctx.clone(),
        );
        *orders = Some(send);
        std::thread::spawn(move || {
            let out = stage.line();
            match Work::new(me, desk, stage, ctx) {
                Ok(mut work) => work.go(&receive),
                Err(why) => drop(out.send(shelf(&json!({ "failed": why })))),
            }
        });
    }
}

impl Drop for Errands {
    fn drop(&mut self) {
        if let Some(orders) = &*lock(&self.orders) {
            let _ = orders.send(In::End);
        }
    }
}

fn shelf(what: &Value) -> Message {
    json!({ "shelf": what }).to_string().into()
}

struct Work {
    me: Sender<In>,
    desk: Arc<Mutex<Desk>>,
    stage: Arc<Stage>,
    ctx: eframe::egui::Context,
    out: UnboundedSender<Message>,
    home: PathBuf,
    shelf: Shelf,
    browser: Option<Browser>,
    /// The browser is bringing something.
    brings: Arc<AtomicBool>,
    /// What it brings: its number, name, and how much is missing where that is known.
    coming: Arc<Mutex<Vec<(String, String, u64)>>>,
    weighed: Instant,
    torrents: Option<Torrents>,
    /// Only one installs at a time.
    installs: Arc<AtomicBool>,
    /// The phone is there to see.
    looks: bool,
    heard: Instant,
    listed: Instant,
    told: Value,
    /// The file that comes from the phone.
    upload: Option<(std::fs::File, String, u64)>,
}

impl Work {
    fn new(
        me: Sender<In>,
        desk: Arc<Mutex<Desk>>,
        stage: Arc<Stage>,
        ctx: eframe::egui::Context,
    ) -> Result<Self, String> {
        let kept = crate::settings::mcp_token_path().ok_or("No encontré tu carpeta")?;
        let home = kept.with_file_name("phone");
        let downloads = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default();
        let shelf = Shelf::new(downloads.join("Downloads/YC Studio"), home.join("open"))?;
        Ok(Self {
            me,
            desk,
            out: stage.line(),
            stage,
            ctx,
            home,
            shelf,
            browser: None,
            brings: Arc::default(),
            coming: Arc::default(),
            weighed: Instant::now(),
            torrents: None,
            installs: Arc::default(),
            looks: true,
            heard: Instant::now(),
            listed: Instant::now(),
            told: Value::Null,
            upload: None,
        })
    }

    fn say(&self, what: &Value) {
        let _ = self.out.send(shelf(what));
    }

    fn go(&mut self, orders: &Receiver<In>) {
        loop {
            match orders.recv_timeout(Duration::from_millis(500)) {
                Ok(In::Said(said)) => {
                    (self.heard, self.looks) = (Instant::now(), true);
                    if !said["browse"].is_null() {
                        self.browse(said["browse"].clone());
                    }
                    if !said["shelf"].is_null() {
                        self.ordered(&said["shelf"]);
                    }
                }
                Ok(In::Downloaded(from, name)) => self.downloaded(&from, &name),
                Ok(In::Changed) => self.list(),
                Err(RecvTimeoutError::Timeout) => {}
                Ok(In::End) | Err(RecvTimeoutError::Disconnected) => break,
            }
            if self.looks && self.heard.elapsed() > LOOKS {
                self.looks = false;
                if let Some(browser) = &self.browser {
                    browser.order(json!({ "away": true }));
                }
            }
            if !self.brings.load(Ordering::Relaxed) && self.heard.elapsed() > IDLE {
                self.browser = None;
            }
            if self.weighed.elapsed() > Duration::from_secs(1) {
                self.weigh();
            }
            if self.looks && self.listed.elapsed() > Duration::from_secs(1) {
                self.list();
            }
        }
    }

    /// What comes down leaves the Mac its room: what would not fit is stopped, and all of it when little is left.
    fn weigh(&mut self) {
        self.weighed = Instant::now();
        let torrents = self.torrents.as_ref().is_some_and(Torrents::busy);
        if !torrents && !self.brings.load(Ordering::Relaxed) {
            return;
        }
        if let Err(why) = fits(&self.shelf.folder, 0)
            && let Some(torrents) = &mut self.torrents
        {
            torrents.give_up(&why);
        }
        let coming = std::mem::take(&mut *lock(&self.coming));
        for (id, name, missing) in coming {
            if let Err(why) = fits(&self.shelf.folder, missing)
                && let Some(browser) = &self.browser
            {
                browser.order(json!({ "cancel": id }));
                self.say(&json!({ "failed": format!("{name}: {why}") }));
            }
        }
    }

    fn browse(&mut self, order: Value) {
        if order["here"] == true {
            return;
        }
        if order["close"] == true {
            if self.brings.load(Ordering::Relaxed) {
                if let Some(browser) = &self.browser {
                    browser.order(json!({ "away": true }));
                }
            } else {
                self.browser = None;
            }
            return;
        }
        if self.browser.is_none() {
            let chrome = match cfg!(test) {
                true => std::env::var_os("YC_CHROME").map(PathBuf::from),
                false => None,
            };
            let places = Places {
                chrome: chrome.unwrap_or_else(|| CHROME.into()),
                home: self.home.join("chrome"),
                downloads: self.home.join("coming"),
            };
            let (out, me, brings) = (self.out.clone(), self.me.clone(), self.brings.clone());
            let coming = self.coming.clone();
            brings.store(false, Ordering::Relaxed);
            let opened = Browser::open(places, move |what| match what {
                Out::Picture(number, [width, height], jpeg) => {
                    let parts = jpeg.chunks(PART).count() as u8;
                    jpeg.chunks(PART).enumerate().all(|(i, part)| {
                        let mut message = vec![PAGE];
                        message.extend(number.to_le_bytes());
                        message.extend([i as u8, parts]);
                        message.extend([width, height].iter().flat_map(|n| n.to_le_bytes()));
                        message.extend(part);
                        out.send(message.into()).is_ok()
                    })
                }
                Out::Said(said) => {
                    if let Some(all) = said["browse"]["downloads"].as_array() {
                        let on = all.iter().filter(|d| d["state"] == "inProgress");
                        let on: Vec<_> = on
                            .map(|d| {
                                let text = |key: &str| d[key].as_str().unwrap_or_default().into();
                                let much = |key: &str| d[key].as_f64().unwrap_or_default();
                                (text("id"), text("name"), (much("of") - much("got")) as u64)
                            })
                            .collect();
                        brings.store(!on.is_empty(), Ordering::Relaxed);
                        *lock(&coming) = on;
                    }
                    out.send(said.to_string().into()).is_ok()
                }
                Out::Downloaded(from, name) => me.send(In::Downloaded(from, name)).is_ok(),
            });
            match opened {
                Ok(browser) => self.browser = Some(browser),
                Err(why) => {
                    let said = json!({ "browse": { "failed": why } });
                    let _ = self.out.send(said.to_string().into());
                    return;
                }
            }
        }
        if let Some(browser) = &self.browser {
            browser.order(order);
        }
    }

    fn list(&mut self) {
        self.listed = Instant::now();
        let coming = self
            .torrents
            .as_ref()
            .map(Torrents::list)
            .unwrap_or_default();
        // By tenths of a GB: it is told when it changes.
        let free = room(&self.shelf.folder).map(|r| r / 100_000_000 * 100_000_000);
        let now =
            json!({ "files": self.shelf.list(), "coming": coming, "room": free, "keep": KEEP });
        if self.looks && now != self.told {
            self.say(&now);
            self.told = now;
        }
    }

    fn downloaded(&mut self, from: &std::path::Path, name: &str) {
        // A torrent's file is only the way to what it brings.
        if name.to_lowercase().ends_with(".torrent") {
            let bytes = std::fs::read(from);
            let _ = std::fs::remove_file(from);
            match bytes {
                Ok(bytes) => self.torrent(From::File(bytes)),
                Err(why) => self.say(&json!({ "failed": why.to_string() })),
            }
            return;
        }
        match self.shelf.take(from, name) {
            Ok(name) => self.say(&json!({ "whole": name })),
            Err(why) => self.say(&json!({ "failed": why })),
        }
        self.list();
    }

    fn torrent(&mut self, from: From) {
        if self.torrents.is_none() {
            match Torrents::new(self.shelf.clone()) {
                Ok(torrents) => self.torrents = Some(torrents),
                Err(why) => return self.say(&json!({ "failed": why })),
            }
        }
        if let Some(torrents) = &mut self.torrents {
            let (out, me) = (self.out.clone(), self.me.clone());
            torrents.add(from, move |name| {
                let _ = out.send(shelf(&json!({ "whole": name })));
                let _ = me.send(In::Changed);
            });
        }
        self.list();
    }

    fn ordered(&mut self, order: &Value) {
        let text = |of: &Value, key: &str| of[key].as_str().unwrap_or_default().to_owned();
        // A phone that came back has nothing of what it was told.
        if order["hello"] == true {
            self.told = Value::Null;
            self.list();
        }
        if let Some(link) = order["magnet"]
            .as_str()
            .filter(|l| l.starts_with("magnet:"))
        {
            self.torrent(From::Magnet(link.to_owned()));
        }
        if let Some(id) = order["stop"]
            .as_str()
            .and_then(|id| id.strip_prefix('t')?.parse().ok())
        {
            if let Some(torrents) = &mut self.torrents {
                torrents.stop(id);
            }
            self.list();
        }
        if order["part"].is_string() {
            self.upload(order);
        }
        if let Some(name) = order["drop"].as_str() {
            if let Err(why) = self.shelf.drop(name) {
                self.say(&json!({ "failed": why }));
            }
            self.list();
        }
        let look = &order["look"];
        if look.is_object() {
            let (name, at, password) =
                (text(look, "name"), text(look, "at"), text(look, "password"));
            let (out, shelf_) = (self.out.clone(), self.shelf.clone());
            std::thread::spawn(move || {
                let mut said = match look::look(&shelf_, &name, &at, &password) {
                    Ok(all) => all,
                    Err(why) if why == look::LOCKED => {
                        json!({ "locked": true, "wrong": !password.is_empty() })
                    }
                    Err(why) => json!({ "failed": why }),
                };
                (said["name"], said["at"]) = (name.into(), at.into());
                let _ = out.send(shelf(&json!({ "looked": said })));
            });
        }
        let read = &order["read"];
        if read.is_object() {
            let said = match look::read(&self.shelf, &text(read, "name"), &text(read, "at")) {
                Ok(said) => json!({ "text": said }),
                Err(why) => json!({ "text": why }),
            };
            self.say(&json!({ "read": said }));
        }
        let parts = &order["choices"];
        if parts.is_object() {
            let all = look::find(&self.shelf, &text(parts, "name"), &text(parts, "at"));
            let all = all.map(|path| install::choices(&path)).unwrap_or_default();
            self.say(&json!({ "choices": all }));
        }
        let run = &order["run"];
        if run.is_object() {
            match look::find(&self.shelf, &text(run, "name"), &text(run, "at")) {
                Ok(path) => self.stage.install(path, run["anyway"] == true),
                Err(why) => self.say(&json!({ "failed": why })),
            }
        }
        if order["scan"] == true {
            self.scan();
        }
        if order["install"].is_object() {
            self.install(&order["install"]);
        }
    }

    fn scan(&self) {
        lock(&self.desk).asks.push(Ask::Scan);
        self.ctx.request_repaint();
    }

    /// `{ name, at: [what of it, …], password, out }`.
    fn install(&self, order: &Value) {
        if self.installs.swap(true, Ordering::AcqRel) {
            return self.say(&json!({ "installing": { "failed": "Ya se está instalando algo" } }));
        }
        let list = |key: &str| -> Vec<String> {
            let all = order[key].as_array().into_iter().flatten();
            all.filter_map(|v| v.as_str().map(str::to_owned)).collect()
        };
        let (name, all, without) = (
            order["name"].as_str().unwrap_or_default().to_owned(),
            list("at"),
            list("out"),
        );
        let password = order["password"].as_str().unwrap_or_default().to_owned();
        let (out, shelf_, installs) = (self.out.clone(), self.shelf.clone(), self.installs.clone());
        let (desk, ctx) = (self.desk.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let say = |what: Value| drop(out.send(shelf(&json!({ "installing": what }))));
            let many = all.len().max(1) as f64;
            let mut failed = None;
            for (i, at) in all.iter().enumerate() {
                let mut told =
                    |done: f64| say(json!({ "at": at, "done": (i as f64 * 100. + done) / many }));
                told(0.);
                let done = look::find(&shelf_, &name, at).and_then(|path| {
                    let package = path.extension().is_some_and(|e| {
                        e.eq_ignore_ascii_case("pkg") || e.eq_ignore_ascii_case("mpkg")
                    });
                    match package {
                        true => {
                            install::package(&path, &without, &password, &shelf_.work, &mut told)
                        }
                        false => install::plugin(&path).map(drop),
                    }
                });
                if let Err(why) = done {
                    failed = Some(why);
                    break;
                }
            }
            installs.store(false, Ordering::Release);
            match failed {
                Some(why) if why == install::WRONG => say(json!({ "wrong": true })),
                Some(why) => say(json!({ "failed": why })),
                None => {
                    say(json!({ "done": 100, "ok": true }));
                    lock(&desk).asks.push(Ask::Scan);
                    ctx.request_repaint();
                }
            }
        });
    }

    /// `{ part: base64, name, first, last }`: a file that the phone has.
    fn upload(&mut self, order: &Value) {
        let path = self.shelf.work.join("from the phone");
        let wrong = |e: std::io::Error| format!("No se pudo guardar: {e}");
        let done = (|| {
            if order["first"] == true {
                fits(&self.shelf.work, order["size"].as_u64().unwrap_or_default())?;
                let name = order["name"]
                    .as_str()
                    .unwrap_or_default()
                    .replace(['/', ':'], "_");
                let name = name.trim_start_matches('.').to_owned();
                let file = std::fs::File::create(&path).map_err(wrong)?;
                self.upload = Some((
                    file,
                    if name.is_empty() {
                        "Archivo".into()
                    } else {
                        name
                    },
                    0,
                ));
            }
            let Some((file, _, size)) = &mut self.upload else {
                return Ok(());
            };
            let part = STANDARD.decode(order["part"].as_str().unwrap_or_default());
            let part = part.map_err(|e| e.to_string())?;
            *size += part.len() as u64;
            if *size > MOST {
                return Err("Ese archivo es demasiado grande".to_owned());
            }
            fits(&self.shelf.work, 0)?;
            file.write_all(&part).map_err(wrong)?;
            let got = *size;
            self.say(&json!({ "got": got }));
            if order["last"] == true
                && let Some((file, name, _)) = self.upload.take()
            {
                drop(file);
                self.downloaded(&path, &name);
            }
            Ok(())
        })();
        if let Err(why) = done {
            self.upload = None;
            let _ = std::fs::remove_file(&path);
            self.say(&json!({ "failed": why, "upload": true }));
        }
    }
}
