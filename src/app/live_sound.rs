//! What the studio plays in the browser, for the page to send to the user's Mac and its Discord bot
//! (cloud/site/discord.js, `app/discord/bridge.rs`).
use honeydew_audio::tap::{OUTPUT, Reader};
use std::cell::RefCell;
use wasm_bindgen::prelude::wasm_bindgen;

thread_local! {
    static READER: RefCell<Option<Reader>> = const { RefCell::new(None) };
}

#[wasm_bindgen]
pub fn live_sound_on(on: bool) {
    OUTPUT.set_on(on);
    READER.set(on.then(|| Reader::new(&OUTPUT)));
}

/// What played since the last call: the rate (u32), then 16-bit stereo, all little-endian. Empty when nothing did.
#[wasm_bindgen]
pub fn live_sound() -> Vec<u8> {
    let sound = READER.with_borrow_mut(|r| r.as_mut().map(Reader::take).unwrap_or_default());
    if sound.is_empty() {
        return Vec::new();
    }
    let mut data = OUTPUT.rate().to_le_bytes().to_vec();
    data.extend(
        sound
            .as_flattened()
            .iter()
            .flat_map(|s| ((s.clamp(-1.0, 1.0) * 32_767.0).round() as i16).to_le_bytes()),
    );
    data
}
