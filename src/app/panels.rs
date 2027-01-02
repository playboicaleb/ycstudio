//! What goes in a song, picked on the page's panels (`cloud/site/panels.js`): a new track, a plugin's preset, a voice
//! preset. On the web they are sheets over the editor; in the Mac app, the pane beside the song (`app/cloud/pane.rs`).
//!
//! The page says what to do in JSON ([`Ask`], [`act`]) and is told in JSON what it draws them with ([`open`]). The
//! studio's own buttons for the same things open them too ([`ask`]), where there is a page; elsewhere they open the
//! app's own menus.

use std::cell::RefCell;
use std::sync::Mutex;

use eframe::egui;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{HoneydewApp, SongEdit, Step};
use crate::song::plugin::intern;
use crate::song::{Channel, ChannelKind, Event, ModuleInstance, PPQ, SynthKind};
use crate::ui::modules_browser::InsertAt;
use crate::ui::views::rack::voice_presets as voice;

/// A panel of the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Panel {
    /// A new track.
    Track,
    /// The user's sounds, to put in the song's drums.
    Sounds,
    /// The plugins, for a rack ([`into`]).
    Plugins,
    /// The voice presets, for a channel.
    Voice,
}

impl Panel {
    fn name(self) -> &'static str {
        match self {
            Self::Track => "track",
            Self::Sounds => "sounds",
            Self::Plugins => "plugins",
            Self::Voice => "voice",
        }
    }
}

/// Where in a song a plugin goes: a channel's rack, by its id.
pub(crate) type Place = (i32, InsertAt);

