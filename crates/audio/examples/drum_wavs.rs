//! Writes the built-in drums the library's "Beats" play in the browser, so that a beat sounds there as it does in the
//! editor: `cargo run -p honeydew-audio --example drum_wavs -- cloud/site/drums`.

use std::path::Path;

const DRUMS: [&str; 8] = [
    "Kick",
    "Snare",
    "Clap",
    "Closed Hat",
    "Open Hat",
    "Tom",
    "Perc",
    "Crash",
];

fn main() -> std::io::Result<()> {
    let dir = std::env::args().nth(1).expect("the folder to write to");
    for name in DRUMS {
        let sample = honeydew_audio::builtin_drums::builtin(&format!("Built-in/{name}"))
            .expect("a built-in drum");
        let data: Vec<u8> = (sample.left.iter())
            .flat_map(|s| ((s * 32767.0) as i16).to_le_bytes())
            .collect();
        let mut wav = Vec::new();
        wav.extend(b"RIFF");
        wav.extend((36 + data.len() as u32).to_le_bytes());
        wav.extend(b"WAVEfmt ");
        wav.extend(16u32.to_le_bytes());
        wav.extend([1u8, 0, 1, 0]);
        wav.extend(sample.sample_rate.to_le_bytes());
        wav.extend((sample.sample_rate * 2).to_le_bytes());
        wav.extend([2u8, 0, 16, 0]);
        wav.extend(b"data");
        wav.extend((data.len() as u32).to_le_bytes());
        wav.extend(data);
        let file = name.to_lowercase().replace(' ', "-");
        std::fs::write(Path::new(&dir).join(format!("{file}.wav")), wav)?;
    }
    Ok(())
}
