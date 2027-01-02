use super::*;

fn shelf(name: &str) -> Shelf {
    let at = std::env::temp_dir().join(format!("yc-shelf-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&at);
    Shelf::new(at.join("down"), at.join("work")).unwrap()
}

fn done(command: &mut Command) {
    let (fine, said) = run(command);
    assert!(fine, "{said}");
}

#[test]
fn the_disk_keeps_room_for_its_user() {
    let gb = 1_000_000_000;
    assert!(fits_in(20 * gb, 15 * gb).is_ok());
    let why = fits_in(20 * gb, 16 * gb).unwrap_err();
    assert!(why.contains("16,0 GB") && why.contains("20,0 GB"), "{why}");
    assert!(fits_in(4 * gb, 0).unwrap_err().contains("4,0 GB"));
    assert!(fits_in(gb, u64::MAX).is_err());
    assert!(room(&std::env::temp_dir()).is_some_and(|r| r > 0));
}

/// A zip with a plugin, a text, a program for Windows and another zip, and one with a password.
#[test]
fn a_zip_tells_what_it_holds() {
    let shelf = shelf("zip");
    let from = shelf.work.join("from");
    std::fs::create_dir_all(from.join("Mac/Synth.vst3/Contents")).unwrap();
    std::fs::write(from.join("Mac/Synth.vst3/Contents/a.txt"), "no").unwrap();
    std::fs::write(from.join("Serial.nfo"), b"K\xe9y: 1234").unwrap();
    std::fs::write(from.join("Setup.exe"), "x").unwrap();
    std::fs::write(from.join("picture.png"), "x").unwrap();
    let zip = |name: &str, more: &[&str]| {
        done(
            Command::new("zip")
                .current_dir(&from)
                .args(more)
                .arg("-qr")
                .arg(name)
                .args(["Mac", "Serial.nfo", "Setup.exe", "picture.png"]),
        );
        from.join(name)
    };
    let inner = zip("Inner.zip", &[]);
    done(
        Command::new("zip")
            .current_dir(&from)
            .arg("-qr")
            .arg("All.zip")
            .args(["Inner.zip", "Mac", "Serial.nfo", "Setup.exe"]),
    );
    assert_eq!(
        shelf.take(&from.join("All.zip"), "All.zip").unwrap(),
        "All.zip"
    );
    assert_eq!(shelf.take(&inner, "All.zip").unwrap(), "All 2.zip");
    shelf
        .take(&zip("Locked.zip", &["-P", "abc"]), "Locked.zip")
        .unwrap();
    assert_eq!(shelf.list().len(), 3);
    let names = |said: &Value| -> Vec<String> {
        (said["items"].as_array().unwrap().iter())
            .map(|i| {
                format!(
                    "{} {}",
                    i["kind"].as_str().unwrap(),
                    i["name"].as_str().unwrap()
                )
            })
            .collect()
    };
    let said = look::look(&shelf, "All.zip", "", "").unwrap();
    assert_eq!(
        names(&said),
        [
            "plugin Synth.vst3",
            "archive Inner.zip",
            "text Serial.nfo",
            "windows Setup.exe"
        ]
    );
    let at = |said: &Value, i: usize| said["items"][i]["at"].as_str().unwrap().to_owned();
    let inside = look::look(&shelf, "All.zip", &at(&said, 1), "").unwrap();
    assert_eq!(
        names(&inside),
        ["plugin Synth.vst3", "text Serial.nfo", "windows Setup.exe"]
    );
    assert_eq!(
        look::read(&shelf, "All.zip", &at(&inside, 1)).unwrap(),
        "Kéy: 1234"
    );
    assert_eq!(
        look::look(&shelf, "Locked.zip", "", "").unwrap_err(),
        look::LOCKED
    );
    assert!(look::look(&shelf, "Locked.zip", "", "abc").is_ok());
    // Nothing outside of it.
    for out in ["../../etc", "/etc/passwd", "../down/All 2.zip"] {
        assert!(look::find(&shelf, "All.zip", out).is_err(), "{out}");
    }
    assert!(shelf.of("../work").is_none());
    look::close(&shelf, "All.zip");
    std::fs::remove_dir_all(shelf.folder.parent().unwrap()).unwrap();
}

#[test]
fn a_secure_connection_knows_its_cryptography() {
    crate::start();
    assert!(rustls::crypto::CryptoProvider::get_default().is_some());
}
