//! Keyframes: setting them, finding them again, and keeping what is on
//! screen in step with them.
//!
//! While a page is drawn, everything with keyframes holds the place it has at
//! the playhead. So all the ways to move, size, turn or fade something work
//! as always; what they changed becomes a keyframe afterwards.

use crate::lang::t;
use super::{Editor, Sheet};
use crate::platform::haptic;
use crate::timeline::Item;
use crate::widgets::{Hint, self, gap, Icon, ACCENT, DIM, FINGER, ON_ACCENT, PANEL, RAISED, TEXT};
use editor_core::{Glide, Key, Keyed};
use egui::{pos2, vec2, Color32, Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2};

/// A change this close (seconds) to a keyframe changes that one.
const REACH: f64 = 0.06;

/// Something with keyframes, at the place it has at the playhead.
pub(super) struct Held {
    item: Item,
    /// Seconds after it starts.
    local: f64,
    before: [f32; 6],
    shown: [f32; 6],
}

/// What the keyframe button does now.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum KeyButton {
    /// The playhead is not over the selected item.
    Off,
    Add,
    Remove,
}

impl Editor {
    fn keyed(&self, item: Item) -> Option<&dyn Keyed> {
        let p = &self.project;
        match item {
            Item::Clip(id) | Item::Overlay(id) => p.any_clip(id).map(|c| c as &dyn Keyed),
            Item::Text(id) => p.texts.iter().find(|t| t.id == id).map(|t| t as &dyn Keyed),
            Item::Shape(id) => p.shape(id).map(|s| s as &dyn Keyed),
            _ => None,
        }
    }

    pub(super) fn keyed_mut(&mut self, item: Item) -> Option<&mut dyn Keyed> {
        let p = &mut self.project;
        match item {
            Item::Clip(id) | Item::Overlay(id) => p.any_clip_mut(id).map(|c| c as &mut dyn Keyed),
            Item::Text(id) => p.text_mut(id).map(|t| t as &mut dyn Keyed),
            Item::Shape(id) => p.shape_mut(id).map(|s| s as &mut dyn Keyed),
            _ => None,
        }
    }

    /// Puts everything with keyframes where it is at the playhead.
    pub(super) fn hold_keys(&mut self) {
        let p = &self.project;
        let items: Vec<Item> = (p.clips.iter().map(|c| Item::Clip(c.id)))
            .chain(p.overlays.iter().map(|o| Item::Overlay(o.clip.id)))
            .chain(p.texts.iter().map(|t| Item::Text(t.id)))
            .chain(p.shapes.iter().map(|s| Item::Shape(s.id)))
            .filter(|i| self.keyed(*i).is_some_and(|k| !k.keys().is_empty()))
            .collect();
        self.held.clear();
        for item in items {
            let Some((start, end)) = self.span_of(item) else { continue };
            let local = (self.time - start).clamp(0.0, (end - start).max(0.0));
            let Some(k) = self.keyed_mut(item) else { continue };
            let Some(now) = k.keys().at(k.key_time(local)) else { continue };
            let before = k.place();
            k.take_key(&now);
            let shown = k.place();
            self.held.push(Held { item, local, before, shown });
        }
        self.held_at = self.time;
    }

