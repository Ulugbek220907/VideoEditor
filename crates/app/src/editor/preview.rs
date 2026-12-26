//! The picture, and handling what is on it with fingers or the mouse:
//! moving, sizing and turning clips, texts and shapes, moving a mask,
//! cropping, and picking the colour to remove.

use super::{Editor, Selection, Sheet};
use crate::lang::t;
use crate::platform::haptic;
use crate::timeline::Item;
use crate::widgets::{Hint, self, strong, Icon, ACCENT, BG, DIM, ON_ACCENT, TEXT, WARN};
use editor_core::compose::{clip_quad, cover_scale, covers_frame, shape_quad};
use editor_core::text::text_quad;
use editor_core::{Clip, Crop, Fit, Overlay, ShapeItem, TextOverlay, Transform};
use egui::{pos2, vec2, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};

/// Where something on the picture is (its centre, as fractions of the
/// frame), how big it is (a clip's scale, a text's size, a shape's width and
/// height) and how it is turned.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Placement {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    rotation: f32,
}

impl Placement {
    fn sized(mut self, k: f32, least: f32, most: f32) -> Placement {
        // One factor for both sides, so the shape stays.
        let k = k.clamp(least / self.w.min(self.h).max(1e-4), (most / self.w.max(self.h).max(1e-4)).max(1e-4));
        self.w *= k;
        self.h *= k;
        self
    }

    fn turned(mut self, degrees: f32) -> Placement {
        self.rotation = (self.rotation + degrees + 180.0).rem_euclid(360.0) - 180.0;
        self
    }
}

/// What a drag on the preview is doing.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum PreviewDrag {
    None,
    Move(Item),
    /// A handle: sizes and turns something about its centre on screen, from
    /// how it was when the finger was `dist0` away at `angle0` degrees.
    Grip { item: Item, center: Pos2, dist0: f32, angle0: f32, from: Placement, sizes: bool, turns: bool },
    /// Moving the mask of a picture (while its settings are open).
    Mask(u64),
    /// An edge or corner of the crop (or, with 0 and 0, all of it), from how
    /// it was when the finger was at `at`.
    Crop { x: i8, y: i8, from: Crop, at: Pos2 },
}

/// What the preview asks the editor to do.
pub(super) enum PreviewAsk {
    Nothing,
    AddMedia,
}

/// The buttons at the corners of what is selected (phones).
#[derive(Clone, Copy, PartialEq, Debug)]
enum Corner {
    Delete,
    Edit,
    Duplicate,
    Grip,
}

/// The outline of a picture's mask on screen, given the picture's screen
/// corners `q` (top-left, top-right, bottom-right, bottom-left).
fn mask_outline(clip: &Clip, q: &[Pos2; 4]) -> Vec<Vec<Pos2>> {
    let Some(m) = clip.mask else { return Vec::new() };
    let (sw, sh) = clip.shown_size();
    let short = sw.min(sh);
    let (cx, cy) = (sw * (0.5 + m.x), sh * (0.5 + m.y));
    let (hw, hh) = (m.w * short / 2.0, m.h * short / 2.0);
    let (sin, cos) = m.rotation.to_radians().sin_cos();
    let mirror = clip.xform.mirror;
    // A point of the mask's own axes, to the screen.
    let at = |x: f32, y: f32| {
        let (px, py) = (cx + x * cos - y * sin, cy + x * sin + y * cos);
        let (u, v) = (px / sw, py / sh);
        let u = if mirror { 1.0 - u } else { u };
        q[0] + (q[1] - q[0]) * u + (q[3] - q[0]) * v
    };
    let long = (sw * sw + sh * sh).sqrt();
    match m.shape {
        editor_core::MaskShape::Circle => vec![(0..=48).map(|k| {
            let a = k as f32 / 48.0 * std::f32::consts::TAU;
            at(a.cos() * hw, a.sin() * hh)
        }).collect()],
        editor_core::MaskShape::Linear => vec![vec![at(-long, 0.0), at(long, 0.0)]],
        editor_core::MaskShape::Band => vec![vec![at(-long, -hh), at(long, -hh)], vec![at(-long, hh), at(long, hh)]],
        _ => vec![vec![at(-hw, -hh), at(hw, -hh), at(hw, hh), at(-hw, hh), at(-hw, -hh)]],
    }
}

/// How close (points) the pointer must be to a handle to grab it.
const HANDLE_REACH: f32 = 14.0;
/// The same for a finger.
const TOUCH_REACH: f32 = 24.0;
/// How far the rotation handle sits below a picture, in points.
const ROTATE_OFFSET: f32 = 28.0;

/// Where the rotation handle of a picture with screen corners `q` (top-left,
/// top-right, bottom-right, bottom-left) is, and the middle of the edge it
/// hangs from: under the picture, or above it (or just inside it) when that
/// would leave the visible area `bounds`.
fn rotate_handle(q: &[Pos2; 4], bounds: Rect) -> (Pos2, Pos2) {
    let bottom = q[2] + (q[3] - q[2]) * 0.5;
    let top = q[0] + (q[1] - q[0]) * 0.5;
    let down = (bottom - top).normalized();
    let down = if down.is_finite() { down } else { vec2(0.0, 1.0) };
    let room = bounds.shrink(12.0);
    [(bottom + down * ROTATE_OFFSET, bottom), (top - down * ROTATE_OFFSET, top)]
        .into_iter()
        .find(|(knob, _)| room.contains(*knob))
        .unwrap_or((bottom - down * ROTATE_OFFSET, bottom))
}

/// Angle of `v` in degrees, clockwise on screen.
fn angle_of(v: Vec2) -> f32 {
    v.y.atan2(v.x).to_degrees()
}

/// Moves `v` onto the nearest of `lines` when it is close enough.
fn snap_to(v: f32, lines: &[f32]) -> f32 {
    lines.iter().copied().find(|l| (v - l).abs() < 0.015).unwrap_or(v)
}

/// Offsets from the frame centre a picture's centre snaps to: the middle,
/// plus the thirds lines when the grid is on.
fn offset_lines(grid: bool) -> &'static [f32] {
    if grid {
        &[0.0, -1.0 / 6.0, 1.0 / 6.0]
    } else {
        &[0.0]
    }
}

/// How close (as a fraction of the frame) a picture must come to a line to
/// snap onto it.
const SNAP_REACH: f32 = 0.02;

