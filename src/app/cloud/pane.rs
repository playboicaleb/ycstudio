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
    /// The id of the cloud song that `beat` is for, which opens first.
    into: Option<String>,
    /// A recorded preset for a song.
    plugin: Option<Preset>,
    /// The cloud song with this id opens in the editor.
    open: Option<String>,
    /// The voice preset that song opens with: its id, or `new` to make one there.
    voice: Option<String>,
    /// What a panel asks of the song (`app/panels.rs`).
    act: Option<String>,
    /// What it asks about this Mac's instruments ([`Ask`]).
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    mac: Option<serde_json::Value>,
    /// What the library makes with a file of this Mac: `beat`.
    create: Option<String>,
    /// The cloud song with this id went back to an earlier version: what the editor has of it is the past.
    restored: Option<String>,
    /// `Cerrar sesión`.
    #[serde(default)]
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    logout: bool,
    /// `Conectar a Discord`.
    #[serde(default)]
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    discord: bool,
    /// `Conectar mi cel`.
    #[serde(default)]
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    phone: bool,
    /// `Compartir mi Mac`.
    #[serde(default)]
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    share: bool,
    /// A file to keep on this Mac: its name and its bytes in base64.
    save: Option<(String, String)>,
    /// The cloud does not answer.
    #[serde(default)]
    away: bool,
    /// The column over the song is done, with these last words for the user.
    closed: Option<String>,
}

/// A preset of the Plugins section, with its files in base64, the main one first.
#[cfg(any(target_os = "macos", test))]
#[derive(serde::Deserialize)]
struct Preset {
    name: String,
    source: String,
    /// For a new song, not the open one.
    #[serde(default)]
    fresh: bool,
    /// The id of the cloud song it is for, which opens first.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    into: Option<String>,
    /// Picked in the studio's panel: the id of the channel it is for, 0 for a new one.
    channel: Option<i32>,
    files: Vec<(String, String)>,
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
    /// How far the recording was when the page was last told, once it asked.
    #[cfg(target_os = "macos")]
    told: Option<Option<serde_json::Value>>,
    #[cfg(target_os = "macos")]
    asks: bool,
    /// What the page says of a song on its way; empty for none.
    #[cfg(target_os = "macos")]
    opening: String,
    /// The page did not open: why.
    failed: Option<String>,
}

impl Cloud {
    /// Whether the library's own page shows the recorded plugins here.
    pub(super) fn in_page(&self) -> bool {
        cfg!(target_os = "macos") && self.pane.failed.is_none()
    }

    /// Whether the page is the whole library here: only the user's Drive, with the cloud away, is the app's to show.
    pub(super) fn whole_page(&self) -> bool {
        self.in_page() && !self.page_away && self.api.as_ref().is_some_and(|api| !api.drive_only())
    }

    /// The page asks which categories of the plugin `uid` to record. False where there is no page.
    #[cfg_attr(not(target_os = "macos"), expect(unused_variables))]
    pub(super) fn pick_categories(&mut self, uid: &str) -> bool {
        #[cfg(target_os = "macos")]
        if self.in_page() {
            let uid = serde_json::Value::from(uid);
            self.pane.waiting = Some(format!("ycPane.categories({uid})"));
            return true;
        }
        false
    }

    /// The page's plugins are no longer all that the account has.
    pub(super) fn page_plugins(&self) {
        #[cfg(target_os = "macos")]
        if let Some(page) = &self.pane.page {
            page.run("globalThis.ycPane?.changed?.()");
        }
    }

    /// The page shows the song `id`, which was just left.
    #[cfg_attr(not(target_os = "macos"), expect(unused_variables))]
    pub(super) fn show_project(&mut self, id: &str) {
        #[cfg(target_os = "macos")]
        if self.whole_page() {
            self.pane.waiting = Some(format!("ycPane.project({})", serde_json::Value::from(id)));
        }
    }

