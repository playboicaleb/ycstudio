//! The plugin's process on a Mac. Its windows are on the screen for the system, so the plugins draw as ever, but at a
//! level under the desktop picture, and the app is never the active one. Everything that could bring one of them up (a
//! level of its own, a menu, a file dialog) is answered here instead ([`keep_under`]).

use std::cell::{Cell, RefCell};
use std::ffi::{c_char, c_void};
use std::path::Path;
use std::time::Duration;

use honeydew_mapper::child::load;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::{AnyClass, AnyObject, Bool, ClassBuilder, Imp, Sel};
use objc2::{ClassType, MainThreadMarker, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSBackingStoreType, NSEvent,
    NSEventModifierFlags, NSEventType, NSView, NSWindow, NSWindowCollectionBehavior,
    NSWindowStyleMask,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
use os_host::{Format, SharedPlugin};

use crate::apart::{finger, keep_apart, mouse};
use crate::picture::Picture;

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGWindowLevelForKey(key: i32) -> i32;
    fn CGWindowListCreateImage(
        bounds: NSRect,
        which: u32,
        window: u32,
        options: u32,
    ) -> *mut c_void;
    fn CGImageGetWidth(image: *mut c_void) -> usize;
    fn CGImageGetHeight(image: *mut c_void) -> usize;
    fn CGImageGetBytesPerRow(image: *mut c_void) -> usize;
    fn CGImageGetBitsPerPixel(image: *mut c_void) -> usize;
    fn CGImageGetDataProvider(image: *mut c_void) -> *mut c_void;
    fn CGDataProviderCopyData(provider: *mut c_void) -> *const c_void;
    fn CGImageRelease(image: *mut c_void);
    fn CGPreflightScreenCaptureAccess() -> bool;
}
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFDataGetBytePtr(data: *const c_void) -> *const u8;
    fn CFDataGetLength(data: *const c_void) -> isize;
    fn CFRelease(what: *const c_void);
}
unsafe extern "C" {
    fn class_replaceMethod(
        class: *const AnyClass,
        name: Sel,
        imp: Imp,
        types: *const c_char,
    ) -> Option<Imp>;
    fn class_getInstanceMethod(class: *const AnyClass, name: Sel) -> *const c_void;
    fn method_getImplementation(method: *const c_void) -> Imp;
    fn method_getTypeEncoding(method: *const c_void) -> *const c_char;
    fn setpriority(which: i32, who: u32, priority: i32) -> i32;
}

/// Left of every screen. What it opens comes back to one, under the desktop picture.
const AWAY: NSPoint = NSPoint::new(-20_000., 200.);
const DESKTOP_LEVEL_KEY: i32 = 2;

fn under() -> isize {
    unsafe { CGWindowLevelForKey(DESKTOP_LEVEL_KEY) as isize - 1 }
}

/// The system's own methods that [`keep_under`] stands before.
#[derive(Clone, Copy, Default)]
struct Own {
    set_level: Option<Imp>,
    order: Option<Imp>,
    front: Option<Imp>,
    key_front: Option<Imp>,
    regardless: Option<Imp>,
}
thread_local! {
    static OWN: Cell<Own> = const { Cell::new(Own { set_level: None, order: None, front: None, key_front: None, regardless: None }) };
}

type WithLevel = unsafe extern "C-unwind" fn(&AnyObject, Sel, isize);
type WithOrder = unsafe extern "C-unwind" fn(&AnyObject, Sel, isize, isize);
type WithSender = unsafe extern "C-unwind" fn(&AnyObject, Sel, *mut AnyObject);
type Plain = unsafe extern "C-unwind" fn(&AnyObject, Sel);

