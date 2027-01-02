use super::*;
use std::io::{Read, Write};
use std::net::TcpListener;

#[test]
fn what_is_typed_is_a_page_or_a_search() {
    for (typed, is) in [
        ("splice.com", "https://splice.com"),
        (" www.a.co/b?c=d ", "https://www.a.co/b?c=d"),
        ("http://a.b/c", "http://a.b/c"),
        ("file:///etc/passwd", "about:blank"),
        (
            "serum presets",
            "https://www.google.com/search?q=serum+presets",
        ),
        ("qué?", "https://www.google.com/search?q=qu%C3%A9%3F"),
    ] {
        assert_eq!(address(typed), is);
    }
}

#[test]
fn a_downloads_name_stays_in_its_folder() {
    assert_eq!(plain_name("../../.ssh/a.zip"), "_.._.ssh_a.zip");
    assert_eq!(plain_name("Mi plugin.dmg"), "Mi plugin.dmg");
    assert_eq!(plain_name("..."), "descarga");
}

/// The browser as a phone has it: `YC_CHROME=<a Chrome or Chromium>`.
#[test]
#[ignore = "needs Chrome"]
fn a_phone_opens_a_page_types_and_downloads() {
    let chrome = std::env::var_os("YC_CHROME").expect("YC_CHROME").into();
    let home = std::env::temp_dir().join(format!("yc-browser-{}", std::process::id()));
    let site = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = format!("http://{}", site.local_addr().unwrap());
    std::thread::spawn(move || {
        for link in site.incoming() {
            let mut link = link.unwrap();
            let mut asked = [0; 4096];
            let n = link.read(&mut asked).unwrap_or(0);
            let asked = String::from_utf8_lossy(&asked[..n]).into_owned();
            let path = asked.split(' ').nth(1).unwrap_or_default();
            let (kind, body) = match path {
                "/a.zip" => (
                    "application/zip\r\nContent-Disposition: attachment",
                    vec![7; 200_000],
                ),
                _ => ("text/html", br#"<!doctype html><meta name=viewport content="width=device-width"><title>Uno</title><body style="margin:0"><input style="position:absolute;left:0;top:0;width:200px;height:50px" oninput="history.pushState(0,'','/'+value)"><a style="position:absolute;left:0;top:100px;width:200px;height:50px" href="/a.zip">A</a><a style="position:absolute;left:0;top:200px;width:200px;height:50px" target=_blank href="/otra">B</a><a style="position:absolute;left:0;top:300px;width:200px;height:50px" href="magnet:?xt=urn:btih:abc">C</a>"#.to_vec()),
            };
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = link
                .write_all(head.as_bytes())
                .and_then(|()| link.write_all(&body));
        }
    });
    let (say, said) = channel();
    let places = Places {
        chrome,
        home: home.clone(),
        downloads: home.join("down"),
    };
    let phone = Browser::open(places, move |out| say.send(out).is_ok()).unwrap();
    let until = |what: &str, is: &dyn Fn(&Out) -> bool| {
        let since = Instant::now();
        while since.elapsed() < Duration::from_secs(15) {
            let Ok(out) = said.recv_timeout(Duration::from_secs(10)) else {
                break;
            };
            if let Out::Picture(number, size, jpeg) = &out {
                println!("picture {number} {size:?} {}", jpeg.len());
                phone.order(json!({ "seen": number }));
            }
            if is(&out) {
                println!("{what}: {:?}", since.elapsed());
                return out;
            }
        }
        panic!("no {what}");
    };
    let told =
        |out: &Out, is: &dyn Fn(&Value) -> bool| matches!(out, Out::Said(v) if is(&v["browse"]));
    let title = |v: &Value, title: &str| {
        (v["tabs"].as_array().into_iter().flatten()).any(|t| t["title"] == title)
    };
    let tap = |x: u32, y: u32| {
        phone.order(json!({ "touch": ["start", [x, y, 0]] }));
        phone.order(json!({ "touch": ["end"] }));
    };
    until("a tab", &|o| told(o, &|v| v["tabs"][0]["id"].is_string()));
    phone.order(json!({ "size": [400, 700, 2], "go": at }));
    until("the page", &|o| told(o, &|v| title(v, "Uno")));
    let Out::Picture(_, size, _) = until("its picture", &|o| matches!(o, Out::Picture(..))) else {
        unreachable!()
    };
    println!("{size:?}");
    std::thread::sleep(Duration::from_millis(500));
    tap(50, 20);
    until("the keyboard", &|o| told(o, &|v| v["typing"] == true));
    phone.order(json!({ "text": "holas" }));
    phone.order(json!({ "key": "Backspace" }));
    until("what was typed", &|o| {
        told(o, &|v| {
            v["tabs"][0]["url"]
                .as_str()
                .is_some_and(|u| u.ends_with("/hola"))
        })
    });
    // Light while a finger moves it, and sharp once it is still.
    let size = |is: [u16; 2]| move |o: &Out| matches!(o, Out::Picture(_, size, _) if *size == is);
    std::thread::sleep(Duration::from_millis(600));
    phone.order(json!({ "touch": ["start", [300, 600, 0]] }));
    phone.order(json!({ "touch": ["move", [300, 560, 0]] }));
    until("a light picture", &size([400, 700]));
    phone.order(json!({ "touch": ["end"] }));
    until("a sharp picture", &size([800, 1400]));
    tap(50, 120);
    let Out::Downloaded(path, name) = until("the download", &|o| matches!(o, Out::Downloaded(..)))
    else {
        unreachable!()
    };
    assert_eq!(
        (name.as_str(), std::fs::read(path).unwrap().len()),
        ("a.zip", 200_000)
    );
    tap(50, 320);
    until("the torrent", &|o| {
        told(o, &|v| {
            v["magnet"]
                .as_str()
                .is_some_and(|m| m.starts_with("magnet:"))
        })
    });
    std::thread::sleep(Duration::from_millis(500));
    tap(50, 220);
    let Out::Said(two) = until("another tab", &|o| {
        told(o, &|v| v["tabs"].as_array().is_some_and(|t| t.len() == 2))
    }) else {
        unreachable!()
    };
    let (first, second) = (
        &two["browse"]["tabs"][0]["id"],
        &two["browse"]["tabs"][1]["id"],
    );
    // What a page opens does not cover it.
    assert_eq!(&two["browse"]["at"], first);
    phone.order(json!({ "tab": second }));
    until("the other tab", &|o| told(o, &|v| &v["at"] == second));
    until("its picture", &|o| matches!(o, Out::Picture(..)));
    phone.order(json!({ "shut": second }));
    until("the first", &|o| told(o, &|v| &v["at"] == first));
    drop(phone);
    while said.recv().is_ok() {}
    std::fs::remove_dir_all(&home).unwrap();
}
