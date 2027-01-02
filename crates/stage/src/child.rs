//! The plugin's process: shows its window, plays its notes and does what the phone orders until the app hangs up.

use std::cell::{Cell, RefCell};
use std::net::{Ipv4Addr, TcpStream};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use os_host::{Format, SharedPlugin};

use crate::host::TOKEN;
use crate::mac::{Mouse, Stage, every, quiet};
use crate::picture::Picture;
use crate::wire::{self, JSON, Open, Order, PICTURE, SOUND, Said};

const RATE: u32 = 48_000;
/// 10 ms.
const BLOCK: usize = 480;
/// Pictures the phone may have on their way: more only make them late.
const AHEAD: u32 = 2;
const MOVING: Duration = Duration::from_millis(66);
/// With nothing new for [`STILL`], it is looked at less often.
const RESTING: Duration = Duration::from_millis(400);
const STILL: Duration = Duration::from_secs(2);
/// A phone that never says it got a picture is sent another anyway.
const LOST: Duration = Duration::from_secs(3);

type Link = Arc<Mutex<TcpStream>>;

fn tell(link: &Link, kind: u8, bytes: &[u8]) {
    // Without the app there is nothing left to do here.
    if link
        .lock()
        .map_or(true, |mut l| wire::send(&mut *l, kind, bytes).is_err())
    {
        end();
    }
}

fn say(link: &Link, said: &Said) {
    tell(link, JSON, &serde_json::to_vec(said).unwrap_or_default());
}

fn end() -> ! {
    unsafe extern "C" {
        fn _exit(code: i32) -> !;
    }
    // Not `exit`: that would run the plugin's own exit handlers.
    unsafe { _exit(0) }
}

struct Show {
    link: Link,
    orders: Receiver<Order>,
    notes: std::sync::mpsc::Sender<(u8, f32)>,
    /// Done between events, not from inside the plugin's own code.
    keep: Rc<Cell<bool>>,
    last: Picture,
    sent: u32,
    seen: u32,
    looked: Instant,
    moved: Instant,
    told: Instant,
}