unsafe extern "C-unwind" fn set_level(window: &AnyObject, sel: Sel, _: isize) {
    if let Some(own) = OWN.get().set_level {
        let own: WithLevel = unsafe { std::mem::transmute(own) };
        unsafe { own(window, sel, under()) };
    }
}
fn lower(window: &AnyObject) {
    unsafe { set_level(window, sel!(setLevel:), 0) };
}
unsafe extern "C-unwind" fn order(window: &AnyObject, sel: Sel, place: isize, other: isize) {
    lower(window);
    if let Some(own) = OWN.get().order {
        let own: WithOrder = unsafe { std::mem::transmute(own) };
        unsafe { own(window, sel, place, other) };
    }
}
unsafe extern "C-unwind" fn front(window: &AnyObject, sel: Sel, sender: *mut AnyObject) {
    lower(window);
    if let Some(own) = OWN.get().front {
        let own: WithSender = unsafe { std::mem::transmute(own) };
        unsafe { own(window, sel, sender) };
    }
}
unsafe extern "C-unwind" fn key_front(window: &AnyObject, sel: Sel, sender: *mut AnyObject) {
    lower(window);
    if let Some(own) = OWN.get().key_front {
        let own: WithSender = unsafe { std::mem::transmute(own) };
        unsafe { own(window, sel, sender) };
    }
}
unsafe extern "C-unwind" fn regardless(window: &AnyObject, sel: Sel) {
    lower(window);
    if let Some(own) = OWN.get().regardless {
        let own: Plain = unsafe { std::mem::transmute(own) };
        unsafe { own(window, sel) };
    }
}
unsafe extern "C-unwind" fn yes(_: &AnyObject, _: Sel) -> Bool {
    Bool::YES
}
/// The phone's finger is this process's mouse.
unsafe extern "C-unwind" fn mouse_at(_: &AnyObject, _: Sel) -> NSPoint {
    mouse().0
}
unsafe extern "C-unwind" fn mouse_in(window: &AnyObject, _: Sel) -> NSPoint {
    let (at, frame): (_, NSRect) = (mouse().0, unsafe { msg_send![window, frame] });
    NSPoint::new(at.x - frame.origin.x, at.y - frame.origin.y)
}
unsafe extern "C-unwind" fn buttons(_: &AnyObject, _: Sel) -> usize {
    usize::from(mouse().1)
}
/// The system says none of a window off the screen, and plugins that ask take no press then.
unsafe extern "C-unwind" fn window_at(_: &AnyObject, _: Sel, at: NSPoint, below: isize) -> isize {
    let all = MainThreadMarker::new().map_or(Vec::new(), windows);
    let from = all.iter().position(|w| w.windowNumber() == below);
    let mut under = all.iter().skip(from.map_or(0, |i| i + 1));
    (under.find(|w| has(w.frame(), at))).map_or(0, |w| w.windowNumber())
}
/// A window on no screen gets no beat to draw at in JUCE, which follows the display of its window's screen.
unsafe extern "C-unwind" fn screen(_: &AnyObject, _: Sel) -> *mut AnyObject {
    unsafe {
        let all: *mut AnyObject = msg_send![objc2::class!(NSScreen), screens];
        msg_send![all, firstObject]
    }
}
unsafe extern "C-unwind" fn nothing(_: &AnyObject, _: Sel) {}
unsafe extern "C-unwind" fn nothing_with(_: &AnyObject, _: Sel, _: usize) {}
unsafe extern "C-unwind" fn nothing_with_three(
    _: &AnyObject,
    _: Sel,
    _: usize,
    _: usize,
    _: usize,
) {
}
unsafe extern "C-unwind" fn no_with(_: &AnyObject, _: Sel, _: usize) -> Bool {
    Bool::NO
}
unsafe extern "C-unwind" fn no_with_two(_: &AnyObject, _: Sel, _: usize, _: usize) -> Bool {
    Bool::NO
}
/// NSModalResponseCancel: a file dialog is another program's window, which would come up on the Mac's screen.
unsafe extern "C-unwind" fn cancel(_: &AnyObject, _: Sel) -> isize {
    0
}
/// NSWindowOcclusionStateVisible: what only draws while it is seen goes on drawing.
unsafe extern "C-unwind" fn seen(_: &AnyObject, _: Sel) -> usize {
    1 << 1
}

fn replace(class: &AnyClass, name: Sel, with: Imp) -> Option<Imp> {
    unsafe {
        let method = class_getInstanceMethod(class, name);
        if method.is_null() {
            return None;
        }
        let was = method_getImplementation(method);
        class_replaceMethod(class, name, with, method_getTypeEncoding(method));
        Some(was)
    }
}

macro_rules! imp {
    ($f:expr, $t:ty) => {{
        let f: $t = $f;
        // SAFETY: a function of the method's own signature.
        unsafe { std::mem::transmute::<$t, Imp>(f) }
    }};
}

