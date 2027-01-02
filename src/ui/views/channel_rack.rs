//! The channel rack: every channel of the song in one window, a bar (or two) at a time, as FL Studio's.
//!
//! - A Drums channel has a row per pad, with a step button per step ([`toggle`]); an instrument's row shows its notes and
//!   an audio channel's its clips, and a tap on either opens the clip's editor.
//! - A row's dot mutes it, its knob is its level, its number is the channel's strip in the mixer, and its name opens its
//!   sound: the pad's sample, or the channel's rack. On a narrow screen the level and the number come out in the place of
//!   the steps when the name is held.
//! - The song has no patterns: the steps are those of the clips that play in the bar shown, so a step of a clip that
//!   repeats changes every repeat. A step where no clip plays makes a clip for its bar.
//!
//! The view takes the whole screen over the transport bar; the keys go meanwhile (`app/panel.rs`).

use eframe::egui::{
    Align2, Color32, Id, Painter, Pos2, Rect, Sense, Stroke, Ui, UiBuilder, Vec2, pos2, vec2,
};
use honeydew_audio::device::AudioCommand;

use super::{AppCtx, Nav, Overlay, View, drum_editor};
use crate::icons::{IconId, draw_icon};
use crate::metrics::{FontSize, Metrics};
use crate::params::{CHANNEL_PARAMS, DRUM_SLOT_PARAMS};
use crate::song::{Channel, ChannelKind, Clip, Event, Lane, LaneKind, PPQ, Song, TimeSig};
use crate::theme::channel_color;
use crate::ui::add_channel_menu::{AddChannelPick, add_channel_menu};
use crate::ui::clips::end_tick;
use crate::ui::main_screen::add_channel_popup_bounds;
use crate::ui::mixer::{self, MixerState};
use crate::ui::preview::ClipKey;
use crate::ui::scroller::{self, Axis, Scroller, Y, Zones};
use crate::ui::step_seq::edit;
use crate::ui::widgets::{self, Control, ParamMenu};
use crate::ui::{UiCtx, drums, focus_lost, popup};

// Sizes in U.
const HEADER_H: f32 = 1.5;
const NUMBERS_H: f32 = 0.6;
const FOOTER_H: f32 = 1.25;
/// Under this width the rows are the narrow ones: taller, with no knob and no number.
const WIDE: f32 = 18.0;
const ROW_H: [f32; 2] = [1.3, 1.8];
/// The room the logo corner takes at the header's right end.
const CORNER: f32 = 2.2;
/// A pad's hue is its channel's, this much further for each pad, so a kit's rows tell apart.
const PAD_HUE: f32 = 0.09;
const LEVEL: usize = 0;
/// The Mute param of a pad's slot and of a channel.
const PAD_MUTE: usize = 3;
const CHANNEL_MUTE: usize = 2;

/// A row: a channel, or one pad (its slot index) of a Drums channel.
type Row = (usize, Option<usize>);

#[derive(Default)]
pub struct State {
    /// The first bar shown, from 0, and how many show (0 reads as 1).
    bar: u32,
    bars: u32,
    scroll: f64,
    scroller: Scroller,
    /// The bar shown follows the playhead: from each Play until a bar is picked by hand.
    follow: bool,
    was_playing: bool,
    /// The row whose level and mixer number are out (a narrow screen).
    open: Option<Row>,
    /// The Swing slider's value while it is out.
    swing: Option<f32>,
    /// The slider moved and is not let go.
    swing_held: bool,
    /// The X was tapped.
    closed: bool,
    add_open: bool,
    /// The add popup's pick, for the app.
    pub add: Option<AddChannelPick>,
    /// `Beats` was tapped, for the app (`app/beats.rs`).
    pub beats: bool,
    /// A pad's level or mute changed under a pointer still down.
    pending: bool,
}

/// The rows, top to bottom, in the playlist's order. The master and the effect tracks have none.
fn rows(song: &Song) -> Vec<Row> {
    let mut rows = Vec::new();
    for c in song.playlist() {
        let ch = &song.channels[c];
        match (&ch.drum_kit, ch.kind) {
            (_, ChannelKind::Master | ChannelKind::EffectTrack) => {}
            (Some(kit), _) => rows.extend((0..kit.slots.len()).map(|pad| (c, Some(pad)))),
            _ => rows.push((c, None)),
        }
    }
    rows
}

/// A clip plays at song tick `tick`.
fn plays_at(clip: &Clip, tick: u32) -> bool {
    clip.loop_ticks().is_some() && clip.start_tick <= tick && f64::from(tick) < end_tick(clip)
}

/// The song tick step `step` of bar `bar` starts at.
fn step_tick(sig: TimeSig, bar: u32, step: usize) -> u32 {
    (bar.saturating_mul(sig.bar_beats() * PPQ)).saturating_add(sig.step_start(step))
}

/// The song ticks that belong to the step at `tick`: half a step either side, so that a hit Swing moved is still on its
/// step, the latest one (a full Swing at 4 steps a beat, half a step late) too.
fn step_span(sig: TimeSig, tick: u32) -> (u64, u64) {
    let half = sig.step_ticks() / 2.0;
    let at = |t: f64| (t.floor() + 1.0).max(0.0) as u64;
    (at(f64::from(tick) - half), at(f64::from(tick) + half))
}