/// Pulls a hand-placed picture onto the obvious positions: upright, original
/// size, grid lines, and edges flush with the frame's edges (so no black
/// line is left along them). `half` gives the picture's half width and
/// height, as fractions of the frame, for a placement. Also returns which
/// frame edges (left, right, top, bottom) the picture was snapped to.
fn snap(raw: Transform, grid: bool, half: impl Fn(&Transform) -> (f32, f32)) -> (Transform, [bool; 4]) {
    let mut t = raw;
    if (t.scale - 1.0).abs() < 0.03 {
        t.scale = 1.0;
    }
    let quarter = (t.rotation / 90.0).round() * 90.0;
    if (t.rotation - quarter).abs() < 3.0 {
        t.rotation = quarter;
    }
    let mut edges = [false; 4];
    // Edges are only straight against the frame when the picture is upright
    // or on its side.
    let (hw, hh) = if t.rotation % 90.0 == 0.0 { half(&t) } else { (f32::NAN, f32::NAN) };
    let mut axis = |v: f32, h: f32, first_edge: usize| -> f32 {
        let mut targets: Vec<(f32, Option<usize>)> = offset_lines(grid).iter().map(|l| (*l, None)).collect();
        if h.is_finite() {
            targets.push((h - 0.5, Some(first_edge)));
            targets.push((0.5 - h, Some(first_edge + 1)));
        }
        let best = targets.into_iter().filter(|(l, _)| (v - l).abs() < SNAP_REACH).min_by(|a, b| (v - a.0).abs().total_cmp(&(v - b.0).abs()));
        match best {
            Some((line, edge)) => {
                if let Some(e) = edge {
                    edges[e] = true;
                }
                line
            }
            None => v,
        }
    };
    t.x = axis(t.x, hw, 0);
    t.y = axis(t.y, hh, 2);
    (t, edges)
}

/// The part of the segment `a`..`b` (as parameters 0..1) inside the convex
/// quadrilateral `q`, if any.
fn inside_part(a: Pos2, b: Pos2, q: &[Pos2; 4]) -> Option<(f32, f32)> {
    let d = b - a;
    let area: f32 = (0..4).map(|i| q[i].x * q[(i + 1) % 4].y - q[(i + 1) % 4].x * q[i].y).sum();
    let sign = if area >= 0.0 { 1.0 } else { -1.0 };
    let (mut t0, mut t1) = (0.0f32, 1.0f32);
    for i in 0..4 {
        let (p, e) = (q[i], q[(i + 1) % 4] - q[i]);
        let c0 = (e.x * (a.y - p.y) - e.y * (a.x - p.x)) * sign;
        let c1 = (e.x * d.y - e.y * d.x) * sign;
        if c1.abs() < 1e-9 {
            if c0 < 0.0 {
                return None;
            }
            continue;
        }
        let t = -c0 / c1;
        if c1 > 0.0 {
            t0 = t0.max(t);
        } else {
            t1 = t1.min(t);
        }
        if t0 >= t1 {
            return None;
        }
    }
    Some((t0, t1))
}

/// Diagonal stripes over the parts of `frame` that the picture `q` leaves
/// empty.
fn hatch_outside(painter: &egui::Painter, frame: Rect, q: &[Pos2; 4], stroke: Stroke) {
    let h = frame.height();
    let mut x = frame.left() - h;
    while x < frame.right() {
        let (a, b) = (pos2(x, frame.bottom()), pos2(x + h, frame.top()));
        // The stretch of this line inside the frame.
        let (lo, hi) = (((frame.left() - x) / h).max(0.0), ((frame.right() - x) / h).min(1.0));
        let at = |t: f32| a + (b - a) * t;
        let draw = |from: f32, to: f32| {
            if to > from {
                painter.line_segment([at(from), at(to)], stroke);
            }
        };
        match inside_part(a, b, q) {
            Some((u0, u1)) => {
                draw(lo, u0.min(hi));
                draw(u1.max(lo), hi);
            }
            None => draw(lo, hi),
        }
        x += 10.0;
    }
}

/// Whether `p` lies inside the convex quadrilateral `q`.
pub(super) fn in_quad(q: &[Pos2; 4], p: Pos2) -> bool {
    let side = |a: Pos2, b: Pos2| (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x);
    let s: Vec<f32> = (0..4).map(|i| side(q[i], q[(i + 1) % 4])).collect();
    s.iter().all(|v| *v >= 0.0) || s.iter().all(|v| *v <= 0.0)
}

/// Around the preview frame; lighter than black so the frame's edges show.
const BACKDROP: Color32 = Color32::from_rgb(29, 31, 37);

/// The middle of a quadrilateral.
fn middle(q: &[Pos2; 4]) -> Pos2 {
    q[0] + (q[2] - q[0]) * 0.5
}

/// A round button on the picture.
fn round_button(p: &egui::Painter, c: Pos2, icon: Icon, fill: Color32, ink: Color32) {
    p.circle_filled(c + vec2(0.0, 1.0), 13.5, Color32::from_black_alpha(90));
    p.circle_filled(c, 13.0, fill);
    icon.paint_sized(p, c, ink, 0.68);
}

impl Editor {
    fn placement(&self, item: Item) -> Option<Placement> {
        let p = &self.project;
        match item {
            Item::Clip(id) | Item::Overlay(id) => {
                p.any_clip(id).map(|c| Placement { x: 0.5 + c.xform.x, y: 0.5 + c.xform.y, w: c.xform.scale, h: c.xform.scale, rotation: c.xform.rotation })
            }
            Item::Text(id) => p.texts.iter().find(|t| t.id == id).map(|t| Placement { x: t.x, y: t.y, w: t.size, h: t.size, rotation: t.rotation }),
            Item::Shape(id) => p.shape(id).map(|s| Placement { x: s.x, y: s.y, w: s.w, h: s.h, rotation: s.rotation }),
            _ => None,
        }
    }

    /// Puts something at `raw`, pulled onto lines and round values nearby.
    /// Returns which lines it was pulled onto, to feel and to draw.
    fn place(&mut self, item: Item, raw: Placement) -> u32 {
        let (out_w, out_h) = self.project.settings.size();
        let (fw, fh) = (out_w as f32, out_h as f32);
        let grid = self.grid;
        let lines: &[f32] = if grid { &[0.5, 1.0 / 3.0, 2.0 / 3.0] } else { &[0.5] };
        let quarter = (raw.rotation / 90.0).round() * 90.0;
        let rotation = if (raw.rotation - quarter).abs() < 3.0 { quarter } else { raw.rotation };
        let (x, y) = (snap_to(raw.x, lines), snap_to(raw.y, lines));
        let on = |v: f32| lines.contains(&v) as u32;
        let mut pulled = on(x) | on(y) << 1 | ((rotation == quarter && raw.rotation != rotation) as u32) << 2;
        match item {
            Item::Clip(id) | Item::Overlay(id) => {
                let Some(c) = self.project.any_clip_mut(id) else { return 0 };
                let shape = c.clone();
                let half = |t: &Transform| {
                    let q = clip_quad(&Clip { xform: Transform { x: 0.0, y: 0.0, ..*t }, ..shape.clone() }, fw, fh);
                    let span = |k: usize, size: f32| q.iter().map(|p| p[k]).fold(f32::MIN, f32::max) / size - 0.5;
                    (span(0, fw), span(1, fh))
                };
                let raw = Transform { x: raw.x - 0.5, y: raw.y - 0.5, scale: raw.w, rotation: raw.rotation, mirror: c.xform.mirror };
                let (t, edges) = snap(raw, grid, half);
                c.xform = t;
                self.edge_snap = edges;
                pulled = on(0.5 + t.x) | on(0.5 + t.y) << 1 | ((t.rotation != raw.rotation) as u32) << 2 | ((t.scale != raw.scale) as u32) << 3;
                for (k, e) in edges.into_iter().enumerate() {
                    pulled |= (e as u32) << (4 + k);
                }
            }
            Item::Text(id) => {
                if let Some(t) = self.project.text_mut(id) {
                    (t.x, t.y, t.size, t.rotation) = (x, y, raw.w, rotation);
                }
            }
            Item::Shape(id) => {
                if let Some(s) = self.project.shape_mut(id) {
                    (s.x, s.y, s.w, s.h, s.rotation) = (x, y, raw.w, raw.h, rotation);
                }
            }
            _ => {}
        }
        pulled
    }