/// Every window of this process stays under the desktop picture, and it never becomes the active app, though what runs
/// in it is told that it is (many close their menus otherwise).
fn keep_under() {
    let window = NSWindow::class();
    OWN.set(Own {
        set_level: replace(window, sel!(setLevel:), imp!(set_level, WithLevel)),
        order: replace(
            window,
            sel!(orderWindow:relativeTo:),
            imp!(order, WithOrder),
        ),
        front: replace(window, sel!(orderFront:), imp!(front, WithSender)),
        key_front: replace(
            window,
            sel!(makeKeyAndOrderFront:),
            imp!(key_front, WithSender),
        ),
        regardless: replace(window, sel!(orderFrontRegardless), imp!(regardless, Plain)),
    });
    type Get = unsafe extern "C-unwind" fn(&AnyObject, Sel) -> Bool;
    type Number = unsafe extern "C-unwind" fn(&AnyObject, Sel) -> isize;
    type State = unsafe extern "C-unwind" fn(&AnyObject, Sel) -> usize;
    type Take = unsafe extern "C-unwind" fn(&AnyObject, Sel, usize);
    replace(window, sel!(occlusionState), imp!(seen, State));
    replace(
        window,
        sel!(setHidesOnDeactivate:),
        imp!(nothing_with, Take),
    );
    let app = NSApplication::class();
    replace(app, sel!(isActive), imp!(yes, Get));
    replace(
        app,
        sel!(activateIgnoringOtherApps:),
        imp!(nothing_with, Take),
    );
    replace(app, sel!(activate), imp!(nothing, Plain));
    type Point = unsafe extern "C-unwind" fn(&AnyObject, Sel) -> NSPoint;
    type Object = unsafe extern "C-unwind" fn(&AnyObject, Sel) -> *mut AnyObject;
    if std::env::var_os("YCSTAGE_EDGE").is_none() {
        replace(window, sel!(screen), imp!(screen, Object));
    }
    type Find = unsafe extern "C-unwind" fn(&AnyObject, Sel, NSPoint, isize) -> isize;
    replace(
        window,
        sel!(mouseLocationOutsideOfEventStream),
        imp!(mouse_in, Point),
    );
    // A key that nobody takes beeps.
    replace(window, sel!(noResponderFor:), imp!(nothing_with, Take));
    replace(
        window.metaclass(),
        sel!(windowNumberAtPoint:belowWindowWithWindowNumber:),
        imp!(window_at, Find),
    );
    let event = NSEvent::class().metaclass();
    replace(event, sel!(mouseLocation), imp!(mouse_at, Point));
    replace(event, sel!(pressedMouseButtons), imp!(buttons, State));
    let cursor = objc2::class!(NSCursor).metaclass();
    replace(cursor, sel!(hide), imp!(nothing, Plain));
    replace(cursor, sel!(unhide), imp!(nothing, Plain));
    // Folders and web pages would open on the Mac's screen.
    type Opens = unsafe extern "C-unwind" fn(&AnyObject, Sel, usize) -> Bool;
    type Shows = unsafe extern "C-unwind" fn(&AnyObject, Sel, usize, usize) -> Bool;
    type Starts = unsafe extern "C-unwind" fn(&AnyObject, Sel, usize, usize, usize);
    let finder = objc2::class!(NSWorkspace);
    for one in [sel!(openURL:), sel!(openFile:), sel!(launchApplication:)] {
        replace(finder, one, imp!(no_with, Opens));
    }
    let select = sel!(selectFile:inFileViewerRootedAtPath:);
    replace(finder, select, imp!(no_with_two, Shows));
    let select = sel!(activateFileViewerSelectingURLs:);
    replace(finder, select, imp!(nothing_with, Take));
    let open = sel!(openURL:configuration:completionHandler:);
    replace(finder, open, imp!(nothing_with_three, Starts));
    for name in [c"NSSavePanel", c"NSOpenPanel"] {
        if let Some(panel) = AnyClass::get(name) {
            replace(panel, sel!(runModal), imp!(cancel, Number));
            replace(
                panel,
                sel!(beginWithCompletionHandler:),
                imp!(nothing_with, Take),
            );
        }
    }
}

/// A window without a frame that takes the keyboard's keys and is told that it has it.
fn window_class() -> &'static AnyClass {
    let mut class = ClassBuilder::new(c"YCStageWindow", NSWindow::class()).expect("once");
    unsafe {
        for name in [
            sel!(canBecomeKeyWindow),
            sel!(isKeyWindow),
            sel!(isMainWindow),
        ] {
            class.add_method(name, yes as unsafe extern "C-unwind" fn(_, _) -> _);
        }
    }
    class.register()
}