/// Which of the `n` steps from `bar` on have a hit of `pad`.
fn hits(ch: &Channel, sig: TimeSig, pad: usize, bar: u32, n: usize) -> Vec<bool> {
    let mut on = vec![false; n];
    let first = u64::from(step_tick(sig, bar, 0));
    let from = step_span(sig, step_tick(sig, bar, 0)).0;
    let to = step_span(sig, step_tick(sig, bar, n.saturating_sub(1))).1;
    for clip in drum_clips(ch) {
        for (tick, e) in clip.plays_to_draw(from, to, 1.0) {
            if is_pad(e, pad) {
                let step = (tick as f64 - first as f64) / sig.step_ticks();
                if let Some(on) = on.get_mut((step - 0.5).ceil().max(0.0) as usize) {
                    *on = true;
                }
            }
        }
    }
    on
}

fn drum_clips(ch: &Channel) -> impl Iterator<Item = &Clip> {
    (ch.lanes.iter())
        .filter(|l| l.kind == LaneKind::Drums)
        .flat_map(|l| &l.clips)
}

fn is_pad(e: &Event, pad: usize) -> bool {
    matches!(*e, Event::Drum { pad: p, .. } if usize::from(p) == pad)
}

/// Turns the step at song tick `tick` of `pad` off, or on when it is off. Returns whether it is now on.
fn toggle(ch: &mut Channel, sig: TimeSig, pad: usize, tick: u32) -> bool {
    let (from, to) = step_span(sig, tick);
    let mut off = false;
    let drums = |l: &&mut Lane| l.kind == LaneKind::Drums;
    for clip in ch.lanes.iter_mut().filter(drums).flat_map(|l| &mut l.clips) {
        let gone: Vec<Event> = (clip.events_in_song_range(from, to))
            .filter(|(_, e)| is_pad(e, pad))
            .map(|(_, e)| *e)
            .collect();
        clip.events.retain(|e| !gone.contains(e));
        off |= !gone.is_empty();
    }
    let Some(lane) = ch.lanes.iter_mut().find(|l| l.kind == LaneKind::Drums) else {
        return false;
    };
    let Ok(pad) = u8::try_from(pad) else {
        return false;
    };
    if off {
        return false;
    }
    let at = clip_at(lane, sig, tick);
    let swing = lane.swing;
    let clip = &mut lane.clips[at];
    let Some(lp) = clip.loop_ticks() else {
        return false;
    };
    // The step's place in the content, moved by the lane's Swing as the step editor moves it.
    let content = f64::from(tick - clip.start_tick) + clip.offset_beats * f64::from(PPQ);
    let pos = content.rem_euclid(lp).round() as u32;
    let pos = if f64::from(pos) < lp { pos } else { 0 };
    let len = 1.0 / f64::from(sig.steps_per_beat());
    edit::add_hit(clip, pad, pos, len, (sig, swing));
    true
}

/// The index of the clip of `lane` that plays at `tick`: the last one drawn, or a new empty one for its bar, kept
/// between its neighbours.
fn clip_at(lane: &mut Lane, sig: TimeSig, tick: u32) -> usize {
    if let Some(i) = lane.clips.iter().rposition(|c| plays_at(c, tick)) {
        return i;
    }
    let bar = sig.bar_beats() * PPQ;
    let ends = lane.clips.iter().map(|c| end_tick(c).ceil() as u32);
    let start = (ends.filter(|&e| e <= tick).max()).map_or(0, |e| e.max(tick / bar * bar));
    let start = start.max(tick / bar * bar);
    let next = (lane.clips.iter().map(|c| c.start_tick))
        .filter(|&s| s > tick)
        .min();
    let clip = lane.add_clip(start, f64::from(sig.bar_beats()));
    if let Some(next) = next.filter(|&n| n < start + bar) {
        clip.visible_len_beats = f64::from(next - start) / f64::from(PPQ);
    }
    lane.clips.len() - 1
}

/// The clip a tap on an instrument's or an audio channel's row opens: the one at `tick`, else the first that plays in
/// the `[from, to)` shown. An instrument with none gets one for the bar (`true`: the song changed).
fn clip_to_open(
    song: &mut Song,
    channel: usize,
    tick: u32,
    (from, to): (u32, u32),
) -> Option<(ClipKey, bool)> {
    let sig = song.time_sig;
    let ch = song.channels.get_mut(channel)?;
    let shown = |l: &Lane| matches!(l.kind, LaneKind::Notes | LaneKind::Audio);
    let find = |plays: &dyn Fn(&Clip) -> bool| {
        (ch.lanes.iter().enumerate())
            .filter(|(_, l)| shown(l))
            .find_map(|(lane, l)| Some((lane, l.clips.iter().find(|c| plays(c))?.id)))
    };
    let found = find(&|c| plays_at(c, tick))
        .or_else(|| find(&|c| c.start_tick < to && end_tick(c) > f64::from(from)));
    if let Some((lane, id)) = found {
        return Some((ClipKey { channel, lane, id }, false));
    }
    let lane = ch.lanes.iter().position(|l| l.kind == LaneKind::Notes)?;
    let at = clip_at(&mut ch.lanes[lane], sig, tick);
    let id = ch.lanes[lane].clips[at].id;
    Some((ClipKey { channel, lane, id }, true))
}

/// The song's drum Swing: the first Drums channel's.
fn swing_of(song: &Song) -> f64 {
    (song.channels.iter().flat_map(|c| &c.lanes))
        .find(|l| l.kind == LaneKind::Drums)
        .map_or(0.0, |l| l.swing.clamp(0.0, 1.0))
}

/// Sets the Swing of every drum lane, moving its clips' hits that are on a step (or where the Swing before had put
/// them): a hit played by hand keeps its time.
fn set_swing(song: &mut Song, amount: f64) {
    let sig = song.time_sig;
    let lanes = song.channels.iter_mut().flat_map(|c| &mut c.lanes);
    for lane in lanes.filter(|l| l.kind == LaneKind::Drums) {
        let before = std::mem::replace(&mut lane.swing, amount);
        for clip in &mut lane.clips {
            edit::reswing(clip, sig, before, amount);
        }
    }
}

