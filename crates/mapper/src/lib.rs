//! Any plugin's knobs learned by turning them (YC Studio's own). The plugin plays in a process of its own ([`child`]),
//! which the app starts, watches and starts again ([`remote`]): one that crashes, hangs or shows an error box ends its
//! process, never the app's, and the knob that did it is left out. The measuring ([`map`]) runs in the app, on a
//! worker.
//!
//! It is a crate of its own so that a change to it is built and tried in seconds, without the app: `ycmap` maps plugin
//! files from a shell.
#![cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]

pub mod bank;
pub mod child;
mod files;
pub mod map;
mod player;
pub mod remote;
mod wire;

pub const RATE: u32 = honeydew_audio::automap::RATE;
/// The command-line switch that makes this program a mapper's child ([`child::main`]).
pub const ARG: &str = "--map-plugin";