/// Before anything else of the process: no icon in the Dock, little of the processor, no naps.
pub fn quiet() -> MainThreadMarker {
    let main = MainThreadMarker::new().expect("the main thread");
    unsafe {
        setpriority(0, 0, 5);
    }
    let app = NSApplication::sharedApplication(main);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    keep_under();
    keep_apart();
    app.finishLaunching();
    // NSActivityUserInitiatedAllowingIdleSystemSleep: the Mac may still go to sleep.
    unsafe {
        let info: Retained<AnyObject> = msg_send![objc2::class!(NSProcessInfo), processInfo];
        let why = NSString::from_str("plugin window");
        let on: Retained<AnyObject> = msg_send![&info, beginActivityWithOptions: 0x00FF_FFFFu64 & !(1u64 << 20), reason: &*why];
        std::mem::forget(on);
    }
    main
}

pub enum Mouse {
    Down,
    Drag,
    Up,
    /// Lines down and right.
    Wheel(f64, f64),
}

/// How far from the editor a window is still beside it, in points.
const NEAR: f64 = 1000.;

fn has(f: NSRect, at: NSPoint) -> bool {
    at.x >= f.origin.x
        && at.y >= f.origin.y
        && at.x < f.origin.x + f.size.width
        && at.y < f.origin.y + f.size.height
}

/// This process's visible windows, the front one first.
fn windows(main: MainThreadMarker) -> Vec<Retained<NSWindow>> {
    let app = NSApplication::sharedApplication(main);
    let list = |all: Retained<AnyObject>| -> Vec<Retained<NSWindow>> {
        let count: usize = unsafe { msg_send![&all, count] };
        (0..count)
            .map(|i| unsafe { msg_send![&all, objectAtIndex: i] })
            .collect()
    };
    let all = list(unsafe { msg_send![&app, windows] });
    let mut list = list(unsafe { msg_send![&app, orderedWindows] });
    // Panels and menus are not among the ordered ones.
    for w in all {
        if !list.contains(&w) {
            list.insert(0, w);
        }
    }
    list.retain(|w| w.isVisible() && w.windowNumber() > 0);
    list
}

pub struct Stage {
    main: MainThreadMarker,
    pub plugin: SharedPlugin,
    window: Retained<NSWindow>,
    view: Retained<NSView>,
    /// What the last picture showed, in AppKit's points from the bottom left.
    shown: Cell<NSRect>,
    /// The window a press began in has the whole of it.
    held: RefCell<Option<Retained<NSWindow>>>,
    pressed: Cell<(f64, NSPoint, isize)>,
    /// How far the windows that went to a screen are shown from where they are.
    brought: Cell<Option<(f64, f64)>>,
}

fn now() -> f64 {
    unsafe {
        let info: Retained<AnyObject> = msg_send![objc2::class!(NSProcessInfo), processInfo];
        msg_send![&info, systemUptime]
    }
}

