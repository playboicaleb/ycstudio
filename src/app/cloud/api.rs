//! The native client uses the same session cookie, sound manifest and decimal chunk size as yc-lib.js.
use reqwest::blocking::{Client, RequestBuilder, Response};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
/// The cloud library's API; a build with `YC_API` set (`http://127.0.0.1:8788/api`) tries another one.
const BASE: &str = match option_env!("YC_API") {
    Some(base) => base,
    None => "https://ycstudio.pages.dev/api",
};
/// The library's own page, whose Beats and Solicitudes the Mac app shows.
pub(super) fn site() -> &'static str {
    BASE.trim_end_matches("/api")
}
const PART: usize = 1_000_000;
const LIMIT: usize = 64 << 20;
/// Sounds of a song that come at the same time.
const AT_ONCE: usize = 8;
/// The most that the sounds of opened songs take on the disk, in bytes: past it the oldest go.
pub(super) const KEPT: u64 = 1 << 30;
/// Of the song that is opening: the sounds that are here, and all of them.
pub(super) static OPENING: [AtomicUsize; 2] = [AtomicUsize::new(0), AtomicUsize::new(0)];

/// A signed-in client: every request carries the session cookie, and the user's own Google Drive for when the cloud's
/// database is away (`cloud/functions/_songs.js`). [`Api::kept`] gives both back so that the next launch can
/// [`Api::resume`] without asking for the password again.
#[derive(Clone)]
pub(super) struct Api {
    client: Client,
    /// Empty for someone who came in with their Drive alone.
    token: String,
    pass: Option<String>,
}

/// A recording the account has, and what it is the sound of ([`crate::song::capture::key`]).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Recording {
    pub name: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub states: Option<String>,
    preset_hash: Option<String>,
}

/// A version of a song, for the app to make its audio ([`Api::next_unheard`]).
pub(super) struct Unheard {
    pub id: String,
    pub name: String,
    pub version: String,
    /// The one that the browser made.
    pub audio: Option<String>,
    /// The audio is the app's already: only the presets are left to record.
    pub heard: bool,
}
pub(super) struct Next {
    pub of: Unheard,
    pub project: Vec<u8>,
    pub files: Vec<crate::zip::Entry>,
}

/// An answer that is an error.
#[derive(Debug)]
struct Refused(u16, String);
impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.1.is_empty() {
            true => write!(f, "Error {}", self.0),
            false => f.write_str(&self.1),
        }
    }
}
impl std::error::Error for Refused {}
#[derive(Clone, Deserialize)]
pub(super) struct Item {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub updated: i64,
    #[serde(default)]
    pub owner: Option<String>,
    #[serde(default)]
    pub hash: Option<String>,
}
#[derive(Deserialize)]
pub(super) struct Library {
    #[serde(default)]
    pub folders: Vec<Item>,
    #[serde(default)]
    pub songs: Vec<Item>,
    #[serde(default)]
    pub sounds: Vec<Item>,
    #[serde(default)]
    pub path: Vec<Item>,
    /// The songs of the user's Drive: the cloud is away.
    #[serde(skip)]
    pub drive: bool,
}
#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
struct Sound {
    path: String,
    hash: String,
}
#[derive(Clone, Deserialize, serde::Serialize)]
pub(super) struct SongInfo {
    pub id: String,
    pub name: String,
    ext: String,
    size: usize,
    pub updated: i64,
    pub access: String,
    sounds: Vec<Sound>,
    #[serde(default)]
    owner: Option<String>,
    /// Who changed it last.
    #[serde(default)]
    by: Option<String>,
    /// It was opened from the Drive or saved there, and the cloud does not have that yet.
    #[serde(default)]
    pub drive: Option<Visit>,
}
impl SongInfo {
    /// Whether the user, whose song it is, was the last to change it.
    fn mine(&self) -> bool {
        self.access == "own" && (self.by.is_none() || self.by == self.owner)
    }
}
/// What the saves in the Drive go on from: `base` is the version the cloud had and the last one saved there.
#[derive(Clone, Deserialize, Serialize)]
pub(super) struct Visit {
    by: String,
    base: String,
    fresh: bool,
    /// Sounds of the song that could not be brought: it keeps them.
    lost: Vec<Sound>,
}
/// A song as its Drive has it.
#[derive(Deserialize)]
struct DriveSong {
    id: String,
    name: String,
    ext: String,
    size: usize,
    updated: i64,
    file: String,
    sounds: Vec<DriveSound>,
    by: Option<String>,
    base: String,
    fresh: bool,
}
#[derive(Clone, Deserialize, Serialize)]
struct DriveSound {
    path: String,
    hash: String,
    size: usize,
    files: Vec<String>,
}
#[derive(Deserialize)]
struct Meta {
    song: SongInfo,
}
/// The Plugins tab: recorded instruments, and what friends ask for.
#[derive(Deserialize)]
pub(super) struct Plugins {
    pub plugins: Vec<Plugin>,
    pub requests: Vec<Request>,
}
#[derive(Deserialize)]
pub(super) struct Plugin {
    pub name: String,
    pub source: String,
    pub percent: Option<u8>,
    pub measured: Option<String>,
    pub owner: String,
}
#[derive(Clone, Deserialize)]
pub(super) struct Request {
    pub id: String,
    pub plugin: String,
    pub note: String,
    pub username: String,
    /// 1 for one made to this user, 0 for one of theirs.
    pub received: u8,
}
pub(super) type Sounds = BTreeMap<String, Vec<u8>>;

fn send(mut req: RequestBuilder) -> Result<Response> {
    let mut waits = [1, 3].into_iter();
    let response = loop {
        let again = req.try_clone().zip(waits.next());
        let (client, built) = req.build_split();
        let built = built?;
        // What makes something new is not asked for twice.
        let posts = built.method() == reqwest::Method::POST;
        let response = client.execute(built)?;
        let json = (response.headers().get(reqwest::header::CONTENT_TYPE))
            .is_some_and(|t| t.to_str().is_ok_and(|t| t.contains("json")));
        match again {
            // Cut half way by the server, without words of its own: the cloud is not away.
            Some((again, wait)) if response.status().is_server_error() && !json && !posts => {
                std::thread::sleep(Duration::from_secs(wait));
                req = again;
            }
            _ => break response,
        }
    };
    if !response.status().is_success() {
        let status = response.status();
        let error = response.json::<serde_json::Value>().unwrap_or_default();
        let error = error["error"].as_str().unwrap_or("").to_owned();
        return Err(Refused(status.as_u16(), error).into());
    }
    Ok(response)
}

