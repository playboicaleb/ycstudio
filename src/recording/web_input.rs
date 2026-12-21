//! The web's audio input: the microphone, through `web_input.js`, filling an [`InputRing`] at the engine's rate. The
//! browser asks for the microphone the first time; a refusal or a lost microphone marks the ring failed.

use std::any::Any;
use std::sync::Arc;

use wasm_bindgen::prelude::*;

use super::input::{InputRing, Opened};

#[wasm_bindgen(module = "/src/recording/web_input.js")]
extern "C" {
    #[wasm_bindgen(js_name = openMic)]
    fn open_mic(rate: u32, on_frames: &JsValue, on_fail: &JsValue) -> web_sys::js_sys::Function;
}

/// Seconds of input the ring holds, as the native input's.
const RING_SECONDS: usize = 2;

/// Holds the microphone open while it lives: dropped, the stream and its context close.
struct Mic {
    stop: web_sys::js_sys::Function,
    _frames: Closure<dyn FnMut(web_sys::js_sys::Float32Array, f64)>,
    _fail: Closure<dyn FnMut(String)>,
}

impl Drop for Mic {
    fn drop(&mut self) {
        let _ = self.stop.call0(&JsValue::NULL);
    }
}

/// Opens the microphone (one port) at `rate` Hz.
pub fn open_input(rate: u32) -> Result<Opened, String> {
    let ring = Arc::new(InputRing::new(1, rate, rate as usize * RING_SECONDS));
    let (filled, failed) = (ring.clone(), ring.clone());
    let mut buffer = Vec::new();
    let frames = Closure::<dyn FnMut(web_sys::js_sys::Float32Array, f64)>::new(
        move |data: web_sys::js_sys::Float32Array, latency: f64| {
            buffer.resize(data.length() as usize, 0.0);
            data.copy_to(&mut buffer);
            filled.push(buffer.iter().copied());
            filled.stamp(honeydew_audio::device::web_clock() - latency);
        },
    );
    let fail = Closure::<dyn FnMut(String)>::new(move |err: String| {
        web_sys::console::warn_1(&format!("Microphone: {err}").into());
        failed.set_failed();
    });
    let stop = open_mic(rate, frames.as_ref(), fail.as_ref());
    let mic = Mic {
        stop,
        _frames: frames,
        _fail: fail,
    };
    Ok((ring, Box::new(mic) as Box<dyn Any>))
}
