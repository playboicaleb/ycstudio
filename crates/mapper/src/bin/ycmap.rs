//! Maps plugin files from a shell, several at once, and says how alike each map is:
//! `ycmap [--log] [-j N] <file.vst3|.clap|.so|.vst|.dll>[#name]...`

#[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
mod run {
    use std::path::Path;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::time::Instant;

    use honeydew_mapper::remote::{Open, Remote};
    use honeydew_mapper::{ARG, child, map};

    pub fn main() {
        let args: Vec<String> = std::env::args().skip(1).collect();
        if args.first().is_some_and(|a| a == ARG) {
            child::main(&args[1..]);
        }
        let log = args.iter().any(|a| a == "--log");
        let mut workers = 3;
        let mut files = Vec::new();
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--log" => {}
                "-j" => workers = args.next().and_then(|n| n.parse().ok()).unwrap_or(workers),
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
                        one(file, log);
                    }
                });
            }
        });
    }

    fn one(file: &str, log: bool) {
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
        let program = std::env::current_exe().expect("this program");
        let since = Instant::now();
        let mapped = Remote::open(program, open, Arc::new(AtomicBool::new(false)))
            .and_then(|(mut remote, about)| map::map(&name, &mut remote, &about, &|_, _| {}));
        let seconds = since.elapsed().as_secs();
        match mapped {
            Ok(m) => {
                let mut out = format!(
                    "{name:<26}{:>6.0}%{:>7.0}%{:>8.0}%{:>7}{seconds:>7}  {}",
                    100.0 * m.likeness,
                    100.0 * m.itself,
                    100.0 * m.untouched,
                    m.knobs,
                    m.notes.join("; ")
                );
                if log {
                    m.log
                        .iter()
                        .for_each(|line| out += &format!("\n    {line}"));
                }
                println!("{out}");
            }
            Err(why) => println!("{name:<26}  {why} ({seconds} s)"),
        }
    }
}

fn main() {
    #[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
    run::main();
}