    /// The corners of something on the picture, on screen, while it shows.
    pub(super) fn quad_of(&self, item: Item, rect: Rect) -> Option<[Pos2; 4]> {
        let p = &self.project;
        let t = self.time;
        let on = |start: f64, length: f64| t >= start && t < start + length;
        let (w, h) = (rect.width(), rect.height());
        let q = match item {
            Item::Clip(id) => clip_quad(p.clip(id).filter(|_| p.clip_at(t).is_some_and(|i| p.clips[i].id == id))?, w, h),
            Item::Overlay(id) => clip_quad(p.overlay(id).filter(|o| on(o.start, o.clip.duration())).map(|o| &o.clip)?, w, h),
            Item::Text(id) => text_quad(p.texts.iter().find(|x| x.id == id && on(x.start, x.duration))?, w.round() as u32, h.round() as u32),
            Item::Shape(id) => shape_quad(p.shape(id).filter(|s| on(s.start, s.duration))?, w, h),
            _ => return None,
        };
        let q = q.map(|c| rect.min + vec2(c[0], c[1]));
        // Room around the letters, so the outline does not touch them.
        Some(if matches!(item, Item::Text(_)) { grown(q, 7.0) } else { q })
    }

    /// The topmost thing at `pos`: texts are over shapes, shapes over layers.
    fn item_at(&self, pos: Pos2, rect: Rect) -> Option<Item> {
        let p = &self.project;
        let texts = p.texts.iter().rev().map(|t: &TextOverlay| Item::Text(t.id));
        let shapes = p.shapes.iter().rev().map(|s: &ShapeItem| Item::Shape(s.id));
        let layers = p.overlay_order().into_iter().rev().map(|i| &p.overlays[i]).map(|o: &Overlay| Item::Overlay(o.clip.id));
        texts.chain(shapes).chain(layers).find(|i| self.quad_of(*i, rect).is_some_and(|q| in_quad(&q, pos)))
    }

