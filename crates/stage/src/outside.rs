//! An installer's windows, seen and touched from the phone. They are another program's, on the Mac's own screen, as if
//! somebody were at it: macOS asks the user once whether YC Studio may see the screen and press for them. Only the
//! windows of what was opened, and of the system's questions about it, are shown and pressed.

use std::collections::HashSet;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

use crate::mac::window_picture;
use crate::picture::Picture;
use crate::wire::{self, JSON, Order, PICTURE, Said};

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn CGWindowListCopyWindowInfo(which: u32, window: u32) -> *mut AnyObject;
    fn CGRectMakeWithDictionaryRepresentation(from: *const AnyObject, to: *mut NSRect) -> bool;
    fn CGPreflightScreenCaptureAccess() -> bool;
    fn CGRequestScreenCaptureAccess() -> bool;
    fn AXIsProcessTrustedWithOptions(options: *const AnyObject) -> u8;
    fn CGEventSourceSecondsSinceLastEventType(state: i32, kind: u32) -> f64;
    fn CGEventCreate(source: *const c_void) -> *mut c_void;
    fn CGEventGetLocation(event: *mut c_void) -> NSPoint;
    fn CGEventCreateMouseEvent(
        source: *const c_void,
        kind: u32,
        at: NSPoint,
        button: u32,
    ) -> *mut c_void;
    fn CGEventCreateKeyboardEvent(source: *const c_void, key: u16, down: bool) -> *mut c_void;
    fn CGEventKeyboardSetUnicodeString(event: *mut c_void, length: usize, text: *const u16);
    fn CGEventCreateScrollWheelEvent2(
        source: *const c_void,
        unit: u32,
        count: u32,
        a: i32,
        b: i32,
        c: i32,
    ) -> *mut c_void;
    fn CGEventSetIntegerValueField(event: *mut c_void, field: u32, value: i64);
    fn CGEventPost(tap: u32, event: *mut c_void);
    fn CGWarpMouseCursorPosition(at: NSPoint) -> i32;
}
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(what: *const c_void);
}
unsafe extern "C" {
    fn proc_pidpath(pid: i32, into: *mut u8, size: u32) -> i32;
}

/// Whoever touched the Mac this little ago is at it.
const AT_IT: f64 = 90.;
/// Pictures on their way to the phone, and how long one may take before another goes all the same.
const AHEAD: u32 = 2;
const LOST: Duration = Duration::from_secs(4);
/// Who asks for the Mac's password, and tells of what it does not open.
const ASKERS: [&str; 5] = [
    "/SecurityAgent",
    "/coreauthd",
    "/CoreServicesUIAgent",
    "/UserNotificationCenter",
    "/universalAccessAuthWarn",
];

/// Whether somebody is using the Mac now.
pub fn somebody() -> bool {
    // kCGEventSourceStateHIDSystemState, kCGAnyInputEventType
    unsafe { CGEventSourceSecondsSinceLastEventType(1, u32::MAX) < AT_IT }
}

/// What the user has to allow on the Mac, once; macOS shows its question for it.
pub fn missing() -> Option<String> {
    let (see, touch) = unsafe {
        let see = CGPreflightScreenCaptureAccess() || CGRequestScreenCaptureAccess();
        let yes: Retained<AnyObject> = msg_send![class!(NSNumber), numberWithBool: true];
        let options: Retained<AnyObject> = msg_send![class!(NSDictionary), dictionaryWithObject: &*yes,
            forKey: &*NSString::from_str("AXTrustedCheckOptionPrompt")];
        (see, AXIsProcessTrustedWithOptions(&*options) != 0)
    };
    let what = match (see, touch) {
        (true, true) => return None,
        (false, true) => "Grabación de pantalla",
        (true, false) => "Accesibilidad",
        (false, false) => "Grabación de pantalla y en Accesibilidad",
    };
    Some(format!(
        "Falta un permiso que solo se da en la Mac, una vez: Ajustes del Sistema, Privacidad y seguridad, activa YC Studio en {what}. Después abre YC Studio otra vez."
    ))
}

struct Shown {
    id: u32,
    pid: i32,
    at: NSRect,
    layer: i64,
}

