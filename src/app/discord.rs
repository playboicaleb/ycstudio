//! `Conectar a Discord`: the owner's own bot joins a voice channel and plays, live, what the studio plays.
//!
//! The app is the bot: a worker thread holds the gateway and the voice connection (songbird, with the end-to-end
//! encryption Discord requires), so there is no server and nothing to pay. The sound is a copy of the output
//! ([`honeydew_audio::tap`]); the output itself does not change. Discord documents no way for a bot to send video.
//!
//! The bot's token is typed here once and kept beside the cloud session, readable by this user only. It is never logged,
//! never in a song and never in the cloud.
use super::HoneydewApp;
use eframe::egui;
use honeydew_audio::tap::{self, Ring};
use serenity::all::{ChannelId, Client, Context, EventHandler, GatewayIntents, GuildId};
use serenity::http::{LightMethod, Request, Route};
use songbird::input::core::io::MediaSource;
use songbird::input::{Input, RawAdapter};
use songbird::{CoreEvent, Event, EventContext, Songbird};
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

mod bridge;
mod errands;
mod friends;
mod stage;
use super::cloud::Ask;
use super::cloud::bank::Lent;

const DEVELOPERS: &str = "https://discord.com/developers/applications";
/// View Channel, Connect and Speak.
const PERMISSIONS: u64 = 1 << 10 | 1 << 20 | 1 << 21;
/// Quieter than this (-60 dB) counts as silence.
const AUDIBLE: f32 = 0.001;
/// Music at Opus's transparent end; Discord's own default for a voice channel is 64 kb/s.
const BITRATE: i32 = 128_000;
/// At quit, how long the bot may take to leave.
const GOODBYE: Duration = Duration::from_secs(2);

/// A voice channel the bot can see.
#[derive(Clone, Debug, PartialEq)]
struct Room {
    guild: GuildId,
    channel: ChannelId,
    name: String,
    /// The people in it, bots not counted.
    people: usize,
}

/// What there is to choose from.
#[derive(Clone, Debug, PartialEq)]
struct Rooms {
    list: Vec<Room>,
    /// The servers the bot is in, by name: with no channel to show, where it looked.
    servers: Vec<String>,
    /// The link that adds the bot to another one.
    invite: String,
    /// Discord's error, when it did not say what channels there are.
    error: Option<String>,
}

impl Rooms {
    /// Why there is nothing to choose, and what to do.
    fn nothing(&self) -> String {
        if let Some(error) = &self.error {
            return format!("Discord no dejó ver los canales. Se intenta otra vez solo. ({error})");
        }
        let servers: Vec<_> = self.servers.iter().map(|s| format!("«{s}»")).collect();
        format!(
            "El bot está en {}, pero no ve ningún canal de voz ahí. Crea uno en Discord. Si ya hay uno y es privado, \
             agrega el bot en Editar canal, Permisos. Aquí sale solo.",
            servers.join(", ")
        )
    }
}

