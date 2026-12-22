//! Beats and Solicitudes in the Mac app: the library's own page (cloud/site/index.html, `ycPane`) in a part of the
//! window, so that they are the same as on the web. Over a song it is a column at the right, with what the channel
//! rack's `Beats` button opens; the beats tried there come back as the `.ycbeat` files of `app/beats.rs`.
use super::*;
#[cfg(target_os = "macos")]
use base64::{Engine as _, engine::general_purpose::STANDARD};

/// How wide the column over a song is, in points.
#[cfg(target_os = "macos")]
const COLUMN: f32 = 400.0;

/// A message of the page.
#[cfg(any(target_os = "macos", test))]
#[derive(Default, serde::Deserialize)]
struct Said {
    /// The section it shows. Its first one is also how it says that it is ready.
    tab: Option<String>,
    /// How many shared things wait for a yes.
    asked: Option<usize>,
    /// A `.ycbeat` file in base64: for the open song, or for a new one called `song`.
    beat: Option<String>,
    song: Option<String>,
    /// The column over the song is done, with these last words for the user.
    closed: Option<String>,
}

#[derive(Default)]
pub(super) struct Pane {
    #[cfg(target_os = "macos")]
    page: Option<honeydew_webpane::Pane>,
    #[cfg(target_os = "macos")]
    heard: Option<Receiver<String>>,
    /// The page said that it is ready, and the section it shows.
    #[cfg(target_os = "macos")]
    shows: Option<Tab>,
    /// Asked for by the channel rack, until the page is ready.
    #[cfg(target_os = "macos")]
    waiting: Option<String>,
    /// The column is open over the song.
    #[cfg(target_os = "macos")]
    over: bool,
    /// The page did not open: why.
    failed: Option<String>,
}

impl Cloud {
    /// The place of the page in the library; its words instead where there is none.
    pub(super) fn page_ui(&mut self, ui: &mut egui::Ui) {
        if cfg!(target_os = "macos") && self.pane.failed.is_none() {
            self.page_at = Some(ui.available_rect_before_wrap());
            return;
        }
        if let Some(why) = &self.pane.failed {
            ui.label(format!("No se pudo abrir aquí: {why}"));
        }
        ui.label("Ábrelo en el navegador:");
        let tab = match self.tab {
            Tab::Requests => "requests",
            _ => "beats",
        };
        ui.hyperlink(format!("{}/?tab={tab}", api::site()));
    }
}

#[cfg(any(target_os = "macos", test))]
fn tab_of(name: &str) -> Option<Tab> {
    match name {
        "beats" => Some(Tab::Beats),
        "requests" => Some(Tab::Requests),
        _ => None,
    }
}

#[cfg(target_os = "macos")]
fn name_of(tab: Tab) -> &'static str {
    match tab {
        Tab::Requests => "requests",
        _ => "beats",
    }
}

#[cfg(target_os = "macos")]
impl Cloud {
    /// Opens the beats over the song: `state` and `samples` are what it plays (`app/beats.rs`, `export`).
    pub(in crate::app) fn beats_over(
        &mut self,
        state: &str,
        samples: &[(String, Vec<u8>)],
    ) -> Result<(), String> {
        if self.api.is_none() {
            return Err("Entra a tu cuenta en la Biblioteca para usar tus beats".into());
        }
        if let Some(why) = &self.pane.failed {
            return Err(format!("No se pudieron abrir los beats: {why}"));
        }
        let files: Vec<_> = (samples.iter())
            .map(|(path, data)| (path, STANDARD.encode(data)))
            .collect();
        // Both are JSON, which is also what a script takes.
        let files = serde_json::to_string(&files).map_err(|e| e.to_string())?;
        let state = serde_json::Value::from(state);
        self.pane.waiting = Some(format!("ycPane.studio({state}, {files})"));
        self.pane.over = true;
        Ok(())
    }
}

