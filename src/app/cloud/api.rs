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
const BASE: &str = "https://ycstudio.pages.dev/api";
const PART: usize = 1_000_000;
const LIMIT: usize = 64 << 20;

#[derive(Clone)]
pub(super) struct Api(Client);
#[derive(Clone, Deserialize)]
pub(super) struct Item {
    pub id: String,
    pub name: String,
}
#[derive(Deserialize)]
pub(super) struct Library {
    pub folders: Vec<Item>,
    pub songs: Vec<Item>,
}
#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
struct Sound {
    path: String,
    hash: String,
}
#[derive(Clone, Deserialize)]
pub(super) struct SongInfo {
    pub id: String,
    pub name: String,
    ext: String,
    size: usize,
    updated: i64,
    pub access: String,
    sounds: Vec<Sound>,
}
#[derive(Deserialize)]
struct Meta {
    song: SongInfo,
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
    pub fn login(name: String, password: String) -> Result<Self> {
        let client = Client::builder()
            .cookie_store(true)
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(120))
            .build()?;
        send(
            client
                .post(format!("{BASE}/login"))
                .json(&json!({"username":name,"password":password})),
        )?;
        Ok(Self(client))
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
        let song = self.song(id)?;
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
