//! YC Studio out of sight on the Mac: with a phone connected to it (`app/discord/bridge.rs`) it opens by itself when the
//! Mac starts, with no window and no icon in the Dock, and closing its window leaves it there. An icon beside the clock
//! tells that it is there, pauses what phones may do here, and quits it.
//!
//! Out of sight the app is hidden as with ⌘H: its frames go on when something asks for them, and opening it again,
//! from the icon, the Dock or Finder, shows it.

use std::cell::OnceCell;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::time::Instant;

use eframe::egui;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject};
use objc2::{MainThreadMarker, MainThreadOnly, class, define_class, msg_send, sel};
use objc2_foundation::NSString;

use super::HoneydewApp;
use super::discord::{load_secret, store_secret};

/// What the app is started with to open out of sight.
pub const ARG: &str = "--background";
const PAUSED: &str = "phone-paused";
/// The user does not want it to open by itself.
const BY_HAND: &str = "phone-by-hand";
const AGENT: &str = "dev.ycstudio.desktop.login";

/// What the menu was asked for, one bit each.
static ASKED: AtomicU8 = AtomicU8::new(0);
const PAUSE: u8 = 1;
const LOGIN: u8 = 2;
const QUIT: u8 = 4;
static HIDDEN: AtomicBool = AtomicBool::new(false);

thread_local! {
    static CTX: OnceCell<egui::Context> = const { OnceCell::new() };
}

/// Whether the app was started to stay out of sight.
pub fn started() -> bool {
    std::env::args().any(|a| a == ARG)
}

/// Before the window opens: nothing of the app comes to the front.
pub fn quiet(options: &mut eframe::NativeOptions) {
    use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};
    options.event_loop_builder = Some(Box::new(|builder| {
        builder
            .with_activation_policy(ActivationPolicy::Accessory)
            .with_activate_ignoring_other_apps(false);
    }));
}

fn app() -> Retained<AnyObject> {
    unsafe { msg_send![class!(NSApplication), sharedApplication] }
}

/// Every window of the app as if it were not there, or back.
fn clear(on: bool) {
    unsafe {
        let windows: Retained<AnyObject> = msg_send![&app(), windows];
        let count: usize = msg_send![&windows, count];
        for i in 0..count {
            let window: Retained<AnyObject> = msg_send![&windows, objectAtIndex: i];
            // The icon's own window is another class.
            let titled: usize = msg_send![&window, styleMask];
            if titled & 1 != 0 {
                let alpha = if on { 0.0f64 } else { 1.0 };
                let () = msg_send![&window, setAlphaValue: alpha];
                let () = msg_send![&window, setIgnoresMouseEvents: on];
            }
        }
    }
}

/// Out of sight; who had the keyboard before has it again.
fn hide() {
    HIDDEN.store(true, Ordering::Relaxed);
    unsafe {
        // NSApplicationActivationPolicyAccessory
        let _: bool = msg_send![&app(), setActivationPolicy: 1isize];
        let () = msg_send![&app(), hide: std::ptr::null::<AnyObject>()];
    }
}

fn show() {
    HIDDEN.store(false, Ordering::Relaxed);
    clear(false);
    unsafe {
        let _: bool = msg_send![&app(), setActivationPolicy: 0isize];
        let () = msg_send![&app(), unhide: std::ptr::null::<AnyObject>()];
        let () = msg_send![&app(), activateIgnoringOtherApps: true];
    }
}

fn wake() {
    CTX.with(|ctx| {
        if let Some(ctx) = ctx.get() {
            ctx.request_repaint();
        }
    });
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "YCClockIcon"]
    struct Target;

    impl Target {
        #[unsafe(method(open:))]
        fn open(&self, _: *mut AnyObject) {
            show();
            wake();
        }

        #[unsafe(method(asked:))]
        fn asked(&self, item: &AnyObject) {
            let tag: isize = unsafe { msg_send![item, tag] };
            ASKED.fetch_or(tag as u8, Ordering::Relaxed);
            wake();
        }

        /// The Dock, Finder or ⌘Tab brought it.
        #[unsafe(method(active:))]
        fn active(&self, _: *mut AnyObject) {
            if HIDDEN.load(Ordering::Relaxed) {
                show();
                wake();
            }
        }
    }
);

/// The icon beside the clock.
struct Icon {
    button: Retained<AnyObject>,
    says: Retained<AnyObject>,
    pause: Retained<AnyObject>,
    login: Retained<AnyObject>,
    _all: [Retained<AnyObject>; 3],
}

fn text(text: &str) -> Retained<NSString> {
    NSString::from_str(text)
}

