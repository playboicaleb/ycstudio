//! What the app and the plugin's process say to each other, over a local socket, and the phone with both: the app hands
//! the phone's orders ([`Order`], JSON) to the process, and what the process shows and plays to the phone as it is.
//! Each is its length (4 bytes, little endian), its kind ([`JSON`] …) and its bytes.

use std::io::{Error, ErrorKind, Read, Result, Write};

use serde::{Deserialize, Serialize};

pub const JSON: u8 = 0;
/// A part of a picture ([`parts`]).
pub const PICTURE: u8 = 1;
/// The rate (4 bytes) and 16-bit stereo.
pub const SOUND: u8 = 2;
const MOST: usize = 1 << 28;
/// The relay takes no message over 64 KB; smaller, so that a sound does not wait behind one.
const PART: usize = 12 * 1024;

/// A plugin to open: `format` as `os_host::Format::as_str` has it.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Open {
    pub format: String,
    pub path: std::path::PathBuf,
    pub id: String,
    /// Its state; empty for the plugin's own.
    #[serde(default)]
    pub state: Vec<u8>,
}

/// What the phone asks of an open window. Places are 0 to 1 of the picture, from its top left.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Order {
    Down(f64, f64),
    Drag(f64, f64),
    Up(f64, f64),
    /// Where, and the lines down and right.
    Wheel(f64, f64, f64, f64),
    /// What was typed.
    Text(String),
    /// A note, and how hard, 0 to 1; 0 lets it go.
    Note(u8, f32),
    /// The newest picture the phone has: the next waits for it, so none pile up on a slow network.
    Seen(u32),
    /// Whether the phone is reached without the relay: then pictures do not take the sound's place.
    Near(bool),
    /// What the plugin is at now is asked for ([`Said::Kept`]).
    Keep,
}

/// What the process says of itself, in `stage`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Said {
    Open {
        name: String,
        instrument: bool,
    },
    Failed(String),
    /// An installer that closed its windows.
    Ended,
    /// Its state, in base64, and what each of its params stands at, by the plugin's own id.
    Kept {
        state: String,
        params: Vec<(u32, f32)>,
    },
}

pub fn send(to: &mut impl Write, kind: u8, bytes: &[u8]) -> Result<()> {
    let mut out = Vec::with_capacity(5 + bytes.len());
    out.extend((bytes.len() as u32).to_le_bytes());
    out.push(kind);
    out.extend(bytes);
    to.write_all(&out)
}

pub fn receive(from: &mut impl Read) -> Result<(u8, Vec<u8>)> {
    let mut head = [0; 5];
    from.read_exact(&mut head)?;
    let length = u32::from_le_bytes([head[0], head[1], head[2], head[3]]) as usize;
    if length > MOST {
        return Err(Error::new(ErrorKind::InvalidData, "message"));
    }
    let mut bytes = vec![0; length];
    from.read_exact(&mut bytes)?;
    Ok((head[4], bytes))
}

/// Picture `number`, a JPEG that goes at `area` of a window of `size`, in messages the relay takes. Each begins with the
/// number (4 bytes), which part it is and of how many (1 and 1), and the area and the size (2 each).
pub fn parts(number: u32, area: [usize; 4], size: [usize; 2], jpeg: &[u8]) -> Vec<Vec<u8>> {
    let chunks: Vec<_> = jpeg.chunks(PART).collect();
    (chunks.iter().enumerate())
        .map(|(i, chunk)| {
            let mut out = number.to_le_bytes().to_vec();
            out.extend([i as u8, chunks.len() as u8]);
            out.extend((area.iter().chain(&size)).flat_map(|&n| (n as u16).to_le_bytes()));
            out.extend(*chunk);
            out
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_sent_is_received() {
        let mut line = Vec::new();
        send(&mut line, SOUND, &[1, 2, 3]).unwrap();
        send(&mut line, JSON, b"").unwrap();
        let mut from = &line[..];
        assert_eq!(receive(&mut from).unwrap(), (SOUND, vec![1, 2, 3]));
        assert_eq!(receive(&mut from).unwrap(), (JSON, vec![]));
        assert!(receive(&mut from).is_err());
    }

    /// As cloud/site/mac-window.js writes them.
    #[test]
    fn the_phones_orders_read() {
        let read = |s| serde_json::from_str::<Order>(s).unwrap();
        assert_eq!(read(r#"{"down":[0.5,0.25]}"#), Order::Down(0.5, 0.25));
        assert_eq!(
            read(r#"{"wheel":[0,1,3,-2]}"#),
            Order::Wheel(0., 1., 3., -2.)
        );
        assert_eq!(read(r#"{"note":[60,0.8]}"#), Order::Note(60, 0.8));
        assert_eq!(read(r#"{"seen":7}"#), Order::Seen(7));
        assert_eq!(read(r#"{"near":true}"#), Order::Near(true));
        assert_eq!(read(r#""keep""#), Order::Keep);
        assert_eq!(read(r#"{"text":"a"}"#), Order::Text("a".into()));
    }

    #[test]
    fn a_big_picture_goes_in_parts() {
        let all = parts(9, [1, 2, 300, 400], [500, 600], &vec![7; PART + 10]);
        assert_eq!(all.len(), 2);
        assert!(all.iter().all(|p| p.len() < 64 * 1024));
        assert_eq!(all[1].len(), 18 + 10);
        assert_eq!(&all[1][..8], &[9, 0, 0, 0, 1, 2, 1, 0]);
        assert_eq!(&all[1][14..18], &[0xF4, 1, 0x58, 2]);
    }
}
