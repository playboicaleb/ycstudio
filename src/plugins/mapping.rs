//! `Mapear perillas` (YC Studio's own): any plugin's knobs learned by turning them, so that the plugin plays, knobs and
//! all, where it cannot run. The plugin is played by another process of this program, and measured on a worker
//! (`crates/mapper`): what it does there never reaches the app.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex};

pub use honeydew_mapper::ARG;
pub use honeydew_mapper::bank;
pub use honeydew_mapper::child::main as child_main;
use honeydew_mapper::map;
pub use honeydew_mapper::map::{Lesson, Mapped, teachable};
pub use honeydew_mapper::remote::{Open, Remote};

/// A plugin being mapped. Dropped, it is given up.
pub struct Mapping {
    found: Receiver<Result<Mapped, String>>,
    progress: Arc<Mutex<(String, f32)>>,
    stop: Arc<AtomicBool>,
}

impl Mapping {
    pub fn new(name: &str, open: Open, lesson: Lesson) -> Result<Self, String> {
        let program = std::env::current_exe().map_err(|e| e.to_string())?;
        let stop = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(Mutex::new(("abriendo el plugin".to_owned(), 0.0)));
        let (find, found) = channel();
        let (name, told, stopped) = (name.to_owned(), progress.clone(), stop.clone());
        let tell = move |what: &str, done: f32| {
            if let Ok(mut told) = told.lock() {
                *told = (what.to_owned(), done);
            }
        };
        let work = move || {
            let mapped = Remote::open(program, open, stopped).and_then(|(mut remote, about)| {
                map::map(&name, &lesson, &mut remote, &about, &tell)
            });
            let _ = find.send(mapped);
        };
        std::thread::Builder::new()
            .name("mapping".into())
            .spawn(work)
            .map_err(|e| e.to_string())?;
        Ok(Self {
            found,
            progress,
            stop,
        })
    }

    /// What it is at, and how far it is, 0 to 1.
    pub fn progress(&self) -> (String, f32) {
        self.progress.lock().map(|p| p.clone()).unwrap_or_default()
    }

    /// The map, or why there is none, once it is over.
    pub fn done(&self) -> Option<Result<Mapped, String>> {
        match self.found.try_recv() {
            Ok(found) => Some(found),
            Err(TryRecvError::Disconnected) => Some(Err("Se interrumpió".into())),
            Err(TryRecvError::Empty) => None,
        }
    }
}

impl Drop for Mapping {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}
