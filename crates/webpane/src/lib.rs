//! A piece of the Mac app's window that shows a page of the cloud library: the Beats and Solicitudes sections are the
//! same ones as on the web. The page is told nothing but the session, and answers with messages.
#![cfg(target_os = "macos")]
use wry::dpi::{LogicalPosition, LogicalSize};
use wry::raw_window_handle::HasWindowHandle;
use wry::{NewWindowResponse, Rect, WebView, WebViewBuilder};

/// Left, top, width and height in the window, in points.
pub type Bounds = [f32; 4];

pub struct Pane {
    view: WebView,
    shown: bool,
    bounds: Bounds,
}

fn rect([x, y, width, height]: Bounds) -> Rect {
    Rect {
        position: LogicalPosition::new(x, y).into(),
        size: LogicalSize::new(width.max(1.0), height.max(1.0)).into(),
    }
}

/// Whether `url` is the library's page of `site` (`https://name`), not the web's editor nor another site's.
fn within(site: &str, url: &str) -> bool {
    (url.strip_prefix(site)).is_some_and(|rest| matches!(rest, "" | "/") || rest.starts_with("/?"))
}

impl Pane {
    /// Opens `site` (`https://name`, no `/` at the end) at `query` over `window`, signed in with `token` (hex digits).
    /// Nothing of it is kept on the disk. `heard` gets each of the page's messages.
    pub fn open(
        window: &impl HasWindowHandle,
        site: &str,
        query: &str,
        token: &str,
        bounds: Bounds,
        heard: impl Fn(String) + 'static,
    ) -> Result<Self, String> {
        if token.is_empty() || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("the session is not valid".into());
        }
        // Set by the page itself: WebKit's cookie store is only written through the run loop, which is the app's here.
        let secure = if site.starts_with("https:") {
            "; secure"
        } else {
            ""
        };
        let session = format!(
            "if (location.origin === '{site}') document.cookie = 'yc_session={token}; path=/; samesite=lax{secure}';"
        );
        let (stays, speaks) = (site.to_owned(), site.to_owned());
        let view = WebViewBuilder::new()
            .with_incognito(true)
            .with_autoplay(true)
            .with_accept_first_mouse(true)
            .with_background_color((16, 17, 20, 255))
            .with_initialization_script_for_main_only(session, true)
            // The library alone: its links to the web's editor or anywhere else do not open here.
            .with_navigation_handler(move |url| within(&stays, &url))
            .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
            .with_ipc_handler(move |message| {
                if within(&speaks, &message.uri().to_string()) {
                    heard(message.into_body());
                }
            })
            .with_bounds(rect(bounds))
            .with_url(format!("{site}/{query}"))
            .build_as_child(window)
            .map_err(|e| e.to_string())?;
        Ok(Self {
            view,
            shown: true,
            bounds,
        })
    }

    pub fn run(&self, script: &str) {
        if let Err(err) = self.view.evaluate_script(script) {
            eprintln!("web pane: {err}");
        }
    }

    pub fn show(&mut self, bounds: Bounds) {
        if self.bounds != bounds {
            self.bounds = bounds;
            let _ = self.view.set_bounds(rect(bounds));
        }
        if !self.shown {
            self.shown = true;
            let _ = self.view.set_visible(true);
        }
    }

    /// The page goes on, out of sight, after `last`, and the keyboard is the app's again.
    pub fn hide(&mut self, last: &str) {
        if self.shown {
            self.run(last);
            self.shown = false;
            let _ = self.view.set_visible(false);
            let _ = self.view.focus_parent();
        }
    }
}
