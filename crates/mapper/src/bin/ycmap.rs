//! Maps plugin files from a shell, several at once, and says how alike each map is:
//! `ycmap [--log] [-j N] [--presets N] [--with 'KNOB=0.5;KNOB=1']... <file.vst3|.clap|.so|.vst|.dll>...`
//!
//! `--with` maps it with a preset of its own, those knobs moved. With presets, the plugin is mapped with all but the last of N made at random, and the map then learns the last.

#[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
mod run {
    use std::path::Path;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::time::Instant;

    use honeydew_mapper::remote::{Open, Remote};
    use honeydew_mapper::{ARG, child, map};
    use os_host::Format;

    pub fn main() {
        let args: Vec<String> = std::env::args().skip(1).collect();
        if args.first().is_some_and(|a| a == ARG) {
            child::main(&args[1..]);
        }
        let log = args.iter().any(|a| a == "--log");
        let (mut workers, mut presets) = (3, 0);
        let (mut files, mut with) = (Vec::new(), Vec::new());
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--log" => {}
                "-j" => workers = args.next().and_then(|n| n.parse().ok()).unwrap_or(workers),
                "--with" => with.extend(args.next()),
                "--presets" => {
                    presets = args.next().and_then(|n| n.parse().ok()).unwrap_or(presets);
                }
                _ => files.push(arg),
            }
        }
        let next = AtomicUsize::new(0);
        println!(
            "{:<26}{:>7}{:>8}{:>9}{:>7}{:>7}",
            "plugin", "map", "itself", "nothing", "knobs", "s"
        );
        std::thread::scope(|s| {
            for _ in 0..workers {
                s.spawn(|| {
                    while let Some(file) = files.get(next.fetch_add(1, Ordering::Relaxed)) {
                        one(file, log, presets, &with);
                    }
                });
            }
        });
    }

    /// States of the plugin with some of its params moved.
    fn scrambled(open: &Open, count: usize) -> Option<Vec<Vec<u8>>> {
        let lib = child::load(&open.path, Format::parse(&open.format)?).ok()?;
        let id = lib.plugins().iter().find(|d| d.is_instrument())?.id.clone();
        let mut seed = 77u32;
        let mut random = move || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            f64::from(seed) / 4_294_967_296.0
        };
        let one = |_| {
            let plugin = lib.clone().create(&id).ok()?;
            let mut p = plugin.lock().ok()?;
            p.activate(48_000);
            let params = p.param_count().min(200);
            let mut sides = ([0.0; 512], [0.0; 512]);
            for _ in 0..12 {
                let info = p.param_info((random() * params as f64) as _)?;
                let value = p.param_value(info.id)?;
                if !info.read_only && !info.hidden && !info.bypass {
                    p.set_param(info.id, 0.5 * value + 0.5 * random());
                }
            }
            for _ in 0..8 {
                p.process(48_000, &mut sides.0, &mut sides.1);
                p.idle();
            }
            p.save_state()
        };
        (0..count).map(one).collect()
    }

    /// The state with the knobs `with` names (`name=value;...`) set.
    fn turned(open: &Open, with: &str) -> Option<Vec<u8>> {
        let lib = child::load(&open.path, Format::parse(&open.format)?).ok()?;
        let id = lib.plugins().iter().find(|d| d.is_instrument())?.id.clone();
        let plugin = lib.create(&id).ok()?;
        let mut p = plugin.lock().ok()?;
        p.activate(48_000);
        let mut sides = ([0.0; 512], [0.0; 512]);
        for (name, value) in with.split(';').filter_map(|w| w.split_once('=')) {
            let infos = (0..p.param_count()).filter_map(|i| p.param_info(i));
            let info = infos.into_iter().find(|i| i.name == name);
            match info {
                Some(info) => p.set_param(info.id, value.parse().ok()?),
                None => {
                    eprintln!("no knob {name}");
                    return None;
                }
            };
            for _ in 0..8 {
                p.process(48_000, &mut sides.0, &mut sides.1);
                p.idle();
            }
        }
        p.save_state()
    }

    fn one(file: &str, log: bool, presets: usize, with: &[String]) {
        let path = Path::new(file);
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        let format = match path.extension().and_then(|e| e.to_str()) {
            Some("vst3") => "vst3",
            Some("clap") => "clap",
            _ => "vst2",
        };
        let open = Open {
            format: format.into(),
            path: path.into(),
            ..Open::default()
        };
        let states = match presets {
            0 => Vec::new(),
            n => scrambled(&open, n).unwrap_or_default(),
        };
        if !with.is_empty() {
            let states = with.iter().filter_map(|w| turned(&open, w)).collect();
            map_one(&name, &open, states, None, log);
            return;
        }
        let (last, first) = states
            .split_last()
            .map_or((None, &[][..]), |(l, f)| (Some(l), f));
        let known = map_one(&name, &open, first.to_vec(), None, log);
        if let (Some(known), Some(last)) = (known, last) {
            map_one(&name, &open, vec![last.clone()], Some(known), log);
        }
    }

    fn map_one(
        name: &str,
        open: &Open,
        presets: Vec<Vec<u8>>,
        known: Option<Vec<u8>>,
        log: bool,
    ) -> Option<Vec<u8>> {
        let open = Open {
            presets,
            ..open.clone()
        };
        let lesson = map::Lesson {
            keys: Vec::new(),
            known,
        };
        let program = std::env::current_exe().expect("this program");
        let since = Instant::now();
        let mapped = Remote::open(program, open, Arc::new(AtomicBool::new(false))).and_then(
            |(mut remote, about)| map::map(name, &lesson, &mut remote, &about, &|_, _| {}),
        );
        let seconds = since.elapsed().as_secs();
        match mapped {
            Ok(m) => {
                let mut out = format!(
                    "{name:<26}{:>6.0}%{:>7.0}%{:>8.0}%{:>7}{seconds:>7}{:>5.1} MB  {}",
                    100.0 * m.likeness,
                    100.0 * m.itself,
                    100.0 * m.untouched,
                    m.knobs,
                    m.data.len() as f64 / 1e6,
                    m.notes.join("; ")
                );
                if log {
                    m.log
                        .iter()
                        .for_each(|line| out += &format!("\n    {line}"));
                }
                println!("{out}");
                if m.trained {
                    println!("  (trained)");
                }
                Some(m.data)
            }
            Err(why) => {
                println!("{name:<26}  {why} ({seconds} s)");
                None
            }
        }
    }
}

fn main() {
    #[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
    run::main();
}
