//! The Chrome of this computer for the user's phone: a process without a window (`--headless=new`), with a profile of
//! its own beside the user's, driven through a pipe (the DevTools protocol), which no other program can reach. The
//! picture of its page goes out as it changes, fingers and text come in, and what it downloads lands in a folder.
//!
//! Extensions come from the Chrome Web Store ([`extension`]): a hidden Chrome cannot show the store's own question, and
//! the phone asks it instead.
#![cfg(unix)]

pub mod extension;
mod pipe;

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

use pipe::Pipe;

/// Where Chrome is, on a Mac.
pub const CHROME: &str = "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome";
/// How long the picture on its way may take before another goes all the same.
const LOST: Duration = Duration::from_secs(4);
/// Pictures on their way to the phone: sharp ones, and the light ones of a page that is moved.
const AHEAD: u32 = 2;
const AHEAD_LIGHT: u32 = 5;
/// Between two pictures that the browser makes, and when the phone does not keep up.
const EVERY: Duration = Duration::from_millis(40);
const EVERY_BEHIND: Duration = Duration::from_millis(120);
/// Pixels of a sharp picture: more than a phone's whole screen at two a point.
const SHARP: f64 = 2_000_000.;
/// After the last finger, a page is shown sharp again.
const SETTLED: Duration = Duration::from_millis(450);

/// In each page: a torrent's link is the phone's to answer.
const MAGNETS: &str = "addEventListener('click', (e) => { const a = e.composedPath().find((n) => n.tagName === 'A'); if (a?.href?.startsWith?.('magnet:')) { e.preventDefault(); e.stopImmediatePropagation(); ycMagnet(a.href); } }, true);";

/// What goes to the phone.
pub enum Out {
    /// A JPEG of the whole page, its number and its size.
    Picture(u32, [u16; 2], Vec<u8>),
    Said(Value),
    /// A file that is whole, where the browser left it, and what it is called.
    Downloaded(PathBuf, String),
}

enum In {
    Chrome(Value),
    Order(Value),
    Gone,
}

/// Where the browser keeps what it has.
pub struct Places {
    pub chrome: PathBuf,
    /// Its profile, and its extensions beside it.
    pub home: PathBuf,
    pub downloads: PathBuf,
}

/// A browser; dropped, it is closed.
pub struct Browser {
    orders: Sender<In>,
}

impl Browser {
    /// Opens it. `show` takes what it says, on a thread of its own; `false` from it closes the browser.
    pub fn open(
        places: Places,
        show: impl FnMut(Out) -> bool + Send + 'static,
    ) -> Result<Self, String> {
        if !places.chrome.exists() {
            return Err("No encontré Google Chrome en la Mac. Instálalo ahí una vez.".into());
        }
        let (orders, ordered) = channel();
        let mut run = Run::start(places, orders.clone(), Box::new(show))?;
        std::thread::Builder::new()
            .name("browser".into())
            .spawn(move || run.go(&ordered))
            .map_err(|e| e.to_string())?;
        Ok(Self { orders })
    }

    /// An order of the phone's.
    pub fn order(&self, order: Value) {
        let _ = self.orders.send(In::Order(order));
    }
}

impl Drop for Browser {
    fn drop(&mut self) {
        let _ = self.orders.send(In::Gone);
    }
}

/// What an answer is of.
enum Asked {
    Nothing,
    /// The tab this session is of.
    Attached(String),
    History(String),
    Editable,
    /// The extension in this folder.
    Extension(String),
}

struct Tab {
    id: String,
    session: String,
    title: String,
    url: String,
    loading: bool,
    back: bool,
    forward: bool,
}

struct Download {
    id: String,
    name: String,
    got: f64,
    of: f64,
    state: String,
}

struct Run {
    pipe: Pipe,
    places: Places,
    show: Box<dyn FnMut(Out) -> bool + Send>,
    next: i64,
    asked: HashMap<i64, Asked>,
    tabs: Vec<Tab>,
    at: Option<String>,
    /// Width, height and points to pixels of the phone's.
    size: (u32, u32, f64),
    downloads: Vec<Download>,
    /// The number of the last picture, the last the phone has, and when the last went.
    sent: u32,
    seen: u32,
    when: Instant,
    /// Pictures the browser waits to hear about, by their session, and when it last did.
    frames: VecDeque<(String, i64)>,
    heard: Instant,
    /// The newest that did not go yet.
    waiting: Option<([u16; 2], Vec<u8>)>,
    /// A finger moves the page: its pictures are light until [`SETTLED`].
    light: bool,
    touched: Instant,
    /// The phone looks.
    films: bool,
    told: Value,
    /// Where the tab goes once it is there.
    first: Option<Value>,
    over: bool,
}