impl Stage {
    /// Opens the first plugin of `path` that is `id` (any, if empty) in `state`, with its window.
    pub fn open(
        main: MainThreadMarker,
        path: &Path,
        format: Format,
        id: &str,
        state: &[u8],
        rate: u32,
    ) -> Result<Self, String> {
        let lib = load(path, format)?;
        let desc = (lib.plugins().iter())
            .find(|d| d.id == id || id.is_empty() && (d.is_instrument() || d.is_effect()))
            .ok_or("no está en su archivo")?
            .clone();
        let plugin = lib.create(&desc.id)?;
        let window: Retained<NSWindow> = unsafe {
            let new: *mut AnyObject = msg_send![window_class(), alloc];
            let new: *mut NSWindow = msg_send![
                new,
                initWithContentRect: NSRect::new(AWAY, NSSize::new(400., 300.)),
                styleMask: NSWindowStyleMask::Borderless,
                backing: NSBackingStoreType::Buffered,
                defer: false
            ];
            Retained::from_raw(new).ok_or("no hay ventana")?
        };
        unsafe { window.setReleasedWhenClosed(false) };
        window.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::Stationary
                | NSWindowCollectionBehavior::IgnoresCycle,
        );
        window.setAcceptsMouseMovedEvents(true);
        let view = window.contentView().ok_or("no hay ventana")?;
        let stage = Self {
            main,
            plugin,
            window,
            view,
            shown: Cell::new(NSRect::ZERO),
            held: RefCell::new(None),
            pressed: Cell::new((0., NSPoint::ZERO, 0)),
            brought: Cell::new(None),
        };
        {
            let mut p = stage.plugin.lock().map_err(|_| "se cerró")?;
            if !state.is_empty() {
                p.load_state(state);
            }
            if !p.activate(rate) {
                return Err("no arranca".into());
            }
            if !p.has_editor() {
                return Err("Ese plugin no tiene ventana".into());
            }
            stage.window.orderFrontRegardless();
            let size = p.open_editor(
                Retained::as_ptr(&stage.view) as *mut c_void,
                stage.scale() as f32,
            )?;
            stage.fit(size);
        }
        Ok(stage)
    }

    /// Pixels a point.
    fn scale(&self) -> f64 {
        let scale: f64 = unsafe { msg_send![&self.window, backingScaleFactor] };
        scale.max(1.)
    }

    fn fit(&self, (w, h): (u32, u32)) {
        let scale = self.scale();
        let size = NSSize::new(f64::from(w.max(1)) / scale, f64::from(h.max(1)) / scale);
        if self.view.frame().size != size {
            self.window.setContentSize(size);
            // For the tries: a point of it on the screen.
            if std::env::var_os("YCSTAGE_EDGE").is_some() {
                (self.window).setFrameOrigin(NSPoint::new(1. - size.width, AWAY.y));
            }
        }
    }

    /// The housekeeping of a host, and the system's events for `time`.
    pub fn run(&self, time: Duration) {
        autoreleasepool(|_| {
            let app = NSApplication::sharedApplication(self.main);
            let until = now() + time.as_secs_f64();
            loop {
                let event: Option<Retained<NSEvent>> = unsafe {
                    let date: Retained<AnyObject> = msg_send![objc2::class!(NSDate), dateWithTimeIntervalSinceNow: (until - now()).max(0.)];
                    let mode = NSString::from_str("kCFRunLoopDefaultMode");
                    msg_send![&app, nextEventMatchingMask: u64::MAX, untilDate: &*date, inMode: &*mode, dequeue: true]
                };
                if let Some(event) = &event {
                    if std::env::var_os("OS_DEBUG").is_some() {
                        let number: isize = unsafe { msg_send![event, windowNumber] };
                        eprintln!("event {:?} of {number}", event.r#type());
                    }
                    app.sendEvent(event);
                }
                if now() >= until {
                    break;
                }
            }
            os_host::runloop::dispatch();
            if let Ok(mut p) = self.plugin.try_lock() {
                p.idle();
                if let Some(size) = p.editor_size() {
                    self.fit(size);
                }
            }
        });
    }

    /// The visible windows, the front one first, and where each is shown. A menu goes to the nearest screen, far from the
    /// editor, which is on none: it is shown where the finger pressed, and whatever it opens beside it as on the screen.
    fn shown_windows(&self) -> Vec<(Retained<NSWindow>, NSRect)> {
        let (all, home) = (windows(self.main), self.window.frame());
        let far = |f: NSRect| {
            f.origin.x > home.origin.x + home.size.width + NEAR
                || f.origin.x + f.size.width < home.origin.x - NEAR
        };
        match all.iter().rev().map(|w| w.frame()).find(|f| far(*f)) {
            None => self.brought.set(None),
            Some(first) if self.brought.get().is_none() => {
                let press = self.pressed.get().1;
                // Its top left at the finger, or as near as it all fits over the editor.
                let fit = |at: f64, size: f64, from: f64, room: f64| match size < room {
                    true => at.clamp(from, from + room - size),
                    false => from + (room - size) / 2.,
                };
                let (o, size) = (home.origin, first.size);
                let x = fit(press.x, size.width, o.x, home.size.width);
                let y = fit(press.y - size.height, size.height, o.y, home.size.height);
                self.brought
                    .set(Some((x - first.origin.x, y - first.origin.y)));
            }
            Some(_) => {}
        }
        let by = self.brought.get().unwrap_or_default();
        let place = |w: Retained<NSWindow>| {
            let mut f = w.frame();
            if far(f) {
                f.origin = NSPoint::new(f.origin.x + by.0, f.origin.y + by.1);
            }
            (w, f)
        };
        all.into_iter().map(place).collect()
    }

    pub fn about_windows(&self) -> String {
        let all = self.shown_windows();
        let lines = all.iter().map(|(w, shown)| {
            let (f, class) = (w.frame(), w.class());
            format!(
                "{} level {} {}x{} at {},{} shown at {},{}",
                class.name().to_string_lossy(),
                w.level(),
                f.size.width,
                f.size.height,
                f.origin.x,
                f.origin.y,
                shown.origin.x,
                shown.origin.y
            )
        });
        format!(
            "permission {}: {}",
            unsafe { CGPreflightScreenCaptureAccess() },
            lines.collect::<Vec<_>>().join("; ")
        )
    }

    /// The editor with whatever it opened over it.
    pub fn picture(&self) -> Option<Picture> {
        let windows = self.shown_windows();
        let mut area = self.window.frame();
        for (_, f) in &windows {
            let (left, bottom) = (area.origin.x.min(f.origin.x), area.origin.y.min(f.origin.y));
            let right = (area.origin.x + area.size.width).max(f.origin.x + f.size.width);
            let top = (area.origin.y + area.size.height).max(f.origin.y + f.size.height);
            area = NSRect::new(
                NSPoint::new(left, bottom),
                NSSize::new(right - left, top - bottom),
            );
        }
        self.shown.set(area);
        let scale = self.scale();
        let pixels = |points: f64| (points * scale).round().max(0.) as usize;
        let (width, height) = (pixels(area.size.width), pixels(area.size.height));
        let mut whole = Picture {
            width,
            height,
            row: width * 4,
            bytes: vec![0; width * height * 4],
        };
        // Each by itself, which is all of it wherever it is, and put together here: a picture of a place of the screen has
        // only what the screen has.
        let mut any = false;
        for (w, f) in windows.iter().rev() {
            let Some(one) = alone(w) else {
                continue;
            };
            any = true;
            let left = pixels(f.origin.x - area.origin.x);
            let top = pixels(area.origin.y + area.size.height - f.origin.y - f.size.height);
            whole.put(&one, left, top);
        }
        any.then_some(whole)
    }

    /// Types `text` into the window in front.
    pub fn write(&self, text: &str) {
        let windows = windows(self.main);
        let Some(window) = windows.first() else {
            return;
        };
        let app = NSApplication::sharedApplication(self.main);
        let none = std::ptr::null_mut::<AnyObject>();
        for c in text.chars() {
            // The keys that plugins know by their place on the keyboard.
            let (c, code) = match c {
                '\n' => ('\r', 36u16),
                '\u{8}' => ('\u{7f}', 51),
                '\u{1b}' => (c, 53),
                _ => (c, 0),
            };
            let typed = NSString::from_str(c.encode_utf8(&mut [0; 4]));
            for kind in [NSEventType::KeyDown, NSEventType::KeyUp] {
                let event: Option<Retained<NSEvent>> = unsafe {
                    msg_send![
                        NSEvent::class(),
                        keyEventWithType: kind,
                        location: NSPoint::ZERO,
                        modifierFlags: NSEventModifierFlags::empty(),
                        timestamp: now(),
                        windowNumber: window.windowNumber(),
                        context: none,
                        characters: &*typed,
                        charactersIgnoringModifiers: &*typed,
                        isARepeat: false,
                        keyCode: code
                    ]
                };
                if let Some(event) = event {
                    app.postEvent_atStart(&event, false);
                }
            }
        }
    }

    /// A finger at `(x, y)`, each 0 to 1 of the last picture from its top left.
    pub fn mouse(&self, what: &Mouse, x: f64, y: f64) {
        let area = self.shown.get();
        let at = NSPoint::new(
            area.origin.x + x * area.size.width,
            area.origin.y + (1. - y) * area.size.height,
        );
        let mut held = self.held.borrow_mut();
        let all = self.shown_windows();
        let keeps = held.as_ref().filter(|_| !matches!(what, Mouse::Down));
        let Some((window, shown)) = (keeps.and_then(|h| all.iter().find(|(w, _)| w == h)))
            .or_else(|| all.iter().find(|(_, f)| has(*f, at)))
            .cloned()
        else {
            // The window it pressed is gone, as a menu's is: nothing is pressed.
            *held = None;
            finger(at, true, false);
            return;
        };
        // Where that is for the system, and where the plugin has the mouse.
        let real = window.frame().origin;
        let on = NSPoint::new(
            at.x - shown.origin.x + real.x,
            at.y - shown.origin.y + real.y,
        );
        let on = finger(
            on,
            matches!(what, Mouse::Down | Mouse::Wheel(..)),
            matches!(what, Mouse::Down | Mouse::Drag),
        );
        let place = NSPoint::new(on.x - real.x, on.y - real.y);
        if let Mouse::Wheel(down, right) = what {
            drop(held);
            return wheel(&window, on, *down, *right);
        }
        let (when, last, count) = self.pressed.get();
        let kind = match what {
            Mouse::Down => {
                *held = Some(window.clone());
                let again =
                    now() - when < 0.4 && (last.x - at.x).abs() + (last.y - at.y).abs() < 12.;
                self.pressed
                    .set((now(), at, if again { count + 1 } else { 1 }));
                NSEventType::LeftMouseDown
            }
            Mouse::Up => {
                *held = None;
                NSEventType::LeftMouseUp
            }
            _ => NSEventType::LeftMouseDragged,
        };
        drop(held);
        let count = self.pressed.get().2;
        let none = std::ptr::null_mut::<AnyObject>();
        if std::env::var_os("OS_DEBUG").is_some() {
            let under = window.contentView().and_then(|v| v.hitTest(place));
            let under = under.map(|v| v.class().name().to_string_lossy().into_owned());
            eprintln!(
                "mouse {kind:?} at {place:?} of {}: {under:?}",
                window.windowNumber()
            );
        }
        let post = |kind: NSEventType, count: isize, pressure: f32| {
            let event: Option<Retained<NSEvent>> = unsafe {
                msg_send![
                    NSEvent::class(),
                    mouseEventWithType: kind,
                    location: place,
                    modifierFlags: NSEventModifierFlags::empty(),
                    timestamp: now(),
                    windowNumber: window.windowNumber(),
                    context: none,
                    eventNumber: 0isize,
                    clickCount: count,
                    pressure: pressure
                ]
            };
            if let Some(event) = event {
                // Queued, not sent: a knob that follows the finger reads the queue itself.
                NSApplication::sharedApplication(self.main).postEvent_atStart(&event, false);
            }
        };
        // A mouse gets there before it presses: what lights up under it is what takes the press.
        if matches!(what, Mouse::Down) {
            post(NSEventType::MouseMoved, 0, 0.);
        }
        post(kind, count, if matches!(what, Mouse::Up) { 0. } else { 1. });
    }

    /// For the tries: the middle of the window in front, as [`Self::mouse`] takes it.
    pub fn front(&self) -> Option<(f64, f64)> {
        let (_, f) = self.shown_windows().into_iter().next()?;
        let area = self.shown.get();
        let x = f.origin.x + f.size.width / 2. - area.origin.x;
        let y = f.origin.y + f.size.height / 2. - area.origin.y;
        Some((x / area.size.width, 1. - y / area.size.height))
    }

    /// For the tries: a menu of the system's own, as some plugins have, opened in a moment.
    pub fn menu(&self) {
        let view = self.view.clone();
        let mut once = false;
        every(Duration::from_millis(300), move || {
            if std::mem::replace(&mut once, true) {
                return;
            }
            unsafe {
                let menu: Retained<AnyObject> = msg_send![objc2::class!(NSMenu), new];
                let _: () = msg_send![&menu, setAutoenablesItems: false];
                let none = NSString::from_str("");
                for i in 1..9 {
                    let title = NSString::from_str(&format!("Preset {i}"));
                    let _: *mut AnyObject = msg_send![&menu, addItemWithTitle: &*title, action: sel!(copy:), keyEquivalent: &*none];
                }
                let nothing = std::ptr::null_mut::<AnyObject>();
                let picked: Bool = msg_send![&menu, popUpMenuPositioningItem: nothing, atLocation: NSPoint::new(200., 300.), inView: &*view];
                println!("menu: picked {}", picked.as_bool());
            }
        });
    }
}

