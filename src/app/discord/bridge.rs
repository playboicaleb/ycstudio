//! The studio in a browser to this Mac's bot. A browser can't join Discord's voice, so its page sends the sound here
//! through a relay (cloud/discord-relay), and the bot plays it. While the app is open and was ever paired, a thread
//! keeps a connection to the relay's room of the two; it asks nothing of the window, which may be hidden.
use super::errands::Errands;
use super::stage::{Out, Stage};
use super::{Ask, Bot, Room, Status, load_secret, store_secret};
use eframe::egui;
use futures_util::{SinkExt, StreamExt};
use honeydew_audio::tap::BROWSER;
use honeydew_direct::Direct;
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::oneshot;
use tokio::time::Instant;
use tokio_tungstenite::tungstenite::{Error, Message};

const RELAY: &str = "yc-discord.demenciaemail.workers.dev";
/// The room's key, beside the token: who has it can play through the bot.
const ROOM: &str = "discord-room";
/// No letters or digits that look alike.
const LETTERS: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
/// A browser that is gone longer than this ends the broadcast; a phone that changes networks comes back sooner.
const GONE: Duration = Duration::from_secs(20);

/// Between the bridge's thread and the window.
#[derive(Default)]
pub(super) struct Desk {
    pub asks: Vec<Ask>,
    /// The answers on their way to the browser.
    pub answers: Vec<Value>,
}

type Code = Arc<Mutex<Option<Result<String, String>>>>;

pub(super) struct Bridge {
    code: Code,
    desk: Arc<Mutex<Desk>>,
    /// The plugin's window the browser looks at.
    pub(super) stage: Arc<Stage>,
    /// Dropped with the bridge, which ends its thread.
    _alive: oneshot::Sender<()>,
}

impl Bridge {
    /// The bridge of a Mac paired before.
    pub fn resume(ctx: &egui::Context, bot: &Arc<Bot>) -> Option<Self> {
        // A test never answers for whoever runs it.
        let key = (!cfg!(test)).then(|| load_secret(ROOM)).flatten()?;
        Some(Self::open(
            ctx,
            bot,
            format!("wss://{RELAY}/room/{key}?as=mac"),
            false,
        ))
    }

    /// The room of a friend of the user's, for what they may do here (`friends::allowed`).
    pub fn friend(ctx: &egui::Context, bot: &Arc<Bot>, key: &str) -> Self {
        Self::open(ctx, bot, format!("wss://{RELAY}/room/{key}?as=mac"), true)
    }

    fn open(ctx: &egui::Context, bot: &Arc<Bot>, url: String, friend: bool) -> Self {
        let (alive, mut ended) = oneshot::channel();
        let (ctx, bot) = (ctx.clone(), bot.clone());
        let desk = Arc::new(Mutex::new(Desk::default()));
        let window = desk.clone();
        let mut guest = Guest {
            friend,
            ..Guest::default()
        };
        let (stage, mut out) = Stage::new();
        let shown = stage.clone();
        // A friend has none of it.
        let errands = (!friend).then(|| Errands::new(desk.clone(), stage.clone(), ctx.clone()));
        std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build();
            let Ok(runtime) = runtime else { return };
            runtime.block_on(async {
                tokio::select! {
                    () = keep(&url, &ctx, &bot, &window, (&shown, &mut out), &mut guest, errands.as_ref()) => {}
                    _ = &mut ended => {}
                }
            });
            if guest.playing {
                bot.stop();
            }
            shown.close();
        });
        Self {
            code: Code::default(),
            desk,
            stage,
            _alive: alive,
        }
    }

    pub fn asked(&self) -> Vec<Ask> {
        std::mem::take(&mut super::lock(&self.desk).asks)
    }

    /// Opens the window of the installed plugin `uid`, or of a song's.
    pub fn window(&self, uid: &str, song: Option<Box<crate::song::plugin::PluginRef>>) {
        let plugin = match song {
            Some(song) => crate::plugins::elsewhere(&song),
            None => crate::plugins::opening(uid).map(|(open, ..)| open),
        };
        self.stage.open(plugin);
    }

    /// Records a song's plugin.
    pub fn sound(&self, song: &crate::song::plugin::PluginRef) {
        self.stage.sound(crate::plugins::elsewhere(song));
    }

    pub fn answer(&self, answer: Value) {
        super::lock(&self.desk).answers.push(answer);
    }

    /// The code to type in the browser, or why there is none.
    pub fn code(&self) -> Option<Result<String, String>> {
        super::lock(&self.code).clone()
    }

    /// Asks for a new code. The key stays the same, so browsers paired before go on.
    pub fn pair(bridge: &mut Option<Self>, ctx: &egui::Context, bot: &Arc<Bot>) {
        let key = load_secret(ROOM).or_else(|| {
            let key = room_key()?;
            store_secret(ROOM, &key).ok().map(|()| key)
        });
        if bridge.is_none() {
            *bridge = Self::resume(ctx, bot);
        }
        let (Some(key), Some(bridge)) = (key, bridge) else {
            return;
        };
        bridge.offer(ctx, &key);
    }

    /// Shows a new code for the room of `key`.
    pub fn offer(&self, ctx: &egui::Context, key: &str) {
        let (shown, ctx, key) = (self.code.clone(), ctx.clone(), key.to_owned());
        std::thread::spawn(move || {
            let code = offer(&key).ok_or("No hay conexión. Intenta otra vez.".to_owned());
            *super::lock(&shown) = Some(code.map(|c| format!("{} {}", &c[..4], &c[4..])));
            ctx.request_repaint();
        });
    }
}