/// A row's parts.
struct Cells {
    dot: Rect,
    knob: Rect,
    name: Rect,
    number: Rect,
    /// The steps, or the notes.
    grid: Rect,
}

fn cells(row: Rect, wide: bool, m: &Metrics) -> Cells {
    let row = row.shrink2(vec2(m.u(0.25), 0.0));
    let at = |from: f32, to: f32| Rect::from_x_y_ranges(from..=to, row.y_range());
    let x = row.left();
    let (dot, knob, name, number) = match wide {
        true => (m.u(0.8), m.u(1.2), m.u(3.9), m.u(1.0)),
        false => (row.width() * 0.055, 0.0, row.width() * 0.245, 0.0),
    };
    let (a, b) = (x + dot, x + dot + knob);
    let (c, d) = (b + name, b + name + number);
    Cells {
        dot: at(x, a),
        knob: at(a, b),
        name: at(b, c),
        number: at(c, d),
        grid: at(d + m.u(0.2), row.right()),
    }
}

/// Draws the channel rack in `app.regions.editor`.
pub fn show(
    state: &mut State,
    ui: &mut Ui,
    app: &mut AppCtx,
    editor: &mut drum_editor::State,
    mixer: &mut MixerState,
) -> Option<Nav> {
    let (m, colors) = (app.cx.m, &app.cx.theme.colors);
    let area = app.regions.editor;
    let mut ui = ui.new_child(UiBuilder::new().id("channel rack").max_rect(area));
    ui.set_clip_rect(area.intersect(ui.clip_rect()));
    if !crate::app::CLEARED {
        (ui.painter()).rect_filled(area, 0.0, colors.background.to_color32());
    }
    let (header, rest) = area.split_top_bottom_at_y(area.top() + m.u(HEADER_H));
    let (numbers, rest) = rest.split_top_bottom_at_y(rest.top() + m.u(NUMBERS_H));
    let (list, footer) = rest.split_top_bottom_at_y(rest.bottom() - m.u(FOOTER_H));
    let wide = area.width() >= m.u(WIDE);
    if wide {
        state.open = None;
        if state.bars == 0 {
            state.bars = 2;
        }
    } else {
        state.bars = 1;
    }

    // The bar shown.
    let sig = app.song.time_sig;
    let bar_ticks = sig.bar_beats() * PPQ;
    let bars = state.bars.max(1);
    let tick = app.snapshot.map_or(0, |s| s.transport_tick);
    let tick = tick.saturating_add_signed(app.audio.playhead_lead());
    if app.playing && !state.was_playing {
        state.follow = true;
    }
    state.was_playing = app.playing;
    if app.playing && state.follow {
        state.bar = u32::try_from(tick / u64::from(bar_ticks)).unwrap_or(0) / bars * bars;
    }
    show_header(state, &mut ui, app, header, wide);
    let bar = state.bar;
    let steps = (sig.steps_per_beat() * sig.bar_beats() * bars) as usize;
    let (from, to) = (step_tick(sig, bar, 0), step_tick(sig, bar + bars, 0));

    // The rows: their scroll and its taps, before the knobs, which take their own touches.
    let all = rows(app.song);
    let row_h = m.u(ROW_H[usize::from(!wide)]);
    let mut axes = [
        Axis::OFF,
        Axis {
            pos: state.scroll,
            zoom: 1.0,
            range: [0.0, f64::from(row_h * all.len() as f32)],
            zoom_range: [1.0; 2],
            view: list.y_range(),
        },
    ];
    let zones = Zones {
        touch: [Rect::NOTHING, list],
        wheel_scroll: list,
        ..Zones::NONE
    };
    let opts = scroller::Options {
        covered: app.covered,
        follow: false,
    };
    let id = ui.id().with("rows");
    let report = (state.scroller).update(&ui, id, m.u(1.0), &zones, &mut axes, opts);
    state.scroll = axes[Y].pos;
    let tap = report.tap.filter(|t| list.contains(t.at));

    let grid = cells(list, wide, m).grid;
    let step_w = grid.width() / steps as f32;
    let beat = sig.steps_per_beat() as usize;
    let ink = colors.text.to_color32();
    for b in 0..steps / beat {
        let at = pos2(grid.left() + (b * beat) as f32 * step_w, numbers.center().y);
        let font = m.font_id(FontSize::Pt6);
        let text = (b % sig.bar_beats() as usize + 1).to_string();
        (ui.painter()).text(at, Align2::LEFT_CENTER, text, font, ink.gamma_multiply(0.6));
    }

    let outer = ui.clip_rect();
    ui.set_clip_rect(outer.intersect(list));
    let strips = app.song.rack_order();
    let mut nav = (std::mem::take(&mut state.closed)).then_some(Nav::Show(View::Playlist));
    for (i, &row) in all.iter().enumerate() {
        let top = list.top() + i as f32 * row_h - state.scroll as f32;
        let rect = Rect::from_min_size(pos2(list.left(), top), vec2(list.width(), row_h));
        if !rect.intersects(list) {
            continue;
        }
        let at = cells(rect.shrink2(vec2(0.0, m.t())), wide, m);
        let number = strips.iter().position(|&c| c == row.0).unwrap_or(0);
        let color = row_color(app, row);
        show_strip(state, &mut ui, app, row, &at, (number, color, wide));
        let open = state.open == Some(row);
        if open {
            show_open(state, &mut ui, app, row, at.grid, color);
        } else {
            let painter = ui.painter_at(at.grid.intersect(list));
            match row {
                (c, Some(pad)) => {
                    let on = hits(&app.song.channels[c], sig, pad, bar, steps);
                    paint_steps(&painter, &app.cx, at.grid, &on, beat, color);
                }
                (c, None) => {
                    paint_clips(&painter, &app.cx, at.grid, app.song, c, (from, to), color);
                }
            }
        }
        // The row's taps.
        let Some(tap) = tap.filter(|t| rect.contains(t.at)) else {
            continue;
        };
        *app.selected = row.0;
        if at.dot.expand2(vec2(m.u(0.2), 0.0)).contains(tap.at) {
            mute(state, app, row);
        } else if at.name.contains(tap.at) {
            if tap.long && !wide {
                state.open = (!open).then_some(row);
            } else {
                nav = open_sound(&ui, app, editor, row);
            }
        } else if wide && at.number.contains(tap.at) || open {
            if !open || tap.at.x > at.grid.right() - m.u(1.5) {
                // The strip in the mixer's view.
                mixer.scroll = number as f32 * m.u(mixer::STRIP_W);
                nav = Some(Nav::Show(View::Mixer));
            }
        } else if at.grid.contains(tap.at) {
            let step = (((tap.at.x - at.grid.left()) / step_w) as usize).min(steps - 1);
            let tick = step_tick(sig, bar, step);
            match row {
                (c, Some(pad)) => {
                    if toggle(&mut app.song.channels[c], sig, pad, tick) {
                        app.quiet_edited();
                        hear(&ui, app, editor, row);
                    } else {
                        app.song_edited(true);
                    }
                }
                (c, None) => {
                    if let Some((key, new)) = clip_to_open(app.song, c, tick, (from, to)) {
                        if new {
                            app.song_edited(true);
                        }
                        nav = Some(Nav::EditClip(key));
                    }
                }
            }
        }
        // What the tap changed shows on the next frame.
        ui.ctx().request_repaint();
    }
    // The playhead, over the rows.
    if (u64::from(from)..u64::from(to)).contains(&tick) && !all.is_empty() {
        let x = grid.left() + (tick - u64::from(from)) as f32 / (to - from) as f32 * grid.width();
        let end = list.top() + all.len() as f32 * row_h - state.scroll as f32;
        let line = Rect::from_x_y_ranges(
            x..=x + 2.0 / m.ppp(),
            list.top()..=end.min(list.bottom()).max(list.top()),
        );
        ui.painter().rect_filled(line, 0.0, Color32::WHITE);
    }
    if all.is_empty() {
        let (at, font) = (list.center(), m.font_id(FontSize::Pt10));
        let text = "Agrega un sonido para empezar";
        (ui.painter()).text(at, Align2::CENTER_CENTER, text, font, ink);
    }
    ui.set_clip_rect(outer);
    show_footer(state, &mut ui, app, footer);

    // A pad's level or mute is rack state: reported once no pointer is down.
    if state.pending && ui.input(|i| !i.pointer.any_down() || focus_lost(i)) {
        state.pending = false;
        app.rack_state_edited();
    }
    nav
}

