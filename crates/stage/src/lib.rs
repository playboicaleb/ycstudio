//! A plugin's own window, seen and touched from elsewhere (YC Studio's own): the phone shows it while the plugin runs on
//! the user's Mac. The plugin plays in a process of its own, whose windows are all kept under the desktop picture
//! ([`mac`]): whoever is at the Mac sees and hears nothing of it.
#![cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]

#[cfg(target_os = "macos")]
mod apart;
#[cfg(target_os = "macos")]
mod child;
pub mod host;
#[cfg(target_os = "macos")]
pub mod mac;
#[cfg(target_os = "macos")]
pub mod outside;
pub mod picture;
pub mod wire;

#[cfg(target_os = "macos")]
pub use child::main as child_main;