thread_local! {
    static ASKED: RefCell<Option<(Panel, i32)>> = const { RefCell::new(None) };
    /// The rack that the plugins' panel was opened for, and the plugin it starts at.
    static INTO: RefCell<Option<(Place, String)>> = const { RefCell::new(None) };
    /// Where among the tracks the new one goes, when it is not the end.
    static AT: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
    /// The plugin module whose window is to open: its channel's id and its own.
    #[cfg(target_arch = "wasm32")]
    static WINDOW: std::cell::Cell<Option<(i32, i32)>> = const { std::cell::Cell::new(None) };
    /// The voice preset that the voice's panel opens with: its id, or `new`.
    static PICK: RefCell<Option<String>> = const { RefCell::new(None) };
    /// Whether the Mac app has its page: signed in, and it opened.
    #[cfg(target_os = "macos")]
    pub(super) static OFFERED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether there is a page to open them.
pub(crate) fn here() -> bool {
    #[cfg(target_arch = "wasm32")]
    return crate::project_files::cloud_has("panel");
    #[cfg(target_os = "macos")]
    return OFFERED.get();
    #[cfg(not(any(target_arch = "wasm32", target_os = "macos")))]
    false
}

/// Opens `panel` for the channel of id `channel`. False where there is no page: the app's own menu is to open.
pub(crate) fn ask(panel: Panel, channel: i32) -> bool {
    here() && {
        ASKED.set(Some((panel, channel)));
        true
    }
}

/// Opens the plugins at `plugin` for a place in a rack, as [`ask`].
pub(crate) fn into(place: Place, plugin: &str) -> bool {
    ask(Panel::Plugins, place.0) && {
        INTO.set(Some((place, plugin.to_owned())));
        true
    }
}

/// Opens the voice presets with `pick` put to try, for a song that was opened for it.
#[cfg(target_os = "macos")]
pub(super) fn voice(pick: String) {
    PICK.set(Some(pick));
    ASKED.set(Some((Panel::Voice, 0)));
}

/// Opens the own window of plugin module `module` on channel `channel` from the user's Mac (`cloud/site/mac-window.js`).
#[cfg(target_arch = "wasm32")]
pub(crate) fn window(channel: i32, module: i32) {
    WINDOW.set(Some((channel, module)));
}

/// Opens the new track's panel, for the end of the song or above track `at`, as [`ask`].
pub(crate) fn new_track(at: Option<usize>) -> bool {
    ask(Panel::Track, 0) && {
        AT.set(at);
        true
    }
}

/// Where the plugin that the page picked goes, when the plugins were opened for a rack.
pub(super) fn place() -> Option<Place> {
    INTO.take().map(|(place, _)| place)
}

struct Queue {
    asks: Vec<String>,
    ctx: Option<egui::Context>,
}

static QUEUE: Mutex<Queue> = Mutex::new(Queue {
    asks: Vec::new(),
    ctx: None,
});

/// What the page asks, done in the next frame.
#[cfg_attr(
    not(any(target_arch = "wasm32", target_os = "macos")),
    allow(dead_code)
)]
pub(crate) fn act(ask: String) {
    let mut queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    queue.asks.push(ask);
    if let Some(ctx) = &queue.ctx {
        ctx.request_repaint();
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Ask {
    /// `state` (for a panel it opens), `undo`, `redo`, `track`, `beats`, `plugin`, `voice` (puts a preset, or takes it
    /// out with none), `try` (plays the song with it), `hush`, `keep` (the channel's effects are preset `name`),
    /// `starts` (the ready-made ones), `assistant`, `save` (what changed is saved now), `export` and `settings`.
    #[serde(rename = "do")]
    what: String,
    /// Which one of the asks an answer is for.
    reply: u32,
    /// `track`: `voice`, `audio`, `drums`, `instrument`, `effects`, `rack`, or a synth by its name.
    kind: String,
    /// `plugin`: one installed here, or a preset of the library by where it is listed.
    uid: String,
    path: String,
    /// The channel, by its id.
    channel: i32,
    name: String,
    /// The effects of a voice; `recorded`: where the library lists it.
    modules: Vec<String>,
    /// `window`: what the module `module` was left at in its own window, as `honeydew_stage::wire::Said::Kept`.
    module: i32,
    state: String,
    params: Vec<(u32, f32)>,
    /// 0 = C, and whether it is minor.
    key: usize,
    minor: bool,
}

/// The notes the page tries an instrument with: the first of the track, this many at most.
const NOTES: usize = 48;
/// How long of them, in beats.
const PHRASE: f64 = 8.0;
/// The bars a voice preset is tried on.
const BARS: u32 = 8;

/// The kind of track, for its picture.
fn kind(channel: &Channel) -> &'static str {
    match channel.kind {
        ChannelKind::AudioClip | ChannelKind::AudioRecord => "voice",
        ChannelKind::Drums => "drums",
        ChannelKind::Instrument | ChannelKind::Synth(_) | ChannelKind::Rack => "instrument",
        ChannelKind::Master | ChannelKind::EffectTrack => "effects",
    }
}

/// The channel's first notes: when and how long each sounds, in seconds, and its key.
fn notes(channel: &Channel, bpm: f64) -> Vec<(f64, f64, u8)> {
    let beat = 60.0 / bpm.max(1.0);
    let of = |clip: &crate::song::Clip| {
        let mut notes: Vec<_> = (clip.events.iter())
            .filter_map(|e| match *e {
                Event::Note {
                    pos,
                    len_beats,
                    key,
                    ..
                } => Some((f64::from(pos) / f64::from(PPQ), len_beats, key)),
                _ => None,
            })
            .collect();
        let first = notes.first().map_or(0.0, |n| n.0.floor());
        notes.retain(|n| n.0 - first < PHRASE);
        notes.truncate(NOTES);
        let one = |(at, long, key): (f64, f64, u8)| {
            let at = at - first;
            (at * beat, long.min(PHRASE - at) * beat, key)
        };
        notes.into_iter().map(one).collect::<Vec<_>>()
    };
    let mut clips = channel.lanes.iter().flat_map(|l| &l.clips).map(of);
    clips.find(|notes| !notes.is_empty()).unwrap_or_default()
}

impl HoneydewApp {
    /// Each frame: what the page asked, and the panels the studio's own buttons open.
    pub(super) fn panels(&mut self, ctx: &egui::Context, tick: u64) {
        let asks = {
            let mut queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
            if queue.ctx.is_none() {
                queue.ctx = Some(ctx.clone());
            }
            std::mem::take(&mut queue.asks)
        };
        for text in asks {
            match serde_json::from_str::<Ask>(&text) {
                Ok(ask) => {
                    let reply = ask.reply;
                    let mut answer = match self.panel_ask(ctx, ask, tick) {
                        Ok(answer) => answer,
                        Err(why) => json!({ "failed": why }),
                    };
                    if reply != 0 {
                        answer["reply"] = json!(reply);
                        self.tell_panel(&answer);
                    }
                }
                Err(err) => eprintln!("panels: {err}"),
            }
            ctx.request_repaint();
        }
        #[cfg(target_arch = "wasm32")]
        if let Some((channel, module)) = WINDOW.take()
            && let Some(plugin) = (self.song.channels.iter().find(|c| c.id == channel))
                .and_then(|c| c.rack.modules.iter().find(|m| m.instance_id == module))
                .and_then(|m| m.file.plugin.as_deref())
        {
            use base64::{Engine as _, engine::general_purpose::STANDARD};
            self.tell_panel(&json!({ "window": {
                "channel": channel, "module": module, "format": plugin.format, "id": plugin.id,
                "name": plugin.name, "state": STANDARD.encode(&plugin.state),
            } }));
        }
        if let Some((panel, channel)) = ASKED.take() {
            let mut state = self.panel_state(channel);
            state["open"] = json!(panel.name());
            if let Some((_, plugin)) = INTO.with_borrow(Clone::clone) {
                state["plugin"] = json!(plugin);
            }
            if let Some(pick) = PICK.take() {
                state["pick"] = json!(pick);
            }
            self.tell_panel(&state);
        }
    }

    /// The preset to come goes where the plugins were opened for, or on the channel of id `channel`.
    fn plugin_place(&self, channel: i32) -> Option<Place> {
        place().or_else(|| {
            let index = self.channel_of(channel).ok()?;
            // An effect goes at the end of its rack.
            Some((self.song.channels[index].id, InsertAt::End))
        })
    }

    #[cfg(target_os = "macos")]
    pub(super) fn panel_place(&mut self, channel: i32) {
        self.plugin_into = self.plugin_place(channel);
    }

    fn tell_panel(&mut self, state: &Value) {
        #[cfg(target_arch = "wasm32")]
        crate::project_files::cloud_panel(&state.to_string());
        #[cfg(target_os = "macos")]
        self.cloud.panel(state);
        #[cfg(not(any(target_arch = "wasm32", target_os = "macos")))]
        let _ = state;
    }

    /// What the page draws a panel with, for the channel of id `channel`, or the one selected.
    fn panel_state(&self, channel: i32) -> Value {
        let song = &self.song;
        let selected = (song.channels.iter())
            .find(|c| c.id == channel && channel != 0)
            .or_else(|| song.channels.get(self.selected_channel));
        let track = |c: &Channel| {
            let effects: Vec<_> = voice::effects(c).cloned().collect();
            json!({
                "id": c.id,
                "name": c.name,
                "kind": kind(c),
                "preset": voice::current(c),
                "effects": voice::says(&effects),
            })
        };
        let modules = || song.channels.iter().flat_map(|c| &c.rack.modules);
        let installed: Vec<_> = (crate::plugins::available().into_iter())
            .map(|p| {
                let instrument = p.kind == crate::plugins::PluginKind::Instrument;
                json!({ "uid": p.uid, "name": p.name, "format": p.format, "fx": !instrument })
            })
            .collect();
        let ours: Vec<_> = (crate::plugins::builtin::all().iter())
            .map(|p| json!({ "uid": p.uid, "name": p.name, "fx": !p.instrument() }))
            .collect();
        json!({
            "tracks": song.channels[1..].iter().map(track).collect::<Vec<_>>(),
            "channel": selected.filter(|c| c.kind != ChannelKind::Master).map(|c| c.id),
            "key": modules().find_map(voice::key_of),
            "notes": selected.map(|c| notes(c, song.tempo_bpm)),
            "synths": SynthKind::ALL.map(SynthKind::label),
            "installed": installed,
            "ours": ours,
        })
    }

    fn channel_of(&self, id: i32) -> Result<usize, String> {
        (self.song.channels.iter())
            .position(|c| c.id == id && c.kind != ChannelKind::Master)
            .ok_or_else(|| "Esa pista ya no está en la canción".into())
    }

    /// `Exportar`: the Save dialog on the last audio format rendered (WAV at first).
    pub(super) fn open_export(&mut self) {
        let format =
            crate::project_files::export::quick_render_format(self.settings.last_audio_format);
        self.slots.export.format = Some(format);
        self.files.save_as(&self.song);
    }

    /// `Ajustes`: the settings, all there is of the app's menu.
    pub(super) fn open_settings(&mut self) {
        self.navigate(crate::ui::views::Nav::Open(
            crate::ui::views::Overlay::MainMenu(crate::ui::views::MenuTab::Settings),
        ));
    }

    #[cfg(test)]
    pub(super) fn asked_by_page(&mut self, ask: Value) -> Result<Value, String> {
        let ask = serde_json::from_value(ask).unwrap();
        self.panel_ask(&egui::Context::default(), ask, 0)
    }

    fn panel_ask(&mut self, ctx: &egui::Context, ask: Ask, tick: u64) -> Result<Value, String> {
        match ask.what.as_str() {
            "state" => {
                INTO.take();
                AT.take();
                return Ok(self.panel_state(ask.channel));
            }
            "undo" => self.step(ctx, Step::Undo, tick),
            "redo" => self.step(ctx, Step::Redo, tick),
            "track" => {
                let kind = match ask.kind.as_str() {
                    "voice" => ChannelKind::AudioRecord,
                    "audio" => ChannelKind::AudioClip,
                    "drums" => ChannelKind::Drums,
                    "instrument" => ChannelKind::Instrument,
                    "effects" => ChannelKind::EffectTrack,
                    "rack" => ChannelKind::Rack,
                    name => (SynthKind::ALL.into_iter())
                        .find(|s| s.label() == name)
                        .map(ChannelKind::Synth)
                        .ok_or("No existe ese tipo de pista")?,
                };
                match AT.take().filter(|at| *at < self.song.channels.len()) {
                    Some(at) => self.insert_channel(at, kind, tick),
                    None => self.add_channel(kind, tick),
                }
            }
            "window" => return self.panel_window(&ask, tick),
            // What the page recorded and keeps in the account.
            "recorded" => self.files.cloud_more(ask.modules),
            "beats" => self.slots.channel_rack.beats = true,
            "plugin" => self.panel_plugin(&ask, tick)?,
            "voice" | "try" => {
                let index = self.channel_of(ask.channel)?;
                let (chain, missing) = voice::decode(&ask.modules);
                if chain.is_empty() && !ask.modules.is_empty() {
                    return Err("No se pudo leer ese preset".into());
                }
                let missing = json!({ "missing": missing });
                let key = (ask.key, ask.minor);
                if ask.what == "try" {
                    let mut channel = self.song.channels[index].clone();
                    voice::apply(&mut channel, chain, &ask.name, key);
                    // From where it is heard: the clip the playhead is in, or the first.
                    let clips = || channel.lanes.iter().flat_map(|l| &l.clips);
                    let bar = u64::from(self.song.time_sig.bar_beats() * PPQ);
                    let on = |c: &&crate::song::Clip| {
                        let end = crate::ui::clips::end_tick(c);
                        (f64::from(c.start_tick)..end).contains(&(tick as f64))
                    };
                    let at = match clips().any(|c| on(&c)) {
                        true => tick,
                        false => {
                            let first = clips().map(|c| c.start_tick).min();
                            u64::from(first.ok_or("Esa pista todavía no tiene audio")?)
                        }
                    };
                    let at = match &self.listen {
                        // Another one is tried on the same bars.
                        Some(listen) => u64::from(listen.span.0),
                        None => at,
                    };
                    let at = u32::try_from(at / bar).unwrap_or(0);
                    let rack = (ask.channel, channel.rack);
                    self.hear(Vec::new(), (at, BARS), Some(rack), tick);
                    return Ok(missing);
                }
                self.hush();
                let channel = &mut self.song.channels[index];
                if ask.modules.is_empty() {
                    voice::clear(channel);
                } else {
                    voice::apply(channel, chain, &ask.name, key);
                }
                self.song_edited(SongEdit::Final, tick);
                return Ok(missing);
            }
            "hush" => self.hush(),
            // The studio is being left: nothing sounds, and a take ends with its clip.
            "stop" => {
                self.fall_silent();
            }
            "starts" => return Ok(json!({ "starts": voice::starts() })),
            "keep" => {
                let index = self.channel_of(ask.channel)?;
                let channel = &mut self.song.channels[index];
                let chain: Vec<_> = voice::effects(channel).cloned().collect();
                if chain.is_empty() {
                    return Err("Esa pista todavía no tiene efectos".into());
                }
                if !ask.name.is_empty() {
                    voice::name(channel, &ask.name);
                    self.song_edited(SongEdit::Final, tick);
                }
                return Ok(
                    json!({ "modules": voice::encode(&chain), "says": voice::says(&chain) }),
                );
            }
            "assistant" => {
                let index = self.channel_of(ask.channel)?;
                self.selected_channel = index;
                self.slots.rack.make_voice = Some(ask.channel);
                self.navigate(crate::ui::views::Nav::Open(
                    crate::ui::views::Overlay::Rack(index),
                ));
            }
            "save" => self.files.save_now = true,
            "export" => self.open_export(),
            "settings" => self.open_settings(),
            what => return Err(format!("panels: {what}")),
        }
        Ok(json!({}))
    }

    /// Nothing plays any more.
    pub(super) fn fall_silent(&mut self) {
        self.hush();
        self.main_screen.playing = false;
        self.audio.send(honeydew_audio::device::AudioCommand::Stop);
        self.stop_notes();
        self.audio
            .send(honeydew_audio::device::AudioCommand::ResetSound);
    }

    /// What a plugin was left at in its own window is the song's. What the account is to know a recording of it by is
    /// told, when it has none.
    fn panel_window(&mut self, ask: &Ask, tick: u64) -> Result<Value, String> {
        use base64::{Engine as _, engine::general_purpose::STANDARD};
        let state = STANDARD.decode(&ask.state).map_err(|e| e.to_string())?;
        let index = self.channel_of(ask.channel)?;
        let modules = &mut self.song.channels[index].rack.modules;
        let module = (modules.iter_mut())
            .find(|m| m.instance_id == ask.module)
            .ok_or("Ese plugin ya no está en la canción")?;
        if left_at(module, state, &ask.params) {
            self.song_edited(SongEdit::Final, tick);
            self.files.save_now = true;
        }
        let channel = &self.song.channels[index];
        let whole =
            crate::song::capture::instrument(channel).is_some_and(|m| m.instance_id == ask.module);
        let plugin = (channel.rack.modules.iter())
            .find(|m| m.instance_id == ask.module)
            .and_then(|m| m.file.plugin.as_deref())
            .filter(|_| whole && self.files.recording_of(channel).is_none());
        Ok(plugin.map_or_else(
            || json!({}),
            |plugin| {
                json!({ "sound": {
                    "source": plugin.name,
                    "identity": plugin.identity(),
                    "name": plugin.preset().unwrap_or_else(|| channel.name.trim().to_owned()),
                    "state": crate::song::capture::key(channel),
                    // With effects after it, a recording of the plugin alone is not all of it.
                    "effects": !crate::song::capture::effects_name(channel).is_empty(),
                } })
            },
        ))
    }

    /// A plugin for the song: where the panel was opened for, on the channel said, or on a new one.
    fn panel_plugin(&mut self, ask: &Ask, tick: u64) -> Result<(), String> {
        let place = self.plugin_place(ask.channel);
        if !ask.path.is_empty() {
            self.plugin_into = place;
            return self.files.use_cloud(&ask.path);
        }
        let uid = intern(&ask.uid);
        let Some((id, at)) = place else {
            let at = AT.take().unwrap_or(self.song.channels.len());
            self.insert_plugin_channel(at, uid, tick);
            return Ok(());
        };
        let index = self.channel_of(id)?;
        let channel = &mut self.song.channels[index];
        crate::ui::modules_browser::add_plugin(&mut channel.rack, id, uid, at)?;
        self.song_edited(SongEdit::Final, tick);
        self.navigate(crate::ui::views::Nav::Open(
            crate::ui::views::Overlay::Rack(index),
        ));
        Ok(())
    }
}

/// The page's side, `globalThis.ycStudio.act(json)`.
#[cfg(target_arch = "wasm32")]
pub(crate) fn attach() -> Result<(), wasm_bindgen::JsValue> {
    use wasm_bindgen::closure::Closure;
    use web_sys::js_sys::{Object, Reflect, global};
    let page = Object::new();
    let act = Closure::<dyn Fn(String)>::new(act).into_js_value();
    Reflect::set(&page, &"act".into(), &act)?;
    Reflect::set(&global(), &"ycStudio".into(), &page).map(drop)
}

/// Puts the plugin of `module` at `state`, with its params by the plugin's own ids. False when it is there already.
fn left_at(module: &mut ModuleInstance, state: Vec<u8>, params: &[(u32, f32)]) -> bool {
    let Some(plugin) = module.file.plugin.as_deref_mut() else {
        return false;
    };
    if state.is_empty() || *plugin.state == state[..] {
        return false;
    }
    plugin.state = state.into();
    for (i, param) in plugin.params.iter().enumerate() {
        let now = params.iter().find(|(id, _)| *id == param.id);
        if let (Some((_, value)), Some(at)) = (now, module.params.get_mut(1 + i)) {
            *at = value.clamp(0.0, 1.0);
        }
    }
    // Its preset is another now. Each time another name: a state is no edit ([`crate::song::plugin::PluginRef::state`]),
    // and that of a plugin whose knobs stay where they were would go unseen, here and by who has the song open too.
    const LEFT: &str = "Desde el celular";
    let was = module.file.preset_name.as_str();
    let name = plugin.preset().filter(|name| name != was);
    module.file.preset_name = name.unwrap_or_else(|| match was.strip_prefix(LEFT) {
        None => LEFT.into(),
        Some(n) => format!("{LEFT} {}", n.trim().parse().unwrap_or(1) + 1),
    });
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::plugin::{PluginParam, PluginRef};

    #[test]
    fn what_a_plugin_is_left_at_is_the_songs() {
        let param = |id| PluginParam {
            id,
            ..Default::default()
        };
        let mut module = ModuleInstance::new(crate::song::plugin::PLUGIN_INSTRUMENT, 1);
        module.params = vec![1.0, 0.1, 0.2];
        module.file.preset_name = "Before".into();
        module.file.plugin = Some(Box::new(PluginRef {
            params: vec![param(40), param(7)],
            ..Default::default()
        }));
        // In the plugin's order, not the song's, and one that the song does not know.
        assert!(left_at(
            &mut module,
            vec![1, 2],
            &[(7, 0.9), (3, 0.5), (40, 0.4)]
        ));
        assert_eq!(module.params, [1.0, 0.4, 0.9]);
        // With no knob moved it is an edit too.
        let first = module.clone();
        assert_ne!(first.file.preset_name, "Before");
        assert!(left_at(&mut module, vec![3], &[]));
        assert_ne!(first, module);
        assert!(left_at(&mut module, vec![1, 2], &[]));
        assert!(!left_at(&mut module, vec![1, 2], &[]));
        assert!(!left_at(&mut module, vec![], &[]));
        assert_eq!(*module.file.plugin.unwrap().state, [1, 2]);
    }
}