impl Icon {
    fn new(main: MainThreadMarker) -> Self {
        unsafe {
            let target: Retained<Target> = msg_send![Target::alloc(main), init];
            let target: Retained<AnyObject> = Retained::cast_unchecked(target);
            let center: Retained<AnyObject> =
                msg_send![class!(NSNotificationCenter), defaultCenter];
            let () = msg_send![&center, addObserver: &*target, selector: sel!(active:),
                name: &*text("NSApplicationDidBecomeActiveNotification"), object: std::ptr::null::<AnyObject>()];
            let menu: Retained<AnyObject> = msg_send![class!(NSMenu), new];
            let () = msg_send![&menu, setAutoenablesItems: false];
            let add = |title: &str, tag: u8| {
                let item: Retained<AnyObject> = msg_send![class!(NSMenuItem), new];
                let () = msg_send![&item, setTitle: &*text(title)];
                let () = msg_send![&item, setTag: tag as isize];
                let () = msg_send![&item, setTarget: &*target];
                let action = if tag == 0 { sel!(open:) } else { sel!(asked:) };
                let () = msg_send![&item, setAction: action];
                let () = msg_send![&menu, addItem: &*item];
                item
            };
            let line = || {
                let line: Retained<AnyObject> = msg_send![class!(NSMenuItem), separatorItem];
                let () = msg_send![&menu, addItem: &*line];
            };
            let says = add("YC Studio", 0);
            let () = msg_send![&says, setEnabled: false];
            line();
            add("Abrir YC Studio", 0);
            let pause = add("Pausar", PAUSE);
            let login = add("Abrir al prender la Mac", LOGIN);
            line();
            add("Salir de YC Studio", QUIT);
            let bar: Retained<AnyObject> = msg_send![class!(NSStatusBar), systemStatusBar];
            // NSVariableStatusItemLength
            let item: Retained<AnyObject> = msg_send![&bar, statusItemWithLength: -1.0f64];
            let () = msg_send![&item, setMenu: &*menu];
            let button: Retained<AnyObject> = msg_send![&item, button];
            Self {
                button,
                says,
                pause,
                login,
                _all: [target, menu, item],
            }
        }
    }

    fn tell(&self, shown: &Shown) {
        let Shown {
            paused,
            login,
            used,
        } = *shown;
        unsafe {
            let title = |item: &AnyObject, says: &str| {
                let () = msg_send![item, setTitle: &*text(says)];
            };
            title(
                &self.says,
                match (paused, used) {
                    (true, _) => "En pausa: ningún celular puede usar tus plugins",
                    (_, 0) => "Lista para abrir tus plugins desde el celular",
                    (_, 1) => "Un celular tiene abierto un plugin",
                    _ => "Varios celulares tienen abiertos plugins",
                },
            );
            title(&self.pause, if paused { "Continuar" } else { "Pausar" });
            let () = msg_send![&self.login, setState: isize::from(login)];
            let name = if paused { "pause.circle" } else { "pianokeys" };
            let image: Option<Retained<AnyObject>> = msg_send![class!(NSImage), imageWithSystemSymbolName: &*text(name),
                accessibilityDescription: &*text("YC Studio")];
            match image {
                Some(image) => {
                    let () = msg_send![&self.button, setImage: &*image];
                }
                None => title(&self.button, "YC"),
            }
            let () = msg_send![&self.button, setAppearsDisabled: paused];
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Shown {
    paused: bool,
    login: bool,
    /// Plugins' windows open on phones.
    used: usize,
}

#[derive(Default)]
pub(super) struct Background {
    /// Started out of sight: its window is to be hidden once it is there. Frames left.
    starts: Option<u8>,
    icon: Option<Icon>,
    shown: Option<Shown>,
    paused: bool,
    /// Only with `YC_FRAMES`, which the checks on GitHub set: the frames since then.
    frames: Option<(Instant, u32)>,
}

/// What macOS runs when the user signs in.
fn agent() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(
        PathBuf::from(home)
            .join("Library/LaunchAgents")
            .join(format!("{AGENT}.plist")),
    )
}

/// The app opens by itself when the user signs in, or no longer. Only the one in Applications: a copy tried elsewhere
/// is not to come back.
fn at_login(on: bool) {
    let Some(path) = agent() else { return };
    if !on {
        let _ = std::fs::remove_file(path);
        return;
    }
    let Some(bundle) = super::mac_update::running_bundle() else {
        return;
    };
    if !bundle.components().any(|c| c.as_os_str() == "Applications") {
        return;
    }
    let bundle = bundle
        .to_string_lossy()
        .replace('&', "&amp;")
        .replace('<', "&lt;");
    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>Label</key><string>{AGENT}</string>
  <key>ProgramArguments</key><array><string>/usr/bin/open</string><string>-g</string><string>{bundle}</string><string>--args</string><string>{ARG}</string></array>
  <key>RunAtLoad</key><true/>
  <key>AssociatedBundleIdentifiers</key><string>dev.ycstudio.desktop</string>
</dict></plist>
"#
    );
    if std::fs::read_to_string(&path).is_ok_and(|there| there == plist) {
        return;
    }
    if let Some(folder) = path.parent() {
        let _ = std::fs::create_dir_all(folder);
    }
    if let Err(err) = std::fs::write(&path, plist) {
        eprintln!("background: {}: {err}", path.display());
    }
}

/// Without naps, which hold back what a hidden app does; the Mac may still go to sleep.
fn stay_awake() {
    unsafe {
        let info: Retained<AnyObject> = msg_send![class!(NSProcessInfo), processInfo];
        // NSActivityUserInitiatedAllowingIdleSystemSleep
        let on: Retained<AnyObject> =
            msg_send![&info, beginActivityWithOptions: 0x00EF_FFFFu64, reason: &*text("phone")];
        std::mem::forget(on);
    }
}

impl Background {
    pub(super) fn new() -> Self {
        Self {
            starts: started().then_some(3),
            paused: load_secret(PAUSED).is_some(),
            frames: std::env::var_os("YC_FRAMES").map(|_| (Instant::now(), 0)),
            ..Self::default()
        }
    }