/// The bot in a channel.
#[derive(Clone, Debug, PartialEq)]
struct OnAir {
    room: String,
    /// Why nobody can hear it, when Discord does not let it speak.
    blocked: Option<Blocked>,
    /// Whether the studio plays something now.
    sounding: bool,
    /// The link that adds the bot again, with its permissions.
    invite: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Blocked {
    /// Somebody of the server muted it.
    Muted,
    /// It has no permission to speak there.
    NoPermission,
}

impl OnAir {
    fn text(&self) -> String {
        let room = &self.room;
        match (self.blocked, self.sounding) {
            (Some(Blocked::Muted), _) => format!(
                "El bot está en {room}, pero silenciado en el servidor, y nadie lo escucha. En Discord, clic derecho \
                 en el bot y quita Silenciar en el servidor."
            ),
            (Some(Blocked::NoPermission), _) => format!(
                "El bot está en {room}, pero sin permiso de Hablar, y nadie lo escucha. En Discord: Editar canal, \
                 Permisos, agrega el bot y activa Hablar. Luego desconecta y conecta otra vez aquí."
            ),
            (None, true) => format!("En vivo en {room}. Está saliendo sonido."),
            (None, false) => {
                format!("En vivo en {room}. Ahora no suena nada en el studio: dale play.")
            }
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
enum Status {
    #[default]
    Off,
    Connecting,
    /// The bot is in no server yet: the link that adds it to one.
    NoServer(String),
    Choose(Rooms),
    Live(OnAir),
    Failed(String),
}

enum Command {
    Join(Room),
    Stop,
}

struct Worker {
    commands: mpsc::UnboundedSender<Command>,
    thread: std::thread::JoinHandle<()>,
}

/// The bot, which the window and the bridge from the browser both start and stop.
#[derive(Default)]
struct Bot {
    status: Mutex<Status>,
    worker: Mutex<Option<Worker>>,
    /// Counts the starts and stops: a worker on its way out no longer speaks for the bot.
    turn: AtomicU64,
}

#[derive(Default)]
pub(super) struct Discord {
    bot: Arc<Bot>,
    bridge: Option<bridge::Bridge>,
    friends: friends::Friends,
    /// How far a recording was when the browser was last told.
    told: Option<Option<serde_json::Value>>,
    /// The plugins there were when the phone installed some, until the new ones are found.
    scan: Option<std::collections::HashSet<String>>,
    pub(super) open: bool,
    /// The sheet with the code for a phone.
    phone: bool,
    /// The token field, cleared once stored.
    typed: String,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

fn token_path() -> Option<PathBuf> {
    secret_path("discord-bot")
}

fn secret_path(name: &str) -> Option<PathBuf> {
    Some(crate::settings::mcp_token_path()?.with_file_name(name))
}

fn load_token() -> Option<String> {
    load_secret("discord-bot")
}

pub(super) fn load_secret(name: &str) -> Option<String> {
    let token = std::fs::read_to_string(secret_path(name)?).ok()?;
    Some(token.trim().to_owned()).filter(|t| !t.is_empty())
}

#[cfg(target_os = "macos")]
pub(super) fn drop_secret(name: &str) -> std::io::Result<()> {
    std::fs::remove_file(secret_path(name).ok_or(std::io::ErrorKind::NotFound)?)
}

/// Written to a file that is this user's only from the start.
pub(super) fn store_secret(name: &str, token: &str) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let path = secret_path(name).ok_or(std::io::ErrorKind::NotFound)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let _ = std::fs::remove_file(&path);
    (std::fs::OpenOptions::new().write(true).create_new(true))
        .mode(0o600)
        .open(path)?
        .write_all(token.as_bytes())
}

impl Bot {
    fn status(&self) -> Status {
        lock(&self.status).clone()
    }

    fn live(&self) -> bool {
        matches!(*lock(&self.status), Status::Live(_))
    }

    /// Whether its worker is at it, from the login to the goodbye.
    fn busy(&self) -> bool {
        (lock(&self.worker).as_ref()).is_some_and(|w| !w.thread.is_finished())
    }

    /// Plays what comes into `source`, after stopping what it was at.
    fn start(self: &Arc<Self>, ctx: &egui::Context, token: String, source: &'static Ring) {
        self.stop();
        let (commands, inbox) = mpsc::unbounded_channel();
        let turn = self.turn.load(Ordering::Acquire);
        *lock(&self.status) = Status::Connecting;
        let (bot, ctx) = (self.clone(), ctx.clone());
        let thread = std::thread::spawn(move || {
            let show = |next: Status| {
                let mut now = lock(&bot.status);
                if bot.turn.load(Ordering::Acquire) == turn && *now != next {
                    *now = next;
                    ctx.request_repaint();
                }
            };
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build();
            let result = match runtime {
                Ok(runtime) => {
                    let result = runtime.block_on(run(&token, source, inbox, &show));
                    runtime.shutdown_timeout(Duration::from_millis(500));
                    result
                }
                Err(e) => Err(e.to_string()),
            };
            show(match result {
                Ok(()) => Status::Off,
                Err(message) => Status::Failed(message),
            });
        });
        *lock(&self.worker) = Some(Worker { commands, thread });
    }

    fn join(&self, room: Room) {
        if let Some(worker) = &*lock(&self.worker) {
            let _ = worker.commands.send(Command::Join(room));
        }
    }

    /// Takes the bot out of the channel, waiting a moment for its goodbye.
    fn stop(&self) {
        let Some(worker) = lock(&self.worker).take() else {
            return;
        };
        self.turn.fetch_add(1, Ordering::AcqRel);
        let _ = worker.commands.send(Command::Stop);
        let start = Instant::now();
        while !worker.thread.is_finished() && start.elapsed() < GOODBYE {
            std::thread::sleep(Duration::from_millis(10));
        }
        *lock(&self.status) = Status::Off;
    }
}

impl Discord {
    pub(super) fn live(&self) -> bool {
        self.bot.live()
    }

    /// Whether a phone knows this Mac, the user's or a friend's.
    #[cfg(target_os = "macos")]
    pub(super) fn paired(&self) -> bool {
        self.bridge.is_some() || self.friends.bridges().next().is_some()
    }

    /// The plugins' windows that phones have open.
    #[cfg(target_os = "macos")]
    pub(super) fn used(&self) -> usize {
        let all = self.bridge.iter().chain(self.friends.bridges());
        all.filter(|b| b.stage.used()).count()
    }

    /// No phone is listened to, until [`HoneydewApp::discord_ui`] goes on.
    #[cfg(target_os = "macos")]
    pub(super) fn pause(&mut self) {
        self.bridge = None;
        self.friends = friends::Friends::default();
    }

    /// At quit.
    pub(super) fn stop(&mut self) {
        self.bridge = None;
        self.friends.stop();
        self.bot.stop();
    }

    /// The button of the menu and the library.
    /// Returns whether it was pressed.
    pub(super) fn button(&mut self, ui: &mut egui::Ui) -> bool {
        let text = if self.live() {
            "En vivo ahora"
        } else {
            "En vivo con amigos"
        };
        if ui.button("Conectar mi cel").clicked() {
            self.phone = true;
            return true;
        }
        let pressed = ui.button(text).clicked();
        if pressed {
            self.press(ui.ctx());
        }
        if ui.button("Compartir mi Mac").clicked() {
            self.share();
            return true;
        }
        pressed
    }

    /// `Compartir mi Mac`.
    pub(super) fn share(&mut self) {
        self.friends.open = true;
    }

    /// `Conectar mi cel`.
    #[cfg(target_os = "macos")]
    pub(super) fn phone(&mut self) {
        self.phone = true;
    }

    /// Whether one of its sheets is over the app.
    #[cfg(target_os = "macos")]
    pub(super) fn over(&self) -> bool {
        self.open || self.phone || self.friends.open
    }

    pub(super) fn press(&mut self, ctx: &egui::Context) {
        self.open = true;
        if !self.bot.busy()
            && let Some(token) = load_token()
        {
            self.bot.start(ctx, token, &tap::OUTPUT);
        }
    }
}

/// The bot from login to goodbye. An error is the message to show.
async fn run(
    token: &str,
    source: &'static Ring,
    mut inbox: mpsc::UnboundedReceiver<Command>,
    show: &impl Fn(Status),
) -> Result<(), String> {
    let voice = Songbird::serenity();
    let (ready, mut context) = mpsc::unbounded_channel();
    let intents = GatewayIntents::GUILDS | GatewayIntents::GUILD_VOICE_STATES;
    let builder = Client::builder(token, intents).event_handler(Ready(ready));
    let login = songbird::serenity::register_with(builder, voice.clone());
    let mut client = tokio::select! {
        client = login => client.map_err(|e| explain(&e))?,
        () = stopped(&mut inbox) => return Ok(()),
    };
    let shards = client.shard_manager.clone();
    let mut gateway = tokio::spawn(async move { client.start().await });
    let result = tokio::select! {
        ended = &mut gateway => match ended {
            Ok(Err(e)) => Err(explain(&e)),
            _ => Err("Discord cerró la conexión. Intenta otra vez.".into()),
        },
        result = broadcast(&voice, source, &mut context, &mut inbox, show) => result,
    };
    source.set_on(false);
    for (guild, _) in voice.iter() {
        let _ = tokio::time::timeout(Duration::from_secs(1), voice.remove(guild)).await;
    }
    shards.shutdown_all().await;
    result
}

async fn stopped(inbox: &mut mpsc::UnboundedReceiver<Command>) {
    while !matches!(inbox.recv().await, Some(Command::Stop) | None) {}
}

/// Finds the channel, joins it and plays until told to stop.
async fn broadcast(
    voice: &Songbird,
    source: &'static Ring,
    context: &mut mpsc::UnboundedReceiver<Context>,
    inbox: &mut mpsc::UnboundedReceiver<Command>,
    show: &impl Fn(Status),
) -> Result<(), String> {
    let context = tokio::select! {
        context = context.recv() => context.ok_or("Discord no respondió.")?,
        () = stopped(inbox) => return Ok(()),
    };
    let own = context.cache.current_user().id;
    // A bot's application has the bot's id, but for the oldest ones: ask.
    let client = match context.http.get_current_application_info().await {
        Ok(info) => info.id.get(),
        Err(_) => own.get(),
    };
    let invite = format!(
        "https://discord.com/oauth2/authorize?client_id={client}&scope=bot&permissions={PERMISSIONS}"
    );
    let start = Instant::now();
    // By itself it joins only at first; a channel that fills up later waits for the owner's tap.
    let mut alone = true;
    let mut channels = Channels::default();
    let mut tick = tokio::time::interval(Duration::from_millis(500));
    loop {
        let command = tokio::select! {
            command = inbox.recv() => Some(command.unwrap_or(Command::Stop)),
            _ = tick.tick() => None,
        };
        let room = match command {
            Some(Command::Stop) => return Ok(()),
            Some(Command::Join(room)) => room,
            None => {
                // The servers arrive one by one after the login.
                let waiting = context.cache.unavailable_guilds().len() > 0;
                if waiting && start.elapsed() < Duration::from_secs(5) {
                    continue;
                }
                if context.cache.guild_count() == 0 {
                    show(Status::NoServer(invite.clone()));
                    continue;
                }
                channels.look(&context).await;
                let rooms = rooms(&context, &channels.found);
                match only_one_with_people(&rooms) {
                    Some(room) if alone => room.clone(),
                    _ => {
                        alone = false;
                        show(Status::Choose(Rooms {
                            list: rooms,
                            servers: servers(&context),
                            invite: invite.clone(),
                            error: channels.error.clone(),
                        }));
                        continue;
                    }
                }
            }
        };
        show(Status::Connecting);
        return play(voice, source, &context, &room, &invite, inbox, show).await;
    }
}

/// Plays in `room` until told to stop, or until the connection ends for good.
async fn play(
    voice: &Songbird,
    source: &'static Ring,
    context: &Context,
    room: &Room,
    invite: &str,
    inbox: &mut mpsc::UnboundedReceiver<Command>,
    show: &impl Fn(Status),
) -> Result<(), String> {
    let joined = tokio::select! {
        joined = voice.join(room.guild, room.channel) => joined,
        () = stopped(inbox) => return Ok(()),
    };
    let call = joined.map_err(|_| {
        format!(
            "El bot no pudo entrar a {}. Revisa que tenga permiso de Conectar y Hablar en ese canal.",
            room.name
        )
    })?;
    let lost = Arc::new(AtomicBool::new(false));
    {
        let mut call = call.lock().await;
        call.add_global_event(CoreEvent::DriverDisconnect.into(), Lost(lost.clone()));
        call.set_bitrate(songbird::driver::Bitrate::Bits(BITRATE));
    }
    source.set_on(true);
    let own = context.cache.current_user().id;
    let mut meter = tap::Reader::new(source);
    let mut sounded: Option<Instant> = None;
    let mut playing = 0;
    let mut tick = tokio::time::interval(Duration::from_millis(100));
    loop {
        tokio::select! {
            command = inbox.recv() => if matches!(command, Some(Command::Stop) | None) {
                return Ok(());
            },
            _ = tick.tick() => {}
        }
        let mut call = call.lock().await;
        if lost.load(Ordering::Acquire) || call.current_channel().is_none() {
            return Err("El bot salió del canal de voz.".into());
        }
        if meter.take().iter().flatten().any(|s| s.abs() > AUDIBLE) {
            sounded = Some(Instant::now());
        }
        show(Status::Live(OnAir {
            room: room.name.clone(),
            blocked: context.cache.guild(room.guild).and_then(|guild| {
                let state = guild.voice_states.get(&own)?;
                blocked(state.mute, state.suppress)
            }),
            sounding: sounded.is_some_and(|at| at.elapsed() < Duration::from_secs(2)),
            invite: invite.to_owned(),
        }));
        // The output's rate is known with its first block, and changes with the device.
        let rate = source.rate();
        if rate != 0 && rate != playing {
            playing = rate;
            call.play_only_input(live_input(source, rate));
        }
    }
}

fn explain(error: &serenity::Error) -> String {
    use serenity::all::{GatewayError, HttpError};
    match error {
        serenity::Error::Gateway(GatewayError::InvalidAuthentication) => BAD_TOKEN.into(),
        serenity::Error::Http(HttpError::UnsuccessfulRequest(r)) if r.status_code == 401 => {
            BAD_TOKEN.into()
        }
        serenity::Error::Http(_) => "No hay conexión con Discord. Revisa tu internet.".into(),
        _ => "Discord no aceptó la conexión. Intenta otra vez.".into(),
    }
}

const BAD_TOKEN: &str = "Discord no reconoce ese token. Copia uno nuevo con Reset Token.";

/// What Discord says of the bot in its channel: `mute` by the server, `suppress` for lack of the permission.
fn blocked(mute: bool, suppress: bool) -> Option<Blocked> {
    match (mute, suppress) {
        (true, _) => Some(Blocked::Muted),
        (_, true) => Some(Blocked::NoPermission),
        _ => None,
    }
}

/// The voice channels of each server the bot is in, asked of Discord. Not taken from the servers as serenity keeps
/// them: it leaves out, without a word, any channel with a field it does not know how to read.
#[derive(Default)]
struct Channels {
    found: Vec<(GuildId, ChannelId, String)>,
    /// When, and of how many servers.
    looked: Option<(Instant, usize)>,
    error: Option<String>,
}

impl Channels {
    /// Looks again when a server was added, and every few seconds for a channel just made or opened to the bot.
    async fn look(&mut self, context: &Context) {
        let guilds = context.cache.guilds();
        if let Some((at, count)) = self.looked
            && count == guilds.len()
            && at.elapsed() < Duration::from_secs(5)
        {
            return;
        }
        let mut found = Vec::new();
        self.error = None;
        for &guild in &guilds {
            let request = Request::new(Route::GuildChannels { guild_id: guild }, LightMethod::Get);
            match context.http.fire::<serde_json::Value>(request).await {
                Ok(list) => {
                    found.extend(voice_channels(&list).map(|(id, name)| (guild, id, name)));
                }
                // As it was: the next look may do better.
                Err(e) => {
                    self.error = Some(e.to_string());
                    found.extend(self.found.iter().filter(|c| c.0 == guild).cloned());
                }
            }
        }
        self.found = found;
        self.looked = Some((Instant::now(), guilds.len()));
    }
}

/// The voice channels in Discord's list of a server's channels.
fn voice_channels(list: &serde_json::Value) -> impl Iterator<Item = (ChannelId, String)> {
    (list.as_array().into_iter().flatten())
        .filter(|c| c["type"].as_u64() == Some(2))
        .filter_map(|c| {
            let id: u64 = c["id"].as_str()?.parse().ok().filter(|id| *id != 0)?;
            Some((ChannelId::new(id), c["name"].as_str()?.to_owned()))
        })
}

fn servers(context: &Context) -> Vec<String> {
    let guilds = context.cache.guilds().into_iter();
    let mut names: Vec<_> = guilds
        .filter_map(|id| Some(context.cache.guild(id)?.name.clone()))
        .collect();
    names.sort();
    names
}

/// `channels` with who is in them, those with people first.
fn rooms(context: &Context, channels: &[(GuildId, ChannelId, String)]) -> Vec<Room> {
    let several = context.cache.guild_count() > 1;
    let mut rooms = Vec::new();
    for (id, channel, name) in channels {
        let Some(guild) = context.cache.guild(*id) else {
            continue;
        };
        let people = (guild.voice_states.values())
            .filter(|state| state.channel_id == Some(*channel))
            .filter(|state| !state.member.as_ref().is_some_and(|m| m.user.bot))
            .count();
        rooms.push(Room {
            guild: *id,
            channel: *channel,
            name: match several {
                true => format!("{} · {name}", guild.name),
                false => name.clone(),
            },
            people,
        });
    }
    rooms.sort_by(|a, b| b.people.cmp(&a.people).then_with(|| a.name.cmp(&b.name)));
    rooms
}

/// The one channel with people in it: where the owner is, so there is nothing to ask.
fn only_one_with_people(rooms: &[Room]) -> Option<&Room> {
    let mut busy = rooms.iter().filter(|room| room.people > 0);
    let room = busy.next()?;
    busy.next().is_none().then_some(room)
}

struct Ready(mpsc::UnboundedSender<Context>);

#[serenity::async_trait]
impl EventHandler for Ready {
    async fn ready(&self, context: Context, _: serenity::all::Ready) {
        let _ = self.0.send(context);
    }
}

/// Songbird retries by itself; this is its last word.
struct Lost(Arc<AtomicBool>);

#[serenity::async_trait]
impl songbird::EventHandler for Lost {
    async fn act(&self, _: &EventContext<'_>) -> Option<Event> {
        self.0.store(true, Ordering::Release);
        None
    }
}

/// The copy of the output as an endless stream of raw samples.
struct Live {
    reader: tap::Reader,
    /// Bytes of a frame that did not fit the last read.
    left: Vec<u8>,
}

fn live_input(source: &'static Ring, rate: u32) -> Input {
    let live = Live {
        reader: tap::Reader::new(source),
        left: Vec::new(),
    };
    RawAdapter::new(live, rate, 2).into()
}

impl Read for Live {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        if self.left.is_empty() {
            let mut frames = [[0.0; 2]; 1024];
            let most = (out.len() / 8).clamp(1, frames.len());
            let count = self.reader.read(&mut frames[..most]);
            (self.left).extend(
                frames[..count]
                    .as_flattened()
                    .iter()
                    .flat_map(|s| s.to_le_bytes()),
            );
        }
        let count = out.len().min(self.left.len());
        out[..count].copy_from_slice(&self.left[..count]);
        self.left.drain(..count);
        Ok(count)
    }
}

impl Seek for Live {
    fn seek(&mut self, _: SeekFrom) -> std::io::Result<u64> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
}

impl MediaSource for Live {
    fn is_seekable(&self) -> bool {
        false
    }

    fn byte_len(&self) -> Option<u64> {
        None
    }
}

impl HoneydewApp {
    /// Each frame: what the user's browser asks of this Mac's plugins, and how far a recording is.
    /// The plugin of a song that is open here too: a knob turned here since the song was last saved goes along.
    fn as_it_is_here(&self, plugin: &mut crate::song::plugin::PluginRef) {
        for channel in &self.song.channels {
            for module in &channel.rack.modules {
                let here = module.file.plugin.as_deref();
                // The phone knows of nothing newer.
                if here.is_some_and(|h| h.id == plugin.id && h.state == plugin.state) {
                    let mut now = [module.clone()];
                    crate::plugins::store_copy_states(channel.id, &mut now);
                    if let Some(now) = now[0].file.plugin.take() {
                        plugin.state = now.state;
                    }
                    return;
                }
            }
        }
    }

    fn friends_ask(&mut self, ctx: &egui::Context) {
        let mut friends = std::mem::take(&mut self.discord.friends);
        let mut recording = friends.recording() || self.bank_told().is_some();
        for friend in friends.each() {
            let bridge = &friend.bridge;
            for ask in bridge.asked() {
                match ask {
                    Ask::Window { uid, song } => bridge.window(&uid, song),
                    Ask::Sound(song) => bridge.sound(&song),
                    Ask::Plugins => {
                        let mut listed = crate::app::cloud::bank::listed();
                        // Whom they may share with what they record here.
                        listed["owner"] = self.cloud.account().into();
                        listed["records"] = true.into();
                        bridge.answer(listed);
                    }
                    Ask::Categories { .. } => {
                        if let Some(answer) = self.bank_asked(ctx, ask) {
                            bridge.answer(answer);
                        }
                    }
                    Ask::Record { .. } if recording => bridge.answer(serde_json::json!({
                        "refused": "Esa Mac ya está grabando un plugin. Intenta cuando termine."
                    })),
                    Ask::Record { uid, pick } => match bridge.stage.lend(ctx, &uid, pick) {
                        Ok(lent) => {
                            friend.lent = Some(lent);
                            recording = true;
                        }
                        Err(why) => bridge.answer(serde_json::json!({ "refused": why })),
                    },
                    Ask::Got(id) => friend.lent.iter().for_each(|l| l.got(id)),
                    // Their own, never the user's.
                    Ask::Stop => friend.lent.iter().for_each(Lent::stop),
                    _ => {}
                }
            }
        }
        self.discord.friends = friends;
    }

    fn browser_asks(&mut self, ctx: &egui::Context) {
        self.friends_ask(ctx);
        let Some(bridge) = &self.discord.bridge else {
            return;
        };
        let asked = bridge.asked();
        let mut answers = Vec::new();
        for ask in asked {
            if ask == Ask::Plugins {
                self.discord.told = None;
            }
            match (ask, &self.discord.bridge) {
                (Ask::Window { uid, mut song }, Some(bridge)) => {
                    if let Some(song) = &mut song {
                        self.as_it_is_here(song);
                    }
                    bridge.window(&uid, song);
                }
                (Ask::Sound(song), Some(bridge)) => {
                    bridge.sound(&song);
                    // Its song is saved in a moment, and has more to record than the plugin alone: its effects, and
                    // what the library plays of it.
                    self.hear_soon(ctx, 60.);
                }
                // The plugin's window is on the Mac, not where the browser is.
                (Ask::One { .. }, _) => {}
                (Ask::Scan, _) => {
                    let there = crate::plugins::available().into_iter().map(|p| p.uid);
                    self.discord.scan = Some(there.collect());
                    crate::plugins::rescan_folders(&self.settings.plugin_folders, false);
                }
                (ask, _) => answers.extend(self.bank_asked(ctx, ask)),
            }
        }
        if self.discord.scan.is_some() {
            if crate::plugins::scanning() {
                ctx.request_repaint_after(Duration::from_millis(500));
            } else if let Some(before) = self.discord.scan.take() {
                let new: Vec<_> = (crate::plugins::available().into_iter())
                    .filter(|p| !before.contains(&p.uid))
                    .map(|p| {
                        serde_json::json!({ "uid": p.uid, "name": p.name, "format": p.format,
                        "instrument": p.kind == crate::plugins::PluginKind::Instrument })
                    })
                    .collect();
                answers.push(serde_json::json!({ "shelf": { "ready": new } }));
            }
        }
        let now = self.bank_told();
        if self.discord.told.as_ref() != Some(&now) {
            answers.push(serde_json::json!({ "recording": now }));
            self.discord.told = Some(now);
        }
        if let Some(bridge) = &self.discord.bridge {
            answers.into_iter().for_each(|a| bridge.answer(a));
        }
    }

    /// Each frame: the Discord sheet while it is open.
    pub(super) fn discord_ui(&mut self, ctx: &egui::Context) {
        self.browser_asks(ctx);
        #[cfg(target_os = "macos")]
        let paused = self.background.paused();
        #[cfg(not(target_os = "macos"))]
        let paused = false;
        let discord = &mut self.discord;
        if !paused {
            if discord.bridge.is_none() {
                discord.bridge = bridge::Bridge::resume(ctx, &discord.bot);
            }
            discord.friends.resume(ctx, &discord.bot);
        }
        if (lock(&discord.bot.worker).take_if(|w| w.thread.is_finished())).is_some() {
            // It ended by itself: say why.
            discord.open |= matches!(discord.bot.status(), Status::Failed(_));
        }
        if discord.friends.open {
            let sheet = egui::Modal::new("share the Mac".into()).show(ctx, |ui| {
                ui.set_width(380.);
                ui.heading("Compartir mi Mac");
                ui.add_space(8.);
                discord.friends.sheet(ui, &discord.bot);
                ui.add_space(12.);
                ui.button("Cerrar").clicked()
            });
            discord.friends.open = !(sheet.inner || sheet.should_close());
        }
        if discord.phone {
            let sheet = egui::Modal::new("connect the phone".into()).show(ctx, |ui| {
                ui.set_width(380.);
                ui.heading("Conectar mi cel");
                ui.add_space(8.);
                discord.phone_ui(ui);
                ui.add_space(12.);
                ui.button("Cerrar").clicked()
            });
            discord.phone = !(sheet.inner || sheet.should_close());
        }
        if !discord.open {
            return;
        }
        let sheet = egui::Modal::new("discord".into()).show(ctx, |ui| {
            ui.set_width(380.);
            ui.heading("En vivo con amigos");
            ui.add_space(8.);
            discord.bot_ui(ui);
            ui.add_space(12.);
            if ui.button("Cerrar").clicked() {
                discord.open = false;
            }
        });
        if sheet.should_close() {
            discord.open = false;
        }
        if !discord.open {
            discord.typed.clear();
        }
    }
}

impl Discord {
    fn bot_ui(&mut self, ui: &mut egui::Ui) {
        if matches!(self.bot.status(), Status::Off) {
            ui.label("Tus amigos oyen tu studio mientras trabajas, en un canal de voz de Discord.");
            ui.add_space(8.);
        }
        match self.bot.status() {
            Status::Connecting => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Conectando…");
                });
                if ui.button("Cancelar").clicked() {
                    self.bot.stop();
                }
            }
            Status::NoServer(invite) => {
                ui.label("Falta agregar el bot a tu servidor. Ábrelo, elige el servidor y autoriza; aquí sigue solo.");
                if ui.button("Agregar el bot a mi servidor").clicked() {
                    let _ = webbrowser::open(&invite);
                }
            }
            Status::Choose(rooms) => {
                ui.label(match rooms.list.is_empty() {
                    true => rooms.nothing(),
                    false => "¿En qué canal de voz se escucha?".to_owned(),
                });
                egui::ScrollArea::vertical()
                    .max_height(280.)
                    .show(ui, |ui| {
                        for room in rooms.list {
                            let name = match room.people {
                                0 => room.name.clone(),
                                1 => format!("{} (1 persona)", room.name),
                                n => format!("{} ({n} personas)", room.name),
                            };
                            if ui.button(name).clicked() {
                                self.bot.join(room);
                            }
                        }
                    });
                if ui.button("Agregar el bot a otro servidor").clicked() {
                    let _ = webbrowser::open(&rooms.invite);
                }
                if ui.button("Cancelar").clicked() {
                    self.bot.stop();
                }
            }
            Status::Live(air) => {
                ui.label(air.text());
                if air.blocked == Some(Blocked::NoPermission)
                    && ui.button("Darle permiso en el servidor").clicked()
                {
                    let _ = webbrowser::open(&air.invite);
                }
                ui.label("Para que también vean, comparte la ventana de YC Studio desde Discord, sin el sonido.");
                if ui.button("Desconectar").clicked() {
                    self.bot.stop();
                }
            }
            status @ (Status::Off | Status::Failed(_)) => {
                if let Status::Failed(message) = status {
                    ui.label(message);
                    ui.add_space(4.);
                }
                match load_token() {
                    Some(token) => {
                        ui.horizontal(|ui| {
                            if ui.button("Conectar").clicked() {
                                self.bot.start(ui.ctx(), token, &tap::OUTPUT);
                            }
                            if ui.button("Usar otro token").clicked()
                                && let Some(path) = token_path()
                            {
                                let _ = std::fs::remove_file(path);
                                *lock(&self.bot.status) = Status::Off;
                            }
                        });
                    }
                    None => self.token_ui(ui),
                }
            }
        }
    }

