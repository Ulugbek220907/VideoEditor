//! The timeline of the desktop layout (landscape windows), laid out like the
//! timelines of desktop video editors: time runs from the left edge, the
//! playhead moves across it, and the rows are named on the left. From the top
//! they are drawn over each other in that order: texts, the picture layers,
//! the main track, then sounds.
//!
//! * Click an item to select it, drag it to move it, drag its edges to trim.
//! * Main track clips drag to a new place in the sequence, or up onto a layer
//!   (or the free row above the layers, for a new layer). Pictures on layers
//!   drag between layers, in time, or down into the main track.
//! * Click or drag on the ruler or on empty space to move the playhead.
//! * The wheel scrolls through time (over the row names: through the rows);
//!   Ctrl + wheel zooms around the pointer. Right click for more.

use crate::lang::{t, tf};
use crate::editor::{Editor, LibraryDrag, LibraryDrop, Selection, Sheet};
use crate::timeline::{clip_peaks, nearest, pack, paint_clip, paint_junction, paint_selection, Action, Edge, Item, AUDIO_COLOR, EFFECT_COLOR, FILTER_COLOR, OVERLAY_COLOR, SNAP_COLOR, TEXT_COLOR};
use crate::widgets::{Hint, self, fmt_time, Icon, ACCENT, DIM, PANEL, TEXT};
use editor_core::TransitionKind;
use egui::{pos2, vec2, Align2, Color32, CursorIcon, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};

const HEADER_W: f32 = 118.0;
const RULER_H: f32 = 26.0;
const SCROLLBAR_H: f32 = 12.0;
const MAIN_H: f32 = 64.0;
const LAYER_H: f32 = 46.0;
const LANE_H: f32 = 30.0;
/// The free row above the layers: a picture dropped there gets a new layer.
const NEW_LAYER_H: f32 = 30.0;
const ROW_GAP: f32 = 4.0;
/// Space between the left edge of the rows and time 0.
const INSET: f32 = 12.0;
/// How far inside an item's edge the pointer grabs it for trimming.
const EDGE_GRAB: f32 = 8.0;
/// Movement (points) that turns a press on an item into a move.
const DRAG_SLOP: f32 = 4.0;
/// Snapping distance, in points.
const SNAP: f32 = 10.0;
/// Width of the zones at both ends that scroll while something is dragged.
const EDGE_ZONE: f32 = 40.0;
pub const MIN_ZOOM: f32 = 4.0;
pub const MAX_ZOOM: f32 = 600.0;
const ROWS_BG: Color32 = Color32::from_rgb(22, 24, 29);
/// The strip along the top edge that resizes the timeline.
const GRIP_H: f32 = 6.0;

/// A row of the timeline.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Row {
    /// Texts, in lanes where they overlap.
    Text(usize),
    /// Filters on the timeline, in lanes where they overlap.
    Filter(usize),
    NewLayer,
    Layer(u32),
    Main,
    /// A sound row.
    Audio(usize),
    /// Below the sounds: drop a sound here for a row of its own. Also keeps
    /// the last sound row clear of the scroll bar.
    NewSound,
}