/// All of a window and nothing else, without its shadow, in the screen's own pixels.
fn alone(window: &NSWindow) -> Option<Picture> {
    window_picture(window.windowNumber() as u32)
}

/// The same of any program's window, by its number.
pub(crate) fn window_picture(window: u32) -> Option<Picture> {
    // CGRectNull: as big as it is.
    let bounds = NSRect::new(NSPoint::new(f64::INFINITY, f64::INFINITY), NSSize::ZERO);
    unsafe {
        let image = CGWindowListCreateImage(bounds, 1 << 3, window, 1 | 1 << 3);
        if image.is_null() {
            return None;
        }
        let data = CGDataProviderCopyData(CGImageGetDataProvider(image));
        let mut picture = Picture {
            width: CGImageGetWidth(image),
            height: CGImageGetHeight(image),
            row: CGImageGetBytesPerRow(image),
            bytes: Vec::new(),
        };
        let good = CGImageGetBitsPerPixel(image) == 32 && !data.is_null();
        if good {
            let bytes =
                std::slice::from_raw_parts(CFDataGetBytePtr(data), CFDataGetLength(data) as usize);
            picture.bytes = bytes.to_vec();
        }
        if !data.is_null() {
            CFRelease(data);
        }
        CGImageRelease(image);
        (good && picture.bytes.len() >= picture.row * picture.height).then_some(picture)
    }
}