pub(super) fn room_key() -> Option<String> {
    Some(random::<16>()?.iter().map(|b| format!("{b:02x}")).collect())
}

fn random<const N: usize>() -> Option<[u8; N]> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).ok()?;
    Some(bytes)
}

/// Leaves the key with the relay under a new code.
fn offer(key: &str) -> Option<String> {
    let code: String = (random::<8>()?.iter())
        .map(|b| char::from(LETTERS[usize::from(b % 32)]))
        .collect();
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()
        .ok()?;
    let answer = client
        .put(format!("https://{RELAY}/code/{code}"))
        .body(key.to_owned())
        .send()
        .ok()?;
    answer.status().is_success().then_some(code)
}

/// Stays in the room, coming back whenever the connection drops.
async fn keep(
    url: &str,
    ctx: &egui::Context,
    bot: &Arc<Bot>,
    desk: &Mutex<Desk>,
    (stage, out): (&Stage, &mut Out),
    guest: &mut Guest,
    errands: Option<&Errands>,
) {
    let mut wait = 2;
    loop {
        let start = Instant::now();
        let replaced = matches!(
            serve(url, ctx, bot, desk, (stage, &mut *out), guest, errands).await,
            Ok(true)
        );
        guest.away.get_or_insert_with(Instant::now);
        // Another copy of the app took the place: leave it a good while, or the two would take turns.
        wait = match () {
            () if replaced => 300,
            () if start.elapsed() > Duration::from_secs(60) => 2,
            () => (wait * 2).min(60),
        };
        let until = Instant::now() + Duration::from_secs(wait);
        while Instant::now() < until {
            tokio::time::sleep(Duration::from_secs(1)).await;
            guest.end_if_gone(bot);
            stage.close_if_gone(guest.away);
        }
    }
}

/// Who is in the browser.
#[derive(Default)]
struct Guest {
    /// Not the user: a friend, who opens plugins and nothing else.
    friend: bool,
    /// The bot is at the browser's sound.
    playing: bool,
    /// Since when nobody is there.
    away: Option<Instant>,
}

impl Guest {
    fn end_if_gone(&mut self, bot: &Bot) {
        if self.playing && self.away.is_some_and(|at| at.elapsed() > GONE) {
            self.playing = false;
            bot.stop();
        }
    }
}