    /// A code that joins the studio in a browser, the phone's or another's, to this Mac.
    fn phone_ui(&mut self, ui: &mut egui::Ui) {
        ui.label("Con tu cel conectado abres los plugins de esta Mac y descargas e instalas otros desde donde estés. Es una sola vez por aparato.");
        ui.add_space(8.);
        match self.bridge.as_ref().and_then(bridge::Bridge::code) {
            Some(Ok(code)) => {
                ui.label("En el cel abre YC Studio, toca Conectar mi Mac y escribe este código. Sirve una vez, por 10 minutos.");
                ui.label(egui::RichText::new(code).monospace().size(26.));
            }
            Some(Err(message)) => {
                ui.label(message);
            }
            None => {}
        }
        if ui.button("Mostrar un código").clicked() {
            bridge::Bridge::pair(&mut self.bridge, ui.ctx(), &self.bot);
        }
    }

    fn token_ui(&mut self, ui: &mut egui::Ui) {
        ui.label("Solo la primera vez:");
        ui.label("1. Abre Discord Developers, toca New Application y ponle nombre.");
        ui.label("2. En Bot, toca Reset Token y cópialo.");
        ui.label("3. Pégalo aquí. Se guarda solo en esta Mac; no se lo pases a nadie.");
        if ui.button("Abrir Discord Developers").clicked() {
            let _ = webbrowser::open(DEVELOPERS);
        }
        let field = egui::TextEdit::singleline(&mut self.typed)
            .password(true)
            .hint_text("Token del bot")
            .desired_width(f32::INFINITY);
        let entered = ui.add(field).lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let token = self.typed.trim().to_owned();
        let connect = ui.add_enabled(!token.is_empty(), egui::Button::new("Conectar"));
        if !token.is_empty() && (connect.clicked() || entered) {
            self.typed.clear();
            match store_secret("discord-bot", &token) {
                Ok(()) => self.bot.start(ui.ctx(), token, &tap::OUTPUT),
                Err(_) => {
                    *lock(&self.bot.status) =
                        Status::Failed("No se pudo guardar el token en esta Mac.".into());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn room(channel: u64, people: usize) -> Room {
        Room {
            guild: GuildId::new(1),
            channel: ChannelId::new(channel),
            name: String::new(),
            people,
        }
    }

    #[test]
    fn it_says_why_nobody_hears_it() {
        let mut air = OnAir {
            room: "General".into(),
            blocked: blocked(false, false),
            sounding: true,
            invite: String::new(),
        };
        assert!(air.text().contains("Está saliendo sonido"));
        air.sounding = false;
        assert!(air.text().contains("dale play"));
        air.blocked = blocked(true, true);
        assert!(air.text().contains("silenciado en el servidor"));
        air.blocked = blocked(false, true);
        assert!(air.text().contains("sin permiso de Hablar"));
    }

    /// Discord's answer, with fields and kinds that this app does not know.
    #[test]
    fn the_voice_channels_are_read_whatever_else_comes() {
        let list = serde_json::json!([
            { "id": "11", "type": 0, "name": "general" },
            { "id": "12", "type": 2, "name": "General", "position": -1, "flags": "new", "rtc_region": 7 },
            { "id": "13", "type": 13, "name": "Tarima" },
            { "id": "14", "type": 2 },
            { "id": "15", "type": 99, "name": "?" },
        ]);
        let found: Vec<_> = voice_channels(&list).collect();
        assert_eq!(found, [(ChannelId::new(12), "General".to_owned())]);
        assert_eq!(
            voice_channels(&serde_json::json!({ "message": "no" })).count(),
            0
        );
    }

    #[test]
    fn it_joins_by_itself_only_where_there_is_no_doubt() {
        assert_eq!(only_one_with_people(&[room(1, 0), room(2, 0)]), None);
        let rooms = [room(1, 2), room(2, 0)];
        assert_eq!(only_one_with_people(&rooms), Some(&rooms[0]));
        assert_eq!(only_one_with_people(&[room(1, 2), room(2, 1)]), None);
    }

    /// Songbird opens the live stream and decodes it as endless stereo.
    #[test]
    fn songbird_reads_the_live_copy() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let codecs = songbird::input::codecs::get_codec_registry();
        let probe = songbird::input::codecs::get_probe();
        let mut input = live_input(&tap::OUTPUT, 44_100)
            .make_playable(codecs, probe, runtime.handle())
            .unwrap();
        let parsed = input.parsed_mut().unwrap();
        for _ in 0..50 {
            let packet = parsed.format.next_packet().unwrap();
            let sound = parsed.decoder.decode(&packet).unwrap();
            assert_eq!(sound.spec().rate, 44_100);
            assert_eq!(sound.spec().channels.count(), 2);
        }
    }

    /// Against Discord itself, with a token that is nobody's: the app says so and ends.
    #[test]
    #[ignore = "needs the network"]
    fn a_bad_token_says_so() {
        let discord = Discord::default();
        discord.bot.start(
            &egui::Context::default(),
            "MTIz.abc.def".into(),
            &tap::OUTPUT,
        );
        let start = Instant::now();
        while discord.bot.busy() {
            assert!(start.elapsed() < Duration::from_secs(30));
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(discord.bot.status(), Status::Failed(BAD_TOKEN.into()));
    }
}
