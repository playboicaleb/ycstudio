//! A plugin module's card content (`crate::plugins`): a status line (the format and vendor, the plugin's latency,
//! or why it is not running) and its params as sliders, a page at a time (the header's pop-out button opens the
//! plugin's own window). The sliders are the generic editor where the plugin has no window of its own (or it failed),
//! and each is a bound control: the recent control for REC and the CTRL menu, its moves `SetParam`s.
//!
//! YC Studio: a plugin the user mapped ([`crate::plugins::maps`]) lists its presets too, over the sliders (the header's
//! preset name opens and closes the list) or beside them on a wide card: ▶ plays a key of one, a tap loads it, `Borrar`
//! asks once more and deletes it, `+ Guardar preset` saves the knobs as they stand. `General` cannot be deleted.

use eframe::egui::{self, Align2, Color32, Rect, Ui, pos2, vec2};

use honeydew_audio::mapped::MAPPED;

use crate::icons::IconId;
use crate::metrics::FontSize;
use crate::plugins::cloud::GENERAL;
use crate::plugins::{self, State};
use crate::song::ModuleInstance;
use crate::song::plugin::PLUGIN_INSTRUMENT;
use crate::ui::UiCtx;
use crate::ui::rack::PresetAsk;
use crate::ui::widgets::{self, Button, Control};

/// The status row and the page buttons, in U.
const ROW: f32 = 1.2;
/// One param slider, in U.
const SLIDER: f32 = 1.5;
/// The page buttons' width, in U.
const PAGE_W: f32 = 1.5;

/// The list of presets beside the knobs, in U, on a card at least [`WIDE`] across.
const LIST_W: f32 = 8.0;
const WIDE: f32 = 15.0;
/// The end of a preset's row, in U: `Fijo` or the cross, and `¿Borrar?` once that was tapped.
const DELETE_W: f32 = 1.2;
/// The ▶ of a preset, in U.
const PLAY_W: f32 = 1.2;
const SURE_W: f32 = 2.8;
/// A mapped plugin's card, header included, and one of its ring knobs, in U.
pub(super) const MAPPED_H: f32 = 11.5;
const KNOB_W: f32 = 2.2;
const KNOB_H: f32 = 2.7;

/// A plugin card's own state: its page of params, and its list of presets.
#[derive(Debug, Default)]
pub(super) struct PluginCard {
    page: usize,
    /// The list is open over the params.
    pub(super) list: bool,
    list_page: usize,
    search: String,
    /// The preset whose `Borrar` was tapped once.
    deleting: Option<&'static str>,
}

/// What the user did on a card.
#[derive(Debug, Default)]
pub(super) struct Done {
    /// The params moved (module indices, ≥ 1), and the last one pressed.
    pub moved: Vec<i32>,
    pub pressed: Option<i32>,
    pub ask: Option<PresetAsk>,
    pub save: bool,
}

/// The presets of `module`'s plugin, if it was mapped: uid and name.
pub(super) fn presets(module: &ModuleInstance) -> Vec<(&'static str, String)> {
    plugins::cloud::for_module(module)
}

/// Whether `module`'s card is a mapped plugin's: its presets listed and its knobs round.
pub(super) fn mapped(module: &ModuleInstance) -> bool {
    module.type_id != MAPPED && (plugins::maps::has(module) || !presets(module).is_empty())
}

/// A param's name for the width of a knob: a plugin's own are long (`PartA Oscillator2 Mod Level`).
fn short(name: &str) -> String {
    let words = [
        ("Oscillator", "Osc"),
        ("Part", ""),
        ("Resonance", "Res"),
        ("Frequency", "Freq"),
        ("Envelope", "Env"),
        ("Filter", "Filt"),
        ("Level", "Lvl"),
        ("Attack", "Atk"),
        ("Release", "Rel"),
        ("Sustain", "Sus"),
    ];
    (words.iter()).fold(name.to_owned(), |name, (long, short)| {
        name.replace(long, short)
    })
}

/// A word to tap, in the text colour.
fn word(ui: &mut Ui, cx: &UiCtx, id: egui::Id, rect: Rect, label: &str) -> bool {
    let colors = &cx.theme.colors;
    let b = Button {
        fill_off: Color32::TRANSPARENT,
        text_off: Some(colors.text.to_color32()),
        font: FontSize::Pt10,
        ..Button::new(id, rect, label, false, colors)
    };
    widgets::button(ui, cx, &b, false).clicked()
}