    /// Makes keyframes of what was changed since [`Self::hold_keys`], and
    /// puts the rest back exactly.
    pub(super) fn release_keys(&mut self) {
        for h in std::mem::take(&mut self.held) {
            let Some(k) = self.keyed_mut(h.item) else { continue };
            if k.keys().is_empty() {
                // The last one was removed: it stays as it was seen.
                continue;
            }
            if k.place() == h.shown {
                k.put(h.before);
                continue;
            }
            let mut key = k.key_now(h.local);
            let reach = k.key_time(h.local + REACH) - k.key_time(h.local);
            if let Some(i) = k.keys().near(key.t, reach) {
                // Only what was changed: the rest was seen a moment away
                // from the keyframe, where it may be a little different.
                let changed = k.place();
                k.put(h.shown);
                let (was, old) = (k.key_now(h.local), k.keys().list[i]);
                k.put(changed);
                let pick = |new: f32, was: f32, old: f32| if new == was { old } else { new };
                key = Key {
                    t: key.t,
                    x: pick(key.x, was.x, old.x),
                    y: pick(key.y, was.y, old.y),
                    size: pick(key.size, was.size, old.size),
                    turn: pick(key.turn, was.turn, old.turn),
                    opacity: pick(key.opacity, was.opacity, old.opacity),
                };
            }
            k.keys_mut().set(key, reach);
            // On the keyframe that was changed, not just next to it.
            let on = k.keys().near(key.t, reach).map(|i| k.local_time(k.keys().list[i].t) - h.local);
            self.playing = false;
            if let Some(by) = on.filter(|_| self.time == self.held_at) {
                self.time = (self.time + by).max(0.0);
            }
        }
    }

    /// The selected item if it can have keyframes, how far into it the
    /// playhead is, and whether it is over it at all.
    fn key_place(&self) -> Option<(Item, f64, bool)> {
        let item = Item::of(self.selection)?;
        self.keyed(item)?;
        let (start, end) = self.span_of(item)?;
        let inside = self.time >= start - 1e-3 && self.time <= end + 1e-3;
        Some((item, (self.time - start).clamp(0.0, (end - start).max(0.0)), inside))
    }

    /// The keyframe at the playhead.
    fn key_here(&self, item: Item, local: f64) -> Option<usize> {
        let k = self.keyed(item)?;
        k.keys().near(k.key_time(local), k.key_time(local + REACH) - k.key_time(local))
    }

    /// What the keyframe button does; `None` when nothing is selected that
    /// can have keyframes.
    pub(super) fn key_button(&self) -> Option<KeyButton> {
        let (item, local, inside) = self.key_place()?;
        Some(match inside {
            false => KeyButton::Off,
            true if self.key_here(item, local).is_some() => KeyButton::Remove,
            true => KeyButton::Add,
        })
    }

    /// Sets a keyframe at the playhead, or removes the one there.
    pub(super) fn toggle_key(&mut self, ctx: &egui::Context) {
        self.playing = false;
        let Some((item, local, inside)) = self.key_place() else {
            self.say(ctx, "Select a clip, text or shape first");
            return;
        };
        if !inside {
            self.say(ctx, "Move the playhead over it first");
            return;
        }
        let here = self.key_here(item, local);
        let Some(k) = self.keyed_mut(item) else { return };
        let t = k.key_time(local);
        let now = k.keys().at(t).unwrap_or(k.key_now(local));
        match here {
            Some(i) => {
                k.keys_mut().list.remove(i);
                if k.keys().is_empty() {
                    k.take_key(&now);
                }
            }
            None => {
                k.keys_mut().set(now, 0.0);
                // The page for keyframes says this itself.
                if k.keys().list.len() == 1 && self.sheet != Sheet::Keys {
                    self.say(ctx, "Now move the playhead, then drag or resize it");
                }
            }
        }
        haptic();
    }

    /// Where on the timeline an item's keyframes are.
    pub(crate) fn key_times(&self, item: Item) -> Vec<f64> {
        let (Some(k), Some((start, end))) = (self.keyed(item), self.span_of(item)) else { return Vec::new() };
        k.keys().list.iter().map(|key| start + k.local_time(key.t)).filter(|t| *t >= start - 1e-3 && *t <= end + 1e-3).collect()
    }

    pub(crate) fn go_to_key(&mut self, t: f64) {
        self.playing = false;
        self.time = t.clamp(0.0, self.project.duration());
        haptic();
    }