#[cfg(target_os = "macos")]
impl HoneydewApp {
    /// Each frame, after the library's own: what the page said, and where it goes now.
    pub(in crate::app) fn pane_ui(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        if ctx.input(|i| i.time) < 40.0 {
            self.nav.overlays.clear();
        }
        self.check_step(ctx);
        let heard: Vec<String> = (self.cloud.pane.heard.iter())
            .flat_map(|h| h.try_iter())
            .collect();
        for message in heard {
            eprintln!("heard {}", message.chars().take(90).collect::<String>());
            match serde_json::from_str(&message) {
                Ok(said) => self.page_said(ctx, said),
                Err(err) => eprintln!("web pane: {err}"),
            }
        }
        let at = self.cloud.page_at.take();
        let Some(token) = self.cloud.api.as_ref().map(|api| api.token().to_owned()) else {
            // Signed out: the page goes with the session.
            self.cloud.pane = Pane::default();
            return;
        };
        let cloud = &mut self.cloud;
        if cloud.home && cloud.pane.over {
            // The library covers the song: what was being tried there is taken back.
            cloud.pane.over = false;
            cloud.pane.waiting = None;
            if let Some(page) = &cloud.pane.page {
                page.run("globalThis.ycPane?.close()");
            }
        }
        let screen = ctx.content_rect();
        let at = match cloud.pane.over {
            true => Some(screen.with_min_x(screen.right() - COLUMN.min(screen.width()))),
            false => at,
        };
        // The page is over all that the app draws: a question, or a menu over the song, goes before it.
        let asks = match cloud.pane.over {
            true => !self.nav.overlays.is_empty(),
            false => matches!(self.nav.overlays.last(), Some(Overlay::Message { .. })),
        };
        let at = at.filter(|_| !asks);
        let pane = &mut cloud.pane;
        let Some(at) = at else {
            if let Some(page) = &mut pane.page {
                page.hide("globalThis.ycPane?.quiet()");
            }
            return;
        };
        let zoom = ctx.zoom_factor();
        let bounds = [at.left(), at.top(), at.width(), at.height()].map(|v| v * zoom);
        let tab = cloud.tab;
        if pane.page.is_none() {
            let (sent, heard) = channel();
            let wake = ctx.clone();
            let query = format!("?tab={}", name_of(tab));
            let hear = move |message| {
                let _ = sent.send(message);
                wake.request_repaint();
            };
            match honeydew_webpane::Pane::open(frame, api::site(), &query, &token, bounds, hear) {
                Ok(page) => (pane.page, pane.heard) = (Some(page), Some(heard)),
                Err(why) => {
                    eprintln!("web pane: {why}");
                    (pane.failed, pane.over) = (Some(why), false);
                    return;
                }
            }
        }
        let Some(page) = &mut pane.page else { return };
        page.show(bounds);
        if let Some(shows) = pane.shows {
            if let Some(script) = pane.waiting.take() {
                page.run(&script);
            } else if !pane.over && shows != tab {
                // Told once: the page answers with the section it shows, another one if a beat is not saved yet.
                pane.shows = Some(tab);
                page.run(&format!("ycPane.show('{}')", name_of(tab)));
            }
        }
    }

    /// Test branch only: clicks through the page by the clock.
    fn check_step(&mut self, ctx: &egui::Context) {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        ctx.request_repaint_after(std::time::Duration::from_millis(100));
        let click = |css: &str, text: &str| {
            format!("[...document.querySelectorAll('{css}')].find((e) => e.textContent.includes(\"{text}\"))?.click()")
        };
        let steps: Vec<(f64, &str, String)> = vec![
            (8.0, "tab", String::new()),
            (16.0, "page", click(".bt-card", "erre")),
            (20.0, "page", click("button", "Reproducir")),
            (24.0, "requests", String::new()),
            (30.0, "beats", String::new()),
            (34.0, "page", click(".bt-card", "erre")),
            (36.0, "page", click("button", "Importar al Studio")),
            (46.0, "rack", String::new()),
            (54.0, "page", click(".bt-item", "Usar un beat listo")),
            (58.0, "page", click(".bt-tryrow", "Tay Keith")),
            (66.0, "page", click(".bt-go", "Poner en la")),
            (76.0, "rack", String::new()),
            (82.0, "page", click(".bt-item", "Guardar de esta")),
            (88.0, "page", click(".bt-go", "Guardar")),
            (100.0, "home", String::new()),
        ];
        let next = NEXT.load(Ordering::Relaxed);
        let Some((at, what, script)) = steps.get(next) else { return };
        if ctx.input(|i| i.time) < *at {
            return;
        }
        NEXT.store(next + 1, Ordering::Relaxed);
        eprintln!("check {next} {what}: shows={} over={} home={} song={:?} channels={}", self.cloud.pane.shows.is_some(), self.cloud.pane.over, self.cloud.home, self.song.title, self.song.channels.len());
        match *what {
            "tab" | "beats" => self.cloud.show_tab(ctx, Tab::Beats),
            "requests" => self.cloud.show_tab(ctx, Tab::Requests),
            "rack" => self.slots.channel_rack.beats = Some(0),
            "home" => self.cloud.home = true,
            _ => {
                if let Some(page) = &self.cloud.pane.page {
                    page.run(script);
                }
            }
        }
    }

    fn page_said(&mut self, ctx: &egui::Context, said: Said) {
        if let Some(tab) = said.tab.as_deref().and_then(tab_of) {
            let opened = self.cloud.pane.shows.replace(tab).is_none();
            if !opened && self.cloud.home && self.cloud.tab.is_page() {
                self.cloud.tab = tab;
            }
        }
        if let Some(asked) = said.asked {
            self.cloud.asked = asked;
        }
        if let Some(beat) = said.beat {
            match STANDARD.decode(beat) {
                Ok(beat) => match said.song {
                    Some(name) => {
                        self.cloud.leaving = Some(Action::FromBeats(name, beat));
                        self.cloud_leave(ctx);
                    }
                    None => self.cloud.beats.push(beat),
                },
                Err(err) => eprintln!("web pane: {err}"),
            }
            ctx.request_repaint();
        }
        if let Some(words) = said.closed {
            self.cloud.pane.over = false;
            if !words.is_empty() {
                self.files.flash(words);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_messages_are_read() {
        let said = |text: &str| serde_json::from_str::<Said>(text).unwrap();
        let tab = said(r#"{"tab":"requests"}"#).tab.unwrap();
        assert!(tab_of(&tab) == Some(Tab::Requests) && tab_of("mine").is_none());
        assert_eq!(said(r#"{"asked":2}"#).asked, Some(2));
        let new = said(r#"{"song":"Dark","beat":"QQ=="}"#);
        assert_eq!(
            (new.song.as_deref(), new.beat.as_deref()),
            (Some("Dark"), Some("QQ=="))
        );
        assert_eq!(said(r#"{"closed":""}"#).closed.as_deref(), Some(""));
    }
}