/// One connection, until it ends: whether another Mac took its place.
async fn serve(
    url: &str,
    ctx: &egui::Context,
    bot: &Arc<Bot>,
    desk: &Mutex<Desk>,
    (stage, out): (&Stage, &mut Out),
    guest: &mut Guest,
    errands: Option<&Errands>,
) -> Result<bool, Error> {
    let (socket, _) = tokio_tungstenite::connect_async_with_config(url, None, true).await?;
    #[cfg(unix)]
    hold_little(socket.get_ref());
    let (mut send, mut receive) = socket.split();
    let mut tick = tokio::time::interval(Duration::from_millis(250));
    let mut told = None;
    // What goes to the phone: its sound before anything else, however much there is of the rest.
    let (mut sounds, mut rest) = (VecDeque::new(), VecDeque::new());
    // The short way to the phone, while there is one, for what a window shows and plays.
    let mut direct: Option<Direct> = None;
    // A picture's parts all go the same way.
    let mut picture_direct = false;
    let (found, mut finds) = tokio::sync::mpsc::unbounded_channel();
    let (say, mut heard_direct) = tokio::sync::mpsc::unbounded_channel::<String>();
    let (mut pinged, mut heard) = (Instant::now(), Instant::now());
    loop {
        tokio::select! {
            message = receive.next() => {
                heard = Instant::now();
                match message {
                    Some(Ok(Message::Binary(sound))) => {
                        if guest.playing && let Some((rate, sound)) = decode(&sound) {
                            BROWSER.push(&sound, 2, rate);
                        }
                    }
                    Some(Ok(Message::Text(text))) => {
                        let said: Value = serde_json::from_str(&text).unwrap_or_default();
                        match said["phone"].as_bool() {
                            Some(true) => guest.away = None,
                            Some(false) => guest.away = Some(Instant::now()),
                            None => {}
                        }
                        if let Some(orders) = said["window"].as_array() {
                            stage.orders(&[json!({ "near": false })]);
                            stage.orders(orders);
                        }
                        // Not a friend's: each end learns the other's address.
                        if let Some(offer) = said["direct"].as_str()
                            && !guest.friend
                        {
                            let (offer, found, say) = (offer.to_owned(), found.clone(), say.clone());
                            tokio::spawn(async move {
                                let heard = move |text| drop(say.send(text));
                                match honeydew_direct::answer(&offer, heard).await {
                                    Ok(both) => drop(found.send(both)),
                                    Err(why) => eprintln!("{why}"),
                                }
                            });
                        }
                        if let Some(part) = said["part"].as_str() {
                            stage.part(part, said["first"] == true);
                        }
                        if let Some(errands) = errands
                            && !(said["browse"].is_null() && said["shelf"].is_null())
                        {
                            guest.away = None;
                            errands.order(&said);
                        }
                        if let Some(order) = said["do"].as_str() {
                            guest.away = None;
                            match Ask::read(&said) {
                                // The app says no to none of these: it is not asked.
                                Some(ask) if guest.friend && !super::friends::allowed(&ask) => {}
                                Some(mut ask) => {
                                    // Now: the next one's may come before the app looks.
                                    if let Ask::Window { song: Some(song), .. } | Ask::Sound(song) = &mut ask {
                                        song.state = stage.sent().into();
                                    }
                                    super::lock(desk).asks.push(ask);
                                    ctx.request_repaint();
                                }
                                None if guest.friend && order != "window-close" => {}
                                None => {
                                    told = None;
                                    obey(order, &said, ctx, bot, stage, guest);
                                }
                            }
                        }
                    }
                    Some(Ok(Message::Close(why))) => {
                        return Ok(why.is_some_and(|w| u16::from(w.code) == 4000));
                    }
                    Some(Ok(_)) => {}
                    Some(Err(e)) => return Err(e),
                    None => return Ok(false),
                }
            }
            Some((answer, line)) = finds.recv() => {
                direct = Some(line);
                send.send(json!({ "direct": answer }).to_string().into()).await?;
            }
            Some(text) = heard_direct.recv() => {
                guest.away = None;
                let said: Value = serde_json::from_str(&text).unwrap_or_default();
                if let Some(orders) = said["window"].as_array() {
                    stage.orders(&[json!({ "near": true })]);
                    stage.orders(orders);
                }
            }
            Some(shown) = out.recv() => {
                line_up(shown, &mut sounds, &mut rest);
            }
            () = std::future::ready(()), if !(sounds.is_empty() && rest.is_empty()) => {
                while let Ok(more) = out.try_recv() {
                    line_up(more, &mut sounds, &mut rest);
                }
                if guest.away.is_some() {
                    sounds.clear();
                    rest.clear();
                } else if let Some(next) = sounds.pop_front().or_else(|| rest.pop_front()) {
                    use honeydew_stage::wire::{PICTURE, SOUND};
                    match (direct.as_ref().filter(|d| d.open()), next) {
                        (Some(direct), Message::Binary(b)) if b.first() == Some(&SOUND) => {
                            direct.send(true, b.into());
                        }
                        (line, Message::Binary(b)) if b.first() == Some(&PICTURE) => {
                            if b.get(5) == Some(&0) {
                                picture_direct = line.is_some();
                            }
                            match line.filter(|_| picture_direct) {
                                Some(direct) => direct.send(false, b.into()),
                                None => send.send(Message::Binary(b)).await?,
                            }
                        }
                        (_, next) => send.send(next).await?,
                    }
                }
            }
            _ = tick.tick() => {
                guest.end_if_gone(bot);
                stage.close_if_gone(guest.away);
                // A sleep or another network can leave a dead connection that never says so.
                if heard.elapsed() > Duration::from_secs(75) {
                    return Ok(false);
                }
                if pinged.elapsed() > Duration::from_secs(30) {
                    pinged = Instant::now();
                    send.send("ping".into()).await?;
                }
                // With no browser there, what it would be told is stale by the time it comes back.
                let answers = std::mem::take(&mut super::lock(desk).answers);
                if guest.away.is_none() {
                    for answer in answers {
                        send.send(answer.to_string().into()).await?;
                    }
                }
                if guest.away.is_none() && guest.playing {
                    let now = bot.status();
                    if told.as_ref() != Some(&now) {
                        send.send(describe(&now).to_string().into()).await?;
                        guest.playing = !matches!(now, Status::Off | Status::Failed(_));
                        told = Some(now);
                    }
                }
            }
        }
    }
}