/// The rows of [`PluginCard`]'s list in `area`: a page of `presets`, then `+ Guardar preset`.
#[allow(clippy::too_many_arguments)]
fn list(
    ui: &mut Ui,
    cx: &UiCtx,
    area: Rect,
    id: egui::Id,
    module: &ModuleInstance,
    presets: &[(&'static str, String)],
    card: &mut PluginCard,
    ink: Color32,
    done: &mut Done,
) {
    let (m, colors) = (cx.m, &cx.theme.colors);
    let u = m.u(1.0);
    let text = colors.text.to_color32();
    let mut area = area;
    if area.height() >= SLIDER * u * 3.0 {
        let search = Rect::from_min_size(area.min, vec2(area.width(), SLIDER * u));
        let hint = if presets.len() == 1 {
            "1 preset mapeado"
        } else {
            "Buscar preset…"
        };
        if ui
            .put(
                search.shrink(2.0),
                egui::TextEdit::singleline(&mut card.search)
                    .id(id.with("preset-search"))
                    .hint_text(hint)
                    .desired_width(search.width()),
            )
            .changed()
        {
            card.list_page = 0;
        }
        area.min.y = search.max.y;
    } else {
        card.search.clear();
    }
    let query = card.search.trim().to_lowercase();
    let presets: Vec<_> = presets
        .iter()
        .filter(|(_, name)| name.to_lowercase().contains(&query))
        .collect();
    let rows = ((area.height() / (SLIDER * u)).floor() as usize).max(2) - 1;
    let pages = presets.len().div_ceil(rows).max(1);
    card.list_page = card.list_page.min(pages - 1);
    let row = |k: usize| {
        Rect::from_min_size(
            pos2(area.left(), area.top() + k as f32 * SLIDER * u),
            vec2(area.width(), SLIDER * u),
        )
        .shrink2(vec2(0.3 * u, 0.08 * u))
    };
    let label = |rect: Rect, name: &str, color: Color32, painter: &egui::Painter| {
        let font = m.font_id(FontSize::Pt10);
        widgets::truncated(painter, rect, Align2::LEFT_CENTER, name, font, color, 5);
    };
    let word = |ui: &mut Ui, key: &str, rect, label| word(ui, cx, id.with(key), rect, label);
    let page = presets
        .iter()
        .copied()
        .skip(card.list_page * rows)
        .take(rows);
    for (k, (uid, name)) in page.enumerate() {
        let rect = row(k);
        let current = *name == module.file.preset_name;
        // On the channel's colour, which may be as light as the text.
        let on_ink = egui::Rgba::from(ink).intensity() > 0.35;
        let text = if current && on_ink {
            Color32::BLACK
        } else {
            text
        };
        if current {
            ui.painter().rect_filled(rect, 0.2 * u, ink);
        }
        let mut left = rect.left() + 0.4 * u;
        if matches!(module.type_id, PLUGIN_INSTRUMENT | MAPPED) {
            let play = rect.with_max_x(rect.left() + PLAY_W * u);
            let b = Button {
                icon: Some(IconId::Play),
                fill_on: Color32::TRANSPARENT,
                fill_off: Color32::TRANSPARENT,
                text_off: Some(text),
                ..Button::new(id.with(("play", uid)), play, "", false, colors)
            };
            if widgets::button(ui, cx, &b, false).clicked() {
                done.ask = Some(PresetAsk::Hear(uid));
            }
            left = play.right() + 0.1 * u;
        }
        let sure = card.deleting == Some(*uid);
        let end = rect.right() - if sure { SURE_W } else { DELETE_W } * u;
        let name_rect = rect.with_min_x(left).with_max_x(end);
        let tap = ui.interact(name_rect, id.with(("load", uid)), egui::Sense::click());
        tap.widget_info(|| {
            egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, current, name)
        });
        if tap.clicked() {
            done.ask = Some(PresetAsk::Load(uid));
            card.deleting = None;
        }
        label(name_rect, name, text, ui.painter());
        let last = rect.with_min_x(end);
        if name == GENERAL {
            let font = m.font_id(FontSize::Pt10);
            let faint = text.gamma_multiply(0.6);
            widgets::truncated(
                ui.painter(),
                last,
                Align2::CENTER_CENTER,
                "Fijo",
                font,
                faint,
                0,
            );
        } else {
            let ask = if sure { "¿Borrar?" } else { "×" };
            let b = Button {
                fill_off: Color32::TRANSPARENT,
                text_off: Some(text),
                font: FontSize::Pt10,
                ..Button::new(id.with(format!("delete {uid}")), last, ask, false, colors)
            };
            if widgets::button(ui, cx, &b, false).clicked() {
                card.deleting = (!sure).then_some(*uid);
                if sure {
                    done.ask = Some(PresetAsk::Delete(uid));
                }
            }
        }
    }
    let foot = row(rows);
    let arrows = if pages > 1 { 2.0 * PAGE_W * u } else { 0.0 };
    let save = foot.with_max_x(foot.right() - arrows);
    let b = Button {
        corner: 0.2 * u,
        fill_off: colors.menu_fill.to_color32(),
        text_off: Some(text),
        ..Button::new(id.with("save"), save, "+ Guardar preset", false, colors)
    };
    done.save |= widgets::button(ui, cx, &b, false).clicked();
    if pages > 1 {
        let half = save.right() + PAGE_W * u;
        let (back, next) = (
            foot.with_min_x(save.right()).with_max_x(half),
            foot.with_min_x(half),
        );
        if word(ui, "list back", back, "<") {
            card.list_page = (card.list_page + pages - 1) % pages;
        }
        if word(ui, "list next", next, ">") {
            card.list_page = (card.list_page + 1) % pages;
        }
    }
}

/// The presets of a Knobs card, over its panel while the list is open: `None` while it is not.
pub(super) fn over(
    ui: &mut Ui,
    cx: &UiCtx,
    content: Rect,
    channel_id: i32,
    module: &ModuleInstance,
    card: &mut PluginCard,
    ink: Color32,
) -> Option<Done> {
    let presets = (card.list && module.type_id == MAPPED).then(|| presets(module))?;
    if presets.is_empty() {
        return None;
    }
    let id = ui
        .id()
        .with(("plugin card", channel_id, module.instance_id));
    let mut done = Done::default();
    list(ui, cx, content, id, module, &presets, card, ink, &mut done);
    Some(done)
}

/// Draws module `module`'s plugin card in `content` (the module is on the channel with id `channel_id`); `ink` is the
/// channel colour.
pub(super) fn show(
    ui: &mut Ui,
    cx: &UiCtx,
    content: Rect,
    channel_id: i32,
    module: &mut ModuleInstance,
    card: &mut PluginCard,
    ink: Color32,
) -> Done {
    let (m, colors) = (cx.m, &cx.theme.colors);
    let u = m.u(1.0);
    let text = colors.text.to_color32();
    let id = ui
        .id()
        .with(("plugin card", channel_id, module.instance_id));
    let presets = presets(module);
    let mut done = Done::default();
    let mut content = content;
    let wide = content.width() >= WIDE * u;
    if !presets.is_empty() && (card.list || wide) {
        let area = match wide {
            true => content.with_max_x(content.left() + LIST_W * u),
            false => content,
        };
        list(ui, cx, area, id, module, &presets, card, ink, &mut done);
        if !wide {
            return done;
        }
        content.min.x += LIST_W * u;
    }
    let row = Rect::from_min_size(content.min, vec2(content.width(), ROW * u));
    let state = plugins::state(channel_id, module.instance_id);
    let live = match &state {
        Some(State::Live(info)) => Some(info.clone()),
        _ => None,
    };
    // The status line, left; the page buttons, right. The plugin's own editor window opens with the card header's
    // pop-out button.
    let mut right = row.right();
    // Where the plugin does not run its map's knobs turn, if it has one.
    let mapped = match live {
        Some(_) => None,
        None => plugins::maps::knobs(module),
    };
    let count = match &mapped {
        Some(knobs) => knobs.len(),
        None => module.params.len().saturating_sub(1),
    };
    let round = mapped.is_some() || !presets.is_empty();
    let columns = match round {
        true => ((content.width() / (KNOB_W * u)).floor() as usize).max(1),
        false => 1,
    };
    let tall = if round { KNOB_H } else { SLIDER };
    let per_page = columns * (((content.height() - ROW * u) / (tall * u)).floor() as usize).max(1);
    let pages = count.div_ceil(per_page).max(1);
    card.page = card.page.min(pages - 1);
    if pages > 1 {
        for (k, (label, step)) in [("<", -1isize), (">", 1)].into_iter().enumerate() {
            let left = right - (2 - k) as f32 * PAGE_W * u;
            let rect = Rect::from_min_size(pos2(left, row.top()), vec2(PAGE_W * u, ROW * u));
            if word(ui, cx, id.with(("page", k)), rect, label) {
                card.page = (card.page as isize + step).rem_euclid(pages as isize) as usize;
            }
        }
        right -= 2.0 * PAGE_W * u;
    }
    if !presets.is_empty() && !wide {
        let rect = row.with_min_x(right - 4.0 * u).with_max_x(right);
        card.list |= word(ui, cx, id.with("list"), rect, "Presets");
        right = rect.left();
    }
    let plugin = module.file.plugin.as_deref();
    let status = match (&state, plugin) {
        (_, None) => "No plugin".to_owned(),
        (_, Some(p)) if mapped.is_some() => match pages {
            1 => format!("Copia de {}", p.name),
            _ => format!("Copia de {} · {}/{pages}", p.name, card.page + 1),
        },
        (Some(State::Missing(why)), _) => why.clone(),
        (_, Some(p)) => match &live {
            Some(info) if info.stopped.is_some() => info.stopped.clone().unwrap_or_default(),
            Some(info) if info.editor_failed.is_some() => {
                info.editor_failed.clone().unwrap_or_default()
            }
            Some(info) => {
                let mut s = p.format_label().to_owned();
                if !p.vendor.is_empty() {
                    s = format!("{s} · {}", p.vendor);
                }
                if info.latency > 0 {
                    s = format!("{s} · latency {} samples", info.latency);
                }
                if pages > 1 {
                    s = format!("{s} · {}/{pages}", card.page + 1);
                }
                s
            }
            None => format!("{} · not running", p.format_label()),
        },
    };
    let status_rect = row.with_max_x(right).shrink2(vec2(0.2 * u, 0.0));
    let font = m.font_id(FontSize::Pt10);
    widgets::truncated(
        ui.painter(),
        status_rect,
        Align2::LEFT_CENTER,
        &status,
        font,
        text,
        5,
    );

    // The params of the page.
    let names: Vec<(String, f32)> = (plugin.iter())
        .flat_map(|p| p.params.iter().map(|p| (p.name.clone(), p.default)))
        .collect();
    let first = card.page * per_page;
    for (k, index) in (first..count.min(first + per_page)).enumerate() {
        let knob = mapped.as_ref().map(|knobs| &knobs[index]);
        let param = knob.map_or(index + 1, |k| k.param);
        let size = vec2(content.width() / columns as f32, tall * u);
        let at = vec2((k % columns) as f32 * size.x, (k / columns) as f32 * size.y);
        let margin = if round {
            vec2(0.1, 0.1)
        } else {
            vec2(0.3, 0.0)
        };
        let rect =
            Rect::from_min_size(pos2(content.left(), row.bottom()) + at, size).shrink2(margin * u);
        let (mut name, default) = names.get(param - 1).cloned().unwrap_or_default();
        if round {
            let font = m.font_id(Control::new(id, rect, "", ink, 0.0).label_font);
            name = widgets::truncated_text(ui.painter(), &short(&name), font, rect.width(), 5);
        }
        let c = Control {
            value_text: !round,
            ring_text: round,
            disabled: live.is_none() && knob.is_none(),
            ..Control::new(id.with(("param", param)), rect, &name, ink, default)
        };
        let (channel, instance) = (channel_id, module.instance_id);
        let display = |v: f32| {
            if let Some(knob) = knob {
                return knob.text(v);
            }
            plugins::param_text(channel, instance, param, v)
                .unwrap_or_else(|| format!("{:.0}%", v * 100.0))
        };
        let Some(value) = module.params.get_mut(param) else {
            continue;
        };
        let response = match round {
            true => widgets::knob(ui, cx, &c, value, display),
            false => widgets::h_slider(ui, cx, &c, value, display),
        };
        if response.changed() {
            done.moved.push(param as i32);
            // A band is used once one of its knobs is turned, as in the plugin.
            for &(switch, on) in knob.map_or(&[][..], |k| &k.wakes) {
                let Some(at) = module.params.get_mut(switch) else {
                    continue;
                };
                if (*at >= 0.5) != (on >= 0.5) {
                    *at = on;
                    done.moved.push(switch as i32);
                }
            }
        }
        if response.is_pointer_button_down_on() || response.changed() {
            done.pressed = Some(param as i32);
        }
    }
    done
}
