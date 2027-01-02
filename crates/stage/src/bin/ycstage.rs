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
    let args: Vec<String> = std::env::args().skip(1).collect();
    let path = std::path::PathBuf::from(&args[0]);
    let format = os_host::Format::parse(&path.extension().unwrap().to_string_lossy()).unwrap();
    let main = quiet();
    let stage = Stage::open(main, &path, format, "", &[], 48_000).expect("opens");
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