/// A header button. Returns whether it was tapped.
fn button(
    ui: &Ui,
    cx: &UiCtx,
    id: &str,
    rect: Rect,
    text: &str,
    (fill, ink): (Color32, Color32),
) -> bool {
    let m = cx.m;
    let response = ui.interact(rect, ui.id().with(id), Sense::click());
    let label = text.to_owned();
    response.widget_info(|| {
        eframe::egui::WidgetInfo::labeled(eframe::egui::WidgetType::Button, true, label.clone())
    });
    let shown = rect.shrink2(vec2(m.u(0.08), m.u(0.2)));
    let fill = match response.is_pointer_button_down_on() {
        true => fill.gamma_multiply(0.7),
        false => fill,
    };
    ui.painter().rect_filled(shown, m.u(0.2), fill);
    let (font, k) = (m.font_id(FontSize::Pt10), 0);
    let room = shown.shrink2(vec2(m.u(0.1), 0.0));
    widgets::truncated(
        ui.painter(),
        room,
        Align2::CENTER_CENTER,
        text,
        font,
        ink,
        k,
    );
    response.clicked()
}

/// The bar shown and its ‹ ›, the steps, the Swing and the X.
fn show_header(state: &mut State, ui: &mut Ui, app: &mut AppCtx, rect: Rect, wide: bool) {
    let (m, cx) = (app.cx.m, app.cx);
    let colors = &cx.theme.colors;
    let accent = (
        colors.accent.to_color32(),
        colors.text_on_accent.to_color32(),
    );
    let plain = (colors.control_fill.to_color32(), colors.text.to_color32());
    ui.painter()
        .rect_filled(rect, 0.0, colors.module_fill.to_color32());
    let corner = (app.regions.screen.right() - m.u(CORNER)).min(rect.right());
    let mut x = rect.left() + m.u(0.25);
    let mut next = |w: f32| {
        let r = Rect::from_x_y_ranges(x..=x + m.u(w), rect.y_range());
        x = r.right();
        r
    };
    let bars = state.bars.max(1);
    let to = |state: &mut State, bar: u32| {
        state.bar = bar;
        state.follow = false;
    };
    if button(ui, &cx, "previous", next(1.2), "‹", plain) {
        let bar = state.bar.saturating_sub(bars);
        to(state, bar);
    }
    let name = match bars {
        1 => format!("Compás {}", state.bar + 1),
        _ => format!("Compás {}-{}", state.bar + 1, state.bar + bars),
    };
    // A tap goes back to the first bar.
    if button(
        ui,
        &cx,
        "bar",
        next(if wide { 4.4 } else { 3.2 }),
        &name,
        accent,
    ) {
        to(state, 0);
    }
    if button(ui, &cx, "next", next(1.2), "›", plain) {
        let bar = state.bar.saturating_add(bars).min(9_999);
        to(state, bar);
    }
    if wide
        && button(
            ui,
            &cx,
            "steps",
            next(3.2),
            &format!("{bars} comp. ↔"),
            plain,
        )
    {
        state.bars = match bars {
            1 => 2,
            2 => 4,
            4 => 8,
            _ => 1,
        };
        state.bar = state.bar / state.bars * state.bars;
    }
    let close = Rect::from_x_y_ranges(corner - m.u(1.2)..=corner, rect.y_range());
    let left = next(0.0).left();
    let swing = Rect::from_x_y_ranges(left..=(left + m.u(4.0)).min(close.left()), rect.y_range());
    let amount = state.swing.unwrap_or(swing_of(app.song) as f32);
    let text = match wide {
        true => format!("Swing {:.0}%", amount * 100.0),
        false => "Swing".to_owned(),
    };
    let look = if state.swing.is_some() { accent } else { plain };
    if button(ui, &cx, "swing", swing, &text, look) {
        state.swing = (state.swing.is_none()).then_some(amount);
    }
    // The slider hangs under the header, over the rows, until `Swing` is tapped again.
    if state.swing.is_some() {
        let mut amount = match state.swing.filter(|_| state.swing_held) {
            Some(held) => held,
            None => swing_of(app.song) as f32,
        };
        let size = vec2(m.u(8.0).min(rect.width()), m.u(3.0));
        let left = swing.left().min(rect.right() - size.x).max(rect.left());
        let panel = Rect::from_min_size(pos2(left, rect.bottom()), size);
        let layer = eframe::egui::Area::new(ui.id().with("swing panel"))
            .order(eframe::egui::Order::Middle)
            .fixed_pos(panel.min)
            .constrain(false)
            .fade_in(false);
        let response = layer
            .show(ui.ctx(), |ui| {
                ui.allocate_exact_size(size, Sense::click_and_drag());
                (ui.painter()).rect_filled(panel, m.u(0.2), plain.0);
                let control = Control {
                    value_text: true,
                    menu: ParamMenu::Off,
                    ..Control::new(
                        ui.id().with("slider"),
                        panel.shrink(m.u(0.4)),
                        "Swing",
                        plain.1,
                        0.0,
                    )
                };
                let text = |v: f32| format!("{:.0}%", v * 100.0);
                widgets::h_slider(ui, &cx, &control, &mut amount, text)
            })
            .inner;
        state.swing = Some(amount);
        state.swing_held |= response.changed();
        if state.swing_held && !response.dragged() {
            state.swing_held = false;
            set_swing(app.song, f64::from(amount));
            app.song_edited(true);
        }
    }
    let x = ui.interact(close, ui.id().with("close"), Sense::click());
    draw_icon(ui.painter(), close, IconId::Close, plain.1, 0.75, m);
    if x.clicked() {
        state.swing = None;
        state.closed = true;
    }
}