    pub(super) fn preview_ui(&mut self, ui: &mut Ui) -> PreviewAsk {
        let full = ui.available_rect_before_wrap();
        let wide = self.wide;
        // A grey backdrop, so the frame's black edges stand out from it.
        ui.painter().rect_filled(full.expand2(vec2(12.0, 4.0)), 0, if wide { BACKDROP } else { BG });
        let avail = full.shrink(if wide { 6.0 } else { 2.0 });
        let aspect = self.project.settings.aspect();
        let size = if avail.width() / avail.height().max(1.0) > aspect {
            vec2(avail.height() * aspect, avail.height())
        } else {
            vec2(avail.width(), avail.width() / aspect)
        };
        let rect = Rect::from_center_size(avail.center(), size);
        #[cfg(test)]
        {
            self.picture = rect;
        }
        let resp = ui.interact(full, ui.scope_id().with("preview"), Sense::click_and_drag());
        let painter = ui.painter().with_clip_rect(rect);
        painter.rect_filled(rect, 0, Color32::BLACK);
        let empty = self.project.duration() <= 0.0;
        if let Some(tex) = self.preview.as_ref().filter(|_| !empty) {
            painter.image(tex.id(), rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        }
        if let Some(e) = &self.preview_error {
            let galley = painter.layout(e.clone(), FontId::proportional(12.0), widgets::DANGER, rect.width() - 16.0);
            painter.galley(rect.left_bottom() + vec2(8.0, -galley.size().y - 8.0), galley, widgets::DANGER);
        }
        if empty {
            return self.empty_preview(ui, rect);
        }
        if let (Sheet::Crop, Selection::Clip(id) | Selection::Overlay(id)) = (self.sheet, self.selection) {
            self.crop_on_picture(ui, rect, &resp, id);
            return PreviewAsk::Nothing;
        }
        if self.marks_target() {
            self.mark_on_picture(ui, rect, &resp);
            return PreviewAsk::Nothing;
        }
        if self.sheet == Sheet::Split && self.split_on_picture(ui, rect, &resp) {
            return PreviewAsk::Nothing;
        }

        // Everything on the picture can be handled right there: drag to move
        // it, pinch to size it, twist to turn it.
        let selected = Item::of(self.selection);
        let quad = selected.and_then(|i| self.quad_of(i, rect));
        let shown = selected.filter(|_| quad.is_some());
        let shown_clip = match shown {
            Some(Item::Clip(id) | Item::Overlay(id)) => Some(id),
            _ => None,
        };
        // While the mask settings are open, dragging the picture moves the mask.
        let masking = self.sheet == Sheet::Mask && shown_clip.is_some_and(|id| self.project.any_clip(id).is_some_and(|c| c.mask.is_some()));
        let reach = if wide { HANDLE_REACH } else { TOUCH_REACH };
        let handles_on = !masking && !self.picking_key && !self.playing;
        // Phones: buttons at the corners. What does not fit on screen stays
        // at its edge.
        let main = matches!(shown, Some(Item::Clip(_)));
        let corners: Vec<(Corner, Pos2)> = match quad.filter(|_| !wide && !main && handles_on) {
            Some(q) => {
                let room = full.shrink(14.0);
                let mut list = vec![(Corner::Delete, widgets::nearest(room, q[0])), (Corner::Duplicate, widgets::nearest(room, q[3])), (Corner::Grip, widgets::nearest(room, q[2]))];
                if matches!(shown, Some(Item::Text(_) | Item::Shape(_))) && !self.is_sticker_selected() {
                    list.push((Corner::Edit, widgets::nearest(room, q[1])));
                }
                list
            }
            None => Vec::new(),
        };
        let corner_at = |pos: Pos2| {
            corners.iter().map(|(c, at)| (*c, (*at - pos).length())).filter(|(_, d)| *d <= reach).min_by(|a, b| a.1.total_cmp(&b.1)).map(|(c, _)| c)
        };
        let handle_at = |pos: Pos2| -> Option<PreviewDrag> {
            let (item, q) = (shown?, quad?);
            if !handles_on {
                return None;
            }
            let from = self.placement(item)?;
            let center = middle(&q);
            let grip = |sizes, turns| PreviewDrag::Grip { item, center, dist0: (pos - center).length().max(8.0), angle0: angle_of(pos - center), from, sizes, turns };
            if !wide && !main {
                return (corner_at(pos) == Some(Corner::Grip)).then(|| grip(true, true));
            }
            if q.iter().any(|corner| (*corner - pos).length() <= reach) {
                return Some(grip(true, false));
            }
            (wide && (rotate_handle(&q, full).0 - pos).length() <= reach).then(|| grip(false, true))
        };
        let press = ui.input(|i| i.pointer.press_origin());
        let hover = ui.input(|i| i.pointer.hover_pos()).filter(|p| full.contains(*p));
        let hover_handle = hover.and_then(&handle_at);
        if resp.drag_started() && !self.picking_key {
            let inside = press.is_some_and(|p| rect.contains(p) || quad.is_some_and(|q| in_quad(&q, p)));
            let on = press.and_then(|p| self.item_at(p, rect));
            // What is selected is moved even from under something else.
            let own = shown.filter(|_| !main && press.zip(quad).is_some_and(|(p, q)| in_quad(&q, p)));
            self.preview_drag = match (press.and_then(&handle_at), shown_clip) {
                (Some(h), _) => h,
                (None, Some(id)) if masking && inside => PreviewDrag::Mask(id),
                _ => match own.or(on).or(shown.filter(|_| main && inside)) {
                    Some(item) => PreviewDrag::Move(item),
                    None => PreviewDrag::None,
                },
            };
            if let PreviewDrag::Move(item) = self.preview_drag {
                self.playing = false;
                if Some(item) != selected {
                    self.select(item.selection());
                }
            }
        }
        // Pointer feedback for the handles.
        if self.preview_drag == PreviewDrag::None {
            if let Some(h) = hover_handle {
                let turns = matches!(h, PreviewDrag::Grip { sizes: false, .. });
                ui.ctx().set_cursor_icon(if turns { egui::CursorIcon::Alias } else { egui::CursorIcon::ResizeNwSe });
            } else if hover.zip(quad).is_some_and(|(p, q)| in_quad(&q, p)) {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Move);
            }
        } else {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        }
        let pointer = ui.input(|i| i.pointer.interact_pos());
        let over = resp.hovered() || resp.dragged();
        let zoom = if over { ui.input(|i| i.zoom_delta()) } else { 1.0 };
        // Of two fingers, the middle between them moves things. The pointer is
        // only the first one, which also goes its own way to size and turn.
        let two = if over { ui.input(|i| i.multi_touch()) } else { None };
        let twist = two.map_or(0.0, |m| m.rotation_delta.to_degrees());
        let way = match two {
            Some(m) => m.translation_delta,
            None if resp.dragged() => resp.drag_delta(),
            None => Vec2::ZERO,
        };
        let moved = way / rect.size();

        let mut gesture = false;
        let mut pulled = 0;
        if let (PreviewDrag::Mask(id), true) = (self.preview_drag, masking) {
            gesture = true;
            self.move_mask(id, quad, way, zoom, twist);
        } else if masking && (zoom != 1.0 || two.is_some()) {
            if let Some(id) = shown_clip {
                gesture = true;
                self.move_mask(id, quad, if two.is_some() { way } else { Vec2::ZERO }, zoom, twist);
            }
        } else if let Some((item, now)) = Item::of(self.selection).and_then(|i| self.placement(i).map(|p| (i, p))) {
            let (dragging, grip) = match self.preview_drag {
                PreviewDrag::Move(i) => (i == item, None),
                PreviewDrag::Grip { item: i, center, dist0, angle0, from, sizes, turns } if i == item => (false, Some((center, dist0, angle0, from, sizes, turns))),
                _ => (false, None),
            };
            if !self.picking_key && (dragging || grip.is_some() || ((zoom != 1.0 || two.is_some()) && shown.is_some())) {
                gesture = true;
                let (least, most) = match item {
                    Item::Text(_) => (0.015, 0.5),
                    Item::Shape(_) => (0.01, 4.0),
                    _ => (0.05, 10.0),
                };
                let mut raw = self.raw_place.unwrap_or(now);
                if dragging || (two.is_some() && grip.is_none()) {
                    let room = if matches!(item, Item::Clip(_) | Item::Overlay(_)) { 1.5 } else { 0.6 };
                    raw.x = (raw.x + moved.x).clamp(0.5 - room, 0.5 + room);
                    raw.y = (raw.y + moved.y).clamp(0.5 - room, 0.5 + room);
                }
                if let (Some((center, dist0, angle0, from, sizes, turns)), Some(p)) = (grip, pointer) {
                    if sizes {
                        let to = from.sized((p - center).length() / dist0, least, most);
                        (raw.w, raw.h) = (to.w, to.h);
                    }
                    if turns {
                        raw.rotation = from.turned(angle_of(p - center) - angle0).rotation;
                    }
                }
                raw = raw.sized(zoom, least, most).turned(twist);
                self.raw_place = Some(raw);
                pulled = self.place(item, raw);
            }
        }
        if !gesture {
            self.edge_snap = [false; 4];
        }
        // Felt once, when something new locks on.
        if pulled & !self.pulled != 0 {
            haptic();
        }
        self.pulled = pulled;

        self.paint_way(&painter, rect);
        let asked = self.paint_handles(ui, full, rect, gesture, masking, handles_on, &corners);
        if !ui.input(|i| i.pointer.any_down()) {
            self.raw_place = None;
        }
        if resp.drag_stopped() {
            self.preview_drag = PreviewDrag::None;
        }
        if asked {
            // A button over the picture took this tap.
            return PreviewAsk::Nothing;
        }
        if resp.clicked() {
            let Some(tap) = resp.interact_pointer_pos() else { return PreviewAsk::Nothing };
            if self.picking_key {
                self.pick_key(tap, rect);
            } else if let Some(corner) = corner_at(tap).filter(|c| *c != Corner::Grip) {
                let ctx = ui.ctx().clone();
                match corner {
                    Corner::Delete => self.delete_selection(),
                    Corner::Duplicate => self.duplicate_beside(),
                    _ => {
                        self.sheet = if matches!(shown, Some(Item::Text(_))) { Sheet::Text } else { Sheet::Shape };
                        self.focus_text = self.sheet == Sheet::Text;
                    }
                }
                ctx.request_repaint();
            } else if self.playing && !wide {
                self.playing = false;
            } else {
                self.tap_picture(tap, rect, quad, resp.double_clicked());
            }
        }
        PreviewAsk::Nothing
    }