    /// Draws an item's keyframes on its box `r` on the timeline, given where
    /// a time is.
    pub(crate) fn paint_keys(&self, p: &egui::Painter, item: Item, r: Rect, selected: bool, x: impl Fn(f64) -> f32) {
        let times = self.key_times(item);
        // Many close together are small, so that each can still be seen.
        let apart = match (times.first(), times.last()) {
            (Some(a), Some(b)) if times.len() > 1 => (x(*b) - x(*a)) / (times.len() - 1) as f32,
            _ => f32::INFINITY,
        };
        let full: f32 = if selected { 7.5 } else { 3.5 };
        for t in times {
            let c = pos2(x(t).clamp(r.left(), r.right()), if selected { r.center().y } else { r.bottom() - 6.0 });
            let here = selected && (t - self.time).abs() <= REACH;
            let size = if here { full } else { full.min((apart * 0.4).max(2.0)) };
            paint_key(p, c, size + 1.5, Color32::from_black_alpha(170));
            paint_key(p, c, size, if here { ACCENT } else { Color32::WHITE });
        }
    }

    /// The way the selected item takes over the picture.
    pub(super) fn paint_way(&self, p: &egui::Painter, rect: Rect) {
        if self.playing {
            return;
        }
        let Some(item) = Item::of(self.selection) else { return };
        let Some(k) = self.keyed(item) else { return };
        let keys = k.keys();
        // Clips count from the middle of the picture.
        let from = if matches!(item, Item::Clip(_) | Item::Overlay(_)) { 0.5 } else { 0.0 };
        let at = |x: f32, y: f32| rect.min + vec2((from + x) * rect.width(), (from + y) * rect.height());
        let dots: Vec<Pos2> = keys.list.iter().map(|k| at(k.x, k.y)).collect();
        let (Some(first), Some(last)) = (keys.list.first(), keys.list.last()) else { return };
        if dots.iter().all(|d| (*d - dots[0]).length() < 3.0) {
            return;
        }
        if keys.glide != Glide::Jump {
            let way: Vec<Pos2> = (0..=64).filter_map(|i| keys.at(first.t + (last.t - first.t) * i as f64 / 64.0)).map(|k| at(k.x, k.y)).collect();
            p.add(Shape::line(way.clone(), Stroke::new(3.0, Color32::from_black_alpha(90))));
            p.add(Shape::line(way, Stroke::new(1.5, ACCENT)));
        }
        let long: f32 = dots.windows(2).map(|w| (w[1] - w[0]).length()).sum();
        let crowded = long / ((dots.len() - 1) as f32) < 14.0;
        let ends = [0, dots.len() - 1];
        for (_, d) in dots.into_iter().enumerate().filter(|(i, _)| !crowded || ends.contains(i)) {
            paint_key(p, d, 5.5, Color32::from_black_alpha(150));
            paint_key(p, d, 4.0, ACCENT);
        }
    }