fn row_color(app: &AppCtx, (c, pad): Row) -> Color32 {
    let hue = app.song.channels[c].hue + pad.unwrap_or(0) as f32 * PAD_HUE;
    channel_color(hue.fract(), app.cx.theme).to_color32()
}

fn muted(song: &Song, (c, pad): Row) -> bool {
    let ch = &song.channels[c];
    let slot = pad.and_then(|p| ch.drum_kit.as_ref()?.slots.get(p));
    ch.params.0[CHANNEL_MUTE] > 0.5 || slot.is_some_and(|s| s.params[PAD_MUTE] > 0.5)
}

/// Writes `value` to the row's param (`pad` of a slot's, `channel` of a channel's), in the song and the audio.
fn set_param(
    state: &mut State,
    app: &mut AppCtx,
    (c, pad): Row,
    (slot_param, channel_param): (usize, usize),
    value: f32,
) {
    let ch = &mut app.song.channels[c];
    match pad {
        Some(pad) => {
            let slot = ch.drum_kit.as_mut().and_then(|k| k.slots.get_mut(pad));
            let Some(slot) = slot else { return };
            slot.params[slot_param] = value;
            drum_editor::send_slot_param(app.audio, c, slot.file.id, slot_param, value);
            app.files.song_changed();
            state.pending = true;
        }
        None => {
            ch.params.0[channel_param] = value;
            app.audio.send(AudioCommand::SetParam {
                channel: c,
                instance_id: 0,
                index: channel_param as i32,
                value,
            });
            app.channel_param_edited();
        }
    }
}

/// The dot: mutes the row, or sounds it again. A pad of a muted channel sounds the channel again.
fn mute(state: &mut State, app: &mut AppCtx, row: Row) {
    let to = f32::from(u8::from(!muted(app.song, row)));
    let channel = app.song.channels[row.0].params.0[CHANNEL_MUTE] > 0.5;
    if row.1.is_some() && channel {
        set_param(state, app, (row.0, None), (0, CHANNEL_MUTE), 0.0);
    }
    set_param(state, app, row, (PAD_MUTE, CHANNEL_MUTE), to);
}

fn level(song: &Song, (c, pad): Row) -> f32 {
    let ch = &song.channels[c];
    match pad {
        Some(p) => (ch.drum_kit.as_ref())
            .and_then(|k| k.slots.get(p))
            .map_or(0.0, |s| s.params[LEVEL]),
        None => ch.params.0[LEVEL],
    }
}

