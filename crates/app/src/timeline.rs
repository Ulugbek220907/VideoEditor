//! The timeline on phones: clips, overlays, text and audio scroll under a
//! fixed centre playhead. Only rows with something on them show.
//!
//! * Drag anywhere to scroll; a flick keeps it gliding. Pinch or
//!   Ctrl + scroll to zoom.
//! * Tap an item to select it. Drag a selected item's edges to trim it, and
//!   the middle of a selected overlay, text or sound to move it.
//! * Press and hold any item to pick it up: main track clips can then be
//!   dragged into a new order, everything else to a new time.
//! * With the magnet on, moved and trimmed edges snap to the playhead, the
//!   cuts between clips and the ends of other items.
//! * Overlapping overlays, texts and sounds get lanes of their own.
//! * The square on the cut between two clips opens their transition.

use crate::lang::t;
use crate::editor::{Editor, Selection};
use crate::thumbs::{self, Thumbs};
use crate::waveform::{Peaks, Waveforms};
use crate::widgets::{self, crop_uv, within, ACCENT, DIM, PANEL, TEXT};
use editor_core::{Clip, ClipKind, Span, TransitionKind, MIN_CLIP};
use egui::{pos2, vec2, Align2, Color32, FontId, Id, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};

const RULER_H: f32 = 24.0;
/// The main track and the lanes at their usual size: with the gap, a lane is
/// what a finger needs.
const VIDEO_H: f32 = 62.0;
const LANE_H: f32 = 42.0;
const GAP: f32 = 6.0;
/// The row with the whole video in small, under the lanes.
pub(crate) const MAP_H: f32 = widgets::FINGER;
/// The share of the room for the picture and the timeline that the timeline
/// takes at most by itself, and that it can be dragged to.
const SHARE: f32 = 0.45;
const SHARES: (f32, f32) = (0.24, 0.72);
/// Width of a trim handle; it sits outside the item it trims.
const HANDLE_W: f32 = 18.0;
/// How far outside an item's edge a finger still grabs its trim handle, and
/// how far inside.
const HANDLE_REACH: f32 = 34.0;
const HANDLE_INNER: f32 = 8.0;
/// Holding still this long (seconds) picks an item up.
const LONG_PRESS: f64 = 0.32;
/// Movement (points) that turns a press into a drag.
const SLOP: f32 = 9.0;
/// Snapping distance, in points.
const SNAP: f32 = 10.0;
/// The arrows to ends out of sight, and the switch for the clips' sound.
const JUMP_W: f32 = 30.0;
const MUTE_W: f32 = 56.0;
/// Points per second. Shorter videos never need less than the first.
const MIN_ZOOM: f32 = 8.0;
pub(crate) const MAX_ZOOM: f32 = 600.0;
/// Width of the zones at both ends that scroll while something is dragged.
const EDGE: f32 = 44.0;
/// Size of a clip while clips are being reordered.
const TILE: f32 = 50.0;
const TILE_GAP: f32 = 6.0;
/// How quickly a flick slows down (per second).
const FRICTION: f64 = 4.0;

pub(crate) const TEXT_COLOR: Color32 = Color32::from_rgb(232, 121, 249);
pub(crate) const AUDIO_COLOR: Color32 = Color32::from_rgb(96, 165, 250);
pub(crate) const OVERLAY_COLOR: Color32 = Color32::from_rgb(251, 146, 60);
pub(crate) const SNAP_COLOR: Color32 = Color32::from_rgb(250, 204, 21);
/// Filters on the timeline.
pub(crate) const FILTER_COLOR: Color32 = Color32::from_rgb(163, 230, 53);

/// Effects on the timeline.
pub(crate) const EFFECT_COLOR: Color32 = Color32::from_rgb(167, 139, 250);

/// Something on the timeline.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Item {
    Clip(u64),
    Overlay(u64),
    Text(u64),
    Audio(u64),
    Shape(u64),
    /// A filter on its own row (with the texts on phones).
    Filter(u64),
}

impl Item {
    pub fn of(selection: Selection) -> Option<Item> {
        match selection {
            Selection::None => None,
            Selection::Clip(id) => Some(Item::Clip(id)),
            Selection::Overlay(id) => Some(Item::Overlay(id)),
            Selection::Text(id) => Some(Item::Text(id)),
            Selection::Audio(id) => Some(Item::Audio(id)),
            Selection::Shape(id) => Some(Item::Shape(id)),
            Selection::Filter(id) => Some(Item::Filter(id)),
        }
    }

    fn id(self) -> u64 {
        let (Item::Clip(id) | Item::Overlay(id) | Item::Text(id) | Item::Audio(id) | Item::Shape(id) | Item::Filter(id)) = self;
        id
    }

    pub fn selection(self) -> Selection {
        match self {
            Item::Clip(id) => Selection::Clip(id),
            Item::Overlay(id) => Selection::Overlay(id),
            Item::Text(id) => Selection::Text(id),
            Item::Audio(id) => Selection::Audio(id),
            Item::Shape(id) => Selection::Shape(id),
            Item::Filter(id) => Selection::Filter(id),
        }
    }
}

/// The rows under the main track, top to bottom.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Track {
    Overlay,
    Text,
    Audio,
}

impl Track {
    pub(crate) const ALL: [Track; 3] = [Track::Overlay, Track::Text, Track::Audio];

    pub(crate) fn color(self) -> Color32 {
        match self {
            Track::Overlay => OVERLAY_COLOR,
            Track::Text => TEXT_COLOR,
            Track::Audio => AUDIO_COLOR,
        }
    }

}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Edge {
    Start,
    End,
}

/// What is under the finger.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Target {
    Nothing,
    Handle(Item, Edge),
    Body(Item),
    /// The cut before main track clip `i`.
    Junction(usize),
    Add(Track),
    /// The button that adds videos, or the empty main track.
    AddMedia,
    /// The arrow to an end of the selected item that is out of sight.
    Jump(Item, Edge),
    /// The switch for the sound of all clips.
    Mute,
}

/// What the current gesture on the timeline is doing.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Drag {
    None,
    /// Finger down; not yet moved or held long enough to mean anything.
    Pending { origin: Pos2, at: f64, time: f64, target: Target },
    Scrub { x0: f32, time0: f64, zoom0: f32 },
    Pinch,
    /// Scrolling the lanes up and down.
    Lanes { y0: f32, scroll0: f32 },
    /// `grab` is the finger's timeline time minus the edge's. Main track
    /// starts use `x0`, `value0` (the in point) and `time0` instead.
    /// `length0` is how long the item was before.
    Trim { item: Item, edge: Edge, grab: f64, x0: f32, value0: f64, time0: f64, length0: f64 },
    /// Picked up at height `y0` from its track's lane `lane0`.
    Move { item: Item, grab: f64, start0: f64, y0: f32, lane0: u32 },
    Reorder { id: u64, row_x: f32, target: usize },
}

/// What the timeline asks the editor to do.
pub enum Action {
    Add(Track),
    AddMedia,
    Transition(u64),
}

/// How tall everything on the timeline is.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Rows {
    ruler: f32,
    video: f32,
    lane: f32,
    /// What shows of the lanes; the rest scrolls.
    lanes: f32,
    /// Whether there is room for the row with the whole video in small.
    pub(crate) map: bool,
}

impl Rows {
    /// While settings are open: the picture needs the room.
    fn small(lane: bool) -> Rows {
        let lane_h = 38.0;
        Rows { ruler: 20.0, video: 52.0, lane: lane_h, lanes: if lane { lane_h + GAP } else { 0.0 }, map: false }
    }

    /// The rows of a project with `count` lanes where the picture and the
    /// timeline have `room` points together. `share` is how much of it was
    /// chosen for the timeline; by itself it takes what it needs.
    fn fit(count: usize, room: f32, share: Option<f32>) -> Rows {
        let n = count as f32;
        let map = room >= 280.0;
        let head = RULER_H + 2.0 * GAP + if map { MAP_H } else { 0.0 };
        let height = match share {
            Some(s) => room * s.clamp(SHARES.0, SHARES.1),
            None => (head + VIDEO_H + n * (LANE_H + GAP)).min(room * SHARE),
        };
        let rows = (height - head).max(0.0);
        // Either every lane shows, as tall as there is room for, or as many
        // as fit at their usual size. A part of one more tells that there is
        // more. Small screens get lower ones.
        let size = |lanes: f32| (rows - lanes * GAP) / (VIDEO_H + lanes * LANE_H);
        let k = if size(n) >= 1.0 { size(n).min(1.5) } else { size(n.min(1.6)).clamp(0.72, 1.0) };
        let (video, lane) = (VIDEO_H * k, LANE_H * k);
        Rows { ruler: RULER_H, video, lane, lanes: (n * (lane + GAP)).min((rows - video).max(0.0)), map }
    }

    /// From one lane to the next.
    fn pitch(&self) -> f32 {
        self.lane + GAP
    }

    /// The timeline's height, without the row under it.
    fn height(&self) -> f32 {
        self.ruler + GAP + self.video + GAP + self.lanes
    }
}

/// Timeline state kept between frames.
pub struct TimelineState {
    pub drag: Drag,
    /// The height the picture and the timeline have together.
    pub(crate) room: f32,
    rows: Rows,
    /// On the way to a time: from, to, and since when.
    go: Option<(f64, f64, f64)>,
    /// Whether the first pictures were asked for.
    primed: bool,
    /// What was selected last frame, to bring its lane into sight.
    seen: Option<Item>,
    /// Glide speed after a flick, in timeline seconds per second.
    fling: f64,
    /// Recent finger positions while scrolling, `(time, x)`.
    trail: Vec<(f64, f32)>,
    /// Vertical scroll of the lanes, in points.
    lane_scroll: f32,
    /// The time the last move or trim snapped to, drawn as a guide.
    pub(crate) guide: Option<f64>,
    pointer: Pos2,
    /// What was snapped to last frame, to feel it once.
    felt: Option<f64>,
}

impl Default for TimelineState {
    fn default() -> Self {
        TimelineState {
            drag: Drag::None,
            room: 600.0,
            rows: Rows::small(false),
            go: None,
            primed: false,
            seen: None,
            fling: 0.0,
            trail: Vec::new(),
            lane_scroll: 0.0,
            guide: None,
            pointer: Pos2::ZERO,
            felt: None,
        }
    }
}

/// An overlay, text or sound placed on a lane.
struct Placed {
    item: Item,
    track: Track,
    rect: Rect,
}