impl Show {
    /// Also from inside the loops a plugin runs while a menu is open or a knob is held.
    fn tick(&mut self, stage: &Stage) {
        loop {
            match self.orders.try_recv() {
                Ok(Order::Note(key, hard)) => {
                    let _ = self.notes.send((key, hard));
                }
                Ok(Order::Keep) => self.keep.set(true),
                Ok(Order::Seen(number)) => self.seen = self.seen.max(number.min(self.sent)),
                Ok(order) => {
                    self.moved = Instant::now();
                    match order {
                        Order::Down(x, y) => stage.mouse(&Mouse::Down, x, y),
                        Order::Drag(x, y) => stage.mouse(&Mouse::Drag, x, y),
                        Order::Up(x, y) => stage.mouse(&Mouse::Up, x, y),
                        Order::Wheel(x, y, down, right) => {
                            stage.mouse(&Mouse::Wheel(down, right), x, y)
                        }
                        Order::Text(text) => stage.write(&text),
                        Order::Note(..) | Order::Seen(_) | Order::Keep => {}
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => end(),
            }
        }
        let every = if self.moved.elapsed() < STILL {
            MOVING
        } else {
            RESTING
        };
        let full = self.sent - self.seen >= AHEAD && self.told.elapsed() < LOST;
        if full || self.looked.elapsed() < every {
            return;
        }
        self.looked = Instant::now();
        let Some(picture) = stage.picture() else {
            return;
        };
        let Some(area) = picture.changed(&self.last) else {
            return;
        };
        let Some(jpeg) = picture.jpeg(area, 72) else {
            return;
        };
        self.sent += 1;
        self.told = Instant::now();
        // A meter that moves alone does not keep it at full speed.
        if area[2] * area[3] * 20 > picture.width * picture.height {
            self.moved = Instant::now();
        }
        for part in wire::parts(self.sent, area, [picture.width, picture.height], &jpeg) {
            tell(&self.link, PICTURE, &part);
        }
        self.last = picture;
    }
}

/// Plays the notes as they come, and is still once the plugin is.
fn play(plugin: &SharedPlugin, notes: &Receiver<(u8, f32)>, link: &Link) {
    let (mut left, mut right) = ([0f32; BLOCK], [0f32; BLOCK]);
    while let Ok(first) = notes.recv() {
        let mut waiting = vec![first];
        let (mut start, mut blocks, mut quiet) = (Instant::now(), 0u32, 0);
        // 3 s without a sound, or with nothing of the plugin's.
        while quiet < 300 {
            waiting.extend(notes.try_iter());
            left.fill(0.);
            right.fill(0.);
            // Its window may hold it a moment.
            if let Ok(mut p) = plugin.try_lock() {
                for (key, hard) in waiting.drain(..) {
                    quiet = 0;
                    if hard > 0. {
                        p.note_on(0, key.min(127), hard.min(1.));
                    } else {
                        p.note_off(0, key.min(127));
                    }
                }
                p.process(RATE, &mut left, &mut right);
            }
            let silent = left.iter().chain(&right).all(|s| s.abs() < 1e-4);
            quiet = if silent { quiet + 1 } else { 0 };
            if !silent {
                let mut out = RATE.to_le_bytes().to_vec();
                for (l, r) in left.iter().zip(&right) {
                    for s in [l, r] {
                        out.extend(((s.clamp(-1., 1.) * 32_767.) as i16).to_le_bytes());
                    }
                }
                tell(link, SOUND, &out);
            }
            blocks += 1;
            let due = start + Duration::from_millis(10) * blocks;
            match due.checked_duration_since(Instant::now()) {
                Some(wait) => std::thread::sleep(wait),
                // Far behind (the Mac slept): from now on, not all at once.
                None if due.elapsed() > Duration::from_millis(200) => {
                    (start, blocks) = (Instant::now(), 0)
                }
                None => {}
            }
        }
    }
}

fn kept(plugin: &SharedPlugin) -> Said {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let now = || {
        let mut p = plugin.lock().ok()?;
        p.idle();
        let state = STANDARD.encode(p.save_state()?);
        let params = (0..p.param_count()).filter_map(|i| {
            let id = p.param_info(i)?.id;
            Some((id, p.param_value(id)? as f32))
        });
        Some(Said::Kept {
            state,
            params: params.collect(),
        })
    };
    now().unwrap_or_else(|| Said::Failed("El plugin no dejó guardar su sonido".into()))
}

fn serve(port: u16) -> std::io::Result<()> {
    let main = quiet();
    let mut app = TcpStream::connect((Ipv4Addr::LOCALHOST, port))?;
    app.set_nodelay(true)?;
    wire::send(
        &mut app,
        JSON,
        std::env::var(TOKEN).unwrap_or_default().as_bytes(),
    )?;
    let open: Open = serde_json::from_slice(&wire::receive(&mut app)?.1)?;
    let link: Link = Arc::new(Mutex::new(app.try_clone()?));
    let opened = Format::parse(&open.format)
        .ok_or_else(|| "formato desconocido".to_owned())
        .and_then(|format| Stage::open(main, &open.path, format, &open.id, &open.state, RATE));
    let stage = match opened {
        Ok(stage) => stage,
        Err(why) => {
            say(&link, &Said::Failed(why));
            return Ok(());
        }
    };
    let (name, instrument) = (stage.plugin.lock())
        .map(|p| (p.desc().name.clone(), p.desc().is_instrument()))
        .unwrap_or_default();
    say(&link, &Said::Open { name, instrument });
    let (order, orders) = channel();
    std::thread::spawn(move || {
        while let Ok((_, bytes)) = wire::receive(&mut app) {
            if let Ok(what) = serde_json::from_slice(&bytes)
                && order.send(what).is_err()
            {
                break;
            }
        }
        end();
    });
    let (notes, noted) = channel();
    let (plugin, to) = (stage.plugin.clone(), link.clone());
    std::thread::spawn(move || play(&plugin, &noted, &to));
    let (now, keep) = (Instant::now(), Rc::new(Cell::new(false)));
    let to = link.clone();
    let show = RefCell::new(Show {
        link,
        orders,
        notes,
        keep: keep.clone(),
        last: Picture::default(),
        sent: 0,
        seen: 0,
        looked: now,
        moved: now,
        told: now,
    });
    let stage: &'static Stage = Box::leak(Box::new(stage));
    every(Duration::from_millis(12), move || {
        if let Ok(mut show) = show.try_borrow_mut() {
            show.tick(stage);
        }
    });
    loop {
        stage.run(Duration::from_millis(15));
        if keep.take() {
            say(&to, &kept(&stage.plugin));
        }
        if stage.plugin.try_lock().is_ok_and(|p| p.stopped().is_some()) {
            end();
        }
    }
}

/// The process (`args` are the ones after [`crate::host::ARG`]: the app's port).
pub fn main(args: &[String]) -> ! {
    if let Some(port) = args.first().and_then(|p| p.parse().ok())
        && let Err(e) = serve(port)
    {
        eprintln!("window: {e}");
    }
    end()
}