/// The row's level control: a knob, or a slider when `slider`.
fn show_level(
    state: &mut State,
    ui: &mut Ui,
    app: &mut AppCtx,
    row: Row,
    rect: Rect,
    (color, slider): (Color32, bool),
) {
    let mut value = level(app.song, row);
    let params = if row.1.is_some() {
        DRUM_SLOT_PARAMS
    } else {
        CHANNEL_PARAMS
    };
    let control = Control {
        ring_text: false,
        menu: ParamMenu::Unbound,
        ..Control::new(
            ui.id().with(("level", row)),
            rect,
            "",
            color,
            params[LEVEL].default,
        )
    };
    let text = |v| params[LEVEL].display_text(v);
    let cx = app.cx;
    let changed = match slider {
        true => widgets::h_slider(ui, &cx, &control, &mut value, text).changed(),
        false => widgets::knob(ui, &cx, &control, &mut value, text).changed(),
    };
    if changed {
        set_param(state, app, row, (LEVEL, LEVEL), value);
    }
}

/// The row's dot, knob, name and number.
fn show_strip(
    state: &mut State,
    ui: &mut Ui,
    app: &mut AppCtx,
    row: Row,
    at: &Cells,
    (number, color, wide): (usize, Color32, bool),
) {
    let m = app.cx.m;
    let colors = &app.cx.theme.colors;
    let ink = colors.text.to_color32();
    let dot = if muted(app.song, row) {
        colors.menu_fill.to_color32()
    } else {
        color
    };
    let r = m.u(0.17).min(at.dot.width() * 0.4);
    ui.painter().circle_filled(at.dot.center(), r, dot);
    let ch = &app.song.channels[row.0];
    let slot = row.1.and_then(|p| ch.drum_kit.as_ref()?.slots.get(p));
    let (name, under) = match slot {
        Some(slot) => drums::row_lines(slot),
        None => (ch.name.as_str(), ""),
    };
    // An empty pad has no names yet.
    let name = if name.is_empty() && under.is_empty() {
        "Elegir sonido"
    } else {
        name
    };
    let current = *app.selected == row.0;
    let (fill, text) = match current && row.1.is_none() || state.open == Some(row) {
        true => (color, colors.background.to_color32()),
        false => (colors.control_fill.to_color32(), color),
    };
    let painter = ui.painter();
    painter.rect_filled(at.name, m.u(0.2), fill);
    let room = at.name.shrink2(vec2(m.u(0.2), m.u(0.1)));
    let line = |rect: Rect, text: &str, size, ink| {
        let font = m.font_id(size);
        widgets::truncated(painter, rect, Align2::LEFT_CENTER, text, font, ink, 0);
    };
    if under.is_empty() {
        line(room, name, FontSize::Pt8, text);
    } else {
        let y = room.top() + room.height() * 0.58;
        line(room.with_max_y(y), name, FontSize::Pt8, text);
        line(room.with_min_y(y), under, FontSize::Pt6, text);
    }
    if wide {
        let font = m.font_id(FontSize::Pt8);
        let (center, ink) = (at.number.center(), ink.gamma_multiply(0.6));
        painter.text(center, Align2::CENTER_CENTER, number.to_string(), font, ink);
        let knob = at.knob.shrink(m.u(0.12));
        show_level(state, ui, app, row, knob, (color, false));
    }
}

/// A narrow screen's level slider and mixer number, in the place of the steps.
fn show_open(
    state: &mut State,
    ui: &mut Ui,
    app: &mut AppCtx,
    row: Row,
    rect: Rect,
    color: Color32,
) {
    let m = app.cx.m;
    let colors = &app.cx.theme.colors;
    (ui.painter()).rect_filled(rect, m.u(0.2), colors.module_fill.to_color32());
    let (slider, mixer) = rect.split_left_right_at_x(rect.right() - m.u(1.5));
    let ink = colors.text.to_color32();
    draw_icon(ui.painter(), mixer, IconId::Mixer, ink, 0.75, m);
    let slider = slider.shrink2(vec2(m.u(0.4), 0.0));
    show_level(state, ui, app, row, slider, (color, true));
}

/// The step buttons, in groups of a beat.
fn paint_steps(
    painter: &Painter,
    cx: &UiCtx,
    rect: Rect,
    on: &[bool],
    beat: usize,
    color: Color32,
) {
    let (m, colors) = (cx.m, &cx.theme.colors);
    let dark = colors.control_fill.to_color32();
    let light = colors.menu_fill.to_color32();
    let w = rect.width() / on.len().max(1) as f32;
    let gap = (w * 0.08).max(1.0 / m.ppp());
    for (i, &on) in on.iter().enumerate() {
        let fill = match (on, i / beat % 2) {
            (true, _) => color,
            (_, 0) => dark,
            _ => light,
        };
        let cell = Rect::from_min_size(
            pos2(rect.left() + i as f32 * w, rect.top()),
            Vec2::new(w, rect.height()),
        );
        painter.rect_filled(cell.shrink2(vec2(gap, 0.0)), m.u(0.1), fill);
    }
}