impl Run {
    fn start(
        places: Places,
        orders: Sender<In>,
        show: Box<dyn FnMut(Out) -> bool + Send>,
    ) -> Result<Self, String> {
        let failed = |e: std::io::Error| format!("Chrome no abrió: {e}");
        std::fs::create_dir_all(&places.home).map_err(failed)?;
        std::fs::create_dir_all(&places.downloads).map_err(failed)?;
        let profile = places.home.join("profile");
        let gone = orders.clone();
        let pipe = Pipe::open(
            &places.chrome,
            &[
                "--headless=new".into(),
                "--remote-debugging-pipe".into(),
                "--enable-unsafe-extension-debugging".into(),
                format!("--user-data-dir={}", profile.display()),
                "--no-first-run".into(),
                "--no-default-browser-check".into(),
                // Nobody at the Mac hears it.
                "--mute-audio".into(),
                "--disable-background-mode".into(),
                // It is never in front: that is no reason to go slow.
                "--disable-renderer-backgrounding".into(),
                "--disable-backgrounding-occluded-windows".into(),
                "--disable-background-timer-throttling".into(),
                // It looks for televisions in the user's network, and macOS asks the user about it.
                "--disable-features=MediaRouter,DialMediaRouteProvider,GlobalMediaControlsCastStartStop".into(),
                "--force-device-scale-factor=2".into(),
                "about:blank".into(),
            ],
            move |said| {
                let what = match said {
                    Some(said) => In::Chrome(said),
                    None => In::Gone,
                };
                orders.send(what).is_ok()
            },
        )
        .map_err(failed)?;
        drop(gone);
        let mut run = Self {
            pipe,
            places,
            show,
            next: 0,
            asked: HashMap::new(),
            tabs: Vec::new(),
            at: None,
            size: (390, 660, 2.),
            downloads: Vec::new(),
            sent: 0,
            seen: 0,
            when: Instant::now(),
            frames: VecDeque::new(),
            heard: Instant::now(),
            waiting: None,
            light: false,
            touched: Instant::now(),
            films: true,
            told: Value::Null,
            first: None,
            over: false,
        };
        for folder in extension::installed(&run.places.home) {
            run.ask(
                "Extensions.loadUnpacked",
                json!({ "path": folder }),
                None,
                Asked::Nothing,
            );
        }
        run.tell("Target.setDiscoverTargets", json!({ "discover": true }));
        let into = json!({ "behavior": "allowAndName", "downloadPath": run.places.downloads, "eventsEnabled": true });
        run.tell("Browser.setDownloadBehavior", into);
        Ok(run)
    }

    fn go(&mut self, orders: &Receiver<In>) {
        loop {
            let soon = self.light || self.waiting.is_some() || !self.frames.is_empty();
            let rest = Duration::from_millis(if soon { 15 } else { 500 });
            match orders.recv_timeout(rest) {
                Ok(In::Chrome(said)) => self.heard(&said),
                Ok(In::Order(order)) => self.ordered(&order),
                Ok(In::Gone) | Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {}
            }
            self.pace();
            self.report();
            if self.over {
                break;
            }
        }
        // Its cookies are written as it closes.
        self.tell("Browser.close", json!({}));
        self.pipe.end();
    }

    fn out(&mut self, what: Out) {
        self.over |= !(self.show)(what);
    }

    fn ask(&mut self, method: &str, params: Value, session: Option<&str>, what: Asked) {
        self.next += 1;
        let mut ask = json!({ "id": self.next, "method": method, "params": params });
        if let Some(session) = session {
            ask["sessionId"] = session.into();
        }
        self.asked.insert(self.next, what);
        self.pipe.send(&ask);
    }

    fn tell(&mut self, method: &str, params: Value) {
        self.ask(method, params, None, Asked::Nothing);
    }

    /// Of the tab that is shown.
    fn page(&mut self, method: &str, params: Value, what: Asked) {
        if let Some(session) = self.shown().map(|t| t.session.clone()) {
            self.ask(method, params, Some(&session), what);
        } else if method == "Page.navigate" {
            // The tab is still opening.
            self.first = Some(params);
        }
    }