/// Where everything is this frame.
struct Geometry {
    cx: f32,
    time: f64,
    zoom: f32,
    video: Rect,
    lanes: Rect,
    /// How tall all lanes are together, in sight or not.
    lanes_all: f32,
    spans: Vec<Span>,
    clips: Vec<(Item, Rect)>,
    others: Vec<Placed>,
    /// Cut buttons: clip index and centre.
    junctions: Vec<(usize, Pos2)>,
    adds: Vec<(Track, Rect)>,
    /// The button that adds videos.
    plus: Pos2,
    /// Not while a clip is selected: its trim handles need the room.
    plus_shown: bool,
    /// First lane's top (before scrolling) and lane count of every track.
    tracks: [(f32, usize); 3],
    /// Arrows to the ends of the selected item that are out of sight.
    jumps: Vec<(Item, Edge, Rect)>,
    /// The switch for the sound of all clips, before the first one.
    mute: Option<Rect>,
}

impl Geometry {
    fn x(&self, t: f64) -> f32 {
        self.cx + ((t - self.time) as f32) * self.zoom
    }

    fn t(&self, x: f32) -> f64 {
        self.time + ((x - self.cx) / self.zoom) as f64
    }

    /// Whether an item's row is in sight. Its middle may well not be: music
    /// is often longer than the screen is wide.
    fn on_show(&self, item: Item, r: Rect) -> bool {
        matches!(item, Item::Clip(_)) || self.lanes.y_range().contains(r.center().y)
    }

    /// Where an item's name can be read: beside the arrow over it.
    fn beside_arrow(&self, item: Item, rect: Rect) -> Rect {
        let arrow = self.jumps.iter().any(|(i, _, r)| *i == item && r.left() <= rect.left());
        Rect::from_min_max(rect.min + vec2(if arrow { JUMP_W } else { 0.0 }, 0.0), rect.max)
    }

    fn rect_of(&self, item: Item) -> Option<Rect> {
        match item {
            Item::Clip(_) => self.clips.iter().find(|(i, _)| *i == item).map(|(_, r)| *r),
            _ => self.others.iter().find(|p| p.item == item).map(|p| p.rect),
        }
    }
}

/// Puts each `(start, end)` on the first lane where it does not overlap
/// anything. Returns every item's lane and the number of lanes (at least 1).
pub fn pack(items: &[(f64, f64)]) -> (Vec<usize>, usize) {
    let mut order: Vec<usize> = (0..items.len()).collect();
    order.sort_by(|a, b| items[*a].0.total_cmp(&items[*b].0).then(a.cmp(b)));
    let mut ends: Vec<f64> = Vec::new();
    let mut lanes = vec![0; items.len()];
    for i in order {
        let (start, end) = items[i];
        let lane = ends.iter().position(|e| *e <= start + 1e-6).unwrap_or(ends.len());
        if lane == ends.len() {
            ends.push(end);
        } else {
            ends[lane] = end;
        }
        lanes[i] = lane;
    }
    (lanes, ends.len().max(1))
}

/// The nearest of `points` to `t` within `reach`.
pub fn nearest(t: f64, points: &[f64], reach: f64) -> Option<f64> {
    points.iter().copied().filter(|p| (p - t).abs() <= reach).min_by(|a, b| (a - t).abs().total_cmp(&(b - t).abs()))
}

/// Thumbnail spacing for the filmstrip: a power of two (from 1/4 s) at
/// least `seconds`, so zooming and cutting reuse the same pictures.
pub fn quantum(seconds: f64) -> f64 {
    let mut q = 0.25;
    while q < seconds && q < 1024.0 {
        q *= 2.0;
    }
    q
}

/// The seconds between two numbers on the ruler, and in how many parts marks
/// divide them.
fn ruler_step(zoom: f32) -> (f64, u32) {
    let steps = [(0.2, 2), (0.5, 5), (1.0, 4), (2.0, 4), (5.0, 5), (10.0, 5), (30.0, 3), (60.0, 4), (120.0, 4), (300.0, 5), (600.0, 5), (1800.0, 3)];
    steps.into_iter().find(|(s, _)| *s as f32 * zoom >= 68.0).unwrap_or((3600.0, 4))
}

/// Scroll speed (points per second) for a finger at `x` near the ends.
fn edge_speed(x: f32, rect: Rect) -> f32 {
    if x < rect.left() + EDGE {
        -((rect.left() + EDGE - x) / EDGE).min(1.0) * 700.0
    } else if x > rect.right() - EDGE {
        ((x - (rect.right() - EDGE)) / EDGE).min(1.0) * 700.0
    } else {
        0.0
    }
}

impl Editor {
    /// Draws the timeline and handles its gestures.
    pub(crate) fn timeline_ui(&mut self, ui: &mut Ui) -> Option<Action> {
        let ctx = ui.ctx().clone();
        let (now, dt) = ui.input(|i| (i.time, i.stable_dt.min(0.05) as f64));
        let duration = self.project.duration();
        self.glide(&ctx, now, dt, duration);
        self.tl.guide = None;

        if !std::mem::replace(&mut self.tl.primed, true) {
            // A first picture of every file, so that none is grey when one
            // goes there.
            let mut files: Vec<_> = self.project.clips.iter().filter(|c| c.kind == ClipKind::Video).map(|c| (c.path.clone(), (c.start * 4.0).floor() / 4.0)).collect();
            files.sort_by(|a, b| a.0.cmp(&b.0));
            files.dedup_by(|a, b| a.0 == b.0);
            for (path, at) in files.iter().take(30) {
                self.thumbs.get(&ctx, path, *at, thumbs::SMALL);
            }
        }
        self.tl.rows = self.rows();
        let height = self.tl.rows.height();
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::click_and_drag());
        self.show_selected_lane();
        let before = self.geometry(rect);
        #[cfg(test)]
        {
            self.seen = before.clips.iter().copied().chain(before.others.iter().map(|p| (p.item, p.rect))).collect();
        }

        // Mouse wheel / touchpad: scroll the time (or the lanes), Ctrl zooms.
        if resp.hovered() || matches!(self.tl.drag, Drag::Pinch) {
            let zoom = ui.input(|i| i.zoom_delta());
            if zoom != 1.0 {
                self.zoom = (self.zoom * zoom).clamp(self.least_zoom(rect.width()), MAX_ZOOM);
            } else if resp.hovered() {
                let scroll = ui.input(|i| i.smooth_scroll_delta);
                let over_lanes = ui.input(|i| i.pointer.hover_pos()).is_some_and(|p| before.lanes.contains(p));
                if over_lanes && before.lanes_all > before.lanes.height() + 1.0 && scroll.x == 0.0 && scroll.y != 0.0 {
                    self.tl.lane_scroll -= scroll.y;
                } else if scroll != Vec2::ZERO {
                    let d = if scroll.x != 0.0 { scroll.x } else { scroll.y };
                    self.playing = false;
                    self.tl.fling = 0.0;
                    self.time = (self.time - (d / self.zoom) as f64).clamp(0.0, duration);
                }
            }
        }

        // --- gestures ---
        if let Some(p) = widgets::pointer(ui.ctx()) {
            self.tl.pointer = p;
        }
        let pos = self.tl.pointer;
        let (pressed, down, touches) =
            ui.input(|i| (i.pointer.primary_pressed(), i.pointer.primary_down(), i.multi_touch().map_or(0, |m| m.num_touches)));
        let gesture_before = self.tl.drag;
        if pressed && resp.is_pointer_button_down_on() {
            (self.tl.fling, self.tl.go) = (0.0, None);
            let origin = ui.input(|i| i.pointer.press_origin()).unwrap_or(pos);
            let target = self.hit(&before, origin, false);
            self.tl.drag = Drag::Pending { origin, at: now, time: self.time, target };
        }
        // Two fingers zoom wherever the first one came down: also on the row
        // with the whole video, and when it was about to do something else.
        let below = if self.tl.rows.map { MAP_H } else { 0.0 };
        let on_it = |i: &egui::InputState| i.multi_touch().is_some_and(|m| Rect::from_min_max(rect.min, rect.max + vec2(0.0, below)).contains(m.start_pos));
        if touches >= 2 && self.tl.drag != Drag::Pinch && (self.tl.drag != Drag::None || ui.input(on_it)) {
            self.tl.drag = Drag::Pinch;
            self.playing = false;
            if self.prefs.zoom_tip {
                self.prefs.zoom_tip = false;
                self.save_prefs();
            }
        }
        let mut action = None;
        let mut tap = None;
        match self.tl.drag {
            Drag::None => {}
            Drag::Pending { origin, at, time, target } => {
                let moved = (pos - origin).length();
                if !down {
                    self.tl.drag = Drag::None;
                    tap = Some(origin);
                } else if moved >= SLOP {
                    self.tl.drag = self.start_drag(&before, target, origin, time, pos);
                } else if now - at >= LONG_PRESS {
                    self.lift(&before, target, origin);
                } else {
                    ctx.request_repaint_after(std::time::Duration::from_millis(30));
                }
            }
            Drag::Scrub { x0, time0, zoom0 } => {
                if !down {
                    self.tl.drag = Drag::None;
                    self.start_glide(now);
                } else if zoom0 != self.zoom {
                    self.tl.drag = Drag::Scrub { x0: pos.x, time0: self.time, zoom0: self.zoom };
                } else {
                    self.playing = false;
                    self.time = (time0 - ((pos.x - x0) / self.zoom) as f64).clamp(0.0, duration);
                    self.tl.trail.push((now, pos.x));
                    self.tl.trail.retain(|(t, _)| now - t < 0.12);
                }
            }
            Drag::Pinch => {
                if !down && touches < 2 {
                    self.tl.drag = Drag::None;
                }
            }
            Drag::Lanes { y0, scroll0 } => {
                if !down {
                    self.tl.drag = Drag::None;
                } else {
                    self.tl.lane_scroll = scroll0 - (pos.y - y0);
                }
            }
            Drag::Trim { item, edge, grab, x0, value0, time0, .. } => {
                if !down {
                    // The picture stays at the cut when the playhead is not
                    // on what is left.
                    let cut = self.cut_shown();
                    self.tl.drag = Drag::None;
                    if let (Some(cut), Some((start, end))) = (cut, self.span_of(item)) {
                        if self.time < start || self.time >= end {
                            self.go_to(&ctx, cut);
                        }
                    }
                    // A trimmed sound may now run into the next one on its row.
                    if let Item::Audio(_) = item {
                        self.project.tidy_audio();
                    }
                } else {
                    let main_start = matches!((item, edge), (Item::Clip(_), Edge::Start));
                    if !main_start {
                        self.auto_scroll(&ctx, pos.x, rect, dt, duration);
                    }
                    self.trim(&before, item, edge, pos, grab, x0, value0, time0);
                }
            }
            Drag::Move { item, grab, y0, lane0, .. } => {
                if !down {
                    self.tl.drag = Drag::None;
                    match item {
                        Item::Overlay(id) => self.settle_overlay(id),
                        Item::Audio(_) => self.project.tidy_audio(),
                        _ => {}
                    }
                } else {
                    self.auto_scroll(&ctx, pos.x, rect, dt, duration);
                    self.move_item(&before, item, pos, grab);
                    let rows = ((pos.y - y0) / self.tl.rows.pitch()).round() as i64;
                    self.change_lane(item, (lane0 as i64 + rows).max(0) as u32);
                }
            }
            Drag::Reorder { id, row_x, target } => {
                if !down {
                    self.tl.drag = Drag::None;
                    self.drop_clip(id, target);
                } else {
                    let n = self.project.clips.len();
                    let row_w = n as f32 * (TILE + TILE_GAP) - TILE_GAP;
                    let speed = edge_speed(pos.x, rect);
                    // A finger at the edge brings in what is beyond it, up to
                    // the row's end. The row never moves by itself: the clip
                    // that was picked up stays under the finger.
                    let moved = row_x - speed * dt as f32;
                    let row_x = if speed > 0.0 { moved.max(row_x.min(rect.right() - EDGE - row_w)) } else { moved.min(row_x.max(rect.left() + EDGE)) };
                    if speed != 0.0 {
                        ctx.request_repaint();
                    }
                    let slot = ((pos.x - row_x) / (TILE + TILE_GAP)).floor();
                    let before_target = target;
                    let target = (slot.max(0.0) as usize).min(n.saturating_sub(1));
                    if target != before_target {
                        crate::platform::haptic();
                    }
                    self.tl.drag = Drag::Reorder { id, row_x, target };
                }
            }
        }
        // A quick tap whose press and release arrive in the same frame never
        // reaches `Pending`; egui still reports it as a click.
        if tap.is_none() && gesture_before == Drag::None && resp.clicked() {
            tap = resp.interact_pointer_pos();
        }
        if let Some(at) = tap {
            action = self.tap(&ctx, &before, at);
        }
        let max_scroll = (before.lanes_all - self.tl.rows.lanes).max(0.0);
        self.tl.lane_scroll = self.tl.lane_scroll.clamp(0.0, max_scroll);
        // Felt when something snaps onto a line.
        if self.tl.guide.is_some() && self.tl.guide != self.tl.felt {
            crate::platform::haptic();
        }
        self.tl.felt = self.tl.guide;