/// Every window on the screen, the front ones first. Not the Dock's, which is as large as the screen and lets touches
/// through.
fn windows() -> Vec<Shown> {
    autoreleasepool(|_| unsafe {
        // kCGWindowListOptionOnScreenOnly and ExcludeDesktopElements
        let all = CGWindowListCopyWindowInfo(1 | 1 << 4, 0);
        if all.is_null() {
            return Vec::new();
        }
        let count: usize = msg_send![all, count];
        let mut windows = Vec::new();
        for i in 0..count {
            let one: *mut AnyObject = msg_send![all, objectAtIndex: i];
            let value = |key: &str| -> *mut AnyObject {
                msg_send![one, objectForKey: &*NSString::from_str(key)]
            };
            let number = |key: &str| -> i64 {
                let of = value(key);
                if of.is_null() {
                    0
                } else {
                    msg_send![of, longLongValue]
                }
            };
            let bounds = value("kCGWindowBounds");
            let mut at = NSRect::new(NSPoint::new(0., 0.), NSSize::ZERO);
            if bounds.is_null() || !CGRectMakeWithDictionaryRepresentation(bounds, &mut at) {
                continue;
            }
            let alpha = value("kCGWindowAlpha");
            let alpha: f64 = if alpha.is_null() {
                1.
            } else {
                msg_send![alpha, doubleValue]
            };
            let pid = number("kCGWindowOwnerPID") as i32;
            if alpha > 0.05 && !program(pid).ends_with("Dock.app/Contents/MacOS/Dock") {
                windows.push(Shown {
                    id: number("kCGWindowNumber") as u32,
                    pid,
                    at,
                    layer: number("kCGWindowLayer"),
                });
            }
        }
        CFRelease(all.cast());
        windows
    })
}

fn program(pid: i32) -> PathBuf {
    let mut path = vec![0u8; 4096];
    let size = unsafe { proc_pidpath(pid, path.as_mut_ptr(), path.len() as u32) };
    path.truncate(size.max(0) as usize);
    PathBuf::from(String::from_utf8_lossy(&path).into_owned())
}

/// Every process there is.
fn processes() -> HashSet<i32> {
    let asked = Command::new("/bin/ps").args(["-axo", "pid="]).output();
    let said = asked.map(|o| o.stdout).unwrap_or_default();
    (String::from_utf8_lossy(&said).split_whitespace())
        .filter_map(|pid| pid.parse().ok())
        .collect()
}

fn has(rect: &NSRect, at: NSPoint) -> bool {
    let (x, y) = (at.x - rect.origin.x, at.y - rect.origin.y);
    x >= 0. && y >= 0. && x < rect.size.width && y < rect.size.height
}

fn meet(a: &NSRect, b: &NSRect) -> bool {
    a.origin.x < b.origin.x + b.size.width
        && b.origin.x < a.origin.x + a.size.width
        && a.origin.y < b.origin.y + b.size.height
        && b.origin.y < a.origin.y + a.size.height
}

fn around(a: NSRect, b: &NSRect) -> NSRect {
    let (left, top) = (a.origin.x.min(b.origin.x), a.origin.y.min(b.origin.y));
    let right = (a.origin.x + a.size.width).max(b.origin.x + b.size.width);
    let bottom = (a.origin.y + a.size.height).max(b.origin.y + b.size.height);
    NSRect::new(
        NSPoint::new(left, top),
        NSSize::new(right - left, bottom - top),
    )
}

/// An installer that is open; dropped, it is asked to quit.
pub struct Installer {
    orders: Sender<Order>,
}

impl Installer {
    /// Opens the program at `path`, or the package with the system's installer. `show` takes what the phone is to have,
    /// as the plugins' windows say it ([`crate::host::Window`]).
    pub fn open(
        path: &Path,
        show: impl FnMut(u8, Vec<u8>) -> bool + Send + 'static,
    ) -> Result<Self, String> {
        let before = processes();
        let package = path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("pkg") || e.eq_ignore_ascii_case("mpkg"));
        let bundle = match package {
            true => PathBuf::from("/System/Library/CoreServices/Installer.app"),
            false => path.canonicalize().unwrap_or_else(|_| path.to_owned()),
        };
        let mut open = Command::new("/usr/bin/open");
        if package {
            open.arg("-a").arg(&bundle);
        }
        let opened = open.arg(path).stdin(Stdio::null()).output();
        let opened = opened.map_err(|e| e.to_string())?;
        if !opened.status.success() {
            let why = String::from_utf8_lossy(&opened.stderr);
            return Err(format!("La Mac no lo abrió: {}", why.trim()));
        }
        let (orders, ordered) = channel();
        let mut run = Run {
            before,
            bundle,
            show: Box::new(show),
            last: Picture::default(),
            at: NSRect::new(NSPoint::new(0., 0.), NSSize::ZERO),
            mouse: None,
            pressed: false,
            sent: 0,
            seen: 0,
            told: Instant::now(),
        };
        std::thread::spawn(move || run.go(&ordered));
        Ok(Self { orders })
    }

    pub fn order(&self, order: &[u8]) {
        if let Ok(order) = serde_json::from_slice(order) {
            let _ = self.orders.send(order);
        }
    }
}

