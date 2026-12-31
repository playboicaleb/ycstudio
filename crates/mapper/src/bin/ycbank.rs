//! Records an instrument's presets from a shell: `ycbank <plugin file> <folder> [--trial N] [--programs N]`. With
//! `--programs`, the presets are the first N MIDI programs, for a plugin whose presets are not known.

#[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
mod run {
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;

    use honeydew_mapper::bank::{self, FOLDER, Named, SAMPLE, Source};
    use honeydew_mapper::remote::{Load, Open, Remote};
    use honeydew_mapper::{ARG, child};
    use os_host::Format;

    pub fn main() {
        let args: Vec<String> = std::env::args().skip(1).collect();
        if args.first().is_some_and(|a| a == ARG) {
            child::main(&args[1..]);
        }
        if let Err(why) = record(&args) {
            eprintln!("{why}");
            std::process::exit(1);
        }
    }

    fn record(args: &[String]) -> Result<(), String> {
        let [file, out, more @ ..] = args else {
            return Err("ycbank <plugin> <folder> [--trial N] [--programs N]".into());
        };
        let number = |name: &str| -> Option<usize> {
            let at = more.iter().position(|a| a == name)?;
            more.get(at + 1)?.parse().ok()
        };
        let (path, out) = (PathBuf::from(file), PathBuf::from(out));
        let format = match path.extension().and_then(|e| e.to_str()) {
            Some("clap") => "clap",
            Some("vst3") => "vst3",
            _ => "vst2",
        };
        let format = Format::parse(format).ok_or("format")?;
        let lib = child::load(&path, format)?;
        let desc = (lib.plugins().iter().find(|d| d.is_instrument())).ok_or("no instrument")?;
        let open = Open {
            format: format.as_str().into(),
            path,
            id: desc.id.clone(),
            ..Open::default()
        };
        let source = match number("--programs") {
            Some(n) => Source::List((0..n.min(128)).map(program).collect()),
            None => {
                let program = std::env::current_exe().map_err(|e| e.to_string())?;
                let (stop, opens) = (Arc::default(), vec![open.clone()]);
                Source::find(&program, opens, &desc.name, &desc.vendor, &stop)?.1
            }
        };
        println!("{}: {} presets", desc.name, source.count());
        for c in source.categories() {
            println!("  {} > {} {:?}", c.within.join(" > "), c.id, c.count);
        }
        let list = out.join("presets.json");
        let mut done: Vec<bank::Entry> = (std::fs::read(&list).ok())
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let program = std::env::current_exe().map_err(|e| e.to_string())?;
        let (mut remote, _) = Remote::open(program, open, Arc::new(AtomicBool::new(false)))?;
        let before = done.clone();
        let mut ended = |entry: bank::Entry, recorded: Option<bank::Recorded>| {
            println!(
                "{:?} {} / {} {}",
                entry.status, entry.preset.category, entry.preset.name, entry.reason
            );
            if let Some(r) = recorded
                && let Err(why) = keep(&out, &r)
            {
                eprintln!("{why}");
                return false;
            }
            done.retain(|e| e.preset != entry.preset);
            done.push(entry);
            serde_json::to_vec(&done).is_ok_and(|b| std::fs::write(&list, b).is_ok())
        };
        // `--category Piano`, once for each; without any, all.
        let categories = (more.windows(2))
            .filter(|w| w[0] == "--category")
            .map(|w| w[1].clone())
            .collect();
        let plan = bank::Plan {
            categories,
            trial: number("--trial"),
            ..bank::Plan::default()
        };
        bank::record(&mut remote, &source, &before, &plan, &mut ended)
    }

    fn program(n: usize) -> (Named, Load) {
        let preset = Named {
            category: String::new(),
            number: n,
            name: format!("{n:03}"),
        };
        (preset, Load::Midi([0, 0, n as u8]))
    }

    fn keep(out: &Path, r: &bank::Recorded) -> std::io::Result<()> {
        let name = r.preset.name.replace(['/', '\\', ':'], "-");
        let folder = out.join(r.preset.category.replace(['/', '\\', ':'], "-"));
        std::fs::create_dir_all(folder.join(&name))?;
        std::fs::write(folder.join(&name).join(SAMPLE), &r.sample)?;
        std::fs::write(
            folder.join(format!("{name}.sfz")),
            r.text.replace(FOLDER, &name),
        )
    }
}

fn main() {
    #[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
    run::main();
}