    /// Selects what was tapped; a second tap on a text edits it.
    fn tap_picture(&mut self, tap: Pos2, rect: Rect, quad: Option<[Pos2; 4]>, double: bool) {
        let on = self.item_at(tap, rect);
        let was = Item::of(self.selection);
        if let Some(Item::Text(_)) = on {
            if on == was && (double || !self.wide) {
                self.sheet = Sheet::Text;
                self.focus_text = true;
                return;
            }
        }
        let on_selected = quad.is_some_and(|q| in_quad(&q, tap));
        let target = match on {
            Some(item) => item.selection(),
            // Tapping the main picture again lets go of it.
            None if on_selected && self.wide => self.selection,
            None if rect.contains(tap) => match self.project.clip_at(self.time).map(|i| self.project.clips[i].id) {
                Some(id) if self.wide || self.selection != Selection::Clip(id) => Selection::Clip(id),
                _ => Selection::None,
            },
            None => Selection::None,
        };
        self.select(target);
    }

    /// Reads the tapped colour from the picture on screen, to remove it.
    fn pick_key(&mut self, tap: Pos2, rect: Rect) {
        self.picking_key = false;
        let color = self.preview_pixels.as_ref().map(|f| {
            let u = ((tap.x - rect.left()) / rect.width()).clamp(0.0, 0.999);
            let v = ((tap.y - rect.top()) / rect.height()).clamp(0.0, 0.999);
            let px = f.pixel((u * f.width as f32) as u32, (v * f.height as f32) as u32);
            [px[0], px[1], px[2]]
        });
        if let (Some(color), Selection::Clip(id) | Selection::Overlay(id)) = (color, self.selection) {
            if let Some(c) = self.project.any_clip_mut(id) {
                let tolerance = c.key.map_or(0.2, |k| k.tolerance);
                c.key = Some(editor_core::ChromaKey { color, tolerance });
            }
        }
    }

    /// The finger's movement in the picture's own axes, for its mask.
    fn move_mask(&mut self, id: u64, quad: Option<[Pos2; 4]>, d: Vec2, zoom: f32, twist: f32) {
        let (Some(q), Some(c)) = (quad, self.project.any_clip_mut(id)) else { return };
        let (ux, uy) = (q[1] - q[0], q[3] - q[0]);
        let (lx, ly) = (ux.length().max(1.0), uy.length().max(1.0));
        let mut du = d.dot(ux) / (lx * lx);
        let dv = d.dot(uy) / (ly * ly);
        if c.xform.mirror {
            du = -du;
        }
        if let Some(m) = c.mask.as_mut() {
            m.x = (m.x + du).clamp(-1.0, 1.0);
            m.y = (m.y + dv).clamp(-1.0, 1.0);
            m.w = (m.w * zoom).clamp(0.05, 3.0);
            m.h = (m.h * zoom).clamp(0.05, 3.0);
            m.rotation = (m.rotation + twist + 180.0).rem_euclid(360.0) - 180.0;
        }
    }

    /// Whether the video has the shape of the apps with buttons on it.
    pub(super) fn has_safe_zones(&self) -> bool {
        self.project.settings.aspect() < 0.65
    }