    pub(super) fn keyframes_ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let Some((item, _, _)) = self.key_place() else { return };
        let button = self.key_button().unwrap_or(KeyButton::Off);
        let times = self.key_times(item);
        let before = times.iter().copied().filter(|t| *t < self.time - REACH).fold(None, |a: Option<f64>, t| Some(a.map_or(t, |a| a.max(t))));
        let after = times.iter().copied().filter(|t| *t > self.time + REACH).fold(None, |a: Option<f64>, t| Some(a.map_or(t, |a| a.min(t))));
        let height = if self.wide { widgets::CLICK } else { FINGER };
        let mut go = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap::S;
            let middle = ui.available_width() - 2.0 * (height + gap::S);
            if step(ui, Icon::Left, before.is_some(), height).hint("The keyframe before").clicked() {
                go = before;
            }
            let (rect, resp) = ui.allocate_exact_size(vec2(middle, height), if button == KeyButton::Off { Sense::hover() } else { Sense::click() });
            let (fill, ink, label) = match button {
                KeyButton::Off => (RAISED.gamma_multiply(0.6), DIM, "Playhead is not over it"),
                KeyButton::Add => (ACCENT, ON_ACCENT, "Add keyframe"),
                KeyButton::Remove => (RAISED, TEXT, "Remove keyframe"),
            };
            ui.painter().rect_filled(rect, height / 2.0, if resp.is_pointer_button_down_on() { fill.gamma_multiply(0.8) } else { fill });
            let galley = ui.painter().layout_no_wrap(t(label).to_owned(), widgets::strong(14.0), ink);
            let left = rect.center().x - (galley.size().x + 24.0) / 2.0;
            paint_button(ui.painter(), pos2(left + 8.0, rect.center().y), button, ink, fill, 0.8);
            ui.painter().galley(pos2(left + 24.0, rect.center().y - galley.size().y / 2.0), galley, ink);
            if resp.clicked() {
                self.toggle_key(&ctx);
            }
            if step(ui, Icon::Right, after.is_some(), height).hint("The next keyframe").clicked() {
                go = after;
            }
        });
        if let Some(t) = go {
            self.go_to_key(t);
        }
        ui.add_space(gap::S);
        let Some(k) = self.keyed_mut(item) else { return };
        // Everything keeps its place, however many keyframes there are, so
        // nothing moves away under the finger.
        let count = k.keys().list.len();
        let names = Glide::ALL.map(|g| g.label());
        let now = Glide::ALL.iter().position(|g| *g == k.keys().glide).unwrap_or(0);
        let picked = ui.add_enabled_ui(count > 1, |ui| widgets::tabs(ui, "glide", PANEL, &names, now)).inner;
        if let Some(i) = picked {
            k.keys_mut().glide = Glide::ALL[i];
        }
        ui.scope(|ui| {
            ui.set_min_height(34.0);
            widgets::note(ui, match (count, k.keys().glide) {
                (0, _) => "Add a keyframe, move the playhead, then drag or resize: it moves by itself in between.",
                (1, _) => "Now move the playhead and drag, resize, turn or fade. The next keyframe appears by itself.",
                (_, Glide::Smooth) => "Starts and stops gently",
                (_, Glide::Even) => "At the same speed all the way",
                (_, Glide::Jump) => "Jumps from one keyframe to the next",
            });
        });
        ui.add_space(gap::XS);
        if ui.add_enabled_ui(count > 0, |ui| widgets::chip(ui, false, "Remove all keyframes").clicked()).inner {
            // It stays the way it is at the playhead.
            k.keys_mut().list.clear();
        }
    }
}

/// A round button that steps to another keyframe.
fn step(ui: &mut Ui, icon: Icon, on: bool, size: f32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), if on { Sense::click() } else { Sense::hover() });
    let fill = if on && (resp.hovered() || resp.is_pointer_button_down_on()) { RAISED } else { RAISED.gamma_multiply(0.6) };
    ui.painter().circle_filled(rect.center(), size / 2.0, fill);
    icon.paint(ui.painter(), rect.center(), if on { TEXT } else { DIM.gamma_multiply(0.45) });
    resp
}

/// The mark of a keyframe, `size` from its middle to its corners.
pub(crate) fn paint_key(p: &egui::Painter, c: Pos2, size: f32, color: Color32) {
    let corners = vec![c - vec2(0.0, size), c + vec2(size, 0.0), c + vec2(0.0, size), c - vec2(size, 0.0)];
    p.add(Shape::convex_polygon(corners, color, Stroke::NONE));
}

/// The picture on the keyframe button: an empty mark with a plus, or a full
/// one with a minus in the colour of the `ground`.
pub(super) fn paint_button(p: &egui::Painter, c: Pos2, button: KeyButton, ink: Color32, ground: Color32, k: f32) {
    let size = 10.0 * k;
    let sign = 4.0 * k;
    if button == KeyButton::Remove {
        paint_key(p, c, size, ink);
        p.hline(c.x - sign..=c.x + sign, c.y, Stroke::new(1.8, ground));
        return;
    }
    let corners = vec![c - vec2(0.0, size), c + vec2(size, 0.0), c + vec2(0.0, size), c - vec2(size, 0.0)];
    p.add(Shape::closed_line(corners, Stroke::new(1.7, ink)));
    p.hline(c.x - sign..=c.x + sign, c.y, Stroke::new(1.7, ink));
    p.vline(c.x, c.y - sign..=c.y + sign, Stroke::new(1.7, ink));
}