struct Run {
    /// What ran already: none of it is the installer's.
    before: HashSet<i32>,
    bundle: PathBuf,
    show: Box<dyn FnMut(u8, Vec<u8>) -> bool + Send>,
    last: Picture,
    /// Where on the screen the last picture is of.
    at: NSRect,
    /// Where the mouse was before the finger came down, to put it back.
    mouse: Option<NSPoint>,
    pressed: bool,
    sent: u32,
    seen: u32,
    told: Instant,
}

impl Run {
    fn go(&mut self, orders: &Receiver<Order>) {
        let (start, mut there, mut open) = (Instant::now(), Instant::now(), false);
        let mut looked = Instant::now();
        loop {
            match orders.recv_timeout(Duration::from_millis(60)) {
                Ok(order) => self.ordered(order),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            if looked.elapsed() < Duration::from_millis(180) {
                continue;
            }
            looked = Instant::now();
            let mine = self.mine();
            if mine.is_empty() {
                let wait = Duration::from_secs(if open { 6 } else { 40 });
                if there.max(start).elapsed() > wait {
                    let said = match open {
                        true => Said::Ended,
                        false => Said::Failed("El instalador no abrió ninguna ventana.".into()),
                    };
                    self.say(&said);
                    break;
                }
                continue;
            }
            there = Instant::now();
            if !open {
                open = true;
                let name = self.bundle.file_stem().unwrap_or_default();
                let name = name.to_string_lossy().into_owned();
                self.say(&Said::Open {
                    name,
                    instrument: false,
                });
            }
            if !self.picture(&mine) {
                break;
            }
        }
        self.quit();
    }

    fn say(&mut self, said: &Said) -> bool {
        (self.show)(JSON, serde_json::to_vec(said).unwrap_or_default())
    }

    fn is_mine(&self, pid: i32) -> bool {
        let path = program(pid);
        path.starts_with(&self.bundle)
            || !self.before.contains(&pid) && !path.starts_with("/System/Applications")
            || ASKERS
                .iter()
                .any(|end| path.to_string_lossy().ends_with(end))
    }

    /// The front window of the installer and those that touch it, the front ones first.
    fn mine(&self) -> Vec<Shown> {
        let all = windows().into_iter().filter(|w| {
            w.at.size.width > 40. && w.at.size.height > 40. && w.layer < 2000 && self.is_mine(w.pid)
        });
        let mut all: Vec<_> = all.collect();
        if let Some(front) = all.first().map(|w| w.at) {
            all.retain(|w| meet(&w.at, &front));
        }
        all
    }

    /// Whether the phone still takes them.
    fn picture(&mut self, mine: &[Shown]) -> bool {
        if self.sent - self.seen >= AHEAD && self.told.elapsed() < LOST {
            return true;
        }
        let all: Vec<_> = (mine.iter().rev())
            .filter_map(|w| Some((w, window_picture(w.id)?)))
            .collect();
        let Some((front, picture)) = all.last() else {
            return true;
        };
        let scale = (picture.width as f64 / front.at.size.width).max(1.);
        let at = mine.iter().fold(front.at, |all, w| around(all, &w.at));
        let pixels = |points: f64| (points * scale).round().max(0.) as usize;
        let (width, height) = (pixels(at.size.width), pixels(at.size.height));
        let mut now = Picture {
            width,
            height,
            row: width * 4,
            bytes: [24, 22, 20, 255].repeat(width * height),
        };
        for (window, picture) in &all {
            let (x, y) = (
                window.at.origin.x - at.origin.x,
                window.at.origin.y - at.origin.y,
            );
            now.put(picture, pixels(x), pixels(y));
        }
        // What a finger touches is where the phone sees it.
        self.at = at;
        let Some(area) = now.changed(&self.last) else {
            return true;
        };
        let Some(jpeg) = now.jpeg(area, 72) else {
            return true;
        };
        self.sent += 1;
        self.told = Instant::now();
        self.last = now;
        let size = [width, height];
        (wire::parts(self.sent, area, size, &jpeg).into_iter()).all(|p| (self.show)(PICTURE, p))
    }

    fn ordered(&mut self, order: Order) {
        let on = |x: f64, y: f64| {
            NSPoint::new(
                self.at.origin.x + x * self.at.size.width,
                self.at.origin.y + y * self.at.size.height,
            )
        };
        match order {
            Order::Seen(number) => self.seen = self.seen.max(number.min(self.sent)),
            Order::Down(x, y) => {
                let at = on(x, y);
                if !self.front(at) {
                    return;
                }
                unsafe {
                    let now = CGEventCreate(std::ptr::null());
                    self.mouse = Some(CGEventGetLocation(now));
                    CFRelease(now);
                }
                self.pressed = true;
                press(5, at);
                press(1, at);
            }
            Order::Drag(x, y) if self.pressed => press(6, on(x, y)),
            Order::Up(x, y) if self.pressed => {
                press(2, on(x, y));
                self.pressed = false;
                // Once the program has seen it.
                std::thread::sleep(Duration::from_millis(60));
                if let Some(mouse) = self.mouse.take() {
                    unsafe { CGWarpMouseCursorPosition(mouse) };
                }
            }
            Order::Wheel(x, y, down, right) => {
                let at = on(x, y);
                if self.front(at) {
                    press(5, at);
                    unsafe {
                        let it = CGEventCreateScrollWheelEvent2(
                            std::ptr::null(),
                            1,
                            2,
                            -down.round() as i32,
                            -right.round() as i32,
                            0,
                        );
                        CGEventPost(0, it);
                        CFRelease(it);
                    }
                }
            }
            // Only where the installer, or the question of its password, has the keyboard.
            Order::Text(text) if self.has_keyboard() => type_in(&text),
            _ => {}
        }
    }

    /// Whether what is at that place of the screen is the installer's, after bringing it to the front if it was not.
    fn front(&self, at: NSPoint) -> bool {
        let ours = || {
            let all = windows();
            let top = all.iter().find(|w| w.layer < 2000 && has(&w.at, at))?;
            self.is_mine(top.pid).then_some(top.pid)
        };
        let Some(pid) = ours() else {
            let _ = Command::new("/usr/bin/open").arg(&self.bundle).status();
            std::thread::sleep(Duration::from_millis(400));
            return ours().is_some();
        };
        // A program that is not the one in use takes a first click as "come here" and no more.
        if activate(pid) {
            std::thread::sleep(Duration::from_millis(300));
        }
        true
    }

    fn has_keyboard(&self) -> bool {
        let front = windows()
            .into_iter()
            .find(|w| w.at.size.height > 40. && w.layer < 2000);
        front.is_some_and(|w| self.is_mine(w.pid))
    }

    fn quit(&self) {
        let own: HashSet<i32> = (windows().iter().map(|w| w.pid))
            .filter(|&pid| !self.before.contains(&pid) && self.is_mine(pid))
            .filter(|&pid| {
                !ASKERS
                    .iter()
                    .any(|a| program(pid).to_string_lossy().ends_with(a))
            })
            .collect();
        for pid in own {
            autoreleasepool(|_| unsafe {
                let app: *mut AnyObject = msg_send![class!(NSRunningApplication), runningApplicationWithProcessIdentifier: pid];
                if !app.is_null() {
                    let _: bool = msg_send![app, terminate];
                }
            });
        }
    }
}

/// Makes `pid` the program in use; whether it was not and could be.
fn activate(pid: i32) -> bool {
    autoreleasepool(|_| unsafe {
        let app: *mut AnyObject =
            msg_send![class!(NSRunningApplication), runningApplicationWithProcessIdentifier: pid];
        if app.is_null() {
            return false;
        }
        let active: bool = msg_send![app, isActive];
        // NSApplicationActivateIgnoringOtherApps
        !active && msg_send![app, activateWithOptions: 2usize]
    })
}

/// `kind`, a CGEventType: 1 the button goes down, 2 up, 5 the mouse moves, 6 with the button held.
fn press(kind: u32, at: NSPoint) {
    unsafe {
        let event = CGEventCreateMouseEvent(std::ptr::null(), kind, at, 0);
        if kind != 5 {
            // kCGMouseEventClickState
            CGEventSetIntegerValueField(event, 1, 1);
        }
        CGEventPost(0, event);
        CFRelease(event);
    }
}

fn type_in(text: &str) {
    for letter in text.chars() {
        let key = match letter {
            '\n' => 36,
            '\t' => 48,
            '\u{8}' => 51,
            _ => 0,
        };
        let mut units = [0u16; 2];
        let units = letter.encode_utf16(&mut units);
        for down in [true, false] {
            unsafe {
                let event = CGEventCreateKeyboardEvent(std::ptr::null(), key, down);
                if key == 0 {
                    CGEventKeyboardSetUnicodeString(event, units.len(), units.as_ptr());
                }
                CGEventPost(0, event);
                CFRelease(event);
            }
            std::thread::sleep(Duration::from_millis(8));
        }
    }
}