    /// The song `id` closed: the page shows what there is of it now, where it has it.
    #[cfg_attr(
        not(target_os = "macos"),
        expect(unused_variables, clippy::unused_self)
    )]
    pub(super) fn page_left(&self, id: &str) {
        #[cfg(target_os = "macos")]
        if let Some(page) = &self.pane.page {
            let id = serde_json::Value::from(id);
            page.run(&format!("globalThis.ycPane?.left?.({id})"));
        }
    }

    /// The audio of the song `id` is being made here (of its version `version`), or that is over.
    #[cfg_attr(
        not(target_os = "macos"),
        expect(unused_variables, clippy::unused_self)
    )]
    pub(super) fn page_heard(&self, id: &str, version: Option<&str>) {
        #[cfg(target_os = "macos")]
        if let Some(page) = &self.pane.page {
            let said = serde_json::json!([id, version]);
            page.run(&format!("globalThis.ycPane?.heard?.(...{said})"));
        }
    }

    /// The page lists the plugins again, if it is showing them.
    pub(super) fn list_page(&mut self) {
        #[cfg(target_os = "macos")]
        if self.pane.shows == Some(Tab::Plugins) && self.pane.waiting.is_none() {
            self.pane.waiting = Some("ycPane.show('plugins')".into());
        }
    }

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
            Tab::Plugins => "plugins",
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
        "plugins" => Some(Tab::Plugins),
        "mine" | "folders" | "sounds" | "shared" | "voice" => Some(Tab::Projects),
        _ => None,
    }
}