    fn shown(&self) -> Option<&Tab> {
        self.tabs
            .iter()
            .find(|t| Some(&t.id) == self.at.as_ref() && !t.session.is_empty())
    }

    fn tab_of(&mut self, session: &str) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|t| t.session == session)
    }

    fn heard(&mut self, said: &Value) {
        if let Some(id) = said["id"].as_i64() {
            let Some(what) = self.asked.remove(&id) else {
                return;
            };
            return self.answered(what, &said["result"], said["error"]["message"].as_str());
        }
        let params = &said["params"];
        let session = said["sessionId"].as_str().unwrap_or_default();
        let text = |key: &str| params[key].as_str().unwrap_or_default().to_owned();
        match said["method"].as_str().unwrap_or_default() {
            "Target.targetCreated" => self.opened(&params["targetInfo"]),
            "Target.targetInfoChanged" => {
                let info = &params["targetInfo"];
                let changed = (self.tabs.iter_mut()).find(|t| info["targetId"] == t.id.as_str());
                if let Some(tab) = changed {
                    tab.title = info["title"].as_str().unwrap_or_default().into();
                    tab.url = info["url"].as_str().unwrap_or_default().into();
                    let session = tab.session.clone();
                    self.where_it_is(&session);
                }
            }
            "Target.targetDestroyed" => self.closed(&text("targetId")),
            // One that took its memory: as if it had been closed.
            "Target.targetCrashed" => {
                let id = text("targetId");
                self.tell("Target.closeTarget", json!({ "targetId": id }));
                self.closed(&id);
            }
            "Page.loadEventFired"
            | "Page.domContentEventFired"
            | "Page.navigatedWithinDocument" => {
                self.where_it_is(session);
            }
            "Page.frameStartedLoading" | "Page.frameStoppedLoading" => {
                let loading = said["method"] == "Page.frameStartedLoading";
                let frame = text("frameId");
                // Its first frame has the tab's own id.
                if let Some(tab) = self.tab_of(session).filter(|t| t.id == frame) {
                    tab.loading = loading;
                }
            }
            // A torrent's link, that the page's own script saw first ([`MAGNETS`]).
            "Runtime.bindingCalled" => self.magnet(&text("payload")),
            // One that the page went to by itself: Chrome asks now whether to open another program, where nobody sees
            // it, and the tab hears nothing more until it is answered.
            "Page.frameRequestedNavigation" if text("url").starts_with("magnet:") => {
                self.magnet(&text("url"));
                if let Some((id, url)) = self.tab_of(session).map(|t| (t.id.clone(), t.url.clone()))
                {
                    self.at = None;
                    self.tell("Target.createTarget", json!({ "url": url }));
                    self.tell("Target.closeTarget", json!({ "targetId": id }));
                }
            }
            "Page.javascriptDialogOpening" => {
                let dialog = json!({ "text": text("message"), "kind": text("type"), "was": text("defaultPrompt") });
                if self.shown().is_some_and(|t| t.session == session) {
                    self.out(Out::Said(json!({ "browse": { "dialog": dialog } })));
                } else {
                    let no = json!({ "accept": false });
                    self.ask(
                        "Page.handleJavaScriptDialog",
                        no,
                        Some(session),
                        Asked::Nothing,
                    );
                }
            }
            "Page.screencastFrame" => {
                let frame = params["sessionId"].as_i64().unwrap_or_default();
                self.frames.push_back((session.to_owned(), frame));
                if self.shown().is_some_and(|t| t.session == session) {
                    self.picture(params);
                }
            }
            "Browser.downloadWillBegin" => self.downloads.push(Download {
                id: text("guid"),
                name: plain_name(&text("suggestedFilename")),
                got: 0.,
                of: 0.,
                state: "inProgress".into(),
            }),
            "Browser.downloadProgress" => {
                let id = text("guid");
                let Some(download) = self.downloads.iter_mut().find(|d| d.id == id) else {
                    return;
                };
                download.got = params["receivedBytes"].as_f64().unwrap_or_default();
                download.of = params["totalBytes"].as_f64().unwrap_or_default();
                let ended = download.state != "inProgress";
                download.state = text("state");
                if download.state == "completed" && !ended {
                    let name = download.name.clone();
                    let from = self.places.downloads.join(&id);
                    self.out(Out::Downloaded(from, name));
                }
            }
            _ => {}
        }
    }

    /// Asks a tab where it is: its title comes late otherwise, or never.
    fn where_it_is(&mut self, session: &str) {
        if !session.is_empty() {
            self.ask(
                "Page.getNavigationHistory",
                json!({}),
                Some(session),
                Asked::History(session.to_owned()),
            );
        }
    }

    fn magnet(&mut self, link: &str) {
        if link.starts_with("magnet:") && link.len() < 8192 {
            self.out(Out::Said(json!({ "browse": { "magnet": link } })));
        }
    }

    fn opened(&mut self, info: &Value) {
        if info["type"] != "page" {
            return;
        }
        let text = |key: &str| info[key].as_str().unwrap_or_default().to_owned();
        let id = text("targetId");
        if self.tabs.iter().any(|t| t.id == id) {
            return;
        }
        let first = self.tabs.is_empty();
        self.tabs.push(Tab {
            id: id.clone(),
            session: String::new(),
            title: text("title"),
            url: text("url"),
            loading: false,
            back: false,
            forward: false,
        });
        // One that a page opened stays behind: it may be an ad.
        if first || self.at.is_none() {
            self.at = Some(id.clone());
        }
        let attach = json!({ "targetId": id, "flatten": true });
        self.ask("Target.attachToTarget", attach, None, Asked::Attached(id));
    }

    fn closed(&mut self, id: &str) {
        let Some(at) = self.tabs.iter().position(|t| t.id == id) else {
            return;
        };
        self.tabs.remove(at);
        if self.at.as_deref() != Some(id) {
            return;
        }
        self.at = None;
        match self.tabs.get(at.saturating_sub(1)).map(|t| t.id.clone()) {
            Some(next) => self.turn_to(&next),
            None => self.tell("Target.createTarget", json!({ "url": "about:blank" })),
        }
    }

    fn answered(&mut self, what: Asked, result: &Value, error: Option<&str>) {
        match what {
            Asked::Nothing => {
                if let Some(error) = error {
                    eprintln!("browser: {error}");
                }
            }
            Asked::Attached(id) => {
                let session = result["sessionId"].as_str().unwrap_or_default().to_owned();
                let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) else {
                    return;
                };
                tab.session = session.clone();
                if session.is_empty() {
                    return;
                }
                let script = json!({ "source": MAGNETS, "runImmediately": true });
                for (method, params) in [
                    ("Page.enable", json!({})),
                    ("Runtime.enable", json!({})),
                    ("Runtime.addBinding", json!({ "name": "ycMagnet" })),
                    ("Page.addScriptToEvaluateOnNewDocument", script),
                ] {
                    self.ask(method, params, Some(&session), Asked::Nothing);
                }
                self.dress(&session);
                if self.at.as_ref() == Some(&id) {
                    self.film(&session, true);
                    if let Some(to) = self.first.take() {
                        self.page("Page.navigate", to, Asked::Nothing);
                    }
                }
            }
            Asked::History(session) => {
                let at = result["currentIndex"].as_u64().unwrap_or_default() as usize;
                let many = result["entries"].as_array().map_or(0, Vec::len);
                let entry = &result["entries"][at];
                if let Some(tab) = self.tab_of(&session) {
                    (tab.back, tab.forward) = (at > 0, at + 1 < many);
                    if let (Some(title), Some(url)) =
                        (entry["title"].as_str(), entry["url"].as_str())
                    {
                        (tab.title, tab.url) = (title.into(), url.into());
                    }
                }
            }
            Asked::Editable => {
                let typing = result["result"]["value"] == true;
                self.out(Out::Said(json!({ "browse": { "typing": typing } })));
            }
            Asked::Extension(folder) => {
                let name = extension::name(Path::new(&folder));
                let said = match error {
                    None => json!({ "added": name }),
                    Some(why) => {
                        extension::remove(Path::new(&folder));
                        json!({ "refused": format!("Chrome no aceptó «{name}»: {why}") })
                    }
                };
                self.out(Out::Said(json!({ "browse": said })));
                self.extensions();
            }
        }
    }

    /// The tab is the phone's screen, and says it is the Chrome of this computer: a page that offers a download by what
    /// it sees is to offer a Mac's.
    fn dress(&mut self, session: &str) {
        let (width, height, scale) = self.size;
        let all = [
            (
                "Emulation.setDeviceMetricsOverride",
                json!({ "width": width, "height": height, "deviceScaleFactor": scale, "mobile": true }),
            ),
            (
                "Emulation.setTouchEmulationEnabled",
                json!({ "enabled": true, "maxTouchPoints": 2 }),
            ),
            // A hidden one calls itself by another name, which some pages do not know.
            (
                "Emulation.setUserAgentOverride",
                json!({ "userAgent": self.pipe.agent(), "platform": "MacIntel" }),
            ),
        ];
        for (method, params) in all {
            self.ask(method, params, Some(session), Asked::Nothing);
        }
    }

    fn film(&mut self, session: &str, on: bool) {
        let (width, height, scale) = self.size;
        let (scale, quality) = match self.light {
            true => (1., 50),
            // A computer's whole window is many more pixels than a phone's, and each picture would be as much slower.
            false => {
                let points = f64::from(width) * f64::from(height);
                (scale.min((SHARP / points).sqrt()).max(1.), 62)
            }
        };
        let pixels = |points: u32| (f64::from(points) * scale).round() as u32;
        let (method, params) = match on {
            true => (
                "Page.startScreencast",
                json!({ "format": "jpeg", "quality": quality, "maxWidth": pixels(width), "maxHeight": pixels(height) }),
            ),
            false => ("Page.stopScreencast", json!({})),
        };
        self.ask(method, params, Some(session), Asked::Nothing);
    }

    fn turn_to(&mut self, id: &str) {
        if !self.tabs.iter().any(|t| t.id == id) {
            return;
        }
        if let Some(session) = self.shown().map(|t| t.session.clone()) {
            self.film(&session, false);
        }
        self.at = Some(id.to_owned());
        self.waiting = None;
        self.tell("Target.activateTarget", json!({ "targetId": id }));
        if let Some(session) = self.shown().map(|t| t.session.clone()) {
            self.dress(&session);
            self.film(&session, true);
        }
    }

    fn picture(&mut self, params: &Value) {
        let Ok(jpeg) = STANDARD.decode(params["data"].as_str().unwrap_or_default()) else {
            return;
        };
        let Some(size) = jpeg_size(&jpeg) else {
            return;
        };
        self.waiting = Some((size, jpeg));
    }

    /// The newest picture goes once the phone has the last ones; the browser goes on making them meanwhile, so that it is
    /// of now and not of when the phone fell behind.
    fn pace(&mut self) {
        if self.light && self.touched.elapsed() > SETTLED {
            self.weigh(false);
        }
        let ahead = if self.light { AHEAD_LIGHT } else { AHEAD };
        let full = self.sent.saturating_sub(self.seen) >= ahead && self.when.elapsed() < LOST;
        if !full && let Some((size, jpeg)) = self.waiting.take() {
            self.sent += 1;
            self.when = Instant::now();
            self.out(Out::Picture(self.sent, size, jpeg));
        }
        let every = if full { EVERY_BEHIND } else { EVERY };
        if self.frames.is_empty() || self.heard.elapsed() < every {
            return;
        }
        self.heard = Instant::now();
        while let Some((session, frame)) = self.frames.pop_front() {
            let it = json!({ "sessionId": frame });
            self.ask(
                "Page.screencastFrameAck",
                it,
                Some(&session),
                Asked::Nothing,
            );
        }
    }

    /// Light pictures from here on, or sharp ones.
    fn weigh(&mut self, light: bool) {
        if self.light == light {
            return;
        }
        self.light = light;
        if self.films
            && let Some(session) = self.shown().map(|t| t.session.clone())
        {
            self.film(&session, false);
            self.film(&session, true);
        }
    }

    /// What changed of the tabs and the downloads.
    fn report(&mut self) {
        let tabs: Vec<_> = (self.tabs.iter())
            .map(|t| json!({ "id": t.id, "title": t.title, "url": t.url }))
            .collect();
        let shown = self.tabs.iter().find(|t| Some(&t.id) == self.at.as_ref());
        let downloads: Vec<_> = (self.downloads.iter())
            .map(|d| json!({ "id": d.id, "name": d.name, "got": d.got, "of": d.of, "state": d.state }))
            .collect();
        let now = json!({
            "tabs": tabs,
            "at": self.at,
            "loading": shown.is_some_and(|t| t.loading),
            "back": shown.is_some_and(|t| t.back),
            "forward": shown.is_some_and(|t| t.forward),
            "downloads": downloads,
        });
        if now != self.told {
            self.told = now.clone();
            self.out(Out::Said(json!({ "browse": now })));
        }
    }

    fn extensions(&mut self) {
        let all: Vec<_> = (extension::installed(&self.places.home).iter())
            .map(|folder| {
                json!({ "id": folder.file_name().unwrap_or_default().to_string_lossy(),
                    "name": extension::name(folder), "page": extension::popup(folder) })
            })
            .collect();
        self.out(Out::Said(json!({ "browse": { "extensions": all } })));
    }

    fn ordered(&mut self, order: &Value) {
        if let Some(size) = order["size"].as_array() {
            let of = |i: usize| size.get(i).and_then(Value::as_f64).unwrap_or_default();
            self.size = (
                (of(0) as u32).clamp(280, 1600),
                (of(1) as u32).clamp(200, 1600),
                of(2).clamp(1., 2.),
            );
            self.films = true;
            if let Some(session) = self.shown().map(|t| t.session.clone()) {
                self.film(&session, false);
                self.dress(&session);
                self.film(&session, true);
            }
        }
        // Nobody looks: no pictures are made until a size comes again.
        if order["away"] == true {
            self.films = false;
            self.waiting = None;
            if let Some(session) = self.shown().map(|t| t.session.clone()) {
                self.film(&session, false);
            }
        }
        // A phone that came back: it has nothing of what it was told before.
        if order["hello"] == true {
            self.told = Value::Null;
            (self.seen, self.when) = (self.sent, Instant::now());
        }
        if let Some(seen) = order["seen"].as_u64() {
            self.seen = self.seen.max(seen as u32);
        }
        if let Some(touch) = order["touch"].as_array() {
            self.touched(touch);
        }
        if let Some(text) = order["text"].as_str() {
            self.page("Input.insertText", json!({ "text": text }), Asked::Nothing);
        }
        if let Some((key, code, text)) = order["key"].as_str().and_then(key) {
            for kind in ["keyDown", "keyUp"] {
                let mut press =
                    json!({ "type": kind, "key": key, "code": key, "windowsVirtualKeyCode": code });
                if kind == "keyDown" && !text.is_empty() {
                    press["text"] = text.into();
                }
                self.page("Input.dispatchKeyEvent", press, Asked::Nothing);
            }
        }
        if let Some(to) = order["go"].as_str() {
            let url = address(to);
            self.page("Page.navigate", json!({ "url": url }), Asked::Nothing);
        }
        if order["reload"] == true {
            self.page("Page.reload", json!({}), Asked::Nothing);
        }
        for (order, by) in [(&order["back"], -1), (&order["forward"], 1)] {
            if *order == true {
                let go = json!({ "expression": format!("history.go({by})") });
                self.page("Runtime.evaluate", go, Asked::Nothing);
            }
        }
        if let Some(url) = order["new"].as_str() {
            let url = if url.is_empty() {
                "about:blank".into()
            } else {
                address(url)
            };
            // Shown once it is there: it is the only one then.
            self.at = None;
            self.tell("Target.createTarget", json!({ "url": url }));
        }
        if let Some(id) = order["tab"].as_str() {
            self.turn_to(id);
        }
        if let Some(id) = order["shut"].as_str() {
            self.tell("Target.closeTarget", json!({ "targetId": id }));
        }
        if let Some(yes) = order["dialog"].as_bool() {
            let mut answer = json!({ "accept": yes });
            if let Some(text) = order["says"].as_str() {
                answer["promptText"] = text.into();
            }
            self.page("Page.handleJavaScriptDialog", answer, Asked::Nothing);
        }
        if let Some(id) = order["cancel"].as_str() {
            self.tell("Browser.cancelDownload", json!({ "guid": id }));
        }
        if order["extensions"] == true {
            self.extensions();
        }
        if let Some(link) = order["add"].as_str() {
            match extension::fetch(link, &self.places.home, self.pipe.version()) {
                Ok(folder) => {
                    let path = folder.to_string_lossy().into_owned();
                    self.ask(
                        "Extensions.loadUnpacked",
                        json!({ "path": path }),
                        None,
                        Asked::Extension(path),
                    );
                }
                Err(why) => self.out(Out::Said(json!({ "browse": { "refused": why } }))),
            }
        }
        if let Some(id) = order["remove"].as_str()
            && let Some(folder) = (extension::installed(&self.places.home).into_iter())
                .find(|f| f.file_name().is_some_and(|name| name == id))
        {
            self.tell("Extensions.uninstall", json!({ "id": id }));
            extension::remove(&folder);
            self.extensions();
        }
    }

    /// `[kind, [x, y, finger], …]`: the fingers as they are, in the page's points.
    fn touched(&mut self, touch: &[Value]) {
        let kind = match touch.first().and_then(Value::as_str) {
            Some("start") => "touchStart",
            Some("move") => "touchMove",
            Some("end") => "touchEnd",
            _ => "touchCancel",
        };
        let points: Vec<_> = (touch.iter().skip(1))
            .map(|p| json!({ "x": p[0], "y": p[1], "id": p[2] }))
            .collect();
        let it = json!({ "type": kind, "touchPoints": points });
        self.page("Input.dispatchTouchEvent", it, Asked::Nothing);
        self.touched = Instant::now();
        if kind == "touchMove" {
            self.weigh(true);
        }
        if kind == "touchEnd" {
            // Whether what it touched takes text, once the page knows of it.
            const TYPES: &str = "new Promise((ok) => setTimeout(() => { let e = document.activeElement; while (e?.shadowRoot?.activeElement) e = e.shadowRoot.activeElement; ok(!!e && (e.isContentEditable || e.tagName === 'TEXTAREA' || e.tagName === 'IFRAME' || e.tagName === 'INPUT' && !/^(button|checkbox|radio|submit|reset|file|image|range|color)$/.test(e.type))); }, 120))";
            let it = json!({ "expression": TYPES, "awaitPromise": true, "returnByValue": true });
            self.page("Runtime.evaluate", it, Asked::Editable);
        }
    }
}

