//! Tries a plugin's window from a shell, on a Mac: `ycstage <plugin file> <folder>` leaves there what the window shows,
//! before and after a finger goes over it, and says what it cost.

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("only on a Mac");
}

#[cfg(target_os = "macos")]
fn main() {
    use honeydew_stage::mac::{Mouse, Stage, quiet};
    use honeydew_stage::picture::Picture;
    use std::time::{Duration, Instant};
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    if args[0] == honeydew_stage::host::ARG {
        honeydew_stage::child_main(&args[1..]);
    }
    if args[0] == "--wall" {
        honeydew_stage::mac::wall();
    }
    // A plugin may go to another folder.
    for path in &mut args[..2] {
        *path = std::path::absolute(&*path)
            .unwrap()
            .to_string_lossy()
            .into_owned();
    }
    far(&args);
    let path = std::path::PathBuf::from(&args[0]);
    let format = os_host::Format::parse(&path.extension().unwrap().to_string_lossy()).unwrap();
    let main = quiet();
    let stage = std::rc::Rc::new(Stage::open(main, &path, format, "", &[], 48_000).expect("opens"));
    let save = |name: &str, p: &Picture| {
        let jpeg = p.jpeg([0, 0, p.width, p.height], 80).unwrap();
        println!("{name}: {}x{}, {} KB", p.width, p.height, jpeg.len() / 1024);
        std::fs::write(format!("{}/{name}.jpg", args[1]), jpeg).unwrap();
    };
    let wait = |ms| {
        let until = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < until {
            stage.run(Duration::from_millis(15));
        }
    };
    wait(3000);
    println!("{}", stage.about_windows());
    let first = stage.picture().expect("a picture");
    save("1-open", &first);
    // Where to press and drag to, 0 to 1, from the rest of the arguments: x y x2 y2, each.
    for (i, at) in args[2..].chunks_exact(4).enumerate() {
        let at: Vec<f64> = at.iter().map(|n| n.parse().unwrap()).collect();
        let was = stage.picture().unwrap();
        stage.mouse(&Mouse::Down, at[0], at[1]);
        wait(60);
        for step in 1..=10 {
            let t = f64::from(step) / 10.;
            stage.mouse(
                &Mouse::Drag,
                at[0] + (at[2] - at[0]) * t,
                at[1] + (at[3] - at[1]) * t,
            );
            wait(20);
        }
        stage.mouse(&Mouse::Up, at[2], at[3]);
        wait(700);
        let now = stage.picture().unwrap();
        println!(
            "finger {i}: changed {:?}; {}",
            now.changed(&was),
            stage.about_windows()
        );
        save(&format!("{}-finger", i + 2), &now);
        // The Mac's own screen, to see that nothing of it is there.
        let _ = std::process::Command::new("screencapture")
            .args(["-x", &format!("{}/screen-{i}.png", args[1])])
            .status();
    }
    // A menu of the system's own holds the thread: what the phone does goes on inside it.
    stage.menu();
    let (inside, folder, mut step) = (stage.clone(), args[1].clone(), 0);
    honeydew_stage::mac::every(Duration::from_millis(500), move || {
        step += 1;
        let look = |name: &str| {
            let Some(p) = inside.picture() else {
                return;
            };
            let jpeg = p.jpeg([0, 0, p.width, p.height], 80).unwrap();
            std::fs::write(format!("{folder}/{name}.jpg"), jpeg).unwrap();
            println!("{name}: {}", inside.about_windows());
        };
        match step {
            3 => {
                look("menu-1");
                let _ = std::process::Command::new("screencapture")
                    .args(["-x", &format!("{folder}/screen-menu.png")])
                    .status();
            }
            4 | 5 => {
                let what = if step == 4 { Mouse::Down } else { Mouse::Up };
                if let Some((x, y)) = inside.front() {
                    inside.mouse(&what, x, y);
                }
            }
            7 => look("menu-2"),
            _ => {}
        }
    });
    wait(5000);
    let start = Instant::now();
    let mut last = Picture::default();
    let mut bytes = 0;
    for _ in 0..20 {
        let p = stage.picture().unwrap();
        if let Some(area) = p.changed(&last) {
            bytes += p.jpeg(area, 75).unwrap().len();
        }
        last = p;
    }
    println!(
        "a picture takes {:?}; 20 of them, {} KB",
        start.elapsed() / 20,
        bytes / 1024
    );
    std::process::exit(0);
}

/// As the phone has it: the window in its process, a knob turned and a note played, and what comes back.
#[cfg(target_os = "macos")]
fn far(args: &[String]) {
    use honeydew_stage::host::Window;
    use honeydew_stage::wire::{JSON, Open, PICTURE, SOUND};
    use std::sync::mpsc::channel;
    use std::time::{Duration, Instant};
    let path = std::path::PathBuf::from(&args[0]);
    let open = Open {
        format: path.extension().unwrap().to_string_lossy().into_owned(),
        path,
        ..Open::default()
    };
    let (tell, told) = channel();
    let program = std::env::current_exe().unwrap();
    let begun = Instant::now();
    let window = Window::open(&program, &open, move |kind, bytes| {
        tell.send((Instant::now(), kind, bytes)).is_ok()
    })
    .expect("a process");
    let order = |what: String| window.order(what.into_bytes());
    // What comes in `ms`, each picture said to be seen.
    let hear = |ms| {
        let (since, mut pictures, mut kb, mut first, mut loudest, mut blocks) =
            (Instant::now(), 0, 0, None, 0i32, 0);
        while let Some(left) = Duration::from_millis(ms).checked_sub(since.elapsed()) {
            let Ok((at, kind, bytes)) = told.recv_timeout(left) else {
                break;
            };
            match kind {
                JSON => println!(
                    "  says {} after {:?}",
                    String::from_utf8_lossy(&bytes),
                    begun.elapsed()
                ),
                PICTURE => {
                    pictures += 1;
                    kb += bytes.len();
                    first.get_or_insert(at - since);
                    let number = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
                    order(format!("{{\"seen\":{number}}}"));
                }
                SOUND => {
                    blocks += 1;
                    first.get_or_insert(at - since);
                    let samples = bytes[4..].chunks_exact(2);
                    loudest = samples.fold(loudest, |m, s| {
                        m.max(i32::from(i16::from_le_bytes([s[0], s[1]])).abs())
                    });
                }
                _ => {}
            }
        }
        println!(
            "  {pictures} pictures, {} KB, {blocks} blocks of sound, loudest {loudest}, first after {first:?}",
            kb / 1024
        );
    };
    println!("far: opens");
    hear(5000);
    println!("far: nobody touches it");
    hear(3000);
    println!("far: a finger over it");
    order("{\"down\":[0.3,0.5]}".into());
    for i in 0..30 {
        order(format!("{{\"drag\":[0.3,{}]}}", 0.5 - f64::from(i) / 200.));
        std::thread::sleep(Duration::from_millis(20));
    }
    order("{\"up\":[0.3,0.35]}".into());
    hear(1000);
    println!("far: a note");
    order("{\"note\":[60,0.8]}".into());
    hear(1000);
    order("{\"note\":[60,0]}".into());
    hear(500);
}
