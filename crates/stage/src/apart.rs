//! What a plugin asks the system for that is not its window's: the Mac's mouse, which is somebody else's, and its beep.
//! The mouse is the phone's finger here. The functions of C are changed in the tables through which each file that is
//! loaded calls them.

use std::cell::Cell;
use std::ffi::{c_char, c_int, c_void};

use objc2_foundation::NSPoint;

thread_local! {
    /// Where the finger is, in AppKit's points of the screen, and whether it is down.
    static FINGER: Cell<(NSPoint, bool)> = const { Cell::new((NSPoint::ZERO, false)) };
    /// How far the plugin took the mouse from the finger: a knob that turns without end takes it back to where it was.
    static TAKEN: Cell<NSPoint> = const { Cell::new(NSPoint::ZERO) };
}

pub fn mouse() -> (NSPoint, bool) {
    FINGER.get()
}

/// The finger is at `at`: where the mouse is. Each press begins at the finger.
pub fn finger(at: NSPoint, press: bool, down: bool) -> NSPoint {
    if press {
        TAKEN.set(NSPoint::ZERO);
    }
    let taken = TAKEN.get();
    let at = NSPoint::new(at.x + taken.x, at.y + taken.y);
    FINGER.set((at, down));
    at
}

/// `to` is from the top of the first screen, as CoreGraphics counts.
extern "C" fn warp(to: NSPoint) -> i32 {
    let screen = unsafe { CGDisplayBounds(CGMainDisplayID()) };
    let to = NSPoint::new(to.x, screen.size.height - to.y);
    let (at, down) = FINGER.get();
    let taken = TAKEN.get();
    TAKEN.set(NSPoint::new(taken.x + to.x - at.x, taken.y + to.y - at.y));
    FINGER.set((to, down));
    0
}
extern "C" fn warp_on(_: u32, to: NSPoint) -> i32 {
    warp(to)
}
extern "C" fn fine(_: u32) -> i32 {
    0
}
extern "C" fn post(_: u32, _: *const c_void) {}
extern "C" fn quiet() {}
/// kLSNotAnApplicationErr: nothing opens.
extern "C" fn no(_: *const c_void, _: *const c_void) -> i32 {
    -10811
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGMainDisplayID() -> u32;
    fn CGDisplayBounds(display: u32) -> objc2_foundation::NSRect;
}
unsafe extern "C" {
    static mach_task_self_: u32;
    fn vm_protect(task: u32, at: usize, size: usize, most: c_int, to: c_int) -> c_int;
    fn dlsym(library: *mut c_void, name: *const c_char) -> *mut c_void;
    fn _dyld_register_func_for_add_image(call: extern "C" fn(*const u8, isize));
}
/// RTLD_DEFAULT.
const ANY: *mut c_void = -2isize as *mut c_void;

thread_local! {
    /// The system's function and the one in its place.
    static TAKE: Cell<[(usize, usize); 10]> = const { Cell::new([(0, 0); 10]) };
}

/// Once, before a plugin is loaded, on the thread that loads it.
pub fn keep_apart() {
    let real = |name: &std::ffi::CStr| unsafe { dlsym(ANY, name.as_ptr()) as usize };
    TAKE.set([
        (
            real(c"CGWarpMouseCursorPosition"),
            warp as *const () as usize,
        ),
        (
            real(c"CGDisplayMoveCursorToPoint"),
            warp_on as *const () as usize,
        ),
        (
            real(c"CGAssociateMouseAndMouseCursorPosition"),
            fine as *const () as usize,
        ),
        (real(c"CGDisplayHideCursor"), fine as *const () as usize),
        (real(c"CGDisplayShowCursor"), fine as *const () as usize),
        (real(c"CGEventPost"), post as *const () as usize),
        (real(c"CGEventPostToPid"), post as *const () as usize),
        (real(c"LSOpenCFURLRef"), no as *const () as usize),
        (real(c"LSOpenFromURLSpec"), no as *const () as usize),
        (real(c"NSBeep"), quiet as *const () as usize),
    ]);
    unsafe { _dyld_register_func_for_add_image(loaded) };
}

/// A file was loaded, or was before: what its tables have of [`TAKE`] is changed.
extern "C" fn loaded(header: *const u8, slide: isize) {
    const IN_THE_SYSTEMS_CACHE: u32 = 0x8000_0000;
    const MAGIC_64: u32 = 0xfeed_facf;
    const SEGMENT_64: u32 = 0x19;
    // Pointers to functions of other files: bound at load, and at the first call in files for older systems.
    const POINTERS: [u32; 2] = [6, 7];
    const READ_WRITE_COPY: c_int = 1 | 2 | 0x10;
    let take = TAKE.get();
    // SAFETY: dyld gives a whole Mach-O header, whose commands follow it and say where its sections are.
    unsafe {
        let u32_at = |at: *const u8| at.cast::<u32>().read_unaligned();
        let u64_at = |at: *const u8| at.cast::<u64>().read_unaligned();
        if u32_at(header) != MAGIC_64 || u32_at(header.add(24)) & IN_THE_SYSTEMS_CACHE != 0 {
            return;
        }
        let mut command = header.add(32);
        for _ in 0..u32_at(header.add(16)) {
            let size = u32_at(command.add(4)) as usize;
            let sections = match u32_at(command) {
                SEGMENT_64 => u32_at(command.add(64)) as usize,
                _ => 0,
            };
            for i in 0..sections {
                let section = command.add(72 + i * 80);
                if !POINTERS.contains(&(u32_at(section.add(64)) & 0xff)) {
                    continue;
                }
                let start = (u64_at(section.add(32)) as usize).wrapping_add_signed(slide);
                for n in 0..u64_at(section.add(40)) as usize / 8 {
                    let slot = (start + n * 8) as *mut usize;
                    let now = slot.read();
                    let Some(&(_, ours)) = take.iter().find(|&&(real, _)| real != 0 && real == now)
                    else {
                        continue;
                    };
                    if vm_protect(mach_task_self_, slot as usize, 8, 0, READ_WRITE_COPY) == 0 {
                        slot.write(ours);
                    }
                }
            }
            command = command.add(size);
        }
    }
}