/// A key that is no text: what the page calls it, its number and what it writes.
fn key(name: &str) -> Option<(&'static str, u32, &'static str)> {
    Some(match name {
        "Enter" => ("Enter", 13, "\r"),
        "Backspace" => ("Backspace", 8, ""),
        "Tab" => ("Tab", 9, ""),
        "Escape" => ("Escape", 27, ""),
        _ => return None,
    })
}

/// What was typed in the address: a page's, or what to look for.
pub fn address(typed: &str) -> String {
    let typed = typed.trim();
    let scheme = typed
        .split_once("://")
        .map(|(scheme, _)| scheme.to_ascii_lowercase());
    match scheme.as_deref() {
        Some("http" | "https" | "chrome-extension") => return typed.into(),
        // Nothing of the Mac's own files.
        Some(_) => return "about:blank".into(),
        None => {}
    }
    let host = typed.split(['/', '?', '#']).next().unwrap_or_default();
    let named = host
        .rsplit_once('.')
        .is_some_and(|(_, end)| end.len() > 1 && end.chars().all(char::is_alphabetic));
    if named && !typed.contains(char::is_whitespace) {
        return format!("https://{typed}");
    }
    let query: String = (typed.bytes())
        .map(|b| match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' => {
                char::from(b).to_string()
            }
            b' ' => "+".into(),
            _ => format!("%{b:02X}"),
        })
        .collect();
    format!("https://www.google.com/search?q={query}")
}

/// A file's name that stays in the folder it is put in.
pub fn plain_name(name: &str) -> String {
    let name: String = (name.chars())
        .map(|c| {
            if c.is_control() || "/\\:".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let name = name.trim().trim_start_matches('.');
    match name {
        "" => "descarga".into(),
        name => name.chars().take(150).collect(),
    }
}

/// Its width and height, by its frame header.
fn jpeg_size(jpeg: &[u8]) -> Option<[u16; 2]> {
    let mut at = 2;
    loop {
        let head = jpeg.get(at..at + 9)?;
        if head[0] != 0xFF {
            return None;
        }
        let two = |i: usize| u16::from_be_bytes([head[i], head[i + 1]]);
        if matches!(head[1], 0xC0..=0xC2) {
            return Some([two(7), two(5)]);
        }
        at += 2 + usize::from(two(2));
    }
}

#[cfg(test)]
mod tests;