/// Calls `what` on the main thread every `time`, also from inside the loops AppKit runs for a menu or a held knob.
pub fn every(time: Duration, what: impl FnMut() + 'static) {
    type Call = Box<dyn FnMut()>;
    extern "C" fn call(_: *const c_void, what: *mut c_void) {
        // SAFETY: the box `every` left, on the thread it was made on; a call does not run another.
        let what = unsafe { &mut *what.cast::<Call>() };
        autoreleasepool(|_| what());
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        static kCFRunLoopCommonModes: *const c_void;
        fn CFAbsoluteTimeGetCurrent() -> f64;
        fn CFRunLoopGetMain() -> *const c_void;
        fn CFRunLoopAddTimer(at: *const c_void, timer: *const c_void, mode: *const c_void);
        fn CFRunLoopTimerCreate(
            alloc: *const c_void,
            first: f64,
            every: f64,
            flags: u64,
            order: isize,
            call: extern "C" fn(*const c_void, *mut c_void),
            context: *const [*mut c_void; 5],
        ) -> *const c_void;
    }
    let what: *mut Call = Box::into_raw(Box::new(Box::new(what)));
    let none = std::ptr::null_mut();
    unsafe {
        let timer = CFRunLoopTimerCreate(
            std::ptr::null(),
            CFAbsoluteTimeGetCurrent(),
            time.as_secs_f64(),
            0,
            0,
            call,
            &[none, what.cast(), none, none, none],
        );
        CFRunLoopAddTimer(CFRunLoopGetMain(), timer, kCFRunLoopCommonModes);
    }
}