impl Row {
    fn height(self) -> f32 {
        match self {
            Row::Main => MAIN_H,
            Row::Layer(_) => LAYER_H,
            Row::NewLayer => NEW_LAYER_H,
            Row::Text(_) | Row::Filter(_) | Row::Audio(_) | Row::NewSound => LANE_H,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum DeskDrag {
    None,
    /// Pressed on an item; turns into a move once the pointer travels.
    Press { origin: Pos2, item: Item },
    /// Moving the playhead.
    Scrub,
    /// Dragging the scroll bar; `grab` is the pointer's place in the thumb,
    /// in seconds.
    Scrollbar { grab: f64 },
    /// `grab`: pointer time minus the edge's time when pressed. A main
    /// track clip's start uses `origin_t`, its in point `value0` and start
    /// `start0` instead, and is drawn `shift` seconds to the right (with the
    /// clips after it) until the button is let go.
    Trim { item: Item, edge: Edge, grab: f64, origin_t: f64, value0: f64, start0: f64, shift: f64 },
    /// `grab`: pointer time minus the item's start when picked up.
    Move { item: Item, grab: f64 },
}

/// Where a moved item lands.
#[derive(Clone, Copy, PartialEq, Debug)]
enum DropAt {
    /// Its own kind of row (texts, sounds), at a new time.
    Time,
    /// Into the main track, before clip `n` (after the last one when `n`
    /// is the clip count).
    Main(usize),
    /// Onto a layer (above it on a new one, if it has no room there).
    Layer(u32),
    /// On a new layer on top of the others.
    NewTop,
    /// A sound onto sound row `n` (a new row just below, if it has no room
    /// there).
    Sound(u32),
    /// A sound onto a new row below the others.
    NewSound,
}

/// Desktop timeline state kept between frames.
pub struct DeskState {
    /// Timeline time at the left edge of the rows.
    view: f64,
    /// Vertical scroll of the rows, in points.
    scroll: f32,
    drag: DeskDrag,
    last_zoom: f32,
    last_time: f64,
    /// Zoomed to show the whole project the first time.
    fitted: bool,
    /// Asked (menu, Ctrl+0) to show the whole project.
    pub(crate) fit: bool,
    /// The height the timeline needs to show all its rows, ruler and
    /// scroll bar included.
    pub(crate) wanted: f32,
    /// The rows were scrolled to the main track once, on opening.
    scrolled: bool,
}

impl Default for DeskState {
    fn default() -> Self {
        DeskState { view: 0.0, scroll: 0.0, drag: DeskDrag::None, last_zoom: 0.0, last_time: 0.0, fitted: false, fit: false, wanted: 0.0, scrolled: false }
    }
}

/// What is under the pointer.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Hit {
    Nothing,
    Ruler,
    Scrollbar,
    Header,
    /// The transition button on the cut before main track clip `n`.
    Junction(usize),
    /// A keyframe of the selected item, at this time.
    Key(f64),
    Edge(Item, Edge),
    Body(Item),
}

/// Where everything is this frame.
struct View {
    rect: Rect,
    ruler: Rect,
    rows_rect: Rect,
    headers: Rect,
    scrollbar: Rect,
    /// Screen x of time `view`.
    left: f32,
    view: f64,
    zoom: f32,
    rows: Vec<(Row, Rect)>,
    content_h: f32,
    spans: Vec<editor_core::Span>,
    items: Vec<(Item, Row, Rect)>,
    junctions: Vec<(usize, Pos2)>,
    /// End of the last item, in seconds.
    extent: f64,
}

impl View {
    fn x(&self, t: f64) -> f32 {
        self.left + ((t - self.view) as f32) * self.zoom
    }

    fn t(&self, x: f32) -> f64 {
        self.view + ((x - self.left) / self.zoom) as f64
    }

    /// Seconds the rows show at once.
    fn visible(&self) -> f64 {
        ((self.rows_rect.right() - self.left) / self.zoom) as f64
    }

    fn row_rect(&self, row: Row) -> Option<Rect> {
        self.rows.iter().find(|(r, _)| *r == row).map(|(_, rect)| *rect)
    }

    /// The row nearest to height `y`.
    fn row_at(&self, y: f32) -> Option<Row> {
        let distance = |r: &Rect| if y < r.top() { r.top() - y } else if y > r.bottom() { y - r.bottom() } else { 0.0 };
        self.rows.iter().min_by(|a, b| distance(&a.1).total_cmp(&distance(&b.1))).map(|(row, _)| *row)
    }

    fn rect_of(&self, item: Item) -> Option<Rect> {
        self.items.iter().find(|(i, _, _)| *i == item).map(|(_, _, r)| *r)
    }

    /// Length of the scroll bar's track, in seconds.
    fn scroll_total(&self) -> f64 {
        (self.extent + self.visible() * 0.5).max(self.visible())
    }

    fn scroll_thumb(&self) -> Rect {
        let total = self.scroll_total();
        let w = self.scrollbar.width();
        let len = ((self.visible() / total) as f32 * w).clamp(30.0f32.min(w), w);
        let x = self.scrollbar.left() + (self.view / total) as f32 * w;
        Rect::from_min_size(pos2(x.min(self.scrollbar.right() - len), self.scrollbar.top() + 2.0), vec2(len, self.scrollbar.height() - 4.0))
    }

    /// The cut in the main track nearest to screen x: before clip `n`.
    fn main_slot(&self, x: f32) -> usize {
        let n = self.spans.len();
        let at = |k: usize| self.x(if k < n { self.spans[k].start } else { self.spans.last().map_or(0.0, |s| s.end) });
        (0..=n).min_by(|a, b| (at(*a) - x).abs().total_cmp(&(at(*b) - x).abs())).unwrap_or(0)
    }
}

/// Seconds as minutes and seconds, with tenths when the steps are short.
fn ruler_label(t: f64, fine: bool) -> String {
    if fine {
        fmt_time(t)
    } else {
        let s = t.max(0.0).round() as u64;
        format!("{}:{:02}", s / 60, s % 60)
    }
}

impl Editor {
    fn desk_view(&self, rect: Rect) -> View {
        let p = &self.project;
        let ruler = Rect::from_min_max(pos2(rect.left() + HEADER_W, rect.top()), pos2(rect.right(), rect.top() + RULER_H));
        let scrollbar = Rect::from_min_max(pos2(rect.left() + HEADER_W, rect.bottom() - SCROLLBAR_H), rect.right_bottom());
        let rows_rect = Rect::from_min_max(pos2(rect.left() + HEADER_W, ruler.bottom()), pos2(rect.right(), scrollbar.top()));
        let headers = Rect::from_min_max(pos2(rect.left(), ruler.bottom()), pos2(rect.left() + HEADER_W, scrollbar.top()));
        let (view, zoom) = (self.desk.view, self.zoom);
        let left = rows_rect.left() + INSET;
        let x = |t: f64| left + ((t - view) as f32) * zoom;

        // Texts and shapes share the rows at the top.
        let text_spans: Vec<(f64, f64)> =
            p.texts.iter().map(|t| (t.start, t.start + t.duration)).chain(p.shapes.iter().map(|s| (s.start, s.start + s.duration))).collect();
        let (text_lanes, texts) = if text_spans.is_empty() { (Vec::new(), 0) } else { pack(&text_spans) };
        let filter_spans: Vec<(f64, f64)> = p.filters.iter().map(|f| (f.start, f.start + f.duration)).collect();
        let (filter_lanes, filter_rows) = if filter_spans.is_empty() { (Vec::new(), 0) } else { pack(&filter_spans) };
        // Sounds keep the rows they were put on.
        let audio_lanes: Vec<usize> = p.audio.iter().map(|a| a.lane as usize).collect();
        let sounds = p.audio_lanes() as usize;
        let mut order: Vec<Row> = (0..texts).map(Row::Text).collect();
        order.extend((0..filter_rows).map(Row::Filter));
        order.push(Row::NewLayer);
        order.extend((0..p.layer_count()).rev().map(Row::Layer));
        order.push(Row::Main);
        order.extend((0..sounds).map(Row::Audio));
        order.push(Row::NewSound);
        let content_h = order.iter().map(|r| r.height() + ROW_GAP).sum::<f32>() + ROW_GAP;
        let mut y = rows_rect.top() + ROW_GAP - self.desk.scroll;
        let rows: Vec<(Row, Rect)> = order
            .into_iter()
            .map(|row| {
                let r = Rect::from_min_size(pos2(rows_rect.left(), y), vec2(rows_rect.width(), row.height()));
                y += row.height() + ROW_GAP;
                (row, r)
            })
            .collect();
        let row_rect = |row: Row| rows.iter().find(|(r, _)| *r == row).map_or(Rect::NOTHING, |(_, rect)| *rect);

        // While the start of a main track clip is trimmed, it and the clips
        // after it are drawn where the pointer put its edge.
        let shifted = match self.desk.drag {
            DeskDrag::Trim { item: Item::Clip(id), edge: Edge::Start, shift, .. } => p.clip_index(id).map(|i| (i, shift)),
            _ => None,
        };
        let shift_of = |i: usize| shifted.filter(|(from, _)| i >= *from).map_or(0.0, |(_, s)| s);
        let spans = p.layout();
        let main = row_rect(Row::Main);
        let mut items = Vec::new();
        let mut extent = 0.0f64;
        for (i, (c, s)) in p.clips.iter().zip(&spans).enumerate() {
            let d = shift_of(i);
            extent = extent.max(s.end + d);
            items.push((Item::Clip(c.id), Row::Main, Rect::from_min_max(pos2(x(s.start + d), main.top()), pos2(x(s.end + d), main.bottom()))));
        }
        let mut junctions = Vec::new();
        if shifted.is_none() {
            for i in 1..p.clips.len() {
                let (a, b) = (items[i - 1].2, items[i].2);
                if a.width().min(b.width()) >= 28.0 {
                    junctions.push((i, pos2(x(spans[i].start + spans[i].overlap / 2.0), main.center().y)));
                }
            }
        }
        for o in &p.overlays {
            let r = row_rect(Row::Layer(o.layer));
            extent = extent.max(o.end());
            items.push((Item::Overlay(o.clip.id), Row::Layer(o.layer), Rect::from_min_max(pos2(x(o.start), r.top()), pos2(x(o.end()), r.bottom()))));
        }
        let graphics = p.texts.iter().map(|t| (Item::Text(t.id), t.start, t.duration)).chain(p.shapes.iter().map(|s| (Item::Shape(s.id), s.start, s.duration)));
        for ((item, start, length), lane) in graphics.zip(text_lanes) {
            let r = row_rect(Row::Text(lane));
            extent = extent.max(start + length);
            items.push((item, Row::Text(lane), Rect::from_min_max(pos2(x(start), r.top()), pos2(x(start + length), r.bottom()))));
        }
        for (f, lane) in p.filters.iter().zip(filter_lanes) {
            let r = row_rect(Row::Filter(lane));
            extent = extent.max(f.start + f.duration);
            items.push((Item::Filter(f.id), Row::Filter(lane), Rect::from_min_max(pos2(x(f.start), r.top()), pos2(x(f.start + f.duration), r.bottom()))));
        }
        for (a, lane) in p.audio.iter().zip(audio_lanes) {
            let r = row_rect(Row::Audio(lane));
            extent = extent.max(a.start + a.duration());
            items.push((Item::Audio(a.id), Row::Audio(lane), Rect::from_min_max(pos2(x(a.start), r.top()), pos2(x(a.start + a.duration()), r.bottom()))));
        }
        View { rect, ruler, rows_rect, headers, scrollbar, left, view, zoom, rows, content_h, spans, items, junctions, extent }
    }

    fn desk_hit(&self, v: &View, pos: Pos2) -> Hit {
        if v.scrollbar.contains(pos) {
            return Hit::Scrollbar;
        }
        if v.ruler.contains(pos) {
            return Hit::Ruler;
        }
        if pos.x < v.rows_rect.left() {
            return Hit::Header;
        }
        if !v.rows_rect.contains(pos) {
            return Hit::Nothing;
        }
        if let Some((i, _)) = v.junctions.iter().find(|(_, c)| (*c - pos).length() < 12.0) {
            return Hit::Junction(*i);
        }
        // Edges before bodies, the selected item first, then the ones drawn
        // on top (a clip covers the one before it during a transition).
        let selected = Item::of(self.selection);
        let order: Vec<&(Item, Row, Rect)> =
            v.items.iter().filter(|(i, _, _)| Some(*i) == selected).chain(v.items.iter().rev().filter(|(i, _, _)| Some(*i) != selected)).collect();
        for (item, _, r) in &order {
            if r.contains(pos) {
                let grab = EDGE_GRAB.min(r.width() / 4.0);
                if pos.x <= r.left() + grab {
                    return Hit::Edge(*item, Edge::Start);
                }
                if pos.x >= r.right() - grab {
                    return Hit::Edge(*item, Edge::End);
                }
            }
        }
        if let Some(t) = selected.and_then(|i| v.rect_of(i)).and_then(|r| self.key_at(pos, r, 7.0, |t| v.x(t))) {
            return Hit::Key(t);
        }
        // The playhead's line can be grabbed anywhere along it.
        if (v.x(self.time) - pos.x).abs() <= 4.0 {
            return Hit::Ruler;
        }
        match order.iter().find(|(_, _, r)| r.contains(pos)) {
            Some((item, _, _)) => Hit::Body(*item),
            None => Hit::Nothing,
        }
    }

    /// Draws the desktop timeline and handles the mouse on it.
    pub(crate) fn desk_timeline_ui(&mut self, ui: &mut Ui) -> Option<Action> {
        let ctx = ui.ctx().clone();
        let full = ui.available_rect_before_wrap();
        // The top edge resizes the timeline.
        let grip = Rect::from_min_size(full.min, vec2(full.width(), GRIP_H));
        let grip_resp = ui.interact(grip, ui.scope_id().with("timeline-grip"), Sense::drag());
        if grip_resp.hovered() || grip_resp.dragged() {
            ctx.set_cursor_icon(CursorIcon::ResizeVertical);
        }
        if grip_resp.dragged() && self.layout_height > 0.0 {
            let size = full.height() - grip_resp.drag_delta().y;
            self.timeline_share = (size / self.layout_height).clamp(0.15, 0.7);
            // From now on it keeps the size it was given.
            self.timeline_auto = false;
        }
        ui.painter().rect_filled(grip, 0, if grip_resp.hovered() || grip_resp.dragged() { ACCENT.gamma_multiply(0.5) } else { Color32::from_black_alpha(90) });
        let rect = Rect::from_min_max(full.min + vec2(0.0, GRIP_H), full.max);
        let resp = ui.allocate_rect(rect, Sense::click_and_drag());
        let dt = ui.input(|i| i.stable_dt.min(0.05)) as f64;
        let duration = self.project.duration();
        self.tl.guide = None;

        // The first time: the whole project in view, across most of it.
        let width = (rect.width() - HEADER_W - INSET - 24.0).max(50.0);
        if std::mem::take(&mut self.desk.fit) {
            self.zoom = (width / duration.max(0.5) as f32).clamp(MIN_ZOOM, MAX_ZOOM);
            self.desk.last_zoom = self.zoom;
            self.desk.view = 0.0;
        }
        if !self.desk.fitted && duration > 0.0 {
            self.desk.fitted = true;
            self.zoom = (width * 0.85 / duration as f32).clamp(MIN_ZOOM, 200.0);
            self.desk.last_zoom = self.zoom;
        }
        // Zoomed with the buttons under the preview: the playhead (or the
        // middle, when it is off screen) stays where it is.
        if self.zoom != self.desk.last_zoom && self.desk.last_zoom > 0.0 {
            let old = self.desk.last_zoom;
            let px = (self.time - self.desk.view) as f32 * old;
            let anchor = if (0.0..=width).contains(&px) { px } else { width / 2.0 };
            self.desk.view = self.desk.view + (anchor / old) as f64 - (anchor / self.zoom) as f64;
        }

        let mut v = self.desk_view(rect);
        // When not every row fits, open with the main track and the sounds
        // in view (the texts above scroll).
        if !self.desk.scrolled && v.content_h > v.rows_rect.height() + 1.0 {
            self.desk.scrolled = true;
            if let Some(main) = v.row_rect(Row::Main) {
                let below = v.rows_rect.bottom() - main.bottom();
                let needed = v.content_h - (main.bottom() - v.rows_rect.top() + self.desk.scroll);
                if needed > below {
                    self.desk.scroll = (self.desk.scroll + needed - below).min(v.content_h - v.rows_rect.height()).max(0.0);
                    v = self.desk_view(rect);
                }
            }
        }
        #[cfg(test)]
        {
            self.seen = v.items.iter().map(|(item, _, r)| (*item, *r)).collect();
        }
        let hover = ui.input(|i| i.pointer.hover_pos()).filter(|p| rect.contains(*p));
        let dragging = !matches!(self.desk.drag, DeskDrag::None | DeskDrag::Press { .. });

        // Wheel and touchpad: through time, through the rows over their
        // names, Ctrl zooms around the pointer.
        if let Some(h) = hover {
            let zoom = ui.input(|i| i.zoom_delta());
            if zoom != 1.0 {
                let ax = crate::widgets::within(h.x, v.left, v.rows_rect.right());
                let at = v.t(ax);
                self.zoom = (self.zoom * zoom).clamp(MIN_ZOOM, MAX_ZOOM);
                self.desk.view = at - ((ax - v.left) / self.zoom) as f64;
            } else {
                let d = ui.input(|i| i.smooth_scroll_delta);
                if h.x < v.rows_rect.left() {
                    self.desk.scroll -= d.y;
                } else if d.x != 0.0 {
                    self.desk.view -= (d.x / self.zoom) as f64;
                    self.desk.scroll -= d.y;
                } else if d.y != 0.0 {
                    self.desk.view -= (d.y / self.zoom) as f64;
                }
            }
        }
        self.desk_clamp(&v, dragging);
        v = self.desk_view(rect);

        // --- the mouse ---
        let (pressed, down) = ui.input(|i| (i.pointer.primary_pressed(), i.pointer.primary_down()));
        let pos = widgets::pointer(ui.ctx()).unwrap_or(rect.center());
        let mut action = None;
        if pressed && resp.is_pointer_button_down_on() {
            let origin = ui.input(|i| i.pointer.press_origin()).unwrap_or(pos);
            match self.desk_hit(&v, origin) {
                Hit::Scrollbar => {
                    let thumb = v.scroll_thumb();
                    let seconds = |x: f32| ((x - v.scrollbar.left()) / v.scrollbar.width()) as f64 * v.scroll_total();
                    let grab = if thumb.contains(origin) { seconds(origin.x) - self.desk.view } else { v.visible() / 2.0 };
                    self.desk.drag = DeskDrag::Scrollbar { grab };
                }
                hit @ (Hit::Ruler | Hit::Nothing) => {
                    if hit == Hit::Nothing {
                        self.select(Selection::None);
                    }
                    self.playing = false;
                    self.time = v.t(origin.x).clamp(0.0, duration);
                    self.desk.drag = DeskDrag::Scrub;
                }
                Hit::Header => {}
                Hit::Key(t) => self.go_to_key(t),
                Hit::Junction(i) => {
                    if let Some(c) = self.project.clips.get(i) {
                        action = Some(Action::Transition(c.id));
                    }
                }
                Hit::Edge(item, edge) => {
                    self.select(item.selection());
                    self.playing = false;
                    let (start, end) = self.span_of(item).unwrap_or((0.0, 0.0));
                    let at = v.t(origin.x);
                    let value0 = match item {
                        Item::Clip(id) => self.project.clip(id).map_or(0.0, |c| c.start),
                        _ => 0.0,
                    };
                    let edge_t = if edge == Edge::Start { start } else { end };
                    self.desk.drag = DeskDrag::Trim { item, edge, grab: at - edge_t, origin_t: at, value0, start0: start, shift: 0.0 };
                }
                Hit::Body(item) => {
                    self.select(item.selection());
                    self.desk.drag = DeskDrag::Press { origin, item };
                }
            }
        }
        // Two fingers move and size the view, not what the first one is on.
        if let Some(two) = ui.input(|i| i.multi_touch()).filter(|_| !matches!(self.desk.drag, DeskDrag::Trim { .. })) {
            self.desk.drag = DeskDrag::None;
            self.desk.view -= (two.translation_delta.x / self.zoom) as f64;
            self.desk.scroll -= two.translation_delta.y;
        }
        let mut target = None;
        match self.desk.drag {
            DeskDrag::None => {}
            DeskDrag::Move { item, grab } if !down => {
                let (at, start) = self.desk_target(&v, item, grab, pos);
                self.desk_drop(item, at, start);
                self.desk.drag = DeskDrag::None;
            }
            _ if !down => {
                // A trimmed sound may now run into the next one on its row.
                if let DeskDrag::Trim { item: Item::Audio(_), .. } = self.desk.drag {
                    self.project.tidy_audio();
                }
                self.desk.drag = DeskDrag::None;
            }
            DeskDrag::Press { origin, item } => {
                if (pos - origin).length() >= DRAG_SLOP {
                    self.playing = false;
                    let start = self.span_of(item).map_or(0.0, |s| s.0);
                    self.desk.drag = DeskDrag::Move { item, grab: v.t(origin.x) - start };
                }
            }
            DeskDrag::Scrub => {
                self.desk_auto_scroll(&ctx, &v, pos, dt);
                self.time = v.t(pos.x).clamp(0.0, duration);
            }
            DeskDrag::Scrollbar { grab } => {
                let seconds = ((pos.x - v.scrollbar.left()) / v.scrollbar.width()) as f64 * v.scroll_total();
                self.desk.view = seconds - grab;
            }
            DeskDrag::Trim { item, edge, grab, origin_t, value0, start0, .. } => {
                self.desk_auto_scroll(&ctx, &v, pos, dt);
                let at = v.t(pos.x);
                if let (Item::Clip(id), Edge::Start) = (item, edge) {
                    // The clip's left edge follows the pointer, leaving a gap
                    // before it that closes when the button is let go.
                    if let Some(c) = self.project.clip(id) {
                        let (c, end) = (c.clone(), c.end);
                        let points = self.snap_points(&v.spans, item);
                        let edge_t = self.snapped(start0 + at - origin_t, &points);
                        self.project.trim_clip(id, c.pace().travel(value0, edge_t - start0), end);
                        let shift = c.pace().lapse(value0, self.project.clip(id).map_or(value0, |c| c.start));
                        self.desk.drag = DeskDrag::Trim { item, edge, grab, origin_t, value0, start0, shift };
                    }
                } else {
                    self.trim_to(&v.spans, item, edge, at - grab);
                }
            }
            DeskDrag::Move { item, grab } => {
                self.desk_auto_scroll(&ctx, &v, pos, dt);
                target = Some((item, self.desk_target(&v, item, grab, pos)));
            }
        }
        // Back in range (while dragging, the view may run past the end).
        self.desk_clamp(&v, self.desk.drag != DeskDrag::None);

        // Right click: the item's menu.
        if resp.secondary_clicked() {
            if let Some(Hit::Body(item) | Hit::Edge(item, _)) = hover.map(|h| self.desk_hit(&v, h)) {
                self.select(item.selection());
            }
        }
        resp.context_menu(|ui| self.desk_menu(ui));

        // The view follows the playhead when it moves out of sight (playing,
        // keys), but not while the user scrolls away from it.
        let visible = v.visible();
        if self.time != self.desk.last_time && !matches!(self.desk.drag, DeskDrag::Scrub) && (self.time < self.desk.view || self.time > self.desk.view + visible * 0.96) {
            self.desk.view = (self.time - visible * 0.08).max(0.0);
        }
        self.desk.last_time = self.time;
        self.desk.last_zoom = self.zoom;

        let v = self.desk_view(rect);
        // Media, texts and shapes dragged in from the library.
        let library = resp.dnd_hover_payload::<LibraryDrag>().and_then(|d| {
            hover.map(|h| {
                let at = self.library_target(&v, &d, h);
                (d, at)
            })
        });
        if let Some(drag) = resp.dnd_release_payload::<LibraryDrag>() {
            if let Some(h) = hover {
                let at = self.library_target(&v, &drag, h);
                self.drop_from_library(&ctx, &drag, at);
            }
        }
        let v = self.desk_view(rect);
        self.desk.wanted = GRIP_H + (rect.height() - v.rows_rect.height()) + v.content_h;
        let hit = hover.map(|h| self.desk_hit(&v, h));
        let cursor = match (self.desk.drag, hit) {
            (DeskDrag::Move { .. }, _) => Some(CursorIcon::Grabbing),
            (DeskDrag::Trim { .. }, _) | (DeskDrag::None, Some(Hit::Edge(..))) => Some(CursorIcon::ResizeHorizontal),
            (DeskDrag::None, Some(Hit::Body(_))) => Some(CursorIcon::Grab),
            (DeskDrag::None, Some(Hit::Junction(_) | Hit::Key(_))) => Some(CursorIcon::PointingHand),
            (DeskDrag::Scrub, _) | (DeskDrag::None, Some(Hit::Ruler)) if hover.is_some_and(|h| (v.x(self.time) - h.x).abs() <= 4.0) => Some(CursorIcon::ResizeColumn),
            _ => None,
        };
        if let Some(c) = cursor {
            ctx.set_cursor_icon(c);
        }
        let hovered = match hit {
            Some(Hit::Body(i) | Hit::Edge(i, _)) if self.desk.drag == DeskDrag::None => Some(i),
            _ => None,
        };
        self.desk_paint(ui, &ctx, &v, hovered, target);
        if let Some((_, at)) = library {
            self.paint_library_target(ui, &v, at);
        }

        // Zoom to fit, in the corner above the row names.
        let corner = Rect::from_min_size(rect.min + vec2(8.0, 3.0), vec2(HEADER_W - 16.0, RULER_H - 6.0));
        let fit = ui.interact(corner, ui.scope_id().with("fit-view"), Sense::click()).hint("Show the whole project");
        let p = ui.painter();
        p.rect_filled(corner, 10, if fit.hovered() { widgets::RAISED } else { Color32::from_white_alpha(14) });
        p.text(corner.center(), Align2::CENTER_CENTER, t("Fit to view"), FontId::proportional(11.5), if fit.hovered() { TEXT } else { DIM });
        if fit.clicked() {
            let extent = v.extent.max(duration).max(0.5);
            self.zoom = (width / extent as f32).clamp(MIN_ZOOM, MAX_ZOOM);
            self.desk.last_zoom = self.zoom;
            self.desk.view = 0.0;
        }
        action
    }

    /// Where a library item dragged to `pos` would go.
    fn library_target(&self, v: &View, drag: &LibraryDrag, pos: Pos2) -> LibraryDrop {
        let t = v.t(pos.x).max(0.0);
        let file = match drag {
            LibraryDrag::File(path) => path,
            LibraryDrag::Effect(_) => return LibraryDrop::FilterRow(t),
            LibraryDrag::Shape(_) | LibraryDrag::Text(_) => return LibraryDrop::Graphics(t),
            // A filter onto a clip colours that clip; anywhere else it gets a
            // place of its own on the timeline.
            LibraryDrag::Filter(..) => {
                return match v.items.iter().find(|(_, _, r)| r.contains(pos)) {
                    Some((Item::Clip(id) | Item::Overlay(id), _, _)) => LibraryDrop::OnClip(*id),
                    _ => LibraryDrop::FilterRow(t),
                };
            }
        };
        if editor_core::media::is_audio(file) {
            return LibraryDrop::Audio(t);
        }
        match v.row_at(pos.y) {
            Some(Row::Layer(l)) => LibraryDrop::Layer(Some(l), t),
            Some(Row::NewLayer) => LibraryDrop::Layer(None, t),
            Some(Row::Text(_)) => LibraryDrop::Graphics(t),
            Some(Row::Audio(_)) if editor_core::media::is_video(file) => LibraryDrop::Audio(t),
            _ => LibraryDrop::Main(v.main_slot(pos.x)),
        }
    }

    /// Shows where a library item will land.
    fn paint_library_target(&self, ui: &Ui, v: &View, at: LibraryDrop) {
        let p = ui.painter().with_clip_rect(v.rows_rect);
        let (x, band) = match at {
            LibraryDrop::Main(slot) => {
                let n = v.spans.len();
                let x = v.x(if slot < n { v.spans[slot].start } else { v.spans.last().map_or(0.0, |s| s.end) });
                (x, v.row_rect(Row::Main))
            }
            LibraryDrop::Layer(Some(l), t) => (v.x(t), v.row_rect(Row::Layer(l))),
            LibraryDrop::Layer(None, t) => (v.x(t), v.row_rect(Row::NewLayer)),
            LibraryDrop::Audio(t) => (v.x(t), v.row_rect(Row::Audio(0)).or_else(|| v.row_rect(Row::Main))),
            LibraryDrop::Graphics(t) => (v.x(t), v.row_rect(Row::Text(0)).or_else(|| v.row_rect(Row::NewLayer))),
            LibraryDrop::FilterRow(t) => (v.x(t), v.row_rect(Row::Filter(0)).or_else(|| v.row_rect(Row::NewLayer))),
            LibraryDrop::OnClip(id) => {
                // The clip itself lights up.
                let r = v.items.iter().find(|(i, _, _)| matches!(i, Item::Clip(c) | Item::Overlay(c) if *c == id)).map(|(_, _, r)| *r);
                if let Some(r) = r {
                    p.rect_filled(r, 6, FILTER_COLOR.gamma_multiply(0.25));
                    p.rect_stroke(r, 6, Stroke::new(2.5, FILTER_COLOR), StrokeKind::Inside);
                    p.text(pos2(r.left() + 6.0, r.top() + 4.0), Align2::LEFT_TOP, t("On this clip"), FontId::proportional(12.0), Color32::BLACK);
                }
                return;
            }
        };
        if let Some(r) = band {
            p.rect_filled(r, 4, ACCENT.gamma_multiply(0.12));
            p.rect_stroke(r, 4, Stroke::new(1.5, ACCENT.gamma_multiply(0.7)), StrokeKind::Inside);
        }
        p.line_segment([pos2(x, v.rows_rect.top()), pos2(x, v.rows_rect.bottom())], Stroke::new(2.0, ACCENT));
        let label = match at {
            LibraryDrop::Main(_) => "Into the main track",
            LibraryDrop::Layer(Some(_), _) => "On this layer",
            LibraryDrop::Layer(None, _) => "On a new layer",
            LibraryDrop::Audio(_) => "As a sound",
            LibraryDrop::Graphics(_) => "Here",
            LibraryDrop::FilterRow(_) => "Over everything under it",
            LibraryDrop::OnClip(_) => "",
        };
        p.text(pos2(x + 6.0, v.rows_rect.top() + 4.0), Align2::LEFT_TOP, t(label), FontId::proportional(12.0), ACCENT);
    }

    /// Keeps the view inside the project (only from the left while
    /// something is dragged, so it can go past the end).
    fn desk_clamp(&mut self, v: &View, dragging: bool) {
        let visible = v.visible();
        if !dragging {
            let max = (v.extent - visible * 0.5).max(0.0);
            self.desk.view = self.desk.view.min(max);
        }
        self.desk.view = self.desk.view.max(0.0);
        let max_scroll = (v.content_h - v.rows_rect.height()).max(0.0);
        self.desk.scroll = self.desk.scroll.clamp(0.0, max_scroll);
    }

    /// Scrolls while something is dragged near either end, or near the top
    /// or bottom of the rows.
    fn desk_auto_scroll(&mut self, ctx: &egui::Context, v: &View, pos: Pos2, dt: f64) {
        let r = v.rows_rect;
        let speed = if pos.x < r.left() + EDGE_ZONE {
            -((r.left() + EDGE_ZONE - pos.x) / EDGE_ZONE).min(1.5)
        } else if pos.x > r.right() - EDGE_ZONE {
            ((pos.x - (r.right() - EDGE_ZONE)) / EDGE_ZONE).min(1.5)
        } else {
            0.0
        };
        if speed != 0.0 {
            self.desk.view = (self.desk.view + (speed * 700.0 / self.zoom) as f64 * dt).max(0.0);
            ctx.request_repaint();
        }
        if matches!(self.desk.drag, DeskDrag::Move { .. }) && v.content_h > r.height() {
            let vy = if pos.y < r.top() + 16.0 {
                -1.0
            } else if pos.y > r.bottom() - 16.0 {
                1.0
            } else {
                0.0
            };
            if vy != 0.0 {
                self.desk.scroll += vy * 400.0 * dt as f32;
                ctx.request_repaint();
            }
        }
    }

    /// Where a moved item would land, and its start time there (snapped
    /// when the magnet is on).
    fn desk_target(&mut self, v: &View, item: Item, grab: f64, pos: Pos2) -> (DropAt, f64) {
        let (start, end) = self.span_of(item).unwrap_or((0.0, 0.0));
        let length = end - start;
        let mut new_start = (v.t(pos.x) - grab).max(0.0);
        let at = match item {
            Item::Text(_) | Item::Shape(_) | Item::Filter(_) => DropAt::Time,
            // Sounds go onto the sound row under the pointer, or stay on
            // their own row when it is elsewhere.
            Item::Audio(id) => match v.row_at(pos.y) {
                Some(Row::Audio(l)) => DropAt::Sound(l as u32),
                Some(Row::NewSound) => DropAt::NewSound,
                _ => DropAt::Sound(self.project.audio.iter().find(|a| a.id == id).map_or(0, |a| a.lane)),
            },
            Item::Clip(_) | Item::Overlay(_) => match v.row_at(pos.y) {
                Some(Row::Layer(l)) => DropAt::Layer(l),
                Some(Row::NewLayer | Row::Text(_)) => DropAt::NewTop,
                _ => DropAt::Main(v.main_slot(pos.x)),
            },
        };
        if !matches!(at, DropAt::Main(_)) && self.prefs.snap {
            let points = self.snap_points(&v.spans, item);
            let reach = (SNAP / self.zoom) as f64;
            let by_start = nearest(new_start, &points, reach).map(|p| (p - new_start, p));
            let by_end = nearest(new_start + length, &points, reach).map(|p| (p - new_start - length, p));
            let best = match (by_start, by_end) {
                (Some(a), Some(b)) => Some(if a.0.abs() <= b.0.abs() { a } else { b }),
                (a, b) => a.or(b),
            };
            if let Some((shift, p)) = best {
                new_start = (new_start + shift).max(0.0);
                self.tl.guide = Some(p);
            }
        }
        (at, new_start)
    }

    /// Puts a moved item where it was dropped.
    fn desk_drop(&mut self, item: Item, at: DropAt, start: f64) {
        let p = &mut self.project;
        match (item, at) {
            (Item::Text(id), _) => {
                if let Some(t) = p.text_mut(id) {
                    t.start = start;
                }
            }
            (Item::Audio(id), DropAt::Sound(lane)) => p.move_audio(id, start, lane),
            (Item::Audio(id), DropAt::NewSound) => {
                let lane = p.audio_lanes();
                p.move_audio(id, start, lane);
            }
            (Item::Audio(id), _) => {
                let lane = p.audio.iter().find(|a| a.id == id).map_or(0, |a| a.lane);
                p.move_audio(id, start, lane);
            }
            (Item::Shape(id), _) => {
                if let Some(s) = p.shape_mut(id) {
                    s.start = start;
                }
            }
            (Item::Filter(id), _) => {
                if let Some(f) = p.filter_item_mut(id) {
                    f.start = start;
                }
            }
            (Item::Clip(id), DropAt::Main(slot)) => {
                if let Some(from) = p.clip_index(id) {
                    p.move_clip(id, if slot > from { slot - 1 } else { slot });
                }
            }
            (Item::Clip(id), DropAt::Layer(layer)) => {
                let length = p.clip(id).map_or(0.0, |c| c.duration());
                let moved = if p.layer_free(layer, start, start + length, None) {
                    p.clip_to_layer(id, start, layer, false)
                } else {
                    p.clip_to_layer(id, start, layer + 1, true)
                };
                if moved {
                    self.selection = Selection::Overlay(id);
                }
            }
            (Item::Clip(id), DropAt::NewTop | DropAt::Time | DropAt::Sound(_) | DropAt::NewSound) => {
                let top = p.layer_count();
                if p.clip_to_layer(id, start, top, false) {
                    self.selection = Selection::Overlay(id);
                }
            }
            (Item::Overlay(id), DropAt::Main(slot)) => {
                if p.layer_to_main(id, slot) {
                    self.selection = Selection::Clip(id);
                }
            }
            (Item::Overlay(id), DropAt::Layer(layer)) => {
                if let Some(o) = p.overlay_mut(id) {
                    o.start = start;
                    o.layer = layer;
                }
                self.settle_overlay(id);
            }
            (Item::Overlay(id), DropAt::NewTop | DropAt::Time | DropAt::Sound(_) | DropAt::NewSound) => {
                let top = p.layer_count();
                if let Some(o) = p.overlay_mut(id) {
                    o.start = start;
                    o.layer = top;
                }
                p.tidy_layers();
            }
        }
    }

    /// The right-click menu.
    fn desk_menu(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let selected = self.selection != Selection::None;
        let item = |ui: &mut Ui, enabled: bool, text: &str, keys: &str| ui.add_enabled(enabled, egui::Button::new(t(text)).shortcut_text(crate::lang::shortcut(keys))).clicked();
        if item(ui, true, "Split at playhead", "Ctrl+B") {
            self.split(&ctx);
            ui.close();
        }
        ui.separator();
        if item(ui, selected, "Copy", "Ctrl+C") {
            self.copy_selection(&ctx, false);
            ui.close();
        }
        if item(ui, selected, "Cut", "Ctrl+X") {
            self.copy_selection(&ctx, true);
            ui.close();
        }
        if item(ui, self.has_clipboard(), "Paste at playhead", "Ctrl+V") {
            self.paste(&ctx);
            ui.close();
        }
        if self.can_paste_look() && item(ui, true, "Paste look", "") {
            self.sheet = Sheet::PasteLook;
            ui.close();
        }
        if item(ui, selected, "Duplicate", "Ctrl+D") {
            self.duplicate_selection(&ctx);
            ui.close();
        }
        match self.selection {
            Selection::Clip(id) => {
                ui.separator();
                if item(ui, true, "Move to a new layer", "") {
                    self.clip_to_new_layer(&ctx, id);
                    ui.close();
                }
            }
            Selection::Overlay(id) => {
                ui.separator();
                if item(ui, true, "Layer up", "") {
                    self.project.raise_overlay(id, true);
                    ui.close();
                }
                if item(ui, true, "Layer down", "") {
                    self.project.raise_overlay(id, false);
                    ui.close();
                }
                if item(ui, true, "Move into the main track", "") {
                    self.layer_to_main_track(&ctx, id);
                    ui.close();
                }
            }
            _ => {}
        }
        ui.separator();
        if item(ui, selected, "Delete", "Del") {
            self.delete_selection();
            ui.close();
        }
    }

    // ------------------------------------------------------------------
    // Painting

    fn desk_paint(&mut self, ui: &Ui, ctx: &egui::Context, v: &View, hovered: Option<Item>, target: Option<(Item, (DropAt, f64))>) {
        let painter = ui.painter().with_clip_rect(v.rect);
        painter.rect_filled(v.rect, 0, PANEL);
        painter.rect_filled(v.rows_rect, 0, ROWS_BG);
        let rows = painter.with_clip_rect(v.rows_rect);
        let heads = painter.with_clip_rect(v.headers);
        let moving = match self.desk.drag {
            DeskDrag::Move { item, .. } => Some(item),
            _ => None,
        };
        let visual = matches!(moving, Some(Item::Clip(_) | Item::Overlay(_)));

        // Rows and their names. A group of rows (texts, filters, sounds) is
        // named on its first row in view, so the name stays when the rows
        // scroll.
        let first_visible = |group: fn(&Row) -> bool| v.rows.iter().find(|(row, r)| group(row) && r.bottom() > v.rows_rect.top() + 4.0).map(|(row, _)| *row);
        let text_head = first_visible(|r| matches!(r, Row::Text(_)));
        let filter_head = first_visible(|r| matches!(r, Row::Filter(_)));
        let audio_head = first_visible(|r| matches!(r, Row::Audio(_)));
        for (row, r) in &v.rows {
            let named = |head: Option<Row>, name: &str| if head == Some(*row) { t(name).to_owned() } else { String::new() };
            let (tint, name, icon) = match *row {
                Row::Text(_) => (TEXT_COLOR, named(text_head, "Text & more"), Some(Icon::Text)),
                Row::Filter(_) => (EFFECT_COLOR, named(filter_head, "Effects"), Some(Icon::Effects)),
                Row::NewLayer => (ACCENT, String::new(), None),
                Row::Layer(l) => (OVERLAY_COLOR, tf!("Layer {n}", n = l + 1), Some(Icon::Layers)),
                Row::Main => (Color32::WHITE, t("Main track").to_owned(), Some(Icon::Film)),
                Row::Audio(_) => (AUDIO_COLOR, named(audio_head, "Audio"), Some(Icon::Music)),
                Row::NewSound => (AUDIO_COLOR, String::new(), None),
            };
            if *row == Row::NewSound {
                // Shown while a sound is dragged: drop here for a row of its own.
                if matches!(moving, Some(Item::Audio(_))) {
                    let lit = matches!(target, Some((_, (DropAt::NewSound, _))));
                    let band = r.shrink2(vec2(0.0, 2.0));
                    rows.rect_filled(band, 4, AUDIO_COLOR.gamma_multiply(if lit { 0.22 } else { 0.07 }));
                    rows.rect_stroke(band, 4, Stroke::new(1.0, AUDIO_COLOR.gamma_multiply(0.6)), StrokeKind::Inside);
                    let at = pos2(v.rows_rect.left() + 16.0, r.center().y);
                    rows.text(at, Align2::LEFT_CENTER, t("Drop here for a new sound row"), FontId::proportional(12.0), AUDIO_COLOR);
                }
                continue;
            }
            if *row == Row::NewLayer {
                // Shown while a picture is dragged: drop here for a new layer.
                if visual {
                    let lit = matches!(target, Some((_, (DropAt::NewTop, _))));
                    let band = r.shrink2(vec2(0.0, 2.0));
                    rows.rect_filled(band, 4, ACCENT.gamma_multiply(if lit { 0.22 } else { 0.07 }));
                    rows.rect_stroke(band, 4, Stroke::new(1.0, ACCENT.gamma_multiply(0.6)), StrokeKind::Inside);
                    let at = pos2(v.rows_rect.left() + 16.0, r.center().y);
                    rows.text(at, Align2::LEFT_CENTER, t("Drop here for a new layer"), FontId::proportional(12.0), ACCENT);
                }
                continue;
            }
            rows.rect_filled(*r, 4, tint.gamma_multiply(0.05));
            let head = Rect::from_min_max(pos2(v.headers.left() + 6.0, r.top()), pos2(v.headers.right() - 6.0, r.bottom()));
            if !name.is_empty() {
                heads.rect_filled(head, 6, tint.gamma_multiply(0.08));
                if let Some(icon) = icon {
                    icon.paint(&heads, head.left_center() + vec2(15.0, 0.0), tint.gamma_multiply(0.85));
                }
                heads.text(head.left_center() + vec2(32.0, 0.0), Align2::LEFT_CENTER, name, FontId::proportional(12.5), TEXT);
            }
        }

        // Ruler.
        painter.rect_filled(v.ruler, 0, PANEL);
        let zoom = v.zoom;
        let step = [0.1, 0.2, 0.5, 1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0, 600.0].into_iter().find(|s| *s as f32 * zoom >= 76.0).unwrap_or(1200.0);
        let minor = step / 5.0;
        let ruler = painter.with_clip_rect(v.ruler);
        let first = (v.t(v.ruler.left()) / minor).floor().max(0.0) as i64;
        for n in first.. {
            let t = n as f64 * minor;
            let x = v.x(t);
            if x > v.ruler.right() {
                break;
            }
            let major = n % 5 == 0;
            let top = if major { v.ruler.bottom() - 10.0 } else { v.ruler.bottom() - 5.0 };
            ruler.line_segment([pos2(x, top), pos2(x, v.ruler.bottom())], Stroke::new(1.0, if major { DIM } else { DIM.gamma_multiply(0.5) }));
            if major {
                ruler.text(pos2(x + 4.0, v.ruler.top() + 3.0), Align2::LEFT_TOP, ruler_label(t, step < 1.0), FontId::proportional(10.5), DIM);
            }
        }

        // Main track clips.
        let selected = Item::of(self.selection);
        for (i, (item, _, r)) in v.items.iter().enumerate().filter(|(_, (_, row, _))| *row == Row::Main) {
            if r.right() < v.rows_rect.left() || r.left() > v.rows_rect.right() {
                continue;
            }
            let (Some(clip), Some(span)) = (self.project.clips.get(i), v.spans.get(i)) else { continue };
            let mut p = rows.clone();
            if moving == Some(*item) {
                p.multiply_opacity(0.35);
            }
            let peaks = clip_peaks(&mut self.waveforms, clip);
            let quiet = self.project.clips_muted.then(|| clip.silent());
            paint_clip(&p, ctx, &mut self.thumbs, quiet.as_ref().unwrap_or(clip), *r, v.rows_rect, zoom, peaks.as_deref());
            if selected != Some(*item) {
                self.paint_keys(&p, *item, *r, false, |t| v.x(t));
            }
            if clip.transition.kind != TransitionKind::None && span.overlap > 0.0 {
                let band = Rect::from_min_max(r.left_top(), pos2(r.left() + span.overlap as f32 * zoom, r.bottom()));
                p.rect_filled(band, 0, Color32::from_white_alpha(28));
            }
            if hovered == Some(*item) && selected != Some(*item) {
                p.rect_stroke(*r, 6, Stroke::new(1.5, Color32::from_white_alpha(140)), StrokeKind::Inside);
            }
        }
        if self.project.clips.is_empty() {
            if let Some(main) = v.row_rect(Row::Main) {
                rows.text(pos2(v.left + 8.0, main.center().y), Align2::LEFT_CENTER, t("Add videos and photos with Media, or drop them on the window"), FontId::proportional(13.0), DIM);
            }
        }

        // Layers, texts and sounds.
        for (item, _, r) in v.items.iter().filter(|(_, row, _)| *row != Row::Main) {
            if r.right() < v.rows_rect.left() || r.left() > v.rows_rect.right() {
                continue;
            }
            let mut p = rows.clone();
            if moving == Some(*item) {
                p.multiply_opacity(0.35);
            }
            self.desk_paint_item(&p, ctx, *item, *r, v.rows_rect, zoom);
            if selected != Some(*item) {
                self.paint_keys(&p, *item, *r, false, |t| v.x(t));
            }
            if hovered == Some(*item) && selected != Some(*item) {
                p.rect_stroke(*r, 6, Stroke::new(1.5, Color32::from_white_alpha(140)), StrokeKind::Inside);
            }
        }

        // Transition buttons on the cuts.
        if !matches!(self.desk.drag, DeskDrag::Move { .. } | DeskDrag::Trim { .. }) {
            for (i, c) in &v.junctions {
                let has = self.project.clips[*i].transition.kind != TransitionKind::None && v.spans[*i].overlap > 0.0;
                paint_junction(&rows, *c, has);
            }
        }

        // The selection on top.
        if let Some(r) = selected.filter(|s| Some(*s) != moving).and_then(|s| v.rect_of(s)) {
            paint_selection(&rows, r, Color32::WHITE);
            if let Some(item) = selected {
                self.paint_keys(&rows, item, r, true, |t| v.x(t));
            }
        }

        // Where a dragged item will land.
        if let Some((item, (at, start))) = target {
            self.desk_paint_target(&rows, ctx, v, item, at, start);
        }

        self.paint_pauses(&rows, v.rows_rect.y_range(), |t| v.x(t));
        if let Some(from) = self.recording_from() {
            let strip = Rect::from_min_max(pos2(v.x(from), v.rows_rect.top()), pos2(v.x(self.time), v.rows_rect.bottom()));
            crate::editor::voice::paint_recording(&rows, strip);
        }

        // Snap guide, end of the project and the playhead.
        if let Some(t) = self.tl.guide {
            let x = v.x(t);
            painter.line_segment([pos2(x, v.ruler.top()), pos2(x, v.rows_rect.bottom())], Stroke::new(1.5, SNAP_COLOR));
        }
        let duration = self.project.duration();
        if duration > 0.0 {
            let x = v.x(duration);
            rows.line_segment([pos2(x, v.rows_rect.top()), pos2(x, v.rows_rect.bottom())], Stroke::new(1.0, DIM.gamma_multiply(0.4)));
        }
        let px = v.x(self.time);
        if px >= v.rows_rect.left() - 1.0 && px <= v.rows_rect.right() + 1.0 {
            let line = painter.with_clip_rect(Rect::from_min_max(v.ruler.min, v.rows_rect.max));
            line.line_segment([pos2(px, v.ruler.top() + 10.0), pos2(px, v.rows_rect.bottom())], Stroke::new(1.5, Color32::WHITE));
            let top = v.ruler.top() + 2.0;
            let head = vec![pos2(px - 6.0, top), pos2(px + 6.0, top), pos2(px + 6.0, top + 10.0), pos2(px, top + 16.0), pos2(px - 6.0, top + 10.0)];
            line.add(egui::Shape::convex_polygon(head, Color32::WHITE, Stroke::NONE));
        }

        // Scroll bars.
        painter.rect_filled(v.scrollbar, 0, PANEL);
        let thumb = v.scroll_thumb();
        let lit = matches!(self.desk.drag, DeskDrag::Scrollbar { .. });
        painter.rect_filled(thumb, 4, DIM.gamma_multiply(if lit { 0.8 } else { 0.45 }));
        if v.content_h > v.rows_rect.height() {
            let r = v.rows_rect;
            let frac = r.height() / v.content_h;
            let top = r.top() + self.desk.scroll / v.content_h * r.height();
            painter.rect_filled(Rect::from_min_size(pos2(r.right() - 5.0, top), vec2(4.0, r.height() * frac)), 2, DIM.gamma_multiply(0.6));
        }
        painter.line_segment([pos2(v.rows_rect.left(), v.ruler.top()), pos2(v.rows_rect.left(), v.rows_rect.bottom())], Stroke::new(1.0, Color32::from_black_alpha(120)));
    }

    /// A layer's picture, a text or a sound.
    fn desk_paint_item(&mut self, p: &egui::Painter, ctx: &egui::Context, item: Item, r: Rect, bounds: Rect, zoom: f32) {
        match item {
            Item::Overlay(id) => {
                if let Some(o) = self.project.overlay(id) {
                    let peaks = clip_peaks(&mut self.waveforms, &o.clip);
                    paint_clip(p, ctx, &mut self.thumbs, &o.clip, r, bounds, zoom, peaks.as_deref());
                    p.rect_stroke(r.shrink2(vec2(1.0, 0.0)), 6, Stroke::new(1.5, OVERLAY_COLOR), StrokeKind::Inside);
                }
            }
            Item::Text(id) => {
                let label = self.project.texts.iter().find(|t| t.id == id).map(|t| t.text.replace('\n', " ")).unwrap_or_default();
                if crate::editor::is_sticker(&label) {
                    paint_box(p, r, bounds, TEXT_COLOR, None, "");
                    let pic = Rect::from_min_size(r.min + vec2(5.0, 2.0), Vec2::splat(r.height() - 4.0));
                    crate::editor::paint_sticker(&p.with_clip_rect(r.intersect(bounds)), &label, pic);
                } else {
                    paint_box(p, r, bounds, TEXT_COLOR, Some(Icon::Text), &label);
                }
            }
            Item::Shape(id) => {
                if let Some(s) = self.project.shape(id) {
                    let c = if s.filled { s.fill } else { s.stroke_color };
                    let color = Color32::from_rgb(c[0], c[1], c[2]);
                    paint_box(p, r, bounds, TEXT_COLOR, None, &format!("      {}", t(s.kind.label())));
                    let x = (r.left() + 4.0).max(bounds.left() + 4.0).min((r.right() - 30.0).max(r.left() + 4.0));
                    let pic = Rect::from_min_size(pos2(x, r.top() + 3.0), vec2(r.height() - 6.0, r.height() - 6.0));
                    crate::editor::paint_shape_icon(&p.with_clip_rect(r.intersect(bounds)), pic, s.kind, color);
                }
            }
            Item::Filter(id) => {
                if let Some(f) = self.project.filter_item(id) {
                    let label = if f.strength < 0.995 { format!("{} · {:.0}%", t(f.label()), f.strength * 100.0) } else { t(f.label()).to_owned() };
                    let (color, icon) = if f.effect.is_some() { (EFFECT_COLOR, Icon::Effects) } else { (FILTER_COLOR, Icon::Filter) };
                    paint_box(p, r, bounds, color, Some(icon), &label);
                }
            }
            Item::Audio(id) => {
                if let Some(a) = self.project.audio.iter().find(|a| a.id == id) {
                    let label = crate::timeline::sound_name(&a.path);
                    paint_box(p, r, bounds, AUDIO_COLOR, None, "");
                    if let Some(peaks) = self.waveforms.get(&a.path) {
                        let wave = p.with_clip_rect(r.shrink(2.0).intersect(bounds));
                        let source = |x: f32| a.source_time(a.start + (x / zoom) as f64);
                        crate::waveform::paint_along(&wave, r.shrink2(vec2(1.0, 4.0)), bounds, &peaks, &source, Color32::from_white_alpha(90), &|t| a.volume * a.sound.gain_at(t));
                    }
                    crate::editor::paint_beats(&p.with_clip_rect(r.intersect(bounds)), a, r, |t| r.left() + (t - a.start) as f32 * zoom);
                    paint_box_label(p, r, bounds, Some(Icon::Music), &label);
                }
            }
            Item::Clip(id) => {
                if let Some(c) = self.project.clip(id) {
                    let peaks = clip_peaks(&mut self.waveforms, c);
                    paint_clip(p, ctx, &mut self.thumbs, c, r, bounds, zoom, peaks.as_deref());
                }
            }
        }
    }

    fn desk_paint_target(&mut self, p: &egui::Painter, ctx: &egui::Context, v: &View, item: Item, at: DropAt, start: f64) {
        let (s, e) = self.span_of(item).unwrap_or((0.0, 0.0));
        let length = e - s;
        let row = match at {
            DropAt::Main(slot) => {
                // A bar on the cut it goes into, and the clip at the pointer.
                let Some(main) = v.row_rect(Row::Main) else { return };
                let n = v.spans.len();
                let x = v.x(if slot < n { v.spans[slot].start } else { v.spans.last().map_or(0.0, |s| s.end) });
                p.rect_filled(Rect::from_center_size(pos2(x, main.center().y), vec2(4.0, main.height() + 6.0)), 2, ACCENT);
                let w = (length as f32 * v.zoom).clamp(40.0, 180.0);
                let pointer = widgets::pointer(ctx).unwrap_or(main.center());
                let r = Rect::from_center_size(pos2(pointer.x, main.center().y), vec2(w, main.height() - 10.0));
                p.rect_filled(r.translate(vec2(0.0, 4.0)).expand(2.0), 8, Color32::from_black_alpha(120));
                self.desk_paint_item(p, ctx, item, r, v.rows_rect, v.zoom);
                p.rect_stroke(r, 6, Stroke::new(2.0, ACCENT), StrokeKind::Outside);
                return;
            }
            DropAt::Time => v.items.iter().find(|(i, _, _)| *i == item).map(|(_, row, _)| *row),
            DropAt::Layer(l) => Some(Row::Layer(l)),
            DropAt::NewTop => Some(Row::NewLayer),
            DropAt::Sound(l) => Some(Row::Audio(l as usize)),
            DropAt::NewSound => Some(Row::NewSound),
        };
        let Some(r) = row.and_then(|row| v.row_rect(row)) else { return };
        let ghost = Rect::from_min_max(pos2(v.x(start), r.top()), pos2(v.x(start + length), r.bottom()));
        // No room on that layer: it goes on a new layer just above it.
        if let DropAt::Layer(l) = at {
            let except = if let Item::Overlay(id) = item { Some(id) } else { None };
            if !self.project.layer_free(l, start, start + length, except) {
                p.rect_filled(Rect::from_min_max(pos2(v.rows_rect.left(), r.top() - 3.0), pos2(v.rows_rect.right(), r.top() - 1.0)), 1, ACCENT);
                p.text(pos2(ghost.left(), r.top() - 4.0), Align2::LEFT_BOTTOM, t("New layer above"), FontId::proportional(11.0), ACCENT);
            }
        }
        // No room on that sound row: it goes on a new row just below it.
        if let (DropAt::Sound(l), Item::Audio(id)) = (at, item) {
            if !self.project.audio_lane_free(l, start, start + length, Some(id)) {
                p.rect_filled(Rect::from_min_max(pos2(v.rows_rect.left(), r.bottom() + 1.0), pos2(v.rows_rect.right(), r.bottom() + 3.0)), 1, AUDIO_COLOR);
                p.text(pos2(ghost.left(), r.bottom() + 4.0), Align2::LEFT_TOP, t("New row below"), FontId::proportional(11.0), AUDIO_COLOR);
            }
        }
        p.rect_filled(ghost.translate(vec2(0.0, 3.0)).expand(2.0), 8, Color32::from_black_alpha(110));
        self.desk_paint_item(p, ctx, item, ghost, v.rows_rect, v.zoom);
        p.rect_stroke(ghost, 6, Stroke::new(2.0, ACCENT), StrokeKind::Outside);
    }
}

/// A text or a sound: a coloured box with a name.
fn paint_box(p: &egui::Painter, r: Rect, bounds: Rect, color: Color32, icon: Option<Icon>, label: &str) {
    p.rect_filled(r, 6, color.gamma_multiply(0.42));
    p.rect_stroke(r, 6, Stroke::new(1.0, color), StrokeKind::Inside);
    if !label.is_empty() || icon.is_some() {
        paint_box_label(p, r, bounds, icon, label);
    }
}

/// The icon and name of a box (drawn over its waveform for sounds).
fn paint_box_label(p: &egui::Painter, r: Rect, bounds: Rect, icon: Option<Icon>, label: &str) {
    let inner = p.with_clip_rect(r.shrink(2.0).intersect(bounds));
    // Keep the name readable when the item starts off screen.
    let x = (r.left() + 6.0).max(bounds.left() + 6.0).min((r.right() - 40.0).max(r.left() + 6.0));
    let mut text_x = x;
    if let Some(icon) = icon.filter(|_| r.width() > 60.0) {
        let c = pos2(x + 8.0, r.center().y);
        // The icons are drawn 20 points wide; at this size they read fine.
        icon.paint(&inner, c, Color32::WHITE);
        text_x = x + 22.0;
    }
    inner.text(pos2(text_x, r.center().y), Align2::LEFT_CENTER, label, FontId::proportional(11.5), Color32::WHITE);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ruler_labels() {
        assert_eq!(ruler_label(65.0, false), "1:05");
        assert_eq!(ruler_label(0.0, false), "0:00");
        // Ticks a hair short of a minute still read as the minute.
        assert_eq!(ruler_label(59.999_999, false), "1:00");
    }
}