#[cfg(target_os = "macos")]
fn name_of(tab: Tab) -> &'static str {
    match tab {
        Tab::Requests => "requests",
        Tab::Plugins => "plugins",
        Tab::Beats => "beats",
        _ => "mine",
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
        if self.api.is_none() && option_env!("YC_PREVIEW").is_none() {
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

    fn tell_mac(&self, answer: &serde_json::Value) {
        if let Some(page) = &self.pane.page {
            page.run(&format!("ycPane.mac({answer})"));
        }
    }

    /// What `app/panels.rs` tells the page: a panel to open beside the song, or the answer to what one asked.
    pub(in crate::app) fn panel(&mut self, state: &serde_json::Value) {
        if !state["open"].is_null() {
            self.pane.waiting = Some(format!("ycPane.panel({state})"));
            self.pane.over = true;
        } else if let Some(page) = &self.pane.page {
            page.run(&format!("ycPanels.told({state})"));
        }
    }
}

#[cfg(target_os = "macos")]
impl HoneydewApp {
    /// Each frame, after the library's own: what the page said, and where it goes now.
    pub(in crate::app) fn pane_ui(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        let heard: Vec<String> = (self.cloud.pane.heard.iter())
            .flat_map(|h| h.try_iter())
            .collect();
        for message in heard {
            match serde_json::from_str(&message) {
                Ok(said) => self.page_said(ctx, said),
                Err(err) => eprintln!("web pane: {err}"),
            }
        }
        let now = self.bank_told();
        if self.cloud.pane.asks && self.cloud.pane.told.as_ref() != Some(&now) {
            (self.cloud).tell_mac(&serde_json::json!({ "recording": now }));
            self.cloud.pane.told = Some(now);
        }
        let at = self.cloud.page_at.take();
        let page = self.cloud.pane.failed.is_none() && self.cloud.whole_page();
        crate::app::panels::OFFERED.set(page);
        let Some(token) = self
            .cloud
            .api
            .as_ref()
            .map(|api| api.token().to_owned())
            .or_else(|| option_env!("YC_PREVIEW").map(|_| "0".repeat(64)))
        else {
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
            false => {
                self.discord.over()
                    || matches!(self.nav.overlays.last(), Some(Overlay::Message { .. }))
            }
        };
        let at = at.filter(|_| !asks);
        let pane = &mut cloud.pane;
        let Some(at) = at else {
            if let Some(page) = &mut pane.page {
                page.hide("globalThis.ycPane?.quiet()");
            }
            return;
        };
        let at = at.with_max_y(
            at.bottom()
                .min(screen.bottom() - crate::app::mac_update::foot()),
        );
        let zoom = ctx.zoom_factor();
        let bounds = [at.left(), at.top(), at.width(), at.height()].map(|v| v * zoom);
        let tab = cloud.tab;
        if pane.page.is_none() {
            let (sent, heard) = channel();
            let wake = ctx.clone();
            let query = format!("?tab={}&into=1&all=1&one=1&phone=1", name_of(tab));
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
            // The page covers the app's own words.
            let closing = (cloud.closing.is_some() && cloud.home).then(|| cloud.bound.as_ref());
            let opening = match closing {
                _ if cloud.status.starts_with(super::OPENING) => cloud.status.clone(),
                Some(Some(song)) => format!("Guardando «{}»…", song.name),
                Some(None) => "Guardando…".into(),
                None => String::new(),
            };
            if pane.opening != opening {
                // The song that closes is not one that somebody forgot in the studio.
                let id = closing.flatten().map(|song| song.id.as_str());
                let said = serde_json::json!([opening, id]);
                page.run(&format!("ycPane.opening?.(...{said})"));
                pane.opening = opening;
            }
            if let Some(script) = pane.waiting.take() {
                page.run(&script);
            } else if !pane.over && shows != tab {
                // Told once: the page answers with the section it shows, another one if a beat is not saved yet.
                pane.shows = Some(tab);
                page.run(&format!("ycPane.show('{}')", name_of(tab)));
            }
        }
    }

    fn page_said(&mut self, ctx: &egui::Context, said: Said) {
        if let Some(tab) = said.tab.as_deref().and_then(tab_of) {
            let opened = self.cloud.pane.shows.replace(tab).is_none();
            if !opened && self.cloud.home && tab_of(name_of(self.cloud.tab)) == Some(self.cloud.tab)
            {
                self.cloud.tab = tab;
                if tab == Tab::Plugins && self.cloud.plugins.is_none() {
                    // What only the Mac shows of them: its installed ones, the friends' requests.
                    self.cloud.list(ctx, String::new());
                }
            }
        }
        if said.away && !self.cloud.page_away {
            self.cloud.page_away = true;
            self.cloud.away_until = ctx.input(|i| i.time) + super::AWAY_SECS;
            self.cloud.show_tab(ctx, Tab::Projects);
        }
        if let Some(id) = said.restored
            && self.cloud.bound.as_ref().is_some_and(|song| song.id == id)
        {
            self.files.saved();
            (self.cloud.bound, self.cloud.unsaved_new) = (None, false);
        }
        if let Some(ask) = said.mac.as_ref().and_then(Ask::read) {
            if ask == Ask::Plugins {
                (self.cloud.pane.asks, self.cloud.pane.told) = (true, None);
            }
            if let Some(answer) = self.bank_asked(ctx, ask) {
                self.cloud.tell_mac(&answer);
            }
        }
        if let Some(ask) = said.act {
            crate::app::panels::act(ask);
            ctx.request_repaint();
        }
        if let Some(id) = said.open {
            self.cloud.voice_into = said.voice.map(|voice| (id.clone(), voice));
            match &self.cloud.bound {
                // It is the one in the editor, with what it may not have saved yet.
                Some(song) if song.id == id && song.drive.is_none() => {
                    self.cloud.back_to_song();
                    if let Some((_, voice)) = self.cloud.voice_into.take() {
                        crate::app::panels::voice(voice);
                    }
                }
                _ => self.cloud.open_song(ctx, id),
            }
            ctx.request_repaint();
        }
        if said.create.as_deref() == Some("beat") {
            self.cloud.leaving = Some(Action::Beat);
            self.cloud_leave(ctx);
        }
        if said.logout
            && let Some(api) = self.cloud.api.clone()
        {
            self.cloud
                .start(ctx, move || api.logout().map(|()| Reply::Logout));
        }
        if said.discord {
            self.discord.press(ctx);
        }
        if said.phone {
            self.discord.phone();
        }
        if said.share {
            self.discord.share();
        }
        if let Some((name, data)) = said.save {
            self.keep_file(&name, &data);
        }
        if let Some(asked) = said.asked {
            self.cloud.asked = asked;
        }
        if let Some(beat) = said.beat {
            match STANDARD.decode(beat) {
                Ok(beat) => match (said.song, said.into) {
                    (Some(name), _) => {
                        self.cloud.leaving = Some(Action::FromBeats(name, beat));
                        self.cloud_leave(ctx);
                    }
                    (None, Some(id)) => self.beat_for(ctx, id, beat),
                    (None, None) => self.cloud.beats.push(beat),
                },
                Err(err) => eprintln!("web pane: {err}"),
            }
            ctx.request_repaint();
        }
        if let Some(preset) = said.plugin {
            self.preset_said(ctx, preset);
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

#[cfg(target_os = "macos")]
impl HoneydewApp {
    /// `Poner en una canción`: the cloud song `id` opens, unless it is the open one, and takes `beat`.
    fn beat_for(&mut self, ctx: &egui::Context, id: String, beat: Vec<u8>) {
        if self.cloud.bound.as_ref().is_some_and(|song| song.id == id) {
            self.cloud.beats.push(beat);
            self.cloud.back_to_song();
            return;
        }
        self.cloud.beat_into = Some((id.clone(), beat));
        self.cloud.open_song(ctx, id);
    }

    /// A file of the page goes where the user picks.
    fn keep_file(&mut self, name: &str, data: &str) {
        let Some(path) = rfd::FileDialog::new().set_file_name(name).save_file() else {
            return;
        };
        let kept = (STANDARD.decode(data).map_err(|err| err.to_string()))
            .and_then(|data| std::fs::write(&path, data).map_err(|err| err.to_string()));
        if let Err(why) = kept {
            self.files.message = Some(vec!["No se pudo guardar el archivo".into(), why]);
        }
    }

    /// `Usar en una canción` of a recorded preset: kept on this Mac, then in the open song or a new one.
    fn preset_said(&mut self, ctx: &egui::Context, preset: Preset) {
        let files: Result<Vec<_>, _> = (preset.files.into_iter())
            .map(|(path, data)| STANDARD.decode(data).map(|data| (path, data)))
            .collect();
        let kept = (files.map_err(|err| err.to_string()))
            .and_then(|files| (self.files).keep_preset(&preset.source, &preset.name, &files));
        let path = match kept {
            Ok(path) => path,
            Err(why) => {
                self.files.message = Some(vec!["No se pudo usar ese preset".into(), why]);
                return;
            }
        };
        self.files.list_mapped();
        if let Some(id) = preset.into {
            self.cloud.preset_into = Some((id.clone(), path));
            self.cloud.open_song(ctx, id);
        } else if preset.fresh || self.cloud.home {
            self.cloud.leaving = Some(Action::FromPlugin(preset.name, path));
            self.cloud_leave(ctx);
        } else {
            if let Some(channel) = preset.channel {
                self.panel_place(channel);
            }
            self.files.use_plugin(path);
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
        assert!(tab_of(&tab) == Some(Tab::Requests) && tab_of("mine") == Some(Tab::Projects));
        assert_eq!(said(r#"{"asked":2}"#).asked, Some(2));
        let new = said(r#"{"song":"Dark","beat":"QQ=="}"#);
        assert_eq!(
            (new.song.as_deref(), new.beat.as_deref()),
            (Some("Dark"), Some("QQ=="))
        );
        let put = said(r#"{"into":"abc","beat":"QQ=="}"#);
        assert_eq!(put.into.as_deref(), Some("abc"));
        let used = said(
            r#"{"plugin":{"name":"Warm","source":"Hybrid 3","fresh":true,"files":[["Warm.sfz","QQ=="]]}}"#,
        );
        let used = used.plugin.unwrap();
        assert!(used.fresh && used.name == "Warm" && used.source == "Hybrid 3");
        assert_eq!(used.files, [("Warm.sfz".to_owned(), "QQ==".to_owned())]);
        assert!(tab_of("plugins") == Some(Tab::Plugins));
        let out = said(r#"{"open":"a","save":["a.mp3","QQ=="]}"#);
        assert_eq!(out.open.as_deref(), Some("a"));
        assert_eq!(out.save.unwrap().0, "a.mp3");
        assert!(said(r#"{"away":true}"#).away && !new.away && new.restored.is_none());
        assert!(new.create.is_none());
        let sung = said(r#"{"open":"a","voice":"new"}"#);
        assert_eq!(sung.voice.as_deref(), Some("new"));
        let act = said(r#"{"act":"{\"do\":\"state\"}"}"#).act;
        assert_eq!(act.as_deref(), Some(r#"{"do":"state"}"#));
        let picked = said(r#"{"plugin":{"name":"A","source":"B","channel":7,"files":[]}}"#);
        let picked = picked.plugin.unwrap();
        assert!(picked.channel == Some(7) && !picked.fresh);
        assert_eq!(said(r#"{"closed":""}"#).closed.as_deref(), Some(""));
    }
}