/// AppKit makes no scroll event by hand; CoreGraphics' own is given to the window's view.
fn wheel(window: &NSWindow, at: NSPoint, down: f64, right: f64) {
    #[link(name = "ApplicationServices", kind = "framework")]
    unsafe extern "C" {
        fn CGEventCreateScrollWheelEvent2(
            source: *const c_void,
            unit: u32,
            count: u32,
            a: i32,
            b: i32,
            c: i32,
        ) -> *mut c_void;
    }
    unsafe {
        let made =
            CGEventCreateScrollWheelEvent2(std::ptr::null(), 1, 2, -down as i32, -right as i32, 0);
        if made.is_null() {
            return;
        }
        let event: Option<Retained<NSEvent>> = msg_send![NSEvent::class(), eventWithCGEvent: made];
        let origin = window.frame().origin;
        let view = window
            .contentView()
            .and_then(|v| v.hitTest(NSPoint::new(at.x - origin.x, at.y - origin.y)));
        if let (Some(view), Some(event)) = (view, event) {
            view.scrollWheel(&event);
        }
        CFRelease(made);
    }
}

/// For the tries: a desktop picture, plain blue, where the Mac has none (GitHub's).
pub fn wall() -> ! {
    let main = MainThreadMarker::new().expect("the main thread");
    let app = NSApplication::sharedApplication(main);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    unsafe {
        let screens: Retained<AnyObject> = msg_send![objc2::class!(NSScreen), screens];
        let first: Retained<AnyObject> = msg_send![&screens, firstObject];
        let frame: NSRect = msg_send![&first, frame];
        let new: *mut AnyObject = msg_send![NSWindow::class(), alloc];
        let window: *mut AnyObject = msg_send![
            new,
            initWithContentRect: frame,
            styleMask: NSWindowStyleMask::Borderless,
            backing: NSBackingStoreType::Buffered,
            defer: false
        ];
        let blue: Retained<AnyObject> = msg_send![objc2::class!(NSColor), blueColor];
        let _: () = msg_send![window, setBackgroundColor: &*blue];
        let _: () = msg_send![window, setLevel: under() + 1];
        let _: () = msg_send![window, orderFrontRegardless];
    }
    app.run();
    std::process::exit(0)
}
