//! What the app and the plugin's process say to each other, over a local socket: the plugin may write what it likes to
//! its standard output. A message is its length (4 bytes, little endian) and JSON; a take is its frames (4 bytes) and
//! both sides' samples.

use std::io::{Error, ErrorKind, Read, Result, Write};

use honeydew_audio::automap_make::{Ask, Audio, Listed};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

/// A plugin to play: `format` as [`os_host::Format::as_str`] has it.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Open {
    pub format: String,
    pub path: std::path::PathBuf,
    pub id: String,
    /// Its state, as [`os_host::Plugin::load_state`] takes it; empty for the plugin's own.
    pub state: Vec<u8>,
    /// More states of it, that knobs may be turned from ([`Ask::state`](honeydew_audio::automap_make::Ask::state)).
    pub presets: Vec<Vec<u8>>,
}

/// How a plugin is put in one of its presets.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Load {
    /// A file it takes as its state.
    File(std::path::PathBuf),
    /// The bank's high and low byte (control changes 0 and 32) and the program.
    Midi([u8; 3]),
    /// The program of one of the plugin's own lists.
    Program { list: u32, program: u32 },
    /// Where a CLAP plugin says a preset of its is ([`os_host::own_presets::At::Place`]).
    Place {
        kind: u32,
        place: Option<String>,
        key: Option<String>,
    },
}

/// A preset the plugin itself tells of.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Own {
    /// The categories it is in, the outermost first.
    pub category: Vec<String>,
    pub name: String,
    pub load: Load,
}

/// What the child is asked once it is open. [`Self::Load`] is answered with the state it is in then, `None` when it could
/// not; [`Self::Presets`] with every [`Own`].
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Request {
    Take(Ask),
    Load(Load),
    Presets,
}

/// The child's answer to [`Open`].
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Opened {
    Ready {
        instrument: bool,
        features: Vec<String>,
        listed: Vec<Listed>,
        /// What each param stands at in each of [`Open::presets`].
        presets: Vec<Vec<f32>>,
    },
    Failed(String),
}

/// A take's length when the plugin stopped while it played.
const STOPPED: u32 = u32::MAX;
/// Longer than any message or take.
const MOST: usize = 1 << 28;

fn bad(what: &str) -> Error {
    Error::new(ErrorKind::InvalidData, what)
}

fn length(from: &mut impl Read) -> Result<u32> {
    let mut n = [0; 4];
    from.read_exact(&mut n)?;
    Ok(u32::from_le_bytes(n))
}

pub fn send(to: &mut impl Write, message: &impl Serialize) -> Result<()> {
    let json = serde_json::to_vec(message)?;
    let mut out = (json.len() as u32).to_le_bytes().to_vec();
    out.extend(json);
    to.write_all(&out)
}

pub fn receive<T: DeserializeOwned>(from: &mut impl Read) -> Result<T> {
    let n = length(from)? as usize;
    if n > MOST {
        return Err(bad("message"));
    }
    let mut json = vec![0; n];
    from.read_exact(&mut json)?;
    Ok(serde_json::from_slice(&json)?)
}

/// `None`: the plugin stopped.
pub fn send_take(to: &mut impl Write, take: Option<&Audio>) -> Result<()> {
    let Some(take) = take else {
        return to.write_all(&STOPPED.to_le_bytes());
    };
    let mut out = (take[0].len() as u32).to_le_bytes().to_vec();
    out.extend(take.iter().flatten().flat_map(|x| x.to_le_bytes()));
    to.write_all(&out)
}

pub fn receive_take(from: &mut impl Read) -> Result<Audio> {
    let frames = length(from)? as usize;
    if frames * 8 > MOST {
        return Err(bad("the plugin stopped"));
    }
    let mut bytes = vec![0; frames * 8];
    from.read_exact(&mut bytes)?;
    let samples: Vec<f32> = (bytes.chunks_exact(4))
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect();
    let (left, right) = samples.split_at(frames);
    Ok([left.to_vec(), right.to_vec()])
}