fn read_exact_size(response: Response, size: usize) -> Result<Vec<u8>> {
    if size > LIMIT {
        return Err("El archivo supera el límite del servidor".into());
    }
    let mut data = Vec::new();
    response.take(size as u64 + 1).read_to_end(&mut data)?;
    if data.len() != size {
        return Err("Descarga incompleta".into());
    }
    Ok(data)
}

fn digest(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}

/// `N` random bytes, in hex.
fn random<const N: usize>() -> Result<String> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(|e| e.to_string())?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

impl Api {
    fn new(token: String, pass: Option<String>) -> Result<Self> {
        let mut headers = reqwest::header::HeaderMap::new();
        let mut cookies = Vec::new();
        if !token.is_empty() {
            cookies.push(format!("yc_session={token}"));
        }
        cookies.extend(pass.as_ref().map(|pass| format!("yc_drive={pass}")));
        if !cookies.is_empty() {
            let mut cookie = reqwest::header::HeaderValue::from_str(&cookies.join("; "))?;
            cookie.set_sensitive(true);
            headers.insert(reqwest::header::COOKIE, cookie);
        }
        let client = Client::builder()
            .default_headers(headers)
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(120))
            .build()?;
        Ok(Self {
            client,
            token,
            pass,
        })
    }

    fn valid_token(token: &str) -> bool {
        token.len() == 64 && token.bytes().all(|b| b.is_ascii_hexdigit())
    }

    /// The value of the cookie `name` that `response` sets.
    fn cookie(response: &Response, name: &str) -> Option<String> {
        (response
            .headers()
            .get_all(reqwest::header::SET_COOKIE)
            .iter())
        .filter_map(|v| v.to_str().ok())
        .find_map(|v| v.strip_prefix(name)?.strip_prefix('='))
        .and_then(|v| v.split(';').next())
        .filter(|v| !v.is_empty())
        .map(str::to_owned)
    }

    pub fn login(name: String, password: String) -> Result<Self> {
        let response = send(
            Self::new(String::new(), None)?
                .client
                .post(format!("{BASE}/login"))
                .json(&json!({"username":name,"password":password})),
        )?;
        let token = Self::cookie(&response, "yc_session")
            .filter(|t| Self::valid_token(t))
            .ok_or("El servidor no devolvió una sesión")?;
        let api = Self::new(token, None)?;
        // With the way to their Drive, for when the cloud is away.
        Ok(match api.me() {
            Ok(Some((api, _))) => api,
            _ => api,
        })
    }

    /// Whose the session is, with a new pass to their Drive when the server gives one; `None` once it expired or was
    /// closed.
    fn me(&self) -> Result<Option<(Self, String)>> {
        let response = send(self.client.get(format!("{BASE}/me")))?;
        let pass = Self::cookie(&response, "yc_drive");
        let me: serde_json::Value = response.json()?;
        let Some(name) = me["user"]["username"].as_str() else {
            return Ok(None);
        };
        let api = match pass {
            Some(pass) => Self::new(self.token.clone(), Some(pass))?,
            None => self.clone(),
        };
        Ok(Some((api, name.to_owned())))
    }

    /// The same by the Drive alone.
    fn drive_me(&self) -> Result<String> {
        let me: serde_json::Value = send(self.client.get(format!("{BASE}/away/me")))?.json()?;
        Ok((me["user"]["username"].as_str())
            .filter(|name| !name.is_empty())
            .unwrap_or("Mi Drive")
            .to_owned())
    }

    /// The account of what [`Api::kept`] gave, or `None` once its session expired or was closed. With the cloud away
    /// it is its Drive's.
    pub fn resume(kept: String) -> Result<Option<(Self, String)>> {
        let mut parts = kept.split('\n').map(str::trim);
        let token = parts.next().unwrap_or_default().to_owned();
        let pass = parts.next().filter(|p| !p.is_empty()).map(str::to_owned);
        if !(Self::valid_token(&token) || token.is_empty() && pass.is_some()) {
            return Ok(None);
        }
        let api = Self::new(token, pass)?;
        let found = match api.token.is_empty() {
            true => Ok(None),
            false => api.me(),
        };
        match found {
            Ok(Some(found)) => Ok(Some(found)),
            Err(error) if !api.is_away(error.as_ref()) => Err(error),
            Err(error) => match api.drive_me() {
                Ok(name) => Ok(Some((api, name))),
                Err(_) => Err(error),
            },
            Ok(None) => Ok((api.drive_me().ok()).map(|name| (api, name))),
        }
    }

    /// Signs in with the user's Google Drive in their browser, which `open` shows the page of; the answer comes back to
    /// this computer. The session of `kept` stays, for when the cloud is back.
    pub fn by_drive(kept: Option<String>, open: impl FnOnce(String)) -> Result<(Self, String)> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        listener.set_nonblocking(true)?;
        let secret = random::<16>()?;
        let port = listener.local_addr()?.port();
        open(format!("{BASE}/google/connect?app={port}.{secret}"));
        let until = Instant::now() + Duration::from_secs(300);
        while Instant::now() < until {
            let Ok((mut stream, _)) = listener.accept() else {
                std::thread::sleep(Duration::from_millis(100));
                continue;
            };
            stream.set_nonblocking(false)?;
            stream.set_read_timeout(Some(Duration::from_secs(5)))?;
            let mut line = String::new();
            // A browser may open a connection that it says nothing on, or ask for an icon.
            let asked = BufReader::new((&stream).take(8192)).read_line(&mut line);
            let path = line.split(' ').nth(1).unwrap_or_default();
            let url = reqwest::Url::parse(&format!("http://127.0.0.1{path}"));
            let ours = url.ok().filter(|u| u.path() == format!("/{secret}"));
            let (Ok(_), Some(url)) = (asked, ours) else {
                let _ = stream.write_all(
                    b"HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
                );
                continue;
            };
            let said = |name: &str| {
                (url.query_pairs().find(|(k, _)| k == name)).map(|(_, v)| v.into_owned())
            };
            let pass =
                said("pass").filter(|p| p.bytes().all(|b| b.is_ascii_graphic() && b != b';'));
            let text = match pass {
                Some(_) => "Listo. Vuelve a YC Studio.",
                None => "No se conectó tu Drive. Vuelve a YC Studio.",
            };
            let page = format!(
                "<!doctype html><meta charset=utf-8><title>YC Studio</title><body style=\"font:20px system-ui;text-align:center;margin-top:30vh\">{text}"
            );
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\ncontent-type: text/html; charset=utf-8\r\ncache-control: no-store\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{page}",
                page.len()
            );
            let _ = stream.flush();
            let Some(pass) = pass else {
                return Err(match said("why").as_deref() {
                    Some("none") => "Ese Google Drive no tiene nada de YC Studio. Entra con el que conectaste antes.",
                    Some("scope") => "Faltó marcar el permiso de Drive. Inténtalo otra vez y marca la casilla.",
                    _ => "No se conectó tu Drive. Inténtalo otra vez.",
                }
                .into());
            };
            let token = (kept.as_deref().and_then(|k| k.split('\n').next()))
                .map(str::trim)
                .filter(|t| Self::valid_token(t))
                .unwrap_or_default();
            let api = Self::new(token.to_owned(), Some(pass))?;
            let name = api.drive_me()?;
            return Ok((api, name));
        }
        Err("Se acabó el tiempo para entrar con Google. Inténtalo otra vez.".into())
    }

    /// Whether `error` says that the cloud is away and the user's Drive may do instead.
    fn is_away(&self, error: &(dyn std::error::Error + Send + Sync + 'static)) -> bool {
        self.pass.is_some()
            && match error.downcast_ref::<Refused>() {
                Some(Refused(status, _)) => {
                    *status >= 500 || (*status == 401 && self.token.is_empty())
                }
                None => error.is::<reqwest::Error>(),
            }
    }

    /// What `cloud` answers, or `drive` while the cloud is away.
    fn either<T>(
        &self,
        cloud: impl FnOnce() -> Result<T>,
        drive: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        match cloud() {
            Err(error) if self.is_away(error.as_ref()) => {
                drive().map_err(|why| format!("{error}. En tu Drive: {why}").into())
            }
            answer => answer,
        }
    }

    /// Takes into the cloud what was saved in the Drive, and copies there the songs it lacks. For a thread of its own.
    pub fn catch_up(&self) {
        #[derive(Deserialize)]
        struct Left {
            left: usize,
        }
        let (mut last, mut misses) = (usize::MAX, 0);
        while last > 0 && misses < 2 {
            let asked = send(self.client.post(format!("{BASE}/drive-songs")))
                .and_then(|r| Ok(r.json::<Left>()?));
            let Ok(Left { left }) = asked else { return };
            misses = if left < last { 0 } else { misses + 1 };
            last = left;
        }
    }

    pub fn create_folder(&self, name: &str, parent: &str) -> Result<()> {
        let parent = (!parent.is_empty() && parent != "shared").then_some(parent);
        send(
            self.client
                .post(format!("{BASE}/folders"))
                .json(&json!({"name":name,"parent":parent})),
        )?;
        Ok(())
    }

    /// The session, for the page inside the app (`pane.rs`).
    #[cfg(target_os = "macos")]
    pub fn token(&self) -> &str {
        &self.token
    }

    /// What the next launch goes on with ([`Api::resume`]).
    pub fn kept(&self) -> String {
        format!("{}\n{}", self.token, self.pass.as_deref().unwrap_or(""))
    }

    /// Whether they came in with their Drive alone: with the cloud back, the password is still to be typed.
    pub fn drive_only(&self) -> bool {
        self.token.is_empty()
    }

    /// The Sonidos tab: `folder` empty for the top, `shared` for what others share.
    pub fn sounds(&self, folder: &str) -> Result<Library> {
        Ok(send(
            self.client
                .get(format!("{BASE}/sounds"))
                .query(&[("folder", folder)]),
        )?
        .json()?)
    }

    /// Every sound the user can use, by path in the library, and its hash.
    pub fn all_sounds(&self) -> Result<Vec<(String, String)>> {
        #[derive(Deserialize)]
        struct All {
            sounds: Vec<Sound>,
        }
        let all: All = send(self.client.get(format!("{BASE}/sounds/all")))?.json()?;
        Ok(all.sounds.into_iter().map(|s| (s.path, s.hash)).collect())
    }

    /// A sound's audio, checked against its hash.
    pub fn sound(&self, hash: &str) -> Result<Vec<u8>> {
        self.download_blob(hash)
    }

    pub fn logout(&self) -> Result<()> {
        if self.token.is_empty() {
            return Ok(());
        }
        send(self.client.post(format!("{BASE}/logout")))?;
        Ok(())
    }

    pub fn library(&self, folder: &str) -> Result<Library> {
        self.either(|| self.cloud_library(folder), || self.drive_library())
    }

    fn drive_library(&self) -> Result<Library> {
        let mut list: Library = send(self.client.get(format!("{BASE}/away/songs")))?.json()?;
        list.drive = true;
        Ok(list)
    }

    fn cloud_library(&self, folder: &str) -> Result<Library> {
        Ok(send(
            self.client
                .get(format!("{BASE}/library"))
                .query(&[("folder", folder)]),
        )?
        .json()?)
    }

    /// How many things shared with the user wait for their yes.
    pub fn asked(&self) -> Result<usize> {
        #[derive(Deserialize)]
        struct Waiting {
            requests: Vec<serde::de::IgnoredAny>,
        }
        let waiting: Waiting = send(self.client.get(format!("{BASE}/requests")))?.json()?;
        Ok(waiting.requests.len())
    }

    fn song(&self, id: &str) -> Result<SongInfo> {
        if id.is_empty() || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
            return Err("Identificador de canción no válido".into());
        }
        Ok(send(self.client.get(format!("{BASE}/songs/{id}")))?
            .json::<Meta>()?
            .song)
    }

    fn download_blob(&self, hash: &str) -> Result<Vec<u8>> {
        if hash.len() != 64 || !hash.bytes().all(|c| c.is_ascii_hexdigit()) {
            return Err("Hash no válido".into());
        }
        #[derive(Deserialize)]
        struct Info {
            size: usize,
            parts: usize,
        }
        let url = format!("{BASE}/blobs/{hash}");
        let Info { size, parts } = send(self.client.get(format!("{url}/info")))?.json()?;
        if size > LIMIT || parts != size.div_ceil(PART).max(1) {
            return Err("Tamaño de sonido no válido".into());
        }
        let mut bytes = Vec::with_capacity(size);
        for idx in 0..parts {
            let part = if parts == 1 {
                url.clone()
            } else {
                format!("{url}/{idx}")
            };
            bytes.extend(read_exact_size(
                send(self.client.get(part))?,
                (size - bytes.len()).min(PART),
            )?);
        }
        if digest(&bytes) != hash {
            return Err("El sonido descargado no coincide con su hash".into());
        }
        Ok(bytes)
    }

    /// The key of the room of those who have the song `id` open.
    pub fn room(&self, id: &str) -> Result<String> {
        #[derive(Deserialize)]
        struct Found {
            room: String,
        }
        let found: Found = send(self.client.get(format!("{BASE}/songs/{id}/room")))?.json()?;
        Ok(found.room)
    }

    /// A file of a song edited together, in the cloud under the hash given back.
    pub fn share_sound(&self, path: &str, bytes: Vec<u8>) -> Result<String> {
        let sounds = Sounds::from([(path.to_owned(), bytes)]);
        let sent = self.upload_sounds(&sounds)?;
        Ok(sent.into_iter().next().ok_or("Sin sonido")?.hash)
    }

    pub fn open(&self, id: &str) -> Result<(SongInfo, String, Vec<u8>)> {
        self.either(|| self.cloud_open(id), || self.drive_open(id))
    }

    fn drive_song(&self, id: &str) -> Result<DriveSong> {
        #[derive(Deserialize)]
        struct Found {
            song: DriveSong,
        }
        Ok(send(self.client.get(format!("{BASE}/away/songs/{id}")))?
            .json::<Found>()?
            .song)
    }

    fn drive_file(&self, id: &str) -> Result<Vec<u8>> {
        let mut data = Vec::new();
        send(self.client.get(format!("{BASE}/away/files/{id}")))?
            .take(LIMIT as u64 + 1)
            .read_to_end(&mut data)?;
        Ok(data)
    }

    fn drive_open(&self, id: &str) -> Result<(SongInfo, String, Vec<u8>)> {
        if id.is_empty() || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
            return Err("Identificador de canción no válido".into());
        }
        let found = self.drive_song(id)?;
        let data = self.drive_file(&found.file)?;
        if data.len() != found.size {
            return Err("Descarga incompleta".into());
        }
        let (mut sounds, mut lost) = (Vec::new(), Vec::new());
        for sound in found.sounds {
            let (path, hash) = (sound.path, sound.hash);
            // As the cloud's: a sound that came from a Drive link in parts is not named by its content.
            let bytes = (sound.files.iter())
                .map(|file| self.drive_file(file))
                .collect::<Result<Vec<_>>>()
                .map(|parts| parts.concat());
            match bytes {
                Ok(bytes) if !sound.files.is_empty() && bytes.len() == sound.size => {
                    sounds.push((Sound { path, hash }, bytes));
                }
                _ => lost.push(Sound { path, hash }),
            }
        }
        let song = SongInfo {
            id: found.id,
            name: found.name,
            ext: found.ext,
            size: found.size,
            updated: found.updated,
            access: "own".into(),
            sounds: sounds.iter().map(|(sound, _)| sound.clone()).collect(),
            owner: None,
            by: None,
            drive: Some(Visit {
                by: found.by.map_or_else(random::<16>, Ok)?,
                base: found.base,
                fresh: found.fresh,
                lost,
            }),
        };
        let mut sounds = sounds.into_iter();
        Self::packed(song, data, |_| {
            Ok(sounds.next().map(|(_, bytes)| bytes).unwrap_or_default())
        })
    }

    fn cloud_open(&self, id: &str) -> Result<(SongInfo, String, Vec<u8>)> {
        let mut song = self.song(id)?;
        // What a browser saved in the user's Drive with the cloud away comes in first; without it the song opens as it is.
        let back = (self.client.post(format!("{BASE}/drive-songs")))
            .query(&[("song", id)])
            .timeout(Duration::from_secs(10));
        if send(back).is_ok() {
            song = self.song(id)?;
        }
        if song.size == 0 && song.access != "read" {
            let name = song.name.clone();
            return Ok((song, name, Vec::new()));
        }
        if song.size == 0 || !matches!(song.ext.as_str(), "flm" | "zip" | "flp" | "mid") {
            return Err("Esta canción no contiene un proyecto compatible".into());
        }
        let data = read_exact_size(
            send(self.client.get(format!("{BASE}/songs/{id}/file")))?,
            song.size,
        )?;
        let mut sounds = self.sounds_of(&song, super::sounds_path().as_deref())?;
        let shared = song.sounds.len() != sounds.len();
        Self::packed(song, data, |hash| {
            let found = match shared {
                true => sounds.get(hash).cloned(),
                false => sounds.remove(hash),
            };
            found.ok_or_else(|| "Falta un sonido".into())
        })
    }

    /// The sounds of `song` by their hash, [`AT_ONCE`] at a time. Each stays in `dir`, so that the next time it is here.
    fn sounds_of(&self, song: &SongInfo, dir: Option<&Path>) -> Result<BTreeMap<String, Vec<u8>>> {
        let wanted: BTreeSet<&str> = song.sounds.iter().map(|s| s.hash.as_str()).collect();
        OPENING[0].store(0, Ordering::Relaxed);
        OPENING[1].store(wanted.len(), Ordering::Relaxed);
        let left = Mutex::new(wanted.into_iter());
        let found = Mutex::new(Ok(BTreeMap::new()));
        std::thread::scope(|scope| {
            for _ in 0..AT_ONCE {
                scope.spawn(|| {
                    loop {
                        let next = left.lock().unwrap_or_else(|e| e.into_inner()).next();
                        let Some(hash) = next else { return };
                        let sound = self.kept_sound(hash, dir);
                        let mut found = found.lock().unwrap_or_else(|e| e.into_inner());
                        let Ok(sounds) = found.as_mut() else { return };
                        match sound {
                            Ok(bytes) => {
                                sounds.insert(hash.to_owned(), bytes);
                            }
                            Err(err) => {
                                *found = Err(err);
                                return;
                            }
                        }
                        OPENING[0].fetch_add(1, Ordering::Relaxed);
                    }
                });
            }
        });
        OPENING[1].store(0, Ordering::Relaxed);
        if let Some(dir) = dir {
            prune(dir, KEPT);
        }
        found.into_inner().unwrap_or_else(|e| e.into_inner())
    }

    /// The sound `hash` from `dir` when it is there whole, else from the cloud and then there too.
    fn kept_sound(&self, hash: &str, dir: Option<&Path>) -> Result<Vec<u8>> {
        // A hash names the file: nothing else does.
        let plain = hash.len() == 64 && hash.bytes().all(|c| c.is_ascii_hexdigit());
        let path: Option<PathBuf> = dir.filter(|_| plain).map(|dir| dir.join(hash));
        if let Some(bytes) = path.as_ref().and_then(|p| std::fs::read(p).ok())
            && digest(&bytes) == hash
        {
            return Ok(bytes);
        }
        // One that fails on the way is asked for once more.
        let bytes = (self.download_blob(hash)).or_else(|_| self.download_blob(hash))?;
        if let (Some(path), Some(dir)) = (path, dir) {
            // Whole or not at all; without it the song opens all the same.
            let part = path.with_extension("part");
            let _ = std::fs::create_dir_all(dir)
                .and_then(|()| std::fs::write(&part, &bytes))
                .and_then(|()| std::fs::rename(&part, &path));
        }
        Ok(bytes)
    }

    /// A song's project `data` with its sounds, as the editor opens them.
    fn packed(
        song: SongInfo,
        data: Vec<u8>,
        mut sound_of: impl FnMut(&str) -> Result<Vec<u8>>,
    ) -> Result<(SongInfo, String, Vec<u8>)> {
        let name = format!("{}.{}", song.name, song.ext);
        if name.contains(['/', '\\']) || crate::zip::clean(&name)?.as_deref() != Some(&name) {
            return Err("Nombre de proyecto no válido".into());
        }
        if song.ext == "zip" || song.sounds.is_empty() {
            return Ok((song, name, data));
        }
        let mut total = data.len() as u64;
        let mut entries = vec![(name, data)];
        let prefix = format!("Unzipped songs/{}/", song.name);
        let mut seen = HashSet::from([entries[0].0.to_lowercase()]);
        for sound in &song.sounds {
            let path = sound.path.strip_prefix(&prefix).unwrap_or(&sound.path);
            if crate::zip::clean(path)?.as_deref() != Some(path)
                || !seen.insert(path.to_lowercase())
            {
                return Err("Ruta de sonido no válida o repetida".into());
            }
            let data = sound_of(&sound.hash)?;
            total += data.len() as u64;
            if total > crate::project_files::MAX_FILE_BYTES {
                return Err("Proyecto demasiado grande".into());
            }
            entries.push((path.to_owned(), data));
        }
        let name = format!("{}.zip", song.name);
        Ok((song, name, crate::zip::write(&entries)?))
    }

    fn upload_sounds(&self, sounds: &Sounds) -> Result<Vec<Sound>> {
        let mut manifest = Vec::new();
        let mut blobs = BTreeMap::new();
        for (path, data) in sounds {
            if data.len() > LIMIT {
                return Err(format!("Sonido demasiado grande: {path}").into());
            }
            let hash = digest(data);
            manifest.push(Sound {
                path: path.clone(),
                hash: hash.clone(),
            });
            blobs.insert(hash, data);
        }
        if manifest.len() > 2000 || manifest.iter().any(|s| s.path.len() > 500) {
            return Err("El manifiesto supera el límite del servidor".into());
        }
        #[derive(Deserialize)]
        struct Missing {
            missing: Vec<String>,
        }
        let missing: Missing = send(
            self.client
                .post(format!("{BASE}/blobs/missing"))
                .json(&json!({"hashes":blobs.keys().collect::<Vec<_>>()})),
        )?
        .json()?;
        for hash in missing.missing {
            let data = blobs.remove(&hash).ok_or("Hash inesperado")?;
            let url = format!("{BASE}/blobs/{hash}");
            if data.len() <= PART {
                send(self.client.put(url).body(data.clone()))?;
            } else {
                for (idx, part) in data.chunks(PART).enumerate() {
                    send(
                        self.client
                            .put(format!("{url}/{idx}"))
                            .header("x-part-sha256", digest(part))
                            .body(part.to_vec()),
                    )?;
                }
                send(
                    self.client
                        .post(format!("{url}/done"))
                        .json(&json!({"size":data.len(),"parts":data.len().div_ceil(PART)})),
                )?;
            }
        }
        Ok(manifest)
    }

    /// The Plugins tab, once the friends who may see it have this computer's list of instruments (`installed`: name and
    /// maker, nothing else of them).
    pub fn plugins(&self, installed: &[(String, String)]) -> Result<Plugins> {
        let list: Vec<_> = (installed.iter())
            .map(|(name, vendor)| json!({"name":name,"vendor":vendor}))
            .collect();
        send(
            self.client
                .put(format!("{BASE}/plugins/pc"))
                .json(&json!({"plugins":list})),
        )?;
        Ok(send(self.client.get(format!("{BASE}/plugins")))?.json()?)
    }

    /// Keeps a recorded instrument, private until it is shared; one made for a request is its friend's too.
    pub fn save_plugin(&self, plugin: super::Captured) -> Result<()> {
        let files = self.upload_sounds(&plugin.files.into_iter().collect())?;
        send(self.client.post(format!("{BASE}/plugins")).json(&json!({
            "name":plugin.name, "source":plugin.source, "files":files,
            "percent":plugin.alike.map(|a| a.percent), "measured":plugin.alike.map(|a| a.measured),
            "request":plugin.request, "category":plugin.category,
            "identity":plugin.identity, "itself":plugin.itself, "state":plugin.key,
        })))?;
        Ok(())
    }

    /// The recording `name` of the plugin `source` is the sound of `key` too.
    pub fn same_recording(
        &self,
        source: &str,
        identity: Option<&str>,
        name: &str,
        key: &str,
    ) -> Result<()> {
        let said = json!({"source":source,"identity":identity,"name":name,"state":key});
        send(self.client.put(format!("{BASE}/plugins/state")).json(&said)).map(drop)
    }

    /// The recordings the account has: of which plugin, their names and what each is the sound of.
    pub fn recordings(&self) -> Result<Vec<Recording>> {
        #[derive(Deserialize)]
        struct All {
            plugins: Vec<Recording>,
        }
        let all: All = send(self.client.get(format!("{BASE}/plugins")))?.json()?;
        Ok((all.plugins.into_iter())
            .filter(|p| p.preset_hash.is_none())
            .collect())
    }

    /// The category and name of the recorded presets that the account has of the plugin `source`, or of its identifier.
    pub fn presets_of(&self, source: &str, identity: &str) -> Result<Vec<(String, String)>> {
        let answer: serde_json::Value = send(self.client.get(format!("{BASE}/plugins")))?.json()?;
        let list = answer["plugins"].as_array().ok_or("Respuesta no válida")?;
        let text = |v: &serde_json::Value| v.as_str().map(str::to_owned);
        let theirs = |p: &&serde_json::Value| {
            p["presetHash"].is_null()
                && (p["identity"] == identity
                    || (p["source"].as_str())
                        .is_some_and(|s| crate::plugins::cloud::one(s, source)))
        };
        Ok((list.iter().filter(theirs))
            .filter_map(|p| Some((text(&p["category"])?, text(&p["name"])?)))
            .collect())
    }

    /// The presets of the plugin `source` that were left out and the user asked for since: their categories and names.
    pub fn wanted_presets(&self, source: &str) -> Result<Vec<(String, String)>> {
        let url = format!("{BASE}/plugins/skipped");
        let answer: serde_json::Value =
            send(self.client.get(url).query(&[("source", source)]))?.json()?;
        let text = |v: &serde_json::Value| v.as_str().unwrap_or_default().to_owned();
        Ok((answer["skipped"].as_array().into_iter().flatten())
            .filter(|p| p["wanted"].as_i64() == Some(1) || p["wanted"] == true)
            .map(|p| (text(&p["category"]), text(&p["name"])))
            .collect())
    }

    /// Tells the account which presets of `source` were left out, each its category, name and why.
    pub fn left_out(&self, source: &str, presets: &[[String; 3]]) -> Result<()> {
        for part in presets.chunks(1000) {
            let list: Vec<_> = (part.iter())
                .map(|[category, name, reason]| {
                    json!({"category":category,"name":name,"reason":reason})
                })
                .collect();
            send(
                (self.client.post(format!("{BASE}/plugins/skipped")))
                    .json(&json!({"source":source,"skipped":list})),
            )?;
        }
        Ok(())
    }

    /// Deletes the user's own preset `name` of `plugin`; one that is not there is no error.
    pub fn delete_plugin(&self, plugin: &str, name: &str) -> Result<()> {
        send(
            (self.client.delete(format!("{BASE}/plugins")))
                .json(&json!({"source":plugin,"name":name})),
        )?;
        Ok(())
    }

    pub fn decline(&self, request: &str) -> Result<()> {
        send(
            self.client
                .delete(format!("{BASE}/plugins/requests/{request}")),
        )?;
        Ok(())
    }

    /// `lived`: others have had the song open too, and it is as of this change of theirs (`x-live`), or empty for one
    /// made after they left. What they saved meanwhile is in it.
    pub fn save(
        &self,
        target: Option<SongInfo>,
        folder: String,
        name: String,
        data: Vec<u8>,
        sounds: Sounds,
        lived: Option<&str>,
    ) -> Result<SongInfo> {
        if data.is_empty() || data.len() > LIMIT {
            return Err("Tamaño de proyecto no válido".into());
        }
        self.either(
            || self.cloud_save(target.clone(), &folder, &name, &data, &sounds, lived),
            || self.drive_save(target.clone(), &folder, &name, &data, &sounds),
        )
    }

    /// What changed in the song `id` since its last version becomes one.
    pub fn keep_version(&self, id: &str) -> Result<()> {
        let url = format!("{BASE}/songs/{id}/versions");
        let mut tries = 0;
        loop {
            // Without it the song counts as closed without leaving it, so a stumble of the cloud is not the last word.
            match send(self.client.post(&url).json(&json!({}))) {
                Err(_) if tries < 2 => tries += 1,
                done => return done.map(drop),
            }
            std::thread::sleep(Duration::from_secs(2));
        }
    }

    /// The next song whose newest version has no audio made by this app, but those in `not`, with all it plays.
    pub fn next_unheard(&self, not: &BTreeSet<String>) -> Result<Option<Next>> {
        #[derive(Deserialize)]
        struct Listed {
            id: String,
            name: String,
            version: Option<String>,
            audio: Option<String>,
            heard: Option<i64>,
        }
        #[derive(Deserialize)]
        struct All {
            songs: Vec<Listed>,
        }
        #[derive(Deserialize)]
        struct Made {
            id: Option<String>,
        }
        #[derive(Deserialize)]
        struct Version {
            sounds: Vec<Sound>,
        }
        #[derive(Deserialize)]
        struct One {
            version: Version,
        }
        let all: All = send(self.client.get(format!("{BASE}/unheard?mac=2")))?.json()?;
        for song in all.songs {
            let url = format!("{BASE}/songs/{}/versions", song.id);
            let version = match song.version {
                Some(version) => version,
                // From before there were versions.
                None => {
                    let made = self.client.post(&url).json(&json!({"first": true}));
                    let Some(id) = send(made)?.json::<Made>()?.id else {
                        continue;
                    };
                    id
                }
            };
            if not.contains(&version) {
                continue;
            }
            let One { version: about } =
                send(self.client.get(format!("{url}/{version}")))?.json()?;
            let mut project = Vec::new();
            send(self.client.get(format!("{url}/{version}/file")))?
                .take(LIMIT as u64)
                .read_to_end(&mut project)?;
            let dir = super::sounds_path();
            let files = (about.sounds.into_iter())
                .map(|s| {
                    let data = self.kept_sound(&s.hash, dir.as_deref())?;
                    Ok(crate::zip::Entry { path: s.path, data })
                })
                .collect::<Result<_>>()?;
            let of = Unheard {
                id: song.id,
                name: song.name,
                version,
                audio: song.audio,
                heard: song.heard.is_some(),
            };
            return Ok(Some(Next { of, project, files }));
        }
        Ok(None)
    }

    /// The audio of a song's version, made by this app; without it, all of the version is done: the one it has is right,
    /// and the presets its plugins are in are recorded.
    pub fn heard(&self, song: &str, version: &str, mp3: Option<Vec<u8>>) -> Result<()> {
        let done = if mp3.is_some() { 1 } else { 2 };
        let hash = match mp3 {
            Some(mp3) => {
                let sent = self.upload_sounds(&Sounds::from([("version.mp3".to_owned(), mp3)]))?;
                sent.into_iter().next().map(|s| s.hash)
            }
            None => None,
        };
        let url = format!("{BASE}/songs/{song}/versions/{version}/audio");
        send(
            self.client
                .put(url)
                .json(&json!({"hash": hash, "mac": done})),
        )
        .map(drop)
    }

    /// Has the cloud take in `song` as the Drive has it. It is another song when the cloud's changed since.
    fn brought_in(&self, song: &SongInfo, visit: &Visit) -> Result<SongInfo> {
        #[derive(Deserialize)]
        struct Brought {
            copy: Option<String>,
        }
        #[derive(Deserialize)]
        struct Answer {
            brought: Vec<Brought>,
        }
        let answer: Answer =
            send((self.client.post(format!("{BASE}/drive-songs"))).query(&[("song", &song.id)]))?
                .json()?;
        let copy = answer.brought.iter().find_map(|b| b.copy.as_deref());
        let latest = self.song(copy.unwrap_or(&song.id))?;
        let last = visit.base.rsplit(',').next().and_then(|t| t.parse().ok());
        // Google may take a moment to find a file just made.
        if answer.brought.is_empty() && last.is_some_and(|last: i64| latest.updated < last) {
            return Err("La nube todavía no tiene lo que guardaste en tu Drive".into());
        }
        Ok(latest)
    }

    fn drive_save(
        &self,
        target: Option<SongInfo>,
        folder: &str,
        name: &str,
        data: &[u8],
        sounds: &Sounds,
    ) -> Result<SongInfo> {
        let mut known = BTreeMap::new();
        let mut song = match target {
            Some(song) => {
                match self.drive_song(&song.id) {
                    Ok(there) => {
                        known.extend(there.sounds.into_iter().map(|s| (s.hash.clone(), s)))
                    }
                    Err(e) if matches!(e.downcast_ref(), Some(Refused(404, _))) => {}
                    Err(e) => return Err(e),
                }
                song
            }
            None => {
                let id = random::<16>()?;
                SongInfo {
                    id: [&id[..8], &id[8..12], &id[12..16], &id[16..20], &id[20..]].join("-"),
                    name: name.replace(['/', '\\'], "-"),
                    ext: "flm".into(),
                    size: 0,
                    updated: 0,
                    access: "own".into(),
                    sounds: Vec::new(),
                    owner: None,
                    by: None,
                    drive: Some(Visit {
                        by: random::<16>()?,
                        base: String::new(),
                        fresh: true,
                        lost: Vec::new(),
                    }),
                }
            }
        };
        let mut visit = match song.drive.take() {
            Some(visit) => visit,
            None => Visit {
                by: random::<16>()?,
                base: song.updated.to_string(),
                fresh: false,
                lost: Vec::new(),
            },
        };
        let mut list = Vec::new();
        for (path, bytes) in sounds {
            let hash = digest(bytes);
            let files = match known.get(&hash).filter(|k| !k.files.is_empty()) {
                Some(known) => known.files.clone(),
                None => {
                    #[derive(Deserialize)]
                    struct Made {
                        file: String,
                    }
                    let empty: &[u8] = &[];
                    let parts = bytes.chunks(PART).chain(bytes.is_empty().then_some(empty));
                    let made = parts.enumerate().map(|(idx, part)| {
                        let put = (self.client.put(format!("{BASE}/away/parts/{hash}/{idx}")))
                            .body(part.to_vec());
                        Ok(send(put)?.json::<Made>()?.file)
                    });
                    made.collect::<Result<Vec<_>>>()?
                }
            };
            let sound = DriveSound {
                path: path.clone(),
                hash,
                size: bytes.len(),
                files,
            };
            known.insert(sound.hash.clone(), sound.clone());
            list.push(sound);
        }
        song.sounds = (list.iter())
            .map(|s| Sound {
                path: s.path.clone(),
                hash: s.hash.clone(),
            })
            .collect();
        let missing = (visit.lost.iter()).filter(|l| !sounds.contains_key(&l.path));
        list.extend(missing.map(|l| DriveSound {
            path: l.path.clone(),
            hash: l.hash.clone(),
            size: known.get(&l.hash).map_or(0, |k| k.size),
            files: known.get(&l.hash).map_or(Vec::new(), |k| k.files.clone()),
        }));
        // The project, after the list of its sounds and that one's length.
        let mut body = serde_json::to_vec(&list)?;
        let head = body.len().to_string();
        body.extend(data);
        let query = [
            ("list", head.as_str()),
            ("by", &visit.by),
            ("base", &visit.base),
            ("fresh", if visit.fresh { "1" } else { "" }),
            ("name", &song.name),
            ("dir", if folder == "shared" { "" } else { folder }),
        ];
        #[derive(Deserialize)]
        struct Saved {
            updated: i64,
        }
        let put = (self.client.put(format!("{BASE}/away/songs/{}", song.id)))
            .query(&query)
            .body(body);
        let Saved { updated } = send(put)?.json()?;
        let first = visit.base.split(',').next().unwrap_or_default();
        visit.base = format!("{first},{updated}");
        (song.size, song.updated) = (data.len(), updated);
        song.drive = Some(visit);
        Ok(song)
    }

    fn cloud_save(
        &self,
        target: Option<SongInfo>,
        folder: &str,
        name: &str,
        data: &[u8],
        sounds: &Sounds,
        lived: Option<&str>,
    ) -> Result<SongInfo> {
        let mut manifest = self.upload_sounds(sounds)?;
        let had = target.is_some();
        let song = if let Some(previous) = target {
            if let Some(visit) = &previous.drive {
                let lost = visit.lost.iter();
                manifest.extend(lost.filter(|l| !sounds.contains_key(&l.path)).cloned());
            }
            let latest = match &previous.drive {
                Some(visit) => self.brought_in(&previous, visit)?,
                None => self.song(&previous.id)?,
            };
            if lived.is_some() {
                // One of theirs may still be on its way here.
                let others = (latest.sounds.iter()).filter(|s| !sounds.contains_key(&s.path));
                manifest.extend(others.cloned());
            }
            if latest.access == "read" {
                return Err("Solo puedes ver esta canción: guarda una copia".into());
            }
            let alone = previous.drive.is_none() && lived.is_none();
            let same = |list: &[Sound]| -> HashSet<(String, String)> {
                (list.iter())
                    .map(|s| (s.path.clone(), s.hash.clone()))
                    .collect()
            };
            // Changed since this app last heard of it. By this user (a save whose answer was lost, or another device): what
            // is there stays as a version and this one is saved. By somebody else: this one is saved beside it.
            let changed = alone
                && (latest.updated != previous.updated
                    || same(&latest.sounds) != same(&previous.sounds));
            if changed && latest.mine() {
                self.keep_version(&latest.id)?;
            }
            (!changed || latest.mine()).then_some(latest)
        } else {
            None
        };
        let beside = had && song.is_none();
        let song =
            if let Some(song) = song {
                song
            } else {
                let folder = (!folder.is_empty() && folder != "shared").then_some(folder);
                let copy = if beside { " (copia)" } else { "" };
                send(self.client.post(format!("{BASE}/songs")).json(
                    &json!({"name":format!("{name}{copy}.flm"), "ext":"flm", "folder":folder}),
                ))?
                .json::<Meta>()?
                .song
            };
        let url = format!("{BASE}/songs/{}", song.id);
        let mut put = self.client.put(format!("{url}/file")).body(data.to_vec());
        if let Some(live) = lived.filter(|l| !l.is_empty()) {
            put = put.header("x-live", live);
        }
        send(put)?;
        send(
            self.client
                .put(format!("{url}/sounds"))
                .json(&json!({"sounds":manifest})),
        )?;
        self.song(&song.id)
    }
}