        self.paint(ui, &ctx, rect);
        action
    }

    /// How tall the rows are: what there is room for, and only the selected
    /// item's lane while its settings are open, so the picture keeps its
    /// room.
    pub(crate) fn rows(&self) -> Rows {
        if self.sheet == crate::editor::Sheet::None {
            Rows::fit(self.lane_count(), self.tl.room, self.prefs.timeline)
        } else {
            Rows::small(self.selected_lane().is_some())
        }
    }

    /// The timeline's height with what it shows now.
    pub(crate) fn timeline_height(&self) -> f32 {
        let rows = self.rows();
        rows.height() + if rows.map { MAP_H } else { 0.0 }
    }

    /// Gives the timeline another height, or lets it have what it needs when
    /// that is about the same.
    pub(crate) fn resize_timeline(&mut self, height: f32) {
        let room = self.tl.room.max(1.0);
        let own = Rows::fit(self.lane_count(), room, None);
        let own = own.height() + if own.map { MAP_H } else { 0.0 };
        self.prefs.timeline = ((height - own).abs() > 10.0).then(|| (height / room).clamp(SHARES.0, SHARES.1));
    }

    /// Something that was just selected, in the picture say, scrolls into
    /// sight.
    fn show_selected_lane(&mut self) {
        let now = Item::of(self.selection);
        if self.tl.seen == now || self.sheet != crate::editor::Sheet::None {
            return;
        }
        self.tl.seen = now;
        if let Some(lane) = self.selected_lane() {
            let rows = self.tl.rows;
            let top = lane as f32 * rows.pitch();
            // Where not even one lane fits, its top is what shows.
            let least = (top + rows.pitch() - rows.lanes).clamp(0.0, top);
            self.tl.lane_scroll = self.tl.lane_scroll.clamp(least, top);
        }
    }

    /// Which lane, counted over all tracks, the selected item is on.
    fn selected_lane(&self) -> Option<usize> {
        let item = Item::of(self.selection)?;
        let mut first = 0;
        for track in Track::ALL {
            let (lane_of, count) = self.lanes(track);
            if let Some(k) = self.items(track).iter().position(|(i, _, _)| *i == item) {
                return Some(first + lane_of[k]);
            }
            first += count;
        }
        None
    }

    /// How far the lanes are scrolled up.
    fn lane_offset(&self) -> f32 {
        if self.sheet == crate::editor::Sheet::None {
            self.tl.lane_scroll
        } else {
            self.selected_lane().unwrap_or(0) as f32 * self.tl.rows.pitch()
        }
    }

    /// Goes to a time in a moment, so that one sees where it is.
    pub(crate) fn go_to(&mut self, ctx: &egui::Context, t: f64) {
        self.playing = false;
        self.tl.fling = 0.0;
        self.tl.go = Some((self.time, t.clamp(0.0, self.project.duration()), ctx.input(|i| i.time)));
        ctx.request_repaint();
    }

    /// The scale at which the whole video is in sight.
    fn least_zoom(&self, width: f32) -> f32 {
        (width * 0.45 / self.project.duration().max(1.0) as f32).clamp(0.5, MIN_ZOOM)
    }

    /// Whether two fingers are zooming.
    pub(crate) fn pinching(&self) -> bool {
        self.tl.drag == Drag::Pinch
    }

    /// Continues a flick after the finger left, and what a tap began.
    fn glide(&mut self, ctx: &egui::Context, now: f64, dt: f64, duration: f64) {
        if let Some((from, to, since)) = self.tl.go {
            let k = ((now - since) / 0.22).clamp(0.0, 1.0);
            self.time = from + (to - from) * (1.0 - (1.0 - k).powi(3));
            if k >= 1.0 || self.playing {
                self.tl.go = None;
            }
            ctx.request_repaint();
        }
        if self.tl.fling == 0.0 {
            return;
        }
        // Any touch stops it, also one on the picture.
        if self.playing || self.tl.drag != Drag::None || ctx.input(|i| i.pointer.any_down()) {
            self.tl.fling = 0.0;
            return;
        }
        self.time = (self.time + self.tl.fling * dt).clamp(0.0, duration);
        self.tl.fling *= (-FRICTION * dt).exp();
        let slow = self.tl.fling.abs() * (self.zoom as f64) < 12.0;
        if slow || self.time <= 0.0 || self.time >= duration {
            self.tl.fling = 0.0;
        }
        ctx.request_repaint();
    }

    fn start_glide(&mut self, now: f64) {
        let trail = std::mem::take(&mut self.tl.trail);
        let (Some(first), Some(last)) = (trail.iter().find(|(t, _)| now - t < 0.1), trail.last()) else { return };
        let span = last.0 - first.0;
        if span < 0.015 {
            return;
        }
        let speed = (last.1 - first.1) as f64 / span;
        if speed.abs() > 150.0 {
            self.tl.fling = -speed / self.zoom as f64;
        }
    }

    /// Scrolls the timeline while a finger drags something into an end zone.
    fn auto_scroll(&mut self, ctx: &egui::Context, x: f32, rect: Rect, dt: f64, duration: f64) {
        // Not when the finger only began there, or goes back in.
        let from = ctx.input(|i| i.pointer.press_origin()).map_or(rect.center().x, |p| p.x.clamp(rect.left() + 10.0, rect.right() - 10.0));
        let speed = edge_speed(x, rect);
        if speed * (x - from) > 0.0 && (x - from).abs() > 4.0 {
            self.time = (self.time + (speed / self.zoom) as f64 * dt).clamp(0.0, duration);
            ctx.request_repaint();
        }
    }

    /// Number of lanes all tracks need together.
    fn lane_count(&self) -> usize {
        Track::ALL.iter().map(|t| self.lanes(*t).1).sum()
    }

    /// The lane of every item on a track, and the track's lane count. Each
    /// layer is a lane of its own, sounds keep the rows they were put on,
    /// and texts share lanes where they do not overlap. Tracks with nothing
    /// on them have none, except that sound has one to add some with.
    fn lanes(&self, track: Track) -> (Vec<usize>, usize) {
        let p = &self.project;
        match track {
            Track::Overlay => (p.overlays.iter().map(|o| o.layer as usize).collect(), if p.overlays.is_empty() { 0 } else { p.layer_count() as usize }),
            Track::Audio => (p.audio.iter().map(|a| a.lane as usize).collect(), if p.audio.is_empty() { !p.clips.is_empty() as usize } else { p.audio_lanes() as usize }),
            Track::Text => {
                let (lanes, count) = pack(&self.intervals(track));
                let count = if lanes.is_empty() { 0 } else { count };
                (lanes, count)
            }
        }
    }

    /// A layer's picture that was dropped onto another one on its layer
    /// moves up to a new layer of its own, just above.
    pub(crate) fn settle_overlay(&mut self, id: u64) {
        let p = &mut self.project;
        let Some((layer, start, end)) = p.overlay(id).map(|o| (o.layer, o.start, o.end())) else { return };
        if !p.layer_free(layer, start, end, Some(id)) {
            p.insert_layer(layer + 1);
            if let Some(o) = p.overlay_mut(id) {
                o.layer = layer + 1;
            }
        }
        p.tidy_layers();
    }

    /// `(item, start, end)` of every item on a track. An item being moved
    /// keeps its lane from where it was picked up.
    pub(crate) fn items(&self, track: Track) -> Vec<(Item, f64, f64)> {
        let p = &self.project;
        let list: Vec<(Item, f64, f64)> = match track {
            Track::Overlay => p.overlays.iter().map(|o| (Item::Overlay(o.clip.id), o.start, o.start + o.clip.duration())).collect(),
            Track::Text => p
                .texts
                .iter()
                .map(|t| (Item::Text(t.id), t.start, t.start + t.duration))
                .chain(p.shapes.iter().map(|s| (Item::Shape(s.id), s.start, s.start + s.duration)))
                .chain(p.filters.iter().map(|f| (Item::Filter(f.id), f.start, f.start + f.duration)))
                .collect(),
            Track::Audio => p.audio.iter().map(|a| (Item::Audio(a.id), a.start, a.start + a.duration())).collect(),
        };
        list
    }

    fn intervals(&self, track: Track) -> Vec<(f64, f64)> {
        self.items(track)
            .into_iter()
            .map(|(item, start, end)| match self.tl.drag {
                Drag::Move { item: moving, start0, .. } if moving == item => (start0, start0 + end - start),
                _ => (start, end),
            })
            .collect()
    }

    fn geometry(&self, rect: Rect) -> Geometry {
        let cx = rect.center().x;
        let (time, zoom) = (self.time, self.zoom);
        let x_of = |t: f64| cx + ((t - time) as f32) * zoom;
        let rows = self.tl.rows;
        let video = Rect::from_min_size(pos2(rect.left(), rect.top() + rows.ruler + GAP), vec2(rect.width(), rows.video));
        let lanes = Rect::from_min_size(pos2(rect.left(), video.bottom() + GAP), vec2(rect.width(), rows.lanes));
        let spans = self.project.layout();
        let clips: Vec<(Item, Rect)> = self
            .project
            .clips
            .iter()
            .zip(&spans)
            .map(|(c, s)| (Item::Clip(c.id), Rect::from_min_max(pos2(x_of(s.start), video.top()), pos2(x_of(s.end), video.bottom()))))
            .collect();
        let selected = Item::of(self.selection);
        let end = clips.last().map_or(cx, |(_, r)| r.right());
        // After the last clip, but always on screen.
        let plus = pos2((end + 34.0).min(rect.right() - 26.0), video.center().y);
        let plus_shown = !clips.is_empty() && !matches!(self.selection, Selection::Clip(_));
        let mut junctions = Vec::new();
        for i in 1..clips.len() {
            let (a, b) = (clips[i - 1].1, clips[i].1);
            let x = x_of(spans[i].start + spans[i].overlap / 2.0);
            // The selected clip's trim handles go there instead.
            if selected.is_some_and(|s| s == clips[i - 1].0 || s == clips[i].0) {
                continue;
            }
            if plus_shown && (x - plus.x).abs() < 34.0 {
                continue;
            }
            if a.width().min(b.width()) >= 26.0 && x > rect.left() - 12.0 && x < rect.right() + 12.0 {
                junctions.push((i, pos2(x, video.center().y)));
            }
        }
        let mut tracks = [(0.0, 1); 3];
        let mut others = Vec::new();
        let mut adds = Vec::new();
        let mut top = lanes.top();
        let (lane_h, pitch) = (rows.lane, rows.pitch());
        for (k, track) in Track::ALL.into_iter().enumerate() {
            let items = self.items(track);
            let (lane_of, count) = self.lanes(track);
            tracks[k] = (top, count);
            let lane_y = |lane: usize| top + lane as f32 * pitch - self.lane_offset();
            for ((item, start, end), lane) in items.into_iter().zip(lane_of) {
                let y = lane_y(lane);
                let r = Rect::from_min_max(pos2(x_of(start), y), pos2(x_of(end), y + lane_h));
                others.push(Placed { item, track, rect: r });
            }
            if count > 0 && others.iter().all(|p| p.track != track) {
                // All along the video, its label in sight.
                let y = lane_y(0);
                adds.push((track, Rect::from_min_max(pos2(x_of(0.0), y), pos2(x_of(self.project.video_duration()).max(x_of(0.0) + 120.0), y + lane_h))));
            }
            top += count as f32 * pitch;
        }
        let sounds = self.project.clips.iter().any(|c| c.kind == ClipKind::Video && c.has_audio && !c.detached);
        let mute = Rect::from_min_size(pos2(x_of(0.0) - 14.0 - MUTE_W, video.top()), vec2(MUTE_W, video.height()));
        let mute = (sounds && self.sheet == crate::editor::Sheet::None && mute.right() > rect.left()).then_some(mute);
        let mut g = Geometry { cx, time, zoom, video, lanes, lanes_all: top - lanes.top(), spans, clips, others, junctions, adds, plus, plus_shown, tracks, jumps: Vec::new(), mute };
        // The ends of a long item are a tap away.
        let busy = matches!(self.tl.drag, Drag::Trim { .. } | Drag::Move { .. } | Drag::Reorder { .. });
        if let Some((item, r)) = selected.filter(|_| !busy).and_then(|i| g.rect_of(i).map(|r| (i, r))).filter(|(i, r)| g.on_show(*i, *r)) {
            let tab = |x: f32| Rect::from_min_size(pos2(x, r.top()), vec2(JUMP_W, r.height()));
            let (left, right) = (rect.left(), rect.right());
            // Wholly out of sight, the nearer end is where it is. Next to a
            // handle that shows there is no room for an arrow.
            let near = 2.5 * JUMP_W;
            if r.right() < left - HANDLE_W {
                g.jumps.push((item, Edge::End, tab(left)));
            } else if r.left() < left - HANDLE_W && r.right() > left + near {
                g.jumps.push((item, Edge::Start, tab(left)));
            }
            if r.left() > right + HANDLE_W {
                g.jumps.push((item, Edge::Start, tab(right - JUMP_W)));
            } else if r.right() > right + HANDLE_W && r.left() < right - near {
                g.jumps.push((item, Edge::End, tab(right - JUMP_W)));
            }
        }
        g
    }

    /// What is at `pos`. Taps favour the cut buttons; drags favour the
    /// selected item's trim handles.
    fn hit(&self, g: &Geometry, pos: Pos2, tap: bool) -> Target {
        if tap && self.project.clips.is_empty() && g.video.contains(pos) {
            return Target::AddMedia;
        }
        if tap && g.plus_shown && (pos - g.plus).abs().max_elem() < 24.0 {
            return Target::AddMedia;
        }
        if tap && g.mute.is_some_and(|r| r.expand(4.0).contains(pos)) {
            return Target::Mute;
        }
        if let Some((item, edge, _)) = g.jumps.iter().find(|(_, _, r)| tap && r.expand2(vec2(8.0, 3.0)).contains(pos)) {
            return Target::Jump(*item, *edge);
        }
        // A tap on a handle is meant for it, not for what is behind it.
        if let Some((item, r)) = Item::of(self.selection).filter(|_| tap).and_then(|i| g.rect_of(i).map(|r| (i, r))) {
            if (matches!(item, Item::Clip(_)) || g.lanes.contains(pos)) && r.expand2(vec2(0.0, 4.0)).y_range().contains(pos.y) {
                let reach = HANDLE_W + 10.0;
                if (r.left() - reach..r.left()).contains(&pos.x) {
                    return Target::Handle(item, Edge::Start);
                } else if (r.right()..r.right() + reach).contains(&pos.x) {
                    return Target::Handle(item, Edge::End);
                }
            }
        }
        if tap {
            if let Some((i, _)) = g.junctions.iter().find(|(_, c)| (*c - pos).length() < 22.0) {
                return Target::Junction(*i);
            }
            if let Some((track, _)) = g.adds.iter().find(|(_, r)| r.contains(pos) && g.lanes.contains(pos)) {
                return Target::Add(*track);
            }
        } else if let Some(item) = Item::of(self.selection) {
            if let Some(r) = g.rect_of(item).filter(|r| g.on_show(item, *r)) {
                if r.expand2(vec2(HANDLE_REACH, 5.0)).contains(pos) {
                    let grab = (r.width() / 4.0).min(HANDLE_INNER);
                    return if pos.x < r.left() + grab {
                        Target::Handle(item, Edge::Start)
                    } else if pos.x > r.right() - grab {
                        Target::Handle(item, Edge::End)
                    } else {
                        Target::Body(item)
                    };
                }
            }
        }
        if g.lanes.contains(pos) {
            if let Some(p) = g.others.iter().rev().find(|p| p.rect.contains(pos)) {
                return Target::Body(p.item);
            }
        }
        match g.clips.iter().rev().find(|(_, r)| r.contains(pos)) {
            Some((item, _)) => Target::Body(*item),
            None => Target::Nothing,
        }
    }

    fn tap(&mut self, ctx: &egui::Context, g: &Geometry, at: Pos2) -> Option<Action> {
        let own = Item::of(self.selection).and_then(|i| g.rect_of(i));
        if let Some(t) = own.and_then(|r| self.key_at(at, r, 16.0, |t| g.x(t))) {
            self.go_to_key(t);
            return None;
        }
        match self.hit(g, at, true) {
            Target::Junction(i) => return self.project.clips.get(i).map(|c| Action::Transition(c.id)),
            Target::Add(track) => return Some(Action::Add(track)),
            Target::AddMedia => return Some(Action::AddMedia),
            Target::Mute => {
                self.project.clips_muted = !self.project.clips_muted;
                self.tip = Some(if self.project.clips_muted { "The clips are silent. Music and voices are still heard." } else { "The clips are heard again" }.into());
            }
            Target::Handle(item, edge) | Target::Jump(item, edge) => {
                if let Some((start, end)) = self.span_of(item) {
                    self.go_to(ctx, if edge == Edge::Start { start } else { end - 0.01 });
                }
            }
            Target::Body(item) => {
                let selected = Item::of(self.selection) == Some(item);
                self.select(if selected { Selection::None } else { item.selection() });
                if !selected {
                    self.tip_once();
                }
            }
            Target::Nothing => self.select(Selection::None),
        }
        None
    }

    /// The drag that a press on `target` turns into once the finger moves.
    fn start_drag(&mut self, g: &Geometry, target: Target, origin: Pos2, time: f64, pos: Pos2) -> Drag {
        let finger = g.t(origin.x);
        let selected = Item::of(self.selection);
        let d = pos - origin;
        let vertical = d.y.abs() > d.x.abs() * 1.3;
        match target {
            Target::Handle(item, edge) if selected == Some(item) && !vertical => {
                let (start, end) = self.span_of(item).unwrap_or((0.0, 0.0));
                let value0 = match (item, edge) {
                    (Item::Clip(id), Edge::Start) => self.project.clip(id).map_or(0.0, |c| c.start),
                    (_, Edge::Start) => start,
                    (_, Edge::End) => end,
                };
                let edge_t = if edge == Edge::Start { start } else { end };
                Drag::Trim { item, edge, grab: finger - edge_t, x0: origin.x, value0, time0: self.time, length0: end - start }
            }
            _ => {
                // Going along the timeline never moves what is on it: only
                // what was held first. Who expects otherwise is told.
                if matches!(target, Target::Body(item) if selected == Some(item)) && !vertical && self.prefs.hold_tips < 3 {
                    self.prefs.hold_tips += 1;
                    self.save_prefs();
                    self.tip = Some("Press and hold to move it".into());
                }
                if vertical && g.lanes.contains(origin) && g.lanes_all > g.lanes.height() + 1.0 {
                    Drag::Lanes { y0: origin.y, scroll0: self.tl.lane_scroll }
                } else {
                    // Who never zoomed is told how, once there is something
                    // to look at more closely.
                    if self.prefs.zoom_tip && self.tip.is_none() && self.project.duration() > 8.0 {
                        self.prefs.zoom_tip = false;
                        self.save_prefs();
                        self.tip = Some("Two fingers on the timeline make it wider or narrower".into());
                    }
                    self.tl.trail.clear();
                    Drag::Scrub { x0: origin.x, time0: time, zoom0: self.zoom }
                }
            }
        }
    }

    /// Picks up the item under a long press.
    fn lift(&mut self, g: &Geometry, target: Target, origin: Pos2) {
        let item = match target {
            Target::Body(item) | Target::Handle(item, _) => item,
            _ => return,
        };
        crate::platform::haptic();
        self.playing = false;
        self.select(item.selection());
        self.tl.drag = match item {
            Item::Clip(id) => {
                let from = self.project.clip_index(id).unwrap_or(0);
                Drag::Reorder { id, row_x: origin.x - from as f32 * (TILE + TILE_GAP) - TILE / 2.0, target: from }
            }
            _ => {
                let start = self.span_of(item).map_or(0.0, |s| s.0);
                Drag::Move { item, grab: g.t(origin.x) - start, start0: start, y0: origin.y, lane0: self.own_lane(item).unwrap_or(0) }
            }
        };
    }

    /// The row an item was put on, for those that have one of their own.
    fn own_lane(&self, item: Item) -> Option<u32> {
        match item {
            Item::Overlay(id) => self.project.overlay(id).map(|o| o.layer),
            Item::Audio(id) => self.project.audio.iter().find(|a| a.id == id).map(|a| a.lane),
            _ => None,
        }
    }

    /// Puts a layer or a sound that is held onto another row of its kind, or
    /// onto a new one after the last.
    fn change_lane(&mut self, item: Item, lane: u32) {
        let Some(now) = self.own_lane(item) else { return };
        let p = &mut self.project;
        let last = match item {
            Item::Overlay(id) => p.overlays.iter().filter(|o| o.clip.id != id).map(|o| o.layer + 1).max(),
            Item::Audio(id) => p.audio.iter().filter(|a| a.id != id).map(|a| a.lane + 1).max(),
            _ => None,
        };
        let lane = lane.min(last.unwrap_or(0));
        if lane == now {
            return;
        }
        match item {
            Item::Overlay(id) => p.overlay_mut(id).map(|o| o.layer = lane),
            Item::Audio(id) => p.audio_mut(id).map(|a| a.lane = lane),
            _ => None,
        };
        crate::platform::haptic();
    }

    /// The moment to show while an edge is dragged: the cut itself. A sound
    /// has none.
    pub(crate) fn cut_shown(&self) -> Option<f64> {
        let (item, edge) = match self.tl.drag {
            Drag::Trim { item, edge, .. } if !matches!(item, Item::Audio(_)) => (item, edge),
            _ => return None,
        };
        let (start, end) = self.span_of(item)?;
        let spans = self.project.layout();
        let frame = 1.0 / self.project.settings.fps.max(1) as f64;
        // A transition shows some of the clip beside it, too.
        let index = matches!(item, Item::Clip(_)).then(|| self.project.clip_index(item.id())).flatten();
        let overlap = |i: Option<usize>| i.and_then(|i| spans.get(i)).map_or(0.0, |s| s.overlap);
        Some(match edge {
            Edge::Start => start + overlap(index),
            Edge::End => (end - overlap(index.map(|i| i + 1)) - frame).max(start),
        })
    }

    /// Timeline start and end of an item.
    pub(crate) fn span_of(&self, item: Item) -> Option<(f64, f64)> {
        let p = &self.project;
        match item {
            Item::Clip(id) => p.clip_index(id).map(|i| {
                let s = p.layout()[i];
                (s.start, s.end)
            }),
            Item::Overlay(id) => p.overlays.iter().find(|o| o.clip.id == id).map(|o| (o.start, o.start + o.clip.duration())),
            Item::Text(id) => p.texts.iter().find(|t| t.id == id).map(|t| (t.start, t.start + t.duration)),
            Item::Audio(id) => p.audio.iter().find(|a| a.id == id).map(|a| (a.start, a.start + a.duration())),
            Item::Shape(id) => p.shape(id).map(|s| (s.start, s.start + s.duration)),
            Item::Filter(id) => p.filter_item(id).map(|f| (f.start, f.start + f.duration)),
        }
    }

    /// Times an edge of `moving` can snap to: the timeline's ends, the
    /// playhead, the cuts between clips and the ends of other items.
    pub(crate) fn snap_points(&self, spans: &[Span], moving: Item) -> Vec<f64> {
        let mut points = vec![0.0, self.time, self.project.duration()];
        // Clips after a main track clip move along with its edges.
        let fixed = match moving {
            Item::Clip(id) => self.project.clip_index(id).unwrap_or(0),
            _ => spans.len(),
        };
        for s in &spans[..fixed] {
            points.extend([s.start, s.end]);
        }
        for track in Track::ALL {
            for (item, start, end) in self.items(track) {
                if item != moving {
                    points.extend([start, end]);
                }
            }
        }
        // The beat of the music.
        for a in self.project.audio.iter().filter(|a| moving != Item::Audio(a.id)) {
            points.extend(a.beat_times());
        }
        points
    }

    /// Snaps `t` when the magnet is on; remembers the guide to draw.
    pub(crate) fn snapped(&mut self, t: f64, points: &[f64]) -> f64 {
        if !self.prefs.snap {
            return t;
        }
        match nearest(t, points, (SNAP / self.zoom) as f64) {
            Some(p) => {
                self.tl.guide = Some(p);
                p
            }
            None => t,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn trim(&mut self, g: &Geometry, item: Item, edge: Edge, pos: Pos2, grab: f64, x0: f32, value0: f64, time0: f64) {
        let finger = self.time + ((pos.x - g.cx) / self.zoom) as f64;
        match (item, edge) {
            (Item::Clip(id), Edge::Start) => {
                // The in point follows the finger; the playhead moves so the
                // rest of the timeline stays still under it.
                let Some(c) = self.project.clip(id) else { return };
                let (start, end) = (c.pace().travel(value0, ((pos.x - x0) / self.zoom) as f64), c.end);
                self.project.trim_clip(id, start, end);
                let cut = self.project.clip(id).map_or(0.0, |c| c.pace().lapse(value0, c.start));
                self.time = (time0 - cut).max(0.0);
            }
            _ => self.trim_to(&g.spans, item, edge, finger - grab),
        }
    }

    /// The free stretch of its layer around a layer's picture: from the end
    /// of the item before it to the start of the item after it.
    fn layer_room(&self, id: u64) -> (f64, f64) {
        let p = &self.project;
        let Some(o) = p.overlay(id) else { return (0.0, f64::INFINITY) };
        let (mut lo, mut hi) = (0.0f64, f64::INFINITY);
        for x in p.overlays.iter().filter(|x| x.layer == o.layer && x.clip.id != id) {
            if x.start < o.start {
                lo = lo.max(x.end().min(o.start));
            } else {
                hi = hi.min(x.start.max(o.end()));
            }
        }
        (lo, hi)
    }

    /// Moves an item's edge to timeline time `wanted` (snapped when the
    /// magnet is on). Not for the start of a main track clip, whose in
    /// point each timeline moves in its own way.
    pub(crate) fn trim_to(&mut self, spans: &[Span], item: Item, edge: Edge, wanted: f64) {
        let points = self.snap_points(spans, item);
        let g = spans;
        match (item, edge) {
            (Item::Clip(_), Edge::Start) => {}
            (Item::Clip(id), Edge::End) => {
                let Some(i) = self.project.clip_index(id) else { return };
                let span_start = g[i].start;
                let end = self.snapped(wanted, &points);
                let c = &self.project.clips[i];
                let (start, end) = (c.start, c.source_at((end - span_start).max(MIN_CLIP)));
                self.project.trim_clip(id, start, end);
            }
            (Item::Text(id), edge) => {
                let t = self.snapped(wanted, &points);
                if edge == Edge::Start {
                    self.project.trim_start(id, t);
                } else if let Some(text) = self.project.text_mut(id) {
                    text.duration = (t - text.start).max(MIN_CLIP);
                }
            }
            (Item::Shape(id), edge) => {
                let t = self.snapped(wanted, &points);
                if edge == Edge::Start {
                    self.project.trim_start(id, t);
                } else if let Some(s) = self.project.shape_mut(id) {
                    s.duration = (t - s.start).max(MIN_CLIP);
                }
            }
            (Item::Filter(id), edge) => {
                let t = self.snapped(wanted, &points);
                if let Some(f) = self.project.filter_item_mut(id) {
                    let end = f.start + f.duration;
                    if edge == Edge::Start {
                        let start = within(t, 0.0, end - MIN_CLIP);
                        f.start = start;
                        f.duration = end - start;
                    } else {
                        f.duration = (t - f.start).max(MIN_CLIP);
                    }
                }
            }
            (Item::Overlay(id), edge) => {
                // Never past the neighbours on its layer.
                let (lo, hi) = self.layer_room(id);
                let t = self.snapped(wanted, &points).clamp(lo, hi.max(lo));
                let Some(o) = self.project.overlays.iter().find(|o| o.clip.id == id) else { return };
                let (o_start, c) = (o.start, &o.clip);
                let (in_point, out_point, before) = (c.start, c.end, c.duration());
                if edge == Edge::Start {
                    let start = c.source_at(t.max(0.0) - o_start);
                    self.project.trim_clip(id, start, out_point);
                    let change = before - self.project.any_clip(id).map_or(before, |c| c.duration());
                    if let Some(o) = self.project.overlay_mut(id) {
                        o.start = (o.start + change).max(0.0);
                    }
                } else {
                    let end = c.source_at((t - o_start).max(MIN_CLIP));
                    self.project.trim_clip(id, in_point, end);
                }
            }
            (Item::Audio(id), edge) => {
                let t = self.snapped(wanted, &points);
                if let Some(a) = self.project.audio_mut(id) {
                    if edge == Edge::Start {
                        // Not before the sound's own start.
                        let d = within(t - a.start, a.pace().lapse(a.src_in, 0.0).max(-a.start), a.duration() - MIN_CLIP);
                        a.src_in = a.pace().travel(a.src_in, d).max(0.0);
                        a.start += d;
                    } else {
                        let min = a.pace().travel(a.src_in, MIN_CLIP);
                        a.src_out = a.source_time(t).clamp(min, a.src_duration.max(min));
                    }
                }
            }
        }
    }

    fn move_item(&mut self, g: &Geometry, item: Item, pos: Pos2, grab: f64) {
        let Some((start, end)) = self.span_of(item) else { return };
        let length = end - start;
        let finger = self.time + ((pos.x - g.cx) / self.zoom) as f64;
        let mut new_start = (finger - grab).max(0.0);
        if self.prefs.snap {
            let points = self.snap_points(&g.spans, item);
            let reach = (SNAP / self.zoom) as f64;
            let by_start = nearest(new_start, &points, reach).map(|p| (p - new_start, p));
            let by_end = nearest(new_start + length, &points, reach).map(|p| (p - new_start - length, p));
            let best = match (by_start, by_end) {
                (Some(a), Some(b)) => Some(if a.0.abs() <= b.0.abs() { a } else { b }),
                (a, b) => a.or(b),
            };
            if let Some((shift, at)) = best {
                new_start = (new_start + shift).max(0.0);
                self.tl.guide = Some(at);
            }
        }
        let p = &mut self.project;
        match item {
            Item::Overlay(id) => {
                if let Some(o) = p.overlay_mut(id) {
                    o.start = new_start;
                }
            }
            Item::Text(id) => {
                if let Some(t) = p.text_mut(id) {
                    t.start = new_start;
                }
            }
            Item::Audio(id) => {
                if let Some(a) = p.audio_mut(id) {
                    a.start = new_start;
                }
            }
            Item::Shape(id) => {
                if let Some(s) = p.shape_mut(id) {
                    s.start = new_start;
                }
            }
            Item::Filter(id) => {
                if let Some(f) = p.filter_item_mut(id) {
                    f.start = new_start;
                }
            }
            Item::Clip(_) => {}
        }
    }

    /// Puts a picked up clip at its new place in the sequence.
    fn drop_clip(&mut self, id: u64, target: usize) {
        let from = self.project.clip_index(id);
        if from.is_none_or(|f| f == target) || !self.project.move_clip(id, target) {
            return;
        }
        // Bring the clip under the playhead at its new place.
        if let Some(i) = self.project.clip_index(id) {
            let s = self.project.layout()[i];
            self.time = s.start + s.overlap;
        }
    }

    // ------------------------------------------------------------------
    // Painting

    fn paint(&mut self, ui: &mut Ui, ctx: &egui::Context, rect: Rect) {
        let g = self.geometry(rect);
        let painter = ui.painter().with_clip_rect(rect);
        painter.rect_filled(rect, 0, PANEL);
        let reordering = matches!(self.tl.drag, Drag::Reorder { .. });

        // Ruler.
        let zoom = g.zoom;
        let (step, parts) = ruler_step(zoom);
        let first = (g.t(rect.left()) / step).floor().max(0.0) as i64;
        let ruler = self.tl.rows.ruler;
        // Close up, every picture has its mark.
        let frame = 1.0 / self.project.settings.fps.max(1) as f64;
        let small = if frame as f32 * zoom >= 7.0 { frame } else { step / parts as f64 };
        for n in (g.t(rect.left()) / small).floor().max(0.0) as i64.. {
            let x = g.x(n as f64 * small);
            if x > rect.right() {
                break;
            }
            painter.vline(x, rect.top() + ruler - 4.0..=rect.top() + ruler, Stroke::new(1.0, DIM.gamma_multiply(0.45)));
        }
        for n in first.. {
            let t = n as f64 * step;
            let x = g.x(t);
            if x > rect.right() {
                break;
            }
            painter.vline(x, rect.top() + ruler - 9.0..=rect.top() + ruler, Stroke::new(1.0, DIM));
            let label = if step < 1.0 { widgets::fmt_time(t) } else { format!("{}:{:02}", (t / 60.0) as u32, (t % 60.0) as u32) };
            painter.text(pos2(x + 4.0, rect.top() + 2.0), Align2::LEFT_TOP, label, FontId::proportional(11.0), DIM);
        }

        // Track backgrounds, so each row's purpose is visible.
        let lanes = painter.with_clip_rect(g.lanes);
        for (k, track) in Track::ALL.into_iter().enumerate() {
            let (top, count) = g.tracks[k];
            if count == 0 || g.adds.iter().any(|(t, _)| *t == track) {
                continue;
            }
            let y = top - self.lane_offset();
            let band = Rect::from_min_size(pos2(rect.left(), y), vec2(rect.width(), count as f32 * self.tl.rows.pitch() - GAP));
            lanes.rect_filled(band, 0, track.color().gamma_multiply(0.07));
        }

        // Overlays, texts and sounds.
        let lifted = match self.tl.drag {
            Drag::Move { item, .. } => Some(item),
            _ => None,
        };
        let on_top = lifted.or(Item::of(self.selection));
        for p in &g.others {
            if Some(p.item) == on_top || p.rect.right() < rect.left() || p.rect.left() > rect.right() {
                continue;
            }
            self.paint_item(&lanes, ctx, p, g.lanes);
            self.paint_keys(&lanes, p.item, p.rect, false, |t| g.x(t));
        }
        for (track, r) in &g.adds {
            lanes.rect_filled(*r, 8, track.color().gamma_multiply(0.10));
            let x = r.left().max(rect.left()) + 12.0;
            widgets::Icon::Music.paint_sized(&lanes, pos2(x + 6.0, r.center().y), track.color(), 0.8);
            // In two lines where the words are longer than the room.
            let room = (rect.right().min(r.right()) - x - 30.0).max(90.0);
            let words = |size: f32, room: f32| lanes.layout(t("Add music or sounds").to_owned(), FontId::proportional(size), track.color(), room);
            let mut label = words(13.5, f32::INFINITY);
            if label.size().x > room {
                label = words(12.0, room);
            }
            lanes.galley(pos2(x + 22.0, r.center().y - label.size().y / 2.0), label, track.color());
        }
        if g.lanes_all > g.lanes.height() + 1.0 && self.sheet == crate::editor::Sheet::None {
            // Scroll bar.
            let frac = g.lanes.height() / g.lanes_all;
            let top = g.lanes.top() + self.tl.lane_scroll / g.lanes_all * g.lanes.height();
            let bar = Rect::from_min_size(pos2(rect.right() - 4.0, top), vec2(3.0, g.lanes.height() * frac));
            painter.rect_filled(bar, 2, DIM.gamma_multiply(0.6));
        }

        // Main track.
        if self.project.clips.is_empty() {
            let r = g.video.shrink2(vec2(12.0, 0.0));
            painter.rect_filled(r, 10, widgets::RAISED);
            painter.text(r.center(), Align2::CENTER_CENTER, t("+  Add videos or photos"), widgets::strong(14.0), TEXT);
        }
        if reordering {
            // Everything but the clips steps back while they are reordered.
            painter.rect_filled(Rect::from_min_max(rect.min, pos2(rect.right(), g.video.top() - 2.0)), 0, PANEL.gamma_multiply(0.8));
            painter.rect_filled(g.lanes, 0, PANEL.gamma_multiply(0.8));
            painter.text(pos2(rect.left() + 10.0, rect.top() + 2.0), Align2::LEFT_TOP, t("Drag to reorder"), FontId::proportional(11.0), TEXT);
            self.paint_reorder(&painter, ctx, &g);
        } else {
            let selected = Item::of(self.selection);
            // The selected clip goes last, so the next clip never hides its
            // handles.
            let order = (0..g.clips.len()).filter(|i| Some(g.clips[*i].0) != selected).chain((0..g.clips.len()).filter(|i| Some(g.clips[*i].0) == selected));
            for i in order {
                let ((item, r), span, clip) = (g.clips[i], g.spans[i], &self.project.clips[i]);
                if r.right() < rect.left() || r.left() > rect.right() {
                    continue;
                }
                let peaks = clip_peaks(&mut self.waveforms, clip);
                let quiet = self.project.clips_muted.then(|| clip.silent());
                paint_clip(&painter, ctx, &mut self.thumbs, quiet.as_ref().unwrap_or(clip), r, g.beside_arrow(item, rect), zoom, peaks.as_deref());
                if clip.transition.kind != TransitionKind::None && span.overlap > 0.0 {
                    let band = Rect::from_min_max(r.left_top(), pos2(g.x(span.start + span.overlap), r.bottom()));
                    painter.rect_filled(band, 0, Color32::from_white_alpha(28));
                }
                if Some(item) == selected {
                    paint_grips(&painter, r, Color32::WHITE);
                }
                self.paint_keys(&painter, item, r, Some(item) == selected, |t| g.x(t));
            }
            if !matches!(self.tl.drag, Drag::Trim { .. } | Drag::Move { .. }) {
                for (i, c) in &g.junctions {
                    let has = self.project.clips[*i].transition.kind != TransitionKind::None && g.spans[*i].overlap > 0.0;
                    paint_junction(&painter, *c, has);
                }
            }
        }

        // The selected overlay / text / sound, or the one being moved, on top.
        if let Some(p) = g.others.iter().find(|p| Some(p.item) == on_top) {
            let lifted = lifted == Some(p.item);
            if lifted {
                let shadow = p.rect.translate(vec2(0.0, 3.0)).expand(2.0);
                painter.rect_filled(shadow, 8, Color32::from_black_alpha(110));
            }
            let clip = if lifted { painter.clone() } else { lanes.clone() };
            self.paint_item(&clip, ctx, p, g.beside_arrow(p.item, rect));
            paint_grips(&clip, p.rect, Color32::WHITE);
            self.paint_keys(&clip, p.item, p.rect, true, |t| g.x(t));
        }

        if let Some(r) = g.mute.filter(|_| !reordering) {
            let muted = self.project.clips_muted;
            painter.rect_filled(r, 10, if muted { ACCENT.gamma_multiply(0.18) } else { widgets::RAISED });
            let ink = if muted { ACCENT } else { TEXT };
            let icon = if muted { widgets::Icon::Silent } else { widgets::Icon::Volume };
            icon.paint_sized(&painter, r.center() - vec2(0.0, 8.0), ink, 0.95);
            let label = painter.layout_no_wrap(t(if muted { "Muted" } else { "Mute" }).to_owned(), FontId::proportional(11.0), ink);
            let k = ((r.width() - 6.0) / label.size().x).min(1.0);
            let label = if k < 1.0 { painter.layout_no_wrap(label.text().to_owned(), FontId::proportional(11.0 * k), ink) } else { label };
            painter.galley(r.center() + vec2(-label.size().x / 2.0, 6.0), label, ink);
        }
        for (_, _, r) in &g.jumps {
            let (icon, round) = if r.center().x < g.cx {
                (widgets::Icon::Left, egui::CornerRadius { ne: 10, se: 10, nw: 0, sw: 0 })
            } else {
                (widgets::Icon::Right, egui::CornerRadius { nw: 10, sw: 10, ne: 0, se: 0 })
            };
            painter.rect_filled(*r, round, Color32::WHITE);
            icon.paint_sized(&painter, r.center(), widgets::BG, 0.9);
        }
        if g.plus_shown && !reordering && !matches!(self.tl.drag, Drag::Trim { .. } | Drag::Move { .. }) {
            // The button that adds more videos.
            let b = Rect::from_center_size(g.plus, Vec2::splat(40.0));
            painter.rect_filled(b.expand(4.0), 13, PANEL.gamma_multiply(0.85));
            painter.rect_filled(b, 10, Color32::WHITE);
            widgets::Icon::Plus.paint(&painter, b.center(), widgets::BG);
        }
        if let Drag::Trim { item, edge, length0, .. } = self.tl.drag {
            // How long it is now and what that changed, over the edge being
            // dragged.
            if let (Some(r), Some((start, end))) = (g.rect_of(item), self.span_of(item)) {
                let (length, change) = (end - start, end - start - length0);
                let change = if change.abs() < 0.05 { String::new() } else { format!("   {}{}", if change > 0.0 { "+" } else { "−" }, crate::lang::decimal(change.abs(), 1)) };
                let galley = painter.layout_no_wrap(widgets::seconds(length) + &change, widgets::strong(14.0), widgets::ON_ACCENT);
                let x = if edge == Edge::Start { r.left() } else { r.right() };
                let half = galley.size().x / 2.0 + 9.0;
                let c = pos2(within(x, rect.left() + half + 4.0, rect.right() - half - 4.0), rect.top() + 11.0);
                painter.rect_filled(Rect::from_center_size(c, galley.size() + vec2(18.0, 6.0)), 11, ACCENT);
                painter.galley(c - galley.size() / 2.0, galley, widgets::ON_ACCENT);
            }
        }

        self.paint_pauses(&painter, g.video.y_range(), |t| g.x(t));
        if let Some(from) = self.recording_from() {
            let strip = Rect::from_min_max(pos2(g.x(from), g.video.top()), pos2(g.cx, g.video.bottom()));
            crate::editor::voice::paint_recording(&painter, strip);
        }

        // Snap guide, end of the video and the playhead.
        if let Some(t) = self.tl.guide {
            let x = g.x(t);
            painter.line_segment([pos2(x, rect.top()), pos2(x, rect.bottom())], Stroke::new(1.5, SNAP_COLOR));
        }
        if !reordering {
            let duration = self.project.duration();
            if duration > 0.0 {
                let x = g.x(duration);
                if self.project.video_duration() < duration {
                    painter.line_segment([pos2(x, g.video.top()), pos2(x, rect.bottom())], Stroke::new(1.0, DIM.gamma_multiply(0.5)));
                }
            }
            if duration > 0.0 {
                painter.rect_filled(Rect::from_min_max(pos2(g.cx - 2.0, rect.top()), pos2(g.cx + 2.0, rect.bottom())), 2, Color32::from_black_alpha(90));
                painter.rect_filled(Rect::from_min_max(pos2(g.cx - 1.0, rect.top()), pos2(g.cx + 1.0, rect.bottom())), 1, Color32::WHITE);
            }
        }
    }

    fn paint_item(&mut self, painter: &egui::Painter, ctx: &egui::Context, p: &Placed, bounds: Rect) {
        let r = p.rect;
        let color = match p.item {
            Item::Filter(id) if self.project.filter_item(id).is_some_and(|f| f.effect.is_some()) => EFFECT_COLOR,
            Item::Filter(_) => FILTER_COLOR,
            _ => p.track.color(),
        };
        let selected = Item::of(self.selection) == Some(p.item);
        painter.rect_filled(r, 8, color.gamma_multiply(if selected { 0.66 } else { 0.42 }));
        painter.rect_stroke(r, 8, Stroke::new(1.0, color), StrokeKind::Inside);
        let inner = painter.with_clip_rect(r.shrink(2.0).intersect(bounds));
        let mut text_x = r.left() + 9.0;
        let side = r.height() - 6.0;
        // What it is, in sight as long as some of it is. Not on slivers.
        let mut mark = |icon: widgets::Icon| {
            if r.width() > 44.0 {
                let x = (r.left() + 15.0).max(bounds.left() + 15.0).min(r.right() - 30.0);
                icon.paint_sized(&inner, pos2(x, r.center().y), Color32::WHITE, 0.7);
                text_x = x + 14.0;
            }
        };
        let label = match p.item {
            Item::Text(id) => self.project.texts.iter().find(|t| t.id == id).map(|t| {
                if crate::editor::is_sticker(&t.text) {
                    crate::editor::paint_sticker(&inner, &t.text, Rect::from_min_size(r.left_top() + vec2(4.0, 3.0), Vec2::splat(side)));
                    return String::new();
                }
                mark(widgets::Icon::Text);
                t.text.replace('\n', " ")
            }),
            Item::Overlay(id) => self.project.overlays.iter().find(|o| o.clip.id == id).map(|o| {
                // A small picture of the layer at its start.
                let pic = Rect::from_min_size(r.left_top() + vec2(3.0, 3.0), Vec2::splat(side));
                if let Some(tex) = self.thumbs.get(ctx, &o.clip.path, o.clip.start, thumbs::SMALL) {
                    inner.image(tex.id(), pic, crop_uv(tex.size(), pic.size()), Color32::WHITE);
                    text_x = pic.right() + 5.0;
                }
                o.clip.name()
            }),
            Item::Audio(id) => self.project.audio.iter().find(|a| a.id == id).map(|a| {
                // Its waveform behind the name.
                if let Some(peaks) = self.waveforms.get(&a.path) {
                    let source = |x: f32| a.source_time(a.start + (x / self.zoom) as f64);
                    crate::waveform::paint_along(&inner, r.shrink2(vec2(1.0, 3.0)), bounds, &peaks, &source, Color32::from_white_alpha(70), &|t| a.volume * a.sound.gain_at(t));
                }
                crate::editor::paint_beats(&painter.with_clip_rect(r.intersect(bounds)), a, r, |t| r.left() + (t - a.start) as f32 * self.zoom);
                mark(widgets::Icon::Music);
                sound_name(&a.path)
            }),
            Item::Shape(id) => self.project.shape(id).map(|s| {
                let pic = Rect::from_min_size(r.left_top() + vec2(3.0, 3.0), Vec2::splat(side));
                let c = if s.filled { s.fill } else { s.stroke_color };
                crate::editor::paint_shape_icon(&inner, pic, s.kind, Color32::from_rgb(c[0], c[1], c[2]));
                text_x = pic.right() + 5.0;
                t(s.kind.label()).to_owned()
            }),
            Item::Filter(id) => self.project.filter_item(id).map(|f| {
                mark(if f.effect.is_some() { widgets::Icon::Effects } else { widgets::Icon::Filter });
                t(f.label()).to_owned()
            }),
            Item::Clip(_) => None,
        };
        let label = label.unwrap_or_default();
        // Keep the label readable when the item starts off screen.
        let x = text_x.max(bounds.left() + 6.0).min(r.right() - 20.0).max(text_x);
        if widgets::runs_left(&label) {
            widgets::words(&inner, Rect::from_min_max(pos2(x, r.top()), pos2((r.right() - 4.0).max(x + 1.0), r.bottom())), &label, 12.5, Color32::WHITE);
        } else {
            inner.text(pos2(x, r.center().y), Align2::LEFT_CENTER, label, FontId::proportional(12.5), Color32::WHITE);
        }
    }

    /// The keyframe of the selected item at `pos`, for a finger or a mouse
    /// that reaches `reach` points far. `x` tells where a time is.
    pub(crate) fn key_at(&self, pos: Pos2, r: Rect, reach: f32, x: impl Fn(f64) -> f32) -> Option<f64> {
        if (pos.y - r.center().y).abs() > r.height() / 2.0 + 4.0 {
            return None;
        }
        let away = |t: &f64| (x(*t) - pos.x).abs();
        self.key_times(Item::of(self.selection)?).into_iter().filter(|t| away(t) <= reach).min_by(|a, b| away(a).total_cmp(&away(b)))
    }

    fn paint_reorder(&mut self, painter: &egui::Painter, ctx: &egui::Context, g: &Geometry) {
        let Drag::Reorder { id, row_x, target } = self.tl.drag else { return };
        let y = g.video.center().y - TILE / 2.0;
        let mut slot = 0;
        for clip in &self.project.clips {
            if clip.id == id {
                continue;
            }
            if slot == target {
                slot += 1;
            }
            let offset = ctx.animate_value_with_time(Id::NULL.with(("reorder", clip.id)), slot as f32 * (TILE + TILE_GAP), 0.12);
            let tile = Rect::from_min_size(pos2(row_x + offset, y), Vec2::splat(TILE));
            paint_tile(painter, ctx, &mut self.thumbs, clip, tile);
            slot += 1;
        }
        // Where it will land.
        let landing = Rect::from_min_size(pos2(row_x + target as f32 * (TILE + TILE_GAP), y), Vec2::splat(TILE));
        painter.rect_stroke(landing, 8, Stroke::new(1.5, ACCENT.gamma_multiply(0.7)), StrokeKind::Inside);
        // The picked up clip follows the finger.
        if let Some(clip) = self.project.clip(id).cloned() {
            let center = pos2(self.tl.pointer.x, g.video.center().y - 4.0);
            let tile = Rect::from_center_size(center, Vec2::splat(TILE * 1.12));
            painter.rect_filled(tile.translate(vec2(0.0, 4.0)).expand(2.0), 10, Color32::from_black_alpha(120));
            paint_tile(painter, ctx, &mut self.thumbs, &clip, tile);
            painter.rect_stroke(tile, 8, Stroke::new(2.5, ACCENT), StrokeKind::Outside);
        }
    }

    /// Shows a one time hint about picking clips up.
    fn tip_once(&mut self) {
        if !self.prefs.tip_shown {
            self.prefs.tip_shown = true;
            self.save_prefs();
            self.tip = Some("Tip: press and hold a clip to drag it to a new place".into());
        }
    }
}

/// The waveform to draw under a clip: its own sound, when it has one that
/// is heard.
pub(crate) fn clip_peaks(waveforms: &mut Waveforms, clip: &Clip) -> Option<std::sync::Arc<Peaks>> {
    (clip.kind == ClipKind::Video && clip.has_audio && !clip.detached).then(|| waveforms.get(&clip.path)).flatten()
}

/// A sound is called what its file is, without the ending.
pub(crate) fn sound_name(path: &std::path::Path) -> String {
    let name = file_name(path);
    match name.rsplit_once('.') {
        Some((stem, end)) if !stem.is_empty() && end.len() <= 4 => stem.to_owned(),
        _ => name,
    }
}

pub(crate) fn file_name(path: &std::path::Path) -> String {
    let name = editor_core::media::display_name(path);
    // Texts read aloud have a number after what they say.
    match name.rsplit_once(" (") {
        Some((said, end)) if crate::editor::is_reading(end) => said.to_owned(),
        _ => name,
    }
}

/// A main track clip: a strip of pictures from along the clip, its length,
/// and its speed when changed.
pub(crate) fn paint_clip(painter: &egui::Painter, ctx: &egui::Context, thumbs: &mut Thumbs, clip: &Clip, r: Rect, bounds: Rect, zoom: f32, peaks: Option<&Peaks>) {
    let inner = r.shrink2(vec2(1.0, 0.0));
    painter.rect_filled(inner, 6, Color32::from_rgb(52, 56, 66));
    let visible = inner.intersect(bounds);
    if visible.width() > 0.0 {
        let strip = painter.with_clip_rect(visible);
        let aspect = (clip.src_width.max(1) as f32 / clip.src_height.max(1) as f32).clamp(0.5, 2.0);
        let tile_w = (inner.height() * aspect).max(16.0);
        let first = ((visible.left() - inner.left()) / tile_w).floor().max(0.0) as i64;
        let last = ((visible.right() - inner.left()) / tile_w).ceil() as i64;
        for k in first..last {
            let tile = Rect::from_min_size(pos2(inner.left() + k as f32 * tile_w, inner.top()), vec2(tile_w, inner.height()));
            let t = if clip.kind == ClipKind::Image {
                0.0
            } else {
                // Pictures sit on a grid of source times, so cutting or
                // zooming finds them already made.
                let mid = clip.source_at(((k as f32 + 0.5) * tile_w / zoom) as f64);
                let spacing = quantum((tile_w / zoom) as f64 * clip.pace().at(mid));
                ((mid / spacing).floor() * spacing).clamp(0.0, (clip.src_duration - 0.1).max(0.0))
            };
            if let Some(tex) = thumbs.get(ctx, &clip.path, t, thumbs::SMALL) {
                strip.image(tex.id(), tile, crop_uv(tex.size(), tile.size()), Color32::WHITE);
            }
        }
    }
    // The clip's sound along its bottom edge.
    if let Some(peaks) = peaks.filter(|_| inner.height() >= 40.0) {
        let strip = Rect::from_min_max(pos2(inner.left(), inner.bottom() - 16.0), inner.right_bottom());
        painter.with_clip_rect(strip.intersect(bounds)).rect_filled(strip, 0, Color32::from_black_alpha(120));
        let source = |x: f32| clip.source_at((x / zoom) as f64);
        crate::waveform::paint_along(&painter.with_clip_rect(strip.intersect(bounds)), strip.shrink2(vec2(0.0, 1.0)), bounds, peaks, &source, AUDIO_COLOR, &|t| clip.volume * clip.sound.gain_at(t));
    }
    painter.rect_stroke(inner, 6, Stroke::new(1.0, Color32::from_black_alpha(160)), StrokeKind::Inside);
    let label = format!(
        "{}{}{}{}",
        widgets::seconds(clip.duration()),
        if clip.forward.is_some() { format!("  {}", t("backwards")) } else { String::new() },
        match (clip.curve.is_empty(), clip.speed == 1.0) {
            (false, _) => format!("  {}", t("curve")),
            (true, false) => format!("  {}", widgets::times(clip.speed)),
            _ => String::new(),
        },
        if clip.detached { format!("  · {}", t("sound moved")) } else if clip.has_audio && clip.volume == 0.0 { format!("  · {}", t("muted")) } else { String::new() }
    );
    let labels = painter.with_clip_rect(inner.intersect(bounds));
    let lift = if peaks.is_some() && inner.height() >= 40.0 { 16.0 } else { 0.0 };
    let pos = pos2(inner.left().max(bounds.left()) + 5.0, inner.bottom() - 4.0 - lift);
    labels.text(pos + Vec2::splat(1.0), Align2::LEFT_BOTTOM, &label, FontId::proportional(10.5), Color32::BLACK);
    labels.text(pos, Align2::LEFT_BOTTOM, &label, FontId::proportional(10.5), Color32::WHITE);
}

/// A clip as a square while clips are reordered.
fn paint_tile(painter: &egui::Painter, ctx: &egui::Context, thumbs: &mut Thumbs, clip: &Clip, tile: Rect) {
    painter.rect_filled(tile, 8, Color32::from_rgb(52, 56, 66));
    if let Some(tex) = thumbs.get(ctx, &clip.path, if clip.kind == ClipKind::Image { 0.0 } else { clip.start }, thumbs::SMALL) {
        widgets::rounded_image(painter, tex, tile, 8);
    }
    let label = widgets::seconds(clip.duration());
    let pos = tile.left_bottom() + vec2(4.0, -3.0);
    painter.text(pos + Vec2::splat(1.0), Align2::LEFT_BOTTOM, &label, FontId::proportional(10.0), Color32::BLACK);
    painter.text(pos, Align2::LEFT_BOTTOM, &label, FontId::proportional(10.0), Color32::WHITE);
}

/// The button on a cut: plain when there is no transition, filled when
/// there is one.
pub(crate) fn paint_junction(painter: &egui::Painter, c: Pos2, has_transition: bool) {
    let r = Rect::from_center_size(c, Vec2::splat(22.0));
    let (fill, ink) = if has_transition { (ACCENT, Color32::BLACK) } else { (Color32::WHITE, Color32::from_rgb(40, 42, 50)) };
    painter.rect_filled(r.expand(1.5), 6, Color32::from_black_alpha(120));
    painter.rect_filled(r, 5, fill);
    // Two triangles meeting in the middle: one clip into the next.
    let (dx, dy) = (5.5, 5.0);
    painter.add(egui::Shape::convex_polygon(vec![c + vec2(-dx, -dy), c + vec2(0.0, 0.0), c + vec2(-dx, dy)], ink, Stroke::NONE));
    painter.add(egui::Shape::convex_polygon(vec![c + vec2(dx, -dy), c + vec2(dx, dy), c + vec2(0.0, 0.0)], ink, Stroke::NONE));
}

/// The frame of the selected item with its trim handles, which stand
/// outside it so they never cover it.
fn paint_grips(painter: &egui::Painter, r: Rect, color: Color32) {
    painter.rect_stroke(r, 0, Stroke::new(2.0, color), StrokeKind::Outside);
    for (side, x) in [(-1.0, r.left()), (1.0, r.right())] {
        let grip = Rect::from_x_y_ranges(x.min(x + side * HANDLE_W)..=x.max(x + side * HANDLE_W), r.top() - 2.0..=r.bottom() + 2.0);
        let round = if side < 0.0 { egui::CornerRadius { nw: 8, sw: 8, ne: 0, se: 0 } } else { egui::CornerRadius { ne: 8, se: 8, nw: 0, sw: 0 } };
        painter.rect_filled(grip, round, color);
        let c = grip.center();
        let half = (r.height() * 0.18).clamp(5.0, 9.0);
        painter.line_segment([c - vec2(0.0, half), c + vec2(0.0, half)], Stroke::new(2.5, widgets::BG));
    }
}

pub(crate) fn paint_selection(painter: &egui::Painter, r: Rect, color: Color32) {
    painter.rect_stroke(r, 6, Stroke::new(2.5, color), StrokeKind::Inside);
    // Grab handles on both edges.
    for x in [r.left(), r.right()] {
        let handle = Rect::from_center_size(pos2(x, r.center().y), vec2(8.0, (r.height() * 0.6).max(14.0)));
        painter.rect_filled(handle, 4, Color32::WHITE);
        painter.rect_stroke(handle, 4, Stroke::new(1.0, Color32::from_black_alpha(140)), StrokeKind::Outside);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlapping_items_get_their_own_lanes() {
        // Placed in order of start time, each on the first lane free then.
        let (lanes, count) = pack(&[(0.0, 4.0), (2.0, 5.0), (4.0, 6.0), (1.0, 3.0), (5.0, 7.0)]);
        assert_eq!(count, 3);
        assert_eq!(lanes, vec![0, 2, 0, 1, 1]);
        assert_eq!(pack(&[]), (vec![], 1));
        // Touching ends share a lane.
        assert_eq!(pack(&[(0.0, 1.0), (1.0, 2.0)]).1, 1);
    }

    /// On every screen and with any number of lanes the picture keeps most of
    /// the room, a finger can hit the rows, and what does not fit scrolls.
    #[test]
    fn rows_fit_their_room() {
        for room in [120.0, 190.0, 300.0, 430.0, 560.0, 750.0, 1100.0] {
            for count in 0..12 {
                let own = Rows::fit(count, room, None);
                let height = |r: Rows| r.height() + if r.map { MAP_H } else { 0.0 };
                let all = count as f32 * own.pitch();
                assert!(height(own) <= room * SHARE + 1.0 || room < 280.0, "{count} lanes in {room}: {own:?}");
                assert!(own.video >= 44.0 && own.lane >= 30.0 && own.lanes >= 0.0 && own.lanes <= all + 0.1, "{count} lanes in {room}: {own:?}");
                if room >= 560.0 {
                    assert!(own.pitch() >= widgets::FINGER - 0.1, "{count} lanes in {room}: {own:?}");
                    assert!(own.lanes >= all.min(own.pitch() * 1.5) - 0.1, "{count} lanes in {room}: {own:?}");
                }
                // More room is used, and never more than was asked for.
                let more = Rows::fit(count, room, Some(0.7));
                assert!(height(more) + 0.1 >= height(own).min(room * 0.7), "{count} lanes in {room}: {own:?} {more:?}");
                assert!(height(more) <= room * 0.7 + 1.0 || room < 280.0, "{count} lanes in {room}: {more:?}");
            }
        }
    }

    #[test]
    fn ruler_numbers_have_room() {
        for zoom in [0.5, 2.0, 8.0, 33.0, 60.0, 200.0, 600.0] {
            let (step, parts) = ruler_step(zoom);
            assert!(step as f32 * zoom >= 60.0, "{zoom}: {step}");
            assert!(step as f32 * zoom / parts as f32 >= 12.0, "{zoom}: {step} in {parts}");
        }
    }

    #[test]
    fn snapping_and_filmstrip_spacing() {
        assert_eq!(nearest(2.04, &[0.0, 2.0, 2.1], 0.05), Some(2.0));
        assert_eq!(nearest(2.07, &[0.0, 2.0, 2.1], 0.05), Some(2.1));
        assert_eq!(nearest(5.0, &[0.0, 2.0], 0.5), None);
        assert_eq!(quantum(0.1), 0.25);
        assert_eq!(quantum(0.3), 0.5);
        assert_eq!(quantum(3.0), 4.0);
        // Zooming in or out keeps pictures on a shared grid.
        for s in [0.3, 0.6, 1.1, 5.0] {
            assert_eq!((quantum(s) / 0.25).fract(), 0.0);
        }
    }

    #[test]
    fn crop_keeps_the_middle() {
        let wide = crop_uv([200, 100], vec2(50.0, 50.0));
        assert!((wide.min.x - 0.25).abs() < 1e-6 && (wide.max.x - 0.75).abs() < 1e-6 && wide.min.y == 0.0);
        let tall = crop_uv([100, 200], vec2(50.0, 50.0));
        assert!((tall.min.y - 0.25).abs() < 1e-6 && tall.min.x == 0.0);
    }
}