    /// Nothing may be asked of this Mac from elsewhere.
    pub(super) fn paused(&self) -> bool {
        self.paused
    }
}

impl HoneydewApp {
    /// Whether closing the window leaves the app there: a phone may need it.
    pub(super) fn stays(&self) -> bool {
        self.background.icon.is_some() && !self.background.paused
    }

    /// Closes the window and nothing else.
    pub(super) fn leave_window(&mut self) {
        self.fall_silent();
        hide();
    }

    /// The frame's last: nobody sees what a hidden window draws, so it draws nothing.
    pub(super) fn background_end(&mut self, ctx: &egui::Context) {
        if let Some((from, frames)) = &mut self.background.frames {
            *frames += 1;
            if from.elapsed().as_secs() >= 10 {
                let causes = ctx.repaint_causes();
                eprintln!("{frames} frames in 10 s, the last for {causes:?}");
                (*from, *frames) = (Instant::now(), 0);
            }
        }
        if HIDDEN.load(Ordering::Relaxed) {
            ctx.graphics_mut(|g| *g = egui::layers::GraphicLayers::default());
        }
    }

    /// Each frame.
    pub(super) fn background_ui(&mut self, ctx: &egui::Context) {
        let Some(main) = MainThreadMarker::new() else {
            return;
        };
        if let Some(left) = self.background.starts {
            // eframe shows the window after the first frame.
            if left > 1 {
                clear(true);
                self.background.starts = Some(left - 1);
                ctx.request_repaint();
            } else {
                self.background.starts = None;
                hide();
            }
        }
        // Paused it has no connection, and is known to be.
        let paired = self.discord.paired() || self.background.paused;
        if self.background.icon.is_none() {
            // A Mac that no phone uses is as it always was; out of sight, there is no other way back to the window.
            if !paired && !started() {
                return;
            }
            CTX.with(|known| {
                let _ = known.set(ctx.clone());
            });
            self.background.icon = Some(Icon::new(main));
            stay_awake();
            at_login(load_secret(BY_HAND).is_none());
        }
        let asked = ASKED.swap(0, Ordering::Relaxed);
        if asked & PAUSE != 0 {
            let paused = !self.background.paused;
            self.background.paused = paused;
            keep(PAUSED, paused);
            if paused {
                self.discord.pause();
            }
        }
        if asked & LOGIN != 0 {
            let on = load_secret(BY_HAND).is_some();
            keep(BY_HAND, !on);
            at_login(on);
            self.background.shown = None;
        }
        if asked & QUIT != 0 {
            self.quit_now(ctx);
        }
        let used = self.discord.used();
        let same = |shown: &Shown| (shown.paused, shown.used) == (self.background.paused, used);
        if !self.background.shown.as_ref().is_some_and(same) {
            let shown = Shown {
                paused: self.background.paused,
                login: load_secret(BY_HAND).is_none(),
                used,
            };
            if let Some(icon) = &self.background.icon {
                icon.tell(&shown);
            }
            self.background.shown = Some(shown);
        }
    }
}

/// A choice kept by a file that is there or not.
fn keep(name: &str, on: bool) {
    let kept = match on {
        true => store_secret(name, "1"),
        false => super::discord::drop_secret(name),
    };
    if let Err(err) = kept {
        eprintln!("background: {name}: {err}");
    }
}