/// Leaves at most `most` bytes of files in `dir`: the oldest go.
fn prune(dir: &Path, most: u64) {
    let Ok(list) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<_> = (list.flatten())
        .filter_map(|f| {
            let about = f.metadata().ok().filter(|m| m.is_file())?;
            Some((about.modified().ok()?, about.len(), f.path()))
        })
        .collect();
    files.sort_by_key(|f| std::cmp::Reverse(f.0));
    let mut total = 0;
    for (_, size, path) in files {
        total += size;
        if total > most {
            let _ = std::fs::remove_file(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sounds_kept_here_stay_whole_and_the_oldest_go() {
        let dir = std::env::temp_dir().join(format!("yc-song-sounds-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let old = std::time::SystemTime::now() - Duration::from_secs(60);
        for (name, age) in [("old", Some(old)), ("new", None)] {
            std::fs::write(dir.join(name), [0; 10]).unwrap();
            let file = std::fs::File::options().append(true).open(dir.join(name));
            if let Some(at) = age {
                file.unwrap().set_modified(at).unwrap();
            }
        }
        prune(&dir, 20);
        assert!(dir.join("old").exists());
        prune(&dir, 15);
        assert!(!dir.join("old").exists() && dir.join("new").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Against a server of its own: `YC_API=http://127.0.0.1:8799/api`, with `/ctl?away=1` to take its database away.
    #[test]
    #[ignore = "needs the API with a stand-in for Google, not in the repository"]
    fn a_song_goes_on_in_the_drive_and_comes_back() {
        assert!(BASE.starts_with("http://127.0.0.1"));
        let away = |on: &str| {
            let url = format!("{}/ctl?away={on}", site());
            reqwest::blocking::get(url).unwrap();
        };
        let browser = || {
            Client::builder()
                .cookie_store(true)
                .no_proxy()
                .build()
                .unwrap()
        };
        let person = browser();
        let account = json!({"username":"mac","password":"12345678"});
        (person.post(format!("{BASE}/signup")).json(&account).send()).unwrap();
        (person.get(format!("{BASE}/google/connect")).send()).unwrap();
        let api = Api::login("mac".into(), "12345678".into()).unwrap();
        assert!(api.pass.is_some());
        let sounds = |names: &[&str]| -> Sounds {
            let bytes = |n: &str| n.bytes().cycle().take(1_200_000).collect::<Vec<_>>();
            names
                .iter()
                .map(|n| (format!("{n}.wav"), bytes(n)))
                .collect()
        };
        let flm = |text: &str| format!("10LFHEAD {text}").into_bytes();
        let song = (api.save(
            None,
            String::new(),
            "Old Nav".into(),
            flm("uno"),
            sounds(&["a"]),
            None,
        ))
        .unwrap();
        assert!(song.drive.is_none());

        away("1");
        let (again, name) = Api::resume(api.kept()).unwrap().unwrap();
        assert_eq!(name, "mac");
        let list = again.library("").unwrap();
        assert!(list.drive && list.songs[0].name == "Old Nav");
        let (opened, name, _) = again.open(&song.id).unwrap();
        let lost = opened.drive.unwrap().lost.len();
        assert_eq!(
            (name.as_str(), opened.sounds.len(), lost),
            ("Old Nav.zip", 1, 0)
        );
        let two = sounds(&["a", "b"]);
        let saved = (again.save(
            Some(song),
            String::new(),
            "x".into(),
            flm("dos"),
            two.clone(),
            None,
        ))
        .unwrap();
        let saved = (again.save(
            Some(saved),
            String::new(),
            "x".into(),
            flm("tres"),
            two,
            None,
        ))
        .unwrap();
        let fresh = again.save(
            None,
            String::new(),
            "Nueva".into(),
            flm("n"),
            Sounds::new(),
            None,
        );
        let fresh = fresh.unwrap();
        // Signed out: in by the browser.
        let page = |url: String| {
            let person = browser();
            std::thread::spawn(move || person.get(url).send().unwrap());
        };
        let (alone, _) = Api::by_drive(None, page).unwrap();
        assert!(alone.drive_only());
        assert_eq!(alone.library("").unwrap().songs.len(), 2);

        away("0");
        assert!(alone.library("").unwrap().drive, "its Drive is no session");
        let saved = (again.save(
            Some(saved),
            String::new(),
            "x".into(),
            flm("cuatro"),
            sounds(&["b"]),
            None,
        ))
        .unwrap();
        assert!(saved.drive.is_none() && saved.sounds.len() == 1);
        again.catch_up();
        let list = again.library("").unwrap();
        assert_eq!((list.drive, list.songs.len()), (false, 2));
        let (_, name, data) = again.open(&fresh.id).unwrap();
        assert_eq!((name, data), ("Nueva.flm".into(), flm("n")));
    }

    #[test]
    fn an_answer_cut_by_the_server_is_asked_for_again_and_one_in_its_words_is_not() {
        use std::io::Write;
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", server.local_addr().unwrap());
        let served = std::thread::spawn(move || {
            let cut = "HTTP/1.1 503 Cut\r\nContent-Type: text/html\r\n";
            let good = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n";
            let away = "HTTP/1.1 503 Away\r\nContent-Type: application/json\r\n";
            for head in [cut, good, away] {
                let (mut to, _) = server.accept().unwrap();
                let _ = to.read(&mut [0; 4096]).unwrap();
                (write!(
                    to,
                    "{head}Connection: close\r\nContent-Length: 2\r\n\r\n{{}}"
                ))
                .unwrap();
            }
        });
        let client = Client::new();
        assert!(send(client.put(&url).body(vec![1, 2])).is_ok());
        assert!(send(client.get(&url)).is_err());
        served.join().unwrap();
    }

    /// With the library's functions running at `YC_API` (cloud/README.md) and a session of it in `YC_SESSION`.
    #[test]
    #[ignore = "needs a local library"]
    fn a_song_that_changed_in_the_cloud_is_saved_over_it_with_a_version_kept() {
        let api = Api::new(std::env::var("YC_SESSION").unwrap(), None).unwrap();
        let save = |target: Option<SongInfo>, data: &[u8]| {
            let (folder, name) = (String::new(), "Tarde".to_owned());
            api.save(target, folder, name, data.to_vec(), Sounds::new(), None)
                .unwrap()
        };
        let first = save(None, b"10LFHEDT one");
        std::thread::sleep(Duration::from_millis(5));
        save(Some(first.clone()), b"10LFHEDT two");
        // The app never heard of the second one.
        let third = save(Some(first.clone()), b"10LFHEDT three");
        assert_eq!((&third.id, third.size), (&first.id, 14));
        let url = format!("{BASE}/songs/{}/versions", first.id);
        let kept: serde_json::Value = send(api.client.get(url)).unwrap().json().unwrap();
        assert_eq!(kept["versions"][0]["size"], 12);
        // And by somebody else: beside it.
        let mut theirs = third.clone();
        theirs.by = Some("x".into());
        assert!(third.mine() && !theirs.mine());
    }
}