fn line_up(message: Message, sounds: &mut VecDeque<Message>, rest: &mut VecDeque<Message>) {
    let sound =
        matches!(&message, Message::Binary(b) if b.first() == Some(&honeydew_stage::wire::SOUND));
    if sound { sounds } else { rest }.push_back(message);
}

/// The system keeps little of what waits to leave: pictures already in its hands would go before any sound.
#[cfg(unix)]
fn hold_little(line: &tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>) {
    use std::os::fd::AsRawFd;
    let line = match line {
        tokio_tungstenite::MaybeTlsStream::Plain(line) => line,
        tokio_tungstenite::MaybeTlsStream::Rustls(line) => line.get_ref().0,
        _ => return,
    };
    let much: libc::c_int = 96 * 1024;
    unsafe {
        libc::setsockopt(
            line.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_SNDBUF,
            (&raw const much).cast(),
            size_of_val(&much) as libc::socklen_t,
        );
    }
}

/// What the browser asks of the bot.
fn obey(
    order: &str,
    said: &Value,
    ctx: &egui::Context,
    bot: &Arc<Bot>,
    stage: &Stage,
    guest: &mut Guest,
) {
    match order {
        "window-close" => stage.close(),
        // Asked again by a browser that came back: it is told how things stand.
        "start" if guest.playing && bot.busy() => {}
        "start" => {
            guest.playing = true;
            // A test has no bot: it is live at once.
            #[cfg(test)]
            {
                *super::lock(&bot.status) = Status::Live(super::OnAir {
                    room: "General".into(),
                    blocked: None,
                    sounding: true,
                    invite: String::new(),
                });
                let _ = ctx;
            }
            #[cfg(not(test))]
            match super::load_token() {
                Some(token) => bot.start(ctx, token, &BROWSER),
                None => {
                    bot.stop();
                    *super::lock(&bot.status) =
                        Status::Failed("Falta el token del bot en YC Studio de la Mac.".into());
                }
            }
        }
        "stop" if guest.playing => {
            guest.playing = false;
            bot.stop();
        }
        "join" if guest.playing => {
            let Status::Choose(rooms) = bot.status() else {
                return;
            };
            let named = |room: &Room| said["room"].as_str() == Some(&room.channel.to_string());
            if let Some(room) = rooms.list.into_iter().find(named) {
                bot.join(room);
            }
        }
        _ => {}
    }
}