    /// The outline, the handles, the guides and the numbers. Returns whether
    /// a button among them took the tap.
    #[allow(clippy::too_many_arguments)]
    fn paint_handles(&mut self, ui: &mut Ui, full: Rect, rect: Rect, gesture: bool, masking: bool, handles_on: bool, corners: &[(Corner, Pos2)]) -> bool {
        let (out_w, out_h) = self.project.settings.size();
        let (fw, fh) = (out_w as f32, out_h as f32);
        let wide = self.wide;
        let grid = self.grid;
        let painter = ui.painter().with_clip_rect(rect);
        if grid {
            let faint = Stroke::new(1.0, Color32::from_white_alpha(70));
            for f in [1.0 / 3.0, 0.5, 2.0 / 3.0] {
                let stroke = if f == 0.5 { Stroke::new(1.0, Color32::from_white_alpha(40)) } else { faint };
                let (x, y) = (rect.left() + rect.width() * f, rect.top() + rect.height() * f);
                painter.line_segment([pos2(x, rect.top()), pos2(x, rect.bottom())], stroke);
                painter.line_segment([pos2(rect.left(), y), pos2(rect.right(), y)], stroke);
            }
        }
        if self.prefs.safe_zones && self.has_safe_zones() {
            safe_zones(&painter, rect);
        }
        // The frame itself: a clear border, lit up on the sides the picture
        // was snapped flush to.
        let guide = Stroke::new(1.0, WARN);
        let border = ui.painter().with_clip_rect(full);
        border.rect_stroke(rect, 0, Stroke::new(1.0, Color32::from_white_alpha(if wide { 90 } else { 40 })), StrokeKind::Outside);
        let sides = [
            [rect.left_top(), rect.left_bottom()],
            [rect.right_top(), rect.right_bottom()],
            [rect.left_top(), rect.right_top()],
            [rect.left_bottom(), rect.right_bottom()],
        ];
        for (side, on) in sides.iter().zip(self.edge_snap) {
            if on {
                border.line_segment(*side, Stroke::new(2.5, guide.color));
            }
        }

        // The selection where it is now, after any drag.
        let item = Item::of(self.selection);
        let quad = item.and_then(|i| self.quad_of(i, rect));
        let (Some(item), Some(q)) = (item, quad) else { return false };
        let at = self.placement(item).unwrap_or(Placement { x: 0.5, y: 0.5, w: 1.0, h: 1.0, rotation: 0.0 });
        if gesture && !masking {
            for line in [0.5, 1.0 / 3.0, 2.0 / 3.0] {
                if (at.x - line).abs() < 1e-4 {
                    let x = rect.left() + rect.width() * line;
                    painter.line_segment([pos2(x, rect.top()), pos2(x, rect.bottom())], guide);
                }
                if (at.y - line).abs() < 1e-4 {
                    let y = rect.top() + rect.height() * line;
                    painter.line_segment([pos2(rect.left(), y), pos2(rect.right(), y)], guide);
                }
            }
        }
        let frame = ui.painter().with_clip_rect(full.expand(8.0));
        let clip = match item {
            Item::Clip(id) | Item::Overlay(id) => self.project.any_clip(id).cloned(),
            _ => None,
        };
        let mut fill_frame = None;
        if let Some(clip) = &clip {
            // The part of the picture outside the frame, faintly, so its
            // full size is visible.
            for strip in [
                Rect::from_min_max(full.min, pos2(rect.left(), full.bottom())),
                Rect::from_min_max(pos2(rect.right(), full.top()), full.max),
                Rect::from_min_max(pos2(rect.left(), full.top()), pos2(rect.right(), rect.top())),
                Rect::from_min_max(pos2(rect.left(), rect.bottom()), pos2(rect.right(), full.bottom())),
            ] {
                ui.painter().with_clip_rect(strip).add(egui::Shape::convex_polygon(q.to_vec(), Color32::from_white_alpha(18), Stroke::NONE));
            }
            // Main track clips that used to fill the frame but no longer do
            // leave black edges in the video: point them out.
            let at_rest = Clip { xform: Transform::default(), ..clip.clone() };
            if matches!(item, Item::Clip(_)) && clip.fit != Fit::Blur && !covers_frame(clip, fw, fh) && covers_frame(&at_rest, fw, fh) {
                if gesture {
                    hatch_outside(&painter, rect, &q, Stroke::new(1.5, Color32::from_rgba_unmultiplied(250, 204, 21, 150)));
                }
                fill_frame = Some(clip.id);
            }
        }
        if !self.playing {
            frame.add(egui::Shape::closed_line(q.to_vec(), Stroke::new(if wide { 2.0 } else { 1.5 }, if wide { ACCENT } else { Color32::WHITE })));
        }
        if handles_on && corners.is_empty() {
            let r = if wide { 6.0 } else { 7.0 };
            for corner in q {
                let corner = if wide { corner } else { widgets::nearest(full.shrink(6.0), corner) };
                frame.circle_filled(corner, r, Color32::WHITE);
                frame.circle_stroke(corner, r, Stroke::new(1.5, ACCENT));
            }
            if wide {
                // The rotation knob, hanging under the picture.
                let (knob, hang) = rotate_handle(&q, full);
                frame.line_segment([hang, knob], Stroke::new(1.5, ACCENT));
                frame.circle_filled(knob, 9.0, Color32::WHITE);
                frame.circle_stroke(knob, 9.0, Stroke::new(1.5, ACCENT));
                Icon::Redo.paint_sized(&frame, knob, BG, 0.5);
            }
        } else if handles_on && !gesture {
            for (corner, _) in corners {
                let room = full.shrink(14.0);
                let (at, icon) = match corner {
                    Corner::Delete => (q[0], Icon::Close),
                    Corner::Edit => (q[1], Icon::Edit),
                    Corner::Grip => (q[2], Icon::Resize),
                    Corner::Duplicate => (q[3], Icon::Copy),
                };
                let (fill, ink) = if *corner == Corner::Grip { (ACCENT, ON_ACCENT) } else { (Color32::WHITE, BG) };
                round_button(&frame, widgets::nearest(room, at), icon, fill, ink);
            }
        }
        let readout = match item {
            Item::Clip(_) | Item::Overlay(_) => format!("{:.0}%  ·  {:.0}°", at.w * 100.0, at.rotation),
            Item::Shape(_) => format!("{:.0} × {:.0}  ·  {:.0}°", at.w * fh, at.h * fh, at.rotation),
            _ => format!("{} {:.0}  ·  {:.0}°", t("Size"), at.w * 1000.0, at.rotation),
        };
        let mut readout = if wide { format!("X {:.0}  Y {:.0}  ·  {readout}", at.x * fw, at.y * fh) } else { readout };
        // The mask's outline while its settings are open.
        if let Some(clip) = clip.as_ref().filter(|_| masking) {
            for line in mask_outline(clip, &q) {
                frame.add(egui::Shape::dashed_line(&line, Stroke::new(2.0, WARN), 6.0, 4.0));
            }
            if let Some(m) = clip.mask {
                readout = format!("{}  {:.0}%  ·  {:.0}°", t("Mask"), m.w * 100.0, m.rotation);
            }
        }
        if (grid && wide) || gesture {
            let galley = painter.layout_no_wrap(readout, FontId::proportional(12.0), Color32::WHITE);
            let pill = Rect::from_min_size(rect.min + Vec2::splat(6.0), galley.size() + vec2(14.0, 8.0));
            painter.rect_filled(pill, 8, Color32::from_black_alpha(170));
            painter.galley(pill.min + vec2(7.0, 4.0), galley, Color32::WHITE);
        }
        if self.picking_key {
            let c = rect.center_bottom() - vec2(0.0, 24.0);
            let galley = painter.layout_no_wrap(t("Tap the colour to remove").to_owned(), strong(14.0), Color32::WHITE);
            painter.rect_filled(Rect::from_center_size(c, galley.size() + vec2(24.0, 14.0)), 17, Color32::from_black_alpha(190));
            painter.galley(c - galley.size() / 2.0, galley, Color32::WHITE);
            return false;
        }
        // A warning with a one tap fix while the picture leaves black edges.
        let (Some(id), false, false, false) = (fill_frame, gesture, masking, self.playing) else { return false };
        let pill = Rect::from_center_size(rect.center_bottom() - vec2(0.0, 26.0), vec2(186.0f32.min(rect.width() - 8.0), 36.0));
        let resp = ui.interact(pill, ui.scope_id().with("fill-frame"), Sense::click());
        painter.rect_filled(pill, 18, Color32::from_black_alpha(205));
        painter.rect_stroke(pill, 18, Stroke::new(1.0, WARN), StrokeKind::Inside);
        Icon::Warning.paint(&painter, pill.left_center() + vec2(20.0, 0.0), WARN);
        painter.text(pill.left_center() + vec2(35.0, 0.0), Align2::LEFT_CENTER, t("Black edges"), FontId::proportional(13.0), Color32::WHITE);
        let fill = Rect::from_min_max(pill.right_top() + vec2(-60.0, 4.0), pill.right_bottom() - vec2(4.0, 4.0));
        painter.rect_filled(fill, 14, if resp.hovered() { ACCENT.gamma_multiply(0.85) } else { ACCENT });
        painter.text(fill.center(), Align2::CENTER_CENTER, t("Fill"), strong(13.0), ON_ACCENT);
        if resp.clicked() {
            if let Some(c) = self.project.any_clip_mut(id) {
                // Centred, turned as it is, just big enough to cover.
                let scale = cover_scale(c, fw, fh);
                c.xform = Transform { x: 0.0, y: 0.0, scale, ..c.xform };
            }
        }
        resp.clicked()
    }