/// An instrument's notes, or an audio channel's clips, over song ticks `[from, to)`.
fn paint_clips(
    painter: &Painter,
    cx: &UiCtx,
    rect: Rect,
    song: &Song,
    channel: usize,
    (from, to): (u32, u32),
    color: Color32,
) {
    let m = cx.m;
    let module = cx.theme.colors.module_fill.to_color32();
    painter.rect_filled(rect, m.u(0.15), module);
    let ch = &song.channels[channel];
    let x = |tick: f64| {
        let t = (tick - f64::from(from)) / f64::from(to - from);
        rect.left() + t.clamp(0.0, 1.0) as f32 * rect.width()
    };
    let mut notes = Vec::new();
    for lane in &ch.lanes {
        for clip in &lane.clips {
            let end = end_tick(clip);
            if lane.kind == LaneKind::Audio {
                let start = f64::from(clip.start_tick);
                if start < f64::from(to) && end > f64::from(from) {
                    let block = rect.shrink2(vec2(0.0, m.u(0.15)));
                    let block = Rect::from_x_y_ranges(x(start)..=x(end), block.y_range());
                    painter.rect_filled(block, m.u(0.1), color.gamma_multiply(0.6));
                }
            }
            if lane.kind != LaneKind::Notes || clip.loop_ticks().is_none() {
                continue;
            }
            // A note held since before the bar shows too: it starts at most a loop earlier.
            let back = u64::from(from).saturating_sub(clip.loop_ticks().unwrap_or(0.0) as u64);
            for (tick, e) in clip.plays_to_draw(back, u64::from(to), 1.0) {
                if let Event::Note { key, len_beats, .. } = *e {
                    let stop = (tick as f64 + len_beats * f64::from(PPQ)).min(end);
                    if stop > f64::from(from) {
                        notes.push((tick as f64, stop, key));
                    }
                }
            }
        }
    }
    // The rows span an octave at least, about the notes' middle.
    let (Some(low), Some(high)) = (
        notes.iter().map(|n| n.2).min(),
        notes.iter().map(|n| n.2).max(),
    ) else {
        return;
    };
    let span = f32::from(high - low).max(12.0);
    let middle = (f32::from(high) + f32::from(low)) / 2.0;
    let h = m.u(0.12);
    let room = rect.height() - 4.0 * h;
    for (start, stop, key) in notes {
        let y = rect.center().y - (f32::from(key) - middle) / span * room;
        let (a, b) = (x(start), x(stop));
        let bar = Rect::from_x_y_ranges(a..=(b - 1.0).max(a + 2.0), y - h / 2.0..=y + h / 2.0);
        painter.rect_filled(bar, h / 2.0, color);
    }
}

/// Sounds a pad's row.
fn hear(ui: &Ui, app: &mut AppCtx, editor: &mut drum_editor::State, (c, pad): Row) {
    let key = pad.and_then(|p| app.song.channels[c].drum_kit.as_ref()?.pad_note(p));
    drum_editor::hear(editor, app.audio, c, key, ui.input(|i| i.time));
}

/// A name's tap: a pad's sound picker, a channel's rack.
fn open_sound(ui: &Ui, app: &mut AppCtx, editor: &mut drum_editor::State, row: Row) -> Option<Nav> {
    let (channel, pad) = row;
    let Some(pad) = pad else {
        return Some(Nav::Open(Overlay::Rack(channel)));
    };
    hear(ui, app, editor, row);
    let pad = Some(u8::try_from(pad).ok()?);
    Some(Nav::Open(Overlay::SamplePicker { channel, pad }))
}