fn describe(status: &Status) -> Value {
    match status {
        Status::Off => json!({ "status": "off" }),
        Status::Connecting => json!({ "status": "connecting" }),
        Status::NoServer(invite) => json!({ "status": "noserver", "invite": invite }),
        Status::Live(air) => json!({ "status": "live", "text": air.room, "says": air.text() }),
        Status::Failed(message) => json!({ "status": "failed", "text": message }),
        Status::Choose(rooms) => {
            let list: Vec<_> = (rooms.list.iter())
                .map(|r| json!({ "id": r.channel.to_string(), "name": r.name, "people": r.people }))
                .collect();
            json!({ "status": "choose", "rooms": list, "nothing": rooms.nothing(), "invite": rooms.invite })
        }
    }
}

/// The browser's block (`app/live_sound.rs`): its rate and its interleaved stereo.
fn decode(data: &[u8]) -> Option<(u32, Vec<f32>)> {
    let (rate, sound) = data.split_first_chunk()?;
    let rate = u32::from_le_bytes(*rate);
    let sound = (sound.as_chunks().0.iter()).map(|s| f32::from(i16::from_le_bytes(*s)) / 32_768.0);
    (8_000..=192_000)
        .contains(&rate)
        .then(|| (rate, sound.collect()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_block_of_the_browser_reads_back() {
        let mut data = 44_100u32.to_le_bytes().to_vec();
        data.extend(
            [0i16, 16_384, -32_768, 0]
                .iter()
                .flat_map(|s| s.to_le_bytes()),
        );
        assert_eq!(decode(&data), Some((44_100, vec![0.0, 0.5, -1.0, 0.0])));
        assert_eq!(decode(&[1, 2]), None);
        assert_eq!(decode(&[0; 8]), None, "no such rate");
    }

    /// The user's own phone at a relay on this computer, for trying cloud/site/mac-browser.js.
    #[test]
    #[ignore = "stands for the Mac as long as YC_STAY says, in seconds"]
    fn the_mac_for_a_page() {
        let env = |name| std::env::var(name).unwrap();
        let bot = Arc::new(Bot::default());
        let ctx = egui::Context::default();
        let _bridge = Bridge::open(&ctx, &bot, env("YC_RELAY_ROOM"), false);
        std::thread::sleep(Duration::from_secs(env("YC_STAY").parse().unwrap()));
    }

    /// Against the relay on this computer, with cloud/discord-relay/test.mjs as the browser.
    #[test]
    #[ignore = "needs the relay running: cloud/discord-relay/test.mjs starts both"]
    fn the_browser_reaches_the_bot() {
        BROWSER.set_on(true);
        let bot = Arc::new(Bot::default());
        let url = std::env::var("YC_RELAY_ROOM").unwrap();
        let bridge = Bridge::open(&egui::Context::default(), &bot, url, false);
        let mut reader = honeydew_audio::tap::Reader::new(&BROWSER);
        let start = std::time::Instant::now();
        let mut heard = Vec::new();
        while heard.len() < 22_050 && start.elapsed() < Duration::from_secs(30) {
            std::thread::sleep(Duration::from_millis(20));
            heard.extend(reader.take());
        }
        drop(bridge);
        assert_eq!(BROWSER.rate(), 44_100);
        assert!(heard.len() >= 22_050, "{} frames", heard.len());
        assert!(
            heard
                .iter()
                .all(|f| (f[0] - 0.5).abs() < 1e-3 && (f[1] + 0.25).abs() < 1e-3)
        );
    }
}