    /// Before anything is added: one big button that adds videos.
    fn empty_preview(&mut self, ui: &mut Ui, rect: Rect) -> PreviewAsk {
        let c = rect.center() - vec2(0.0, 18.0);
        let resp = ui.interact(rect, ui.scope_id().with("empty"), Sense::click());
        let p = ui.painter().with_clip_rect(rect);
        p.rect_stroke(rect, 0, Stroke::new(1.0, Color32::from_white_alpha(30)), StrokeKind::Inside);
        let r = (rect.height() * 0.12).clamp(20.0, 34.0);
        p.circle_filled(c, r, if resp.hovered() { ACCENT.gamma_multiply(0.85) } else { ACCENT });
        Icon::Plus.paint_sized(&p, c, ON_ACCENT, r / 20.0);
        p.text(c + vec2(0.0, r + 22.0), Align2::CENTER_CENTER, t("Add videos or photos"), strong(16.0), TEXT);
        if self.wide {
            p.text(c + vec2(0.0, r + 44.0), Align2::CENTER_CENTER, t("or drop files onto the window"), FontId::proportional(13.0), DIM);
        }
        if resp.clicked() {
            PreviewAsk::AddMedia
        } else {
            PreviewAsk::Nothing
        }
    }

    /// Crops the selected clip: its whole picture shows, with the part that
    /// stays lit up.
    fn crop_on_picture(&mut self, ui: &mut Ui, rect: Rect, resp: &egui::Response, id: u64) {
        let Some(c) = self.project.any_clip(id) else { return };
        // The whole picture lies in the frame the way "Fit" puts it.
        let (w, h) = (c.src_width.max(1) as f32, c.src_height.max(1) as f32);
        let k = (rect.width() / w).min(rect.height() / h);
        let picture = Rect::from_center_size(rect.center(), vec2(w, h) * k);
        let now = c.crop.map_or(Crop::FULL, Crop::tidy);
        let to_screen = |c: Crop| Rect::from_min_size(picture.min + vec2(c.x, c.y) * picture.size(), vec2(c.w, c.h) * picture.size());
        let part = to_screen(now);
        let reach: f32 = if self.wide { 14.0 } else { 30.0 };
        if resp.drag_started() {
            if let Some(p) = ui.input(|i| i.pointer.press_origin()) {
                if let Some((x, y)) = box_part(part, p, reach) {
                    self.preview_drag = PreviewDrag::Crop { x, y, from: now, at: p };
                }
            }
        }
        if let (PreviewDrag::Crop { x, y, from, at }, Some(p)) = (self.preview_drag, ui.input(|i| i.pointer.interact_pos())) {
            let d = (p - at) / picture.size();
            let new = pulled(from, (x, y), d, Crop::MIN).tidy();
            if let Some(c) = self.project.any_clip_mut(id) {
                c.crop = Some(new).filter(|k| !k.is_full());
            }
        }
        if resp.drag_stopped() {
            self.preview_drag = PreviewDrag::None;
        }
        let part = to_screen(self.project.any_clip(id).and_then(|c| c.crop).map_or(Crop::FULL, Crop::tidy));
        let p = ui.painter().with_clip_rect(rect.expand(10.0));
        let dark = Color32::from_black_alpha(165);
        for strip in [
            Rect::from_min_max(picture.min, pos2(picture.right(), part.top())),
            Rect::from_min_max(pos2(picture.left(), part.bottom()), picture.max),
            Rect::from_min_max(pos2(picture.left(), part.top()), pos2(part.left(), part.bottom())),
            Rect::from_min_max(pos2(part.right(), part.top()), pos2(picture.right(), part.bottom())),
        ] {
            p.rect_filled(strip, 0, dark);
        }
        for f in [1.0 / 3.0, 2.0 / 3.0] {
            let line = Stroke::new(1.0, Color32::from_white_alpha(90));
            p.line_segment([part.min + vec2(part.width() * f, 0.0), pos2(part.left() + part.width() * f, part.bottom())], line);
            p.line_segment([part.min + vec2(0.0, part.height() * f), pos2(part.right(), part.top() + part.height() * f)], line);
        }
        p.rect_stroke(part, 0, Stroke::new(1.5, Color32::WHITE), StrokeKind::Middle);
        // Corner brackets and edge bars to take hold of.
        let bold = Stroke::new(4.0, Color32::WHITE);
        let arm = 18.0f32.min(part.width() / 3.0).min(part.height() / 3.0);
        for (corner, dx, dy) in [(part.left_top(), 1.0, 1.0), (part.right_top(), -1.0, 1.0), (part.right_bottom(), -1.0, -1.0), (part.left_bottom(), 1.0, -1.0)] {
            p.line_segment([corner - vec2(2.0 * dx, 0.0), corner + vec2(arm * dx, 0.0)], bold);
            p.line_segment([corner - vec2(0.0, 2.0 * dy), corner + vec2(0.0, arm * dy)], bold);
        }
        for (c, d) in [(part.center_top(), vec2(arm / 2.0, 0.0)), (part.center_bottom(), vec2(arm / 2.0, 0.0)), (part.left_center(), vec2(0.0, arm / 2.0)), (part.right_center(), vec2(0.0, arm / 2.0))] {
            p.line_segment([c - d, c + d], bold);
        }
    }

    /// What the preview draws while a clip is being cropped, or something in
    /// it marked: that clip alone and whole, and the time in it.
    pub(super) fn crop_view(&self) -> Option<(editor_core::Project, f64)> {
        match (self.sheet, self.selection) {
            (Sheet::Crop, Selection::Clip(id) | Selection::Overlay(id)) => self.alone(id, false),
            (Sheet::Follow, Selection::Clip(id)) if self.marks_target() => self.alone(id, true),
            _ => None,
        }
    }

    /// The project without the colours that are being set, while the button
    /// for comparing is held.
    pub(super) fn compare_view(&mut self) -> Option<editor_core::Project> {
        self.compared = std::mem::take(&mut self.comparing);
        if !self.compared {
            return None;
        }
        let mut plain = self.project.clone();
        match self.selection {
            Selection::Clip(id) | Selection::Overlay(id) => {
                let c = plain.any_clip_mut(id)?;
                (c.filter, c.adjust) = (editor_core::Filter::None, Default::default());
            }
            Selection::Filter(id) => plain.filters.retain(|f| f.id != id),
            _ => return None,
        }
        Some(plain)
    }

    /// Shows the picture as it was for as long as it is held.
    pub(super) fn compare_button(&mut self, ui: &mut Ui) {
        if !matches!(self.sheet, Sheet::Adjust | Sheet::Filter) {
            return;
        }
        let changed = match self.selection {
            Selection::Clip(id) | Selection::Overlay(id) => self.project.any_clip(id).is_some_and(|c| c.filter != editor_core::Filter::None || !c.adjust.is_identity()),
            Selection::Filter(_) => true,
            _ => false,
        };
        if !changed {
            return;
        }
        let resp = widgets::icon_button(ui, Icon::Compare, widgets::hit(ui)).hint("Hold to see it as it was");
        self.comparing = resp.is_pointer_button_down_on();
        if self.comparing != self.compared {
            ui.ctx().request_repaint();
        }
    }

