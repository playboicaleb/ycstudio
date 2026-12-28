//! The native client uses the same session cookie, sound manifest and decimal chunk size as yc-lib.js.
use reqwest::blocking::{Client, RequestBuilder, Response};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    io::Read,
    time::Duration,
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

/// A signed-in client: every request carries the session cookie, which [`Api::token`] gives back so that the next
/// launch can [`Api::resume`] without asking for the password again.
#[derive(Clone)]
pub(super) struct Api(Client, String);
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
    pub folders: Vec<Item>,
    #[serde(default)]
    pub songs: Vec<Item>,
    #[serde(default)]
    pub sounds: Vec<Item>,
    #[serde(default)]
    pub path: Vec<Item>,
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

fn send(req: RequestBuilder) -> Result<Response> {
    let response = req.send()?;
    if !response.status().is_success() {
        let status = response.status();
        let error = response.json::<serde_json::Value>().unwrap_or_default();
        return Err(format!("{status} {}", error["error"].as_str().unwrap_or("")).into());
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

impl Api {
    fn client(token: Option<&str>) -> Result<Client> {
        let mut headers = reqwest::header::HeaderMap::new();
        if let Some(token) = token {
            let mut cookie =
                reqwest::header::HeaderValue::from_str(&format!("yc_session={token}"))?;
            cookie.set_sensitive(true);
            headers.insert(reqwest::header::COOKIE, cookie);
        }
        Ok(Client::builder()
            .default_headers(headers)
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(120))
            .build()?)
    }

    fn valid_token(token: &str) -> bool {
        token.len() == 64 && token.bytes().all(|b| b.is_ascii_hexdigit())
    }

    pub fn login(name: String, password: String) -> Result<Self> {
        let response = send(
            Self::client(None)?
                .post(format!("{BASE}/login"))
                .json(&json!({"username":name,"password":password})),
        )?;
        let token = response
            .headers()
            .get_all(reqwest::header::SET_COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .find_map(|v| v.strip_prefix("yc_session="))
            .and_then(|v| v.split(';').next())
            .filter(|t| Self::valid_token(t))
            .ok_or("El servidor no devolvió una sesión")?
            .to_owned();
        Ok(Self(Self::client(Some(&token))?, token))
    }

    /// The account a saved session still opens, or `None` once it expired or was closed.
    pub fn resume(token: String) -> Result<Option<(Self, String)>> {
        if !Self::valid_token(&token) {
            return Ok(None);
        }
        let api = Self(Self::client(Some(&token))?, token);
        let me: serde_json::Value = send(api.0.get(format!("{BASE}/me")))?.json()?;
        Ok(me["user"]["username"]
            .as_str()
            .map(|name| (api.clone(), name.to_owned())))
    }

    pub fn create_folder(&self, name: &str, parent: &str) -> Result<()> {
        let parent = (!parent.is_empty() && parent != "shared").then_some(parent);
        send(
            self.0
                .post(format!("{BASE}/folders"))
                .json(&json!({"name":name,"parent":parent})),
        )?;
        Ok(())
    }

    pub fn token(&self) -> &str {
        &self.1
    }

    /// The Sonidos tab: `folder` empty for the top, `shared` for what others share.
    pub fn sounds(&self, folder: &str) -> Result<Library> {
        Ok(send(
            self.0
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
        let all: All = send(self.0.get(format!("{BASE}/sounds/all")))?.json()?;
        Ok(all.sounds.into_iter().map(|s| (s.path, s.hash)).collect())
    }

    /// A sound's audio, checked against its hash.
    pub fn sound(&self, hash: &str) -> Result<Vec<u8>> {
        self.download_blob(hash)
    }

    pub fn logout(&self) -> Result<()> {
        send(self.0.post(format!("{BASE}/logout")))?;
        Ok(())
    }

    pub fn library(&self, folder: &str) -> Result<Library> {
        Ok(send(
            self.0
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
        let waiting: Waiting = send(self.0.get(format!("{BASE}/requests")))?.json()?;
        Ok(waiting.requests.len())
    }

    fn song(&self, id: &str) -> Result<SongInfo> {
        if id.is_empty() || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
            return Err("Identificador de canción no válido".into());
        }
        Ok(send(self.0.get(format!("{BASE}/songs/{id}")))?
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
        let Info { size, parts } = send(self.0.get(format!("{url}/info")))?.json()?;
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
                send(self.0.get(part))?,
                (size - bytes.len()).min(PART),
            )?);
        }
        if digest(&bytes) != hash {
            return Err("El sonido descargado no coincide con su hash".into());
        }
        Ok(bytes)
    }

    pub fn open(&self, id: &str) -> Result<(SongInfo, String, Vec<u8>)> {
        let mut song = self.song(id)?;
        // What a browser saved in the user's Drive with the cloud away comes in first; without it the song opens as it is.
        let back = (self.0.post(format!("{BASE}/drive-songs")))
            .query(&[("song", id)])
            .timeout(Duration::from_secs(10));
        if send(back).is_ok() {
            song = self.song(id)?;
        }
        if song.size == 0 || !matches!(song.ext.as_str(), "flm" | "zip" | "flp" | "mid") {
            return Err("Esta canción no contiene un proyecto compatible".into());
        }
        let name = format!("{}.{}", song.name, song.ext);
        if name.contains(['/', '\\']) || crate::zip::clean(&name)?.as_deref() != Some(&name) {
            return Err("Nombre de proyecto no válido".into());
        }
        let data = read_exact_size(
            send(self.0.get(format!("{BASE}/songs/{id}/file")))?,
            song.size,
        )?;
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
            let data = self.download_blob(&sound.hash)?;
            total += data.len() as u64;
            if total > crate::project_files::MAX_FILE_BYTES {
                return Err("Proyecto demasiado grande".into());
            }
            entries.push((path.to_owned(), data));
        }
        let name = format!("{}.zip", song.name);
        Ok((song, name, crate::zip::write(&entries)?))
    }

    fn upload_sounds(&self, sounds: Sounds) -> Result<Vec<Sound>> {
        let mut manifest = Vec::new();
        let mut blobs = BTreeMap::new();
        for (path, data) in sounds {
            if data.len() > LIMIT {
                return Err(format!("Sonido demasiado grande: {path}").into());
            }
            let hash = digest(&data);
            manifest.push(Sound {
                path,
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
            self.0
                .post(format!("{BASE}/blobs/missing"))
                .json(&json!({"hashes":blobs.keys().collect::<Vec<_>>()})),
        )?
        .json()?;
        for hash in missing.missing {
            let data = blobs.remove(&hash).ok_or("Hash inesperado")?;
            let url = format!("{BASE}/blobs/{hash}");
            if data.len() <= PART {
                send(self.0.put(url).body(data))?;
            } else {
                for (idx, part) in data.chunks(PART).enumerate() {
                    send(
                        self.0
                            .put(format!("{url}/{idx}"))
                            .header("x-part-sha256", digest(part))
                            .body(part.to_vec()),
                    )?;
                }
                send(
                    self.0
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
            self.0
                .put(format!("{BASE}/plugins/pc"))
                .json(&json!({"plugins":list})),
        )?;
        Ok(send(self.0.get(format!("{BASE}/plugins")))?.json()?)
    }

    /// Keeps a recorded instrument, private until it is shared; one made for a request is its friend's too.
    pub fn save_plugin(&self, plugin: super::Captured) -> Result<()> {
        let files = self.upload_sounds(plugin.files.into_iter().collect())?;
        send(self.0.post(format!("{BASE}/plugins")).json(&json!({
            "name":plugin.name, "source":plugin.source, "files":files,
            "percent":plugin.alike.map(|a| a.percent), "measured":plugin.alike.map(|a| a.measured),
            "request":plugin.request, "category":plugin.category,
        })))?;
        Ok(())
    }

    /// The presets of the plugin `source` that were left out and the user asked for since: their categories and names.
    pub fn wanted_presets(&self, source: &str) -> Result<Vec<(String, String)>> {
        let url = format!("{BASE}/plugins/skipped");
        let answer: serde_json::Value =
            send(self.0.get(url).query(&[("source", source)]))?.json()?;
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
                (self.0.post(format!("{BASE}/plugins/skipped")))
                    .json(&json!({"source":source,"skipped":list})),
            )?;
        }
        Ok(())
    }

    /// Deletes the user's own preset `name` of `plugin`; one that is not there is no error.
    pub fn delete_plugin(&self, plugin: &str, name: &str) -> Result<()> {
        send(
            (self.0.delete(format!("{BASE}/plugins"))).json(&json!({"source":plugin,"name":name})),
        )?;
        Ok(())
    }

    pub fn decline(&self, request: &str) -> Result<()> {
        send(self.0.delete(format!("{BASE}/plugins/requests/{request}")))?;
        Ok(())
    }

    pub fn save(
        &self,
        target: Option<SongInfo>,
        folder: String,
        name: String,
        data: Vec<u8>,
        sounds: Sounds,
    ) -> Result<SongInfo> {
        if data.is_empty() || data.len() > LIMIT {
            return Err("Tamaño de proyecto no válido".into());
        }
        let manifest = self.upload_sounds(sounds)?;
        let song = if let Some(previous) = target {
            let latest = self.song(&previous.id)?;
            if latest.access == "read"
                || latest.updated != previous.updated
                || latest.sounds != previous.sounds
            {
                return Err(
                    "La canción cambió en la nube. Guarda una copia o vuelve a abrirla.".into(),
                );
            }
            latest
        } else {
            let folder = (!folder.is_empty() && folder != "shared").then_some(folder);
            send(
                self.0
                    .post(format!("{BASE}/songs"))
                    .json(&json!({"name":format!("{name}.flm"), "ext":"flm", "folder":folder})),
            )?
            .json::<Meta>()?
            .song
        };
        let url = format!("{BASE}/songs/{}", song.id);
        send(self.0.put(format!("{url}/file")).body(data))?;
        send(
            self.0
                .put(format!("{url}/sounds"))
                .json(&json!({"sounds":manifest})),
        )?;
        self.song(&song.id)
    }
}