/// `Agregar sonido`, at the right: the page's own `Biblioteca` button is at the left on the web.
fn show_footer(state: &mut State, ui: &mut Ui, app: &mut AppCtx, rect: Rect) {
    let (m, cx) = (app.cx.m, app.cx);
    let colors = &cx.theme.colors;
    let ink = colors.text.to_color32();
    let reach = if rect.width() >= m.u(10.0) { 5.6 } else { 1.6 };
    let hit = rect.with_min_x(rect.right() - m.u(reach));
    let response = ui.interact(hit, Id::new("channel_rack_add"), Sense::click());
    let center = Pos2::new(hit.right() - m.u(0.8), hit.center().y);
    ui.painter().circle_filled(center, m.u(0.45), ink);
    let stroke = Stroke::new(m.u(0.08), colors.background.to_color32());
    let arm = m.u(0.2);
    for reach in [vec2(arm, 0.0), vec2(0.0, arm)] {
        (ui.painter()).line_segment([center - reach, center + reach], stroke);
    }
    // Beside an open instrument the library's button takes the words' place.
    if rect.width() >= m.u(10.0) {
        let (at, font) = (center - vec2(m.u(0.7), 0.0), m.font_id(FontSize::Pt10));
        (ui.painter()).text(at, Align2::RIGHT_CENTER, "Agregar sonido", font, ink);
    }
    // The library's ready-made beats, between the page's button and `Agregar sonido`.
    if crate::project_files::cloud_has_beats() && rect.width() >= m.u(10.0) {
        let beats = Rect::from_x_y_ranges(
            hit.left() - m.u(2.9)..=hit.left() - m.u(0.3),
            rect.y_range(),
        );
        let look = (
            colors.accent.to_color32(),
            colors.text_on_accent.to_color32(),
        );
        if button(ui, &cx, "beats", beats, "Beats", look) {
            state.beats = true;
        }
        // The Mac's window has no bar of the page for these.
        if cfg!(target_os = "macos") && crate::app::panels::here() && rect.width() >= m.u(16.0) {
            use crate::app::panels::{Panel, ask};
            let look = (ink, colors.background.to_color32());
            let mut right = beats.left() - m.u(0.3);
            for (id, label, panel) in [
                ("rack_plugins", "Plugins", Panel::Plugins),
                ("rack_voice", "Voz", Panel::Voice),
            ] {
                let at = Rect::from_x_y_ranges(right - m.u(2.6)..=right, rect.y_range());
                if button(ui, &cx, id, at, label, look) {
                    ask(panel, 0);
                }
                right = at.left() - m.u(0.3);
            }
        }
    }
    state.add_open |= response.clicked()
        && !{
            use crate::app::panels::{Panel, ask};
            ask(Panel::Sounds, 0)
        };
    if state.add_open {
        let screen = app.regions.screen;
        let id = Id::new("channel_rack_add_popup");
        let bounds = add_channel_popup_bounds(center, screen, *m);
        let result = popup::show(ui.ctx(), id, center, bounds, &add_channel_menu(), &cx);
        if result.close {
            state.add_open = false;
            ui.ctx().request_repaint();
        }
        state.add = state.add.or(result.selected);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::{DrumKit, SynthKind};

    /// Master (0), Drums with the default kit (1), MiniSynth (2), Effect Track (3).
    fn song() -> Song {
        let mut song = Song::default();
        for kind in [
            ChannelKind::Drums,
            ChannelKind::Synth(SynthKind::MiniSynth),
            ChannelKind::EffectTrack,
        ] {
            song.add_channel(kind);
        }
        song.channels[1].drum_kit = Some(DrumKit::default_kit());
        song
    }

    fn on(song: &Song, pad: usize, bar: u32) -> Vec<usize> {
        let on = hits(&song.channels[1], song.time_sig, pad, bar, 16);
        (0..16).filter(|&i| on[i]).collect()
    }

    fn tap(song: &mut Song, pad: usize, bar: u32, step: usize) -> bool {
        let sig = song.time_sig;
        toggle(&mut song.channels[1], sig, pad, step_tick(sig, bar, step))
    }

    #[test]
    fn every_pad_and_instrument_has_a_row_and_the_effect_tracks_none() {
        let rows = rows(&song());
        assert_eq!(rows.len(), 9);
        assert_eq!(rows[0], (1, Some(0)));
        assert_eq!(rows[8], (2, None));
    }

    #[test]
    fn a_step_goes_on_and_off_and_an_empty_bar_gets_its_clip() {
        let mut song = song();
        assert!(tap(&mut song, 0, 2, 0));
        assert!(tap(&mut song, 0, 2, 6));
        assert!(tap(&mut song, 1, 2, 15));
        let clips = &song.channels[1].lanes[0].clips;
        assert_eq!((clips.len(), clips[0].start_tick), (1, 2 * 4 * PPQ));
        assert_eq!((on(&song, 0, 2), on(&song, 1, 2)), (vec![0, 6], vec![15]));
        assert!(on(&song, 0, 0).is_empty());
        assert!(!tap(&mut song, 0, 2, 6));
        assert_eq!(on(&song, 0, 2), [0]);
    }

    #[test]
    fn a_repeating_clip_changes_in_every_repeat_and_keeps_its_length() {
        let mut song = song();
        let clip = song.channels[1].lanes[0].add_clip(0, 4.0);
        clip.visible_len_beats = 16.0;
        assert!(tap(&mut song, 0, 3, 4));
        for bar in 0..4 {
            assert_eq!(on(&song, 0, bar), [4]);
        }
        assert!(!tap(&mut song, 0, 1, 4));
        assert!(on(&song, 0, 0).is_empty());
        let clip = &song.channels[1].lanes[0].clips[0];
        assert_eq!((clip.loop_len_beats, clip.visible_len_beats), (4.0, 16.0));
    }

    #[test]
    fn a_clip_with_an_offset_or_off_the_bar_takes_the_step_that_was_tapped() {
        let mut song = song();
        let clip = song.channels[1].lanes[0].add_clip(PPQ, 4.0);
        clip.offset_beats = 1.5;
        for step in 4..16 {
            assert!(tap(&mut song, 2, 0, step), "{step}");
            assert_eq!(on(&song, 2, 0), [step]);
            assert!(!tap(&mut song, 2, 0, step), "{step}");
        }
    }

    #[test]
    fn a_new_clip_stays_between_its_neighbours() {
        let mut song = song();
        let lane = &mut song.channels[1].lanes[0];
        lane.add_clip(0, 1.0);
        lane.add_clip(3 * PPQ, 4.0);
        assert!(tap(&mut song, 0, 0, 5));
        let clip = &song.channels[1].lanes[0].clips[2];
        assert_eq!((clip.start_tick, clip.visible_len_beats), (PPQ, 2.0));
        assert_eq!(on(&song, 0, 0), [5]);
    }

    #[test]
    fn swing_moves_the_steps_on_the_grid_and_goes_back() {
        let mut song = song();
        for step in [0, 1, 3] {
            tap(&mut song, 0, 0, step);
        }
        let played = Event::Drum {
            pos: 77,
            len_beats: 0.25,
            pad: 1,
            velocity: 9,
            pan: 127,
            value: Event::DEFAULT_PITCH,
            repeat: 0,
        };
        song.channels[1].lanes[0].clips[0].events.push(played);
        let at = |song: &Song| -> Vec<u32> {
            let events = &song.channels[1].lanes[0].clips[0].events;
            events.iter().map(Event::pos).collect()
        };
        set_swing(&mut song, 1.0);
        // An eighth of a beat late; the hit played by hand stays.
        assert_eq!(at(&song), [0, 48, 77, 112]);
        assert_eq!((on(&song, 0, 0), swing_of(&song)), (vec![0, 1, 3], 1.0));
        set_swing(&mut song, 0.0);
        assert_eq!(at(&song), [0, 32, 77, 96]);
        // A step added under Swing is on its own step.
        set_swing(&mut song, 0.5);
        assert!(tap(&mut song, 2, 0, 5));
        assert_eq!(on(&song, 2, 0), [5]);
        assert!(!tap(&mut song, 2, 0, 5));
    }

    #[test]
    fn a_tap_on_the_notes_opens_the_clip_there_or_a_new_one() {
        let mut song = song();
        let bar = 4 * PPQ;
        let (key, new) = clip_to_open(&mut song, 2, bar + 5, (bar, 2 * bar)).unwrap();
        assert!(new);
        assert_eq!(key.clip(&song).unwrap().start_tick, bar);
        let again = clip_to_open(&mut song, 2, bar + 99, (bar, 2 * bar));
        assert_eq!(again, Some((key, false)));
    }
}