    /// Only the one clip, as it is in its file or as far as its crop keeps
    /// it, and the time in it.
    pub(super) fn alone(&self, id: u64, cropped: bool) -> Option<(editor_core::Project, f64)> {
        let c = self.project.any_clip(id)?;
        let whole = Clip {
            crop: c.crop.filter(|_| cropped),
            keys: Default::default(),
            xform: Transform::default(),
            fit: Fit::Fit,
            opacity: 1.0,
            mask: None,
            key: None,
            person: None,
            motion: Default::default(),
            anim: Default::default(),
            transition: Default::default(),
            ..c.clone()
        };
        let time = (self.time - self.clip_start(id)).clamp(0.0, (c.duration() - 0.001).max(0.0));
        let mut alone = self.project.clone();
        alone.clips = vec![whole];
        alone.overlays.clear();
        alone.texts.clear();
        alone.shapes.clear();
        alone.filters.clear();
        alone.audio.clear();
        Some((alone, time))
    }
}

/// Which part of a box is taken at `p`: -1 and 1 are its edges, across and
/// down, 0 and 0 all of it.
pub(super) fn box_part(part: Rect, p: Pos2, reach: f32) -> Option<(i8, i8)> {
    // Close to an edge takes it; small parts keep a middle to move them by.
    let side = |v: f32, lo: f32, hi: f32| {
        let near = reach.min((hi - lo) * 0.3);
        if v < lo - reach || v > hi + reach {
            None
        } else if v < lo + near {
            Some(-1)
        } else if v > hi - near {
            Some(1)
        } else {
            Some(0)
        }
    };
    Some((side(p.x, part.left(), part.right())?, side(p.y, part.top(), part.bottom())?))
}

/// A box after the part `(x, y)` of it was pulled by `d`. Taken by the middle
/// it moves; by an edge only that edge does.
pub(super) fn pulled(from: Crop, (x, y): (i8, i8), d: Vec2, least: f32) -> Crop {
    let axis = |side: i8, start: f32, size: f32, d: f32| match side {
        0 => (widgets::within(start + d, 0.0, 1.0 - size), size),
        s if s < 0 => {
            let a = widgets::within(start + d, 0.0, start + size - least);
            (a, start + size - a)
        }
        _ => (start, widgets::within(size + d, least, 1.0 - start)),
    };
    let ((cx, cw), (cy, ch)) = match (x, y) {
        (0, 0) => (axis(0, from.x, from.w, d.x), axis(0, from.y, from.h, d.y)),
        (0, _) => ((from.x, from.w), axis(y, from.y, from.h, d.y)),
        (_, 0) => (axis(x, from.x, from.w, d.x), (from.y, from.h)),
        _ => (axis(x, from.x, from.w, d.x), axis(y, from.y, from.h, d.y)),
    };
    Crop { x: cx, y: cy, w: cw, h: ch }
}

/// `q` with every side `by` points further out.
fn grown(q: [Pos2; 4], by: f32) -> [Pos2; 4] {
    let c = middle(&q);
    let x = (q[1] - q[0]).normalized();
    let y = (q[3] - q[0]).normalized();
    q.map(|p| {
        let d = p - c;
        p + x * by * d.dot(x).signum() + y * by * d.dot(y).signum()
    })
}

/// Shades what TikTok, Reels and Shorts lay over an upright video: their
/// tabs above, a column of buttons on the right, the name and the text
/// below. They all differ a little and change over time, so this keeps clear
/// of about the most any of them takes.
fn safe_zones(p: &egui::Painter, rect: Rect) {
    const LEFT: f32 = 0.055;
    const TOP: f32 = 0.11;
    const BOTTOM: f32 = 0.8;
    /// The column of buttons starts here, from this height on.
    const COLUMN: (f32, f32) = (0.87, 0.42);
    let at = |x: f32, y: f32| rect.min + rect.size() * vec2(x, y);
    let shade = Color32::from_rgba_unmultiplied(255, 70, 90, 44);
    for (a, b) in [((0.0, 0.0), (1.0, TOP)), ((0.0, BOTTOM), (1.0, 1.0)), ((0.0, TOP), (LEFT, BOTTOM)), ((1.0 - LEFT, TOP), (1.0, COLUMN.1)), ((COLUMN.0, COLUMN.1), (1.0, BOTTOM))] {
        p.rect_filled(Rect::from_min_max(at(a.0, a.1), at(b.0, b.1)), 0, shade);
    }
    // What will be there, hinted at.
    let ink = Color32::from_white_alpha(120);
    let u = rect.width();
    for k in 0..4 {
        p.circle_filled(at((COLUMN.0 + 1.0) / 2.0, 0.48 + 0.085 * k as f32), u * 0.036, ink);
    }
    for (y, w) in [(0.835, 0.3), (0.865, 0.62), (0.888, 0.5)] {
        p.rect_filled(Rect::from_min_size(at(LEFT, y), vec2(u * w, u * 0.02)), u * 0.01, ink);
    }
    for x in [0.36, 0.55] {
        p.rect_filled(Rect::from_min_size(at(x, 0.065), vec2(u * 0.12, u * 0.02)), u * 0.01, ink);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_snap_flush_to_the_frame_edges() {
        let close = |a: f32, b: f32| (a - b).abs() < 1e-5;
        // A picture 60% of the frame's size, dragged close to the left edge.
        let half = |_: &Transform| (0.3, 0.3);
        let (t, edges) = snap(Transform { x: -0.19, y: 0.07, ..Default::default() }, false, half);
        assert!(close(t.x, -0.2) && close(t.y, 0.07), "{t:?}");
        assert_eq!(edges, [true, false, false, false]);
        // Near the bottom right corner it locks to both of those edges.
        let (t, edges) = snap(Transform { x: 0.21, y: 0.19, ..Default::default() }, false, half);
        assert!(close(t.x, 0.2) && close(t.y, 0.2), "{t:?}");
        assert_eq!(edges, [false, true, false, true]);
        // Turned at an angle its edges are not straight: no edge snapping.
        let (t, edges) = snap(Transform { x: -0.19, rotation: 20.0, ..Default::default() }, false, half);
        assert_eq!((t.x, edges), (-0.19, [false; 4]));
        // Size and angle still snap to the obvious values.
        let (t, _) = snap(Transform { scale: 1.02, rotation: 88.5, ..Default::default() }, false, half);
        assert_eq!((t.scale, t.rotation), (1.0, 90.0));
    }

    #[test]
    fn stripes_skip_the_picture() {
        let q = [pos2(0.0, 0.0), pos2(10.0, 0.0), pos2(10.0, 10.0), pos2(0.0, 10.0)];
        let (a, b) = inside_part(pos2(-10.0, 5.0), pos2(20.0, 5.0), &q).unwrap();
        assert!((a - 1.0 / 3.0).abs() < 1e-5 && (b - 2.0 / 3.0).abs() < 1e-5, "{a} {b}");
        assert!(inside_part(pos2(-10.0, 20.0), pos2(20.0, 20.0), &q).is_none());
    }
}
