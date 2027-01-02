//! The plugin's process: opens one plugin and plays the takes it is asked for until the app hangs up.

use std::net::{Ipv4Addr, TcpStream};
use std::path::Path;
use std::sync::Arc;

use os_host::{Format, Library};

use crate::player::Player;
use crate::wire::{Open, Opened, Request, receive, send, send_take};
use crate::{RATE, wire};

pub(crate) const TOKEN: &str = "YCMAP_TOKEN";

/// Loads plugin file `path` of `format`.
pub fn load(path: &Path, format: Format) -> Result<Arc<dyn Library>, String> {
    match format {
        Format::Clap => os_clap::Library::load(path).map(|l| l as Arc<dyn Library>),
        Format::Vst3 => os_vst3::Module::load(path).map(|l| l as Arc<dyn Library>),
        Format::Vst2 => os_vst2::Module::load(path).map(|l| l as Arc<dyn Library>),
        Format::Native => Err("no es un plugin".into()),
    }
}

fn open(open: Open) -> Result<(Player, Opened), String> {
    let format = Format::parse(&open.format).ok_or("formato desconocido")?;
    let lib = load(&open.path, format)?;
    let desc = (lib.plugins().iter())
        .find(|d| d.id == open.id || open.id.is_empty() && (d.is_instrument() || d.is_effect()))
        .ok_or("no está en su archivo")?
        .clone();
    let plugin = lib.create(&desc.id)?;
    if !plugin.lock().map_err(|_| "se cerró")?.activate(RATE) {
        return Err("no arranca".into());
    }
    let instrument = desc.is_instrument();
    let (mut player, listed) = Player::new(plugin, instrument, open.state).ok_or("se cerró")?;
    let presets = (open.presets.into_iter())
        .map(|state| player.preset(state))
        .collect::<Option<_>>()
        .ok_or("se cerró")?;
    let ready = Opened::Ready {
        instrument,
        features: desc.features,
        listed,
        presets,
    };
    Ok((player, ready))
}

fn serve(port: u16) -> std::io::Result<()> {
    let mut app = TcpStream::connect((Ipv4Addr::LOCALHOST, port))?;
    app.set_nodelay(true)?;
    send(&mut app, &std::env::var(TOKEN).unwrap_or_default())?;
    let mut player = match open(receive(&mut app)?) {
        Ok((player, ready)) => {
            send(&mut app, &ready)?;
            player
        }
        Err(why) => return send(&mut app, &Opened::Failed(why)),
    };
    loop {
        let ask = match wire::receive(&mut app)? {
            Request::Take(ask) => ask,
            Request::Presets => {
                send(&mut app, &player.presets())?;
                continue;
            }
            Request::Load(load) => {
                let state = player.load(&load, &mut pump);
                send(&mut app, &state)?;
                continue;
            }
        };
        pump();
        let take = player.take(&ask);
        send_take(&mut app, take.as_ref())?;
        if take.is_none() {
            return Ok(());
        }
    }
}

/// The process (`args` are the ones after [`crate::ARG`]: the app's port). It ends at once, without unloading the
/// plugin, whose clean-up code may crash.
pub fn main(args: &[String]) -> ! {
    quiet();
    let served = args.first().and_then(|p| p.parse().ok()).map(serve);
    // Not `exit`: that would run the plugin's own exit handlers.
    let _ = served;
    end()
}

#[cfg(unix)]
fn end() -> ! {
    unsafe extern "C" {
        fn _exit(code: i32) -> !;
    }
    unsafe { _exit(0) }
}

#[cfg(not(unix))]
fn end() -> ! {
    std::process::abort()
}

/// No icon in the Dock and nothing in front of what the user does.
#[cfg(target_os = "macos")]
fn quiet() {
    use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
    if let Some(main) = objc2::MainThreadMarker::new() {
        let app = NSApplication::sharedApplication(main);
        app.setActivationPolicy(NSApplicationActivationPolicy::Prohibited);
    }
}

#[cfg(windows)]
fn quiet() {
    use windows_sys::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
    use windows_sys::Win32::System::Diagnostics::Debug::{
        SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX, SEM_NOOPENFILEERRORBOX, SetErrorMode,
    };
    unsafe {
        SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX | SEM_NOOPENFILEERRORBOX);
        CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
fn quiet() {}

/// Runs what the plugin left for its host's main thread.
fn pump() {
    #[cfg(target_os = "macos")]
    {
        use std::ffi::c_void;
        #[link(name = "CoreFoundation", kind = "framework")]
        unsafe extern "C" {
            static kCFRunLoopDefaultMode: *const c_void;
            fn CFRunLoopRunInMode(mode: *const c_void, seconds: f64, once: u8) -> i32;
        }
        // 4: something was handled, and more may wait.
        for _ in 0..32 {
            if unsafe { CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.0, 1) } != 4 {
                break;
            }
        }
    }
    #[cfg(unix)]
    os_host::runloop::dispatch();
}
