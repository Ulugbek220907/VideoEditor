//! Letting a text, a sticker or a layer go along with something in the
//! video, and keeping somebody in the middle of the picture.

use super::preview::{box_part, pulled, PreviewDrag};
use super::sheets::chip_rows;
use super::{Editor, Selection, Sheet};
use crate::jobs::CANCELLED;
use crate::lang::tf;
use crate::platform::haptic;
use crate::timeline::Item;
use crate::widgets::{self, chip, gap, times, Icon, Slide, ACCENT};
use editor_core::follow::{calm, fewer, find_person, follow, Scene, Sight, Spot};
use editor_core::{Clip, Crop, Fit, Glide, Key, Keys};
use egui::{vec2, Color32, Rect, Stroke, StrokeKind, Ui};
use std::sync::atomic::Ordering;

/// What the page is set to.
pub(super) struct Follow {
    /// The box around the thing, as a part of the picture.
    target: Option<Crop>,
    /// A person is found without a box.
    person: bool,
    /// Texts and layers grow and shrink with the thing.
    size: bool,
    /// How close the picture goes to what it follows.
    zoom: f32,
}

impl Default for Follow {
    fn default() -> Self {
        Follow { target: None, person: true, size: true, zoom: 1.0 }
    }
}

/// Followed no further than this many seconds before and after the playhead:
/// the pictures of that time have to fit into memory.
const FAR: f64 = 60.0;

/// The place a clip has to have to show `spot` of its picture in the middle
/// of a frame of the shape `aspect`, or a bit above it, with no black edges.
fn centred(c: &Clip, aspect: f32, zoom: f32, spot: (f32, f32), high: f32) -> (f32, f32) {
    let (sw, sh) = c.shown_size();
    let fill = (aspect / sw).max(1.0 / sh) * zoom;
    // The picture's size in frames.
    let (w, h) = (sw * fill / aspect, sh * fill);
    let side = if c.xform.mirror { -1.0 } else { 1.0 };
    let place = |at: f32, size: f32, to: f32| {
        let most = ((size - 1.0) / 2.0).max(0.0);
        (to - 0.5 - (at - 0.5) * size).clamp(-most, most)
    };
    (place(0.5 + (spot.0 - 0.5) * side, w, 0.5), place(spot.1, h, high))
}

impl Editor {
    /// Whether a box is put around something in the picture now.
    pub(super) fn marks_target(&self) -> bool {
        self.sheet == Sheet::Follow && (!matches!(self.selection, Selection::Clip(_)) || !self.follow.person)
    }

    pub(super) fn follow_ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let wide = self.wide;
        let main = matches!(self.selection, Selection::Clip(_));
        if main {
            chip_rows(ui, wide, "follow-what", |ui| {
                if chip(ui, self.follow.person, "A person").clicked() {
                    self.follow.person = true;
                }
                if chip(ui, !self.follow.person, "Something else").clicked() {
                    self.follow.person = false;
                }
            });
            Slide::new("Zoom", 1.0..=3.0, &times).neutral(1.0).ui(ui, &mut self.follow.zoom);
        } else {
            widgets::switch(ui, "Size as well", "It grows as the thing comes closer", &mut self.follow.size);
        }
        ui.scope(|ui| {
            ui.set_min_height(34.0);
            widgets::note(ui, match (main, self.follow.person) {
                (true, true) => "The picture moves so that head and shoulders stay in its middle.",
                (true, false) => "Put the box around it. The picture moves so that it stays in the middle.",
                _ => "Put the box around something that moves. This goes along with it from there.",
            });
        });
        ui.add_space(gap::XS);
        if widgets::wide_icon_button(ui, Some(Icon::Follow), "Follow", true).clicked() {
            self.start_following(&ctx);
        }
    }

    fn start_following(&mut self, ctx: &egui::Context) {
        let Some(item) = Item::of(self.selection) else { return };
        let Some((start, end)) = self.span_of(item) else { return };
        let now = self.time.clamp(start, (end - 0.001).max(start));
        let main = matches!(item, Item::Clip(_));
        let aspect = self.project.settings.aspect();
        let (scene, at) = if main {
            let Selection::Clip(id) = self.selection else { return };
            let Some((project, at)) = self.alone(id, true) else { return };
            let Some(c) = self.project.clip(id) else { return };
            let (w, h) = c.shown_size();
            let to = c.duration();
            (Scene { project, aspect: w / h, from: 0.0, to }, at)
        } else {
            // Everything that is under it.
            let mut project = self.project.clone();
            project.texts.clear();
            project.shapes.clear();
            project.filters.clear();
            project.audio.clear();
            if let Item::Overlay(id) = item {
                let at = project.overlays.iter().position(|o| o.clip.id == id).map(|i| project.overlays[i].layer);
                project.overlays.retain(|o| at.is_some_and(|l| o.layer < l));
            }
            (Scene { project, aspect, from: start, to: end.min(self.project.duration()) }, now)
        };
        let person = main && self.follow.person;
        let scene = if person { scene } else { Scene { from: scene.from.max(at - FAR), to: scene.to.min(at + FAR), ..scene } };
        let b = self.follow_box();
        let spot = Spot { x: b.x + b.w / 2.0, y: b.y + b.h / 2.0, w: b.w, h: b.h };
        let backend = self.backend.clone();
        let job_scene = scene.clone();
        self.start_job(ctx, if person { "Looking for the person" } else { "Following it" }, move |tell, stop| {
            let mut going = |p: f32| {
                tell(p);
                !stop.load(Ordering::Relaxed)
            };
            let seen = if person { find_person(&job_scene, &backend, &mut going)? } else { follow(&job_scene, &backend, at, spot, &mut going)? };
            let Some(seen) = seen else { return Err(CANCELLED.into()) };
            Ok(Box::new(move |editor: &mut Editor, ctx: &egui::Context| editor.take_way(ctx, item, &scene, at, person, seen)))
        });
    }

    /// Makes keyframes of where the thing was seen.
    fn take_way(&mut self, ctx: &egui::Context, item: Item, scene: &Scene, at: f64, person: bool, seen: Vec<Sight>) {
        let long = seen.len() as f64 / if person { 5.0 } else { editor_core::follow::RATE };
        if long < 0.4 {
            return self.say(ctx, if person { "No person was found in this clip" } else { "It could not be followed. Choose something with clear edges." });
        }
        let Some((start, end)) = self.span_of(item) else { return };
        let zoom = self.follow.zoom;
        let aspect = self.project.settings.aspect();
        let main = matches!(item, Item::Clip(_));
        let with_size = self.follow.size;
        let Some(here) = seen.iter().min_by(|a, b| (a.t - at).abs().total_cmp(&(b.t - at).abs())).map(|s| s.spot) else { return };
        // Clips count from the middle of the picture.
        let from = if matches!(item, Item::Overlay(_)) { 0.5 } else { 0.0 };
        if let (Item::Clip(id), true) = (item, main) {
            if let Some(c) = self.project.clip_mut(id) {
                (c.fit, c.xform.rotation) = (Fit::Fill, 0.0);
            }
        }
        let clip = match item {
            Item::Clip(id) => self.project.clip(id).cloned(),
            _ => None,
        };
        let Some(k) = self.keyed_mut(item) else { return };
        // From here on the times are those since the item's start.
        let since = if main { 0.0 } else { start };
        // Where it is at the playhead now, by its keyframes if it has any.
        let base = k.keys().at(k.key_time(at - since)).unwrap_or_else(|| k.key_now(at - since));
        let mut way: Vec<(f64, [f32; 3])> = match &clip {
            Some(_) => seen.iter().map(|s| (s.t, [s.spot.x, s.spot.y, 1.0])).collect(),
            None => (seen.iter())
                .map(|s| {
                    let r = if with_size { s.spot.w / here.w } else { 1.0 };
                    let go = |thing: f32, was: f32, own: f32| thing + (own + from - was) * r - from;
                    (s.t - since, [go(s.spot.x, here.x, base.x), go(s.spot.y, here.y, base.y), base.size * r])
                })
                .collect(),
        };
        if let Some(c) = &clip {
            // A camera that follows is calm: it does not take every step.
            calm(&mut way, if person { 0.7 } else { 0.35 });
            for (_, p) in &mut way {
                (p[0], p[1]) = centred(c, aspect, zoom, (p[0], p[1]), if person { 0.42 } else { 0.5 });
                p[2] = zoom;
            }
        } else {
            calm(&mut way, 0.05);
        }
        let near = if main { [0.006, 0.006, 0.01] } else { [0.0018, 0.0018, base.size.abs().max(1e-3) * 0.02] };
        let list: Vec<Key> = fewer(&way, near).into_iter().map(|(t, p)| Key { t: k.key_time(t), x: p[0], y: p[1], size: p[2], turn: if main { 0.0 } else { base.turn }, opacity: base.opacity }).collect();
        *k.keys_mut() = Keys { list, glide: if main { Glide::Smooth } else { Glide::Even } };
        haptic();
        // The way it takes is drawn over the picture now.
        self.sheet = Sheet::None;
        let last = seen.last().map_or(0.0, |s| s.t);
        let short = !person && scene.to - last > 0.5;
        if short {
            let when = if main { start + last } else { last };
            self.say(ctx, tf!("Out of sight after {time}. It stays where it was from there on.", time = widgets::fmt_clock(when.min(end))));
        } else {
            self.say(ctx, if main { "The picture follows now" } else { "It goes along now" });
        }
    }

    /// The box, at first a square in the middle.
    fn follow_box(&self) -> Crop {
        let aspect = match self.selection {
            Selection::Clip(id) => self.project.clip(id).map_or(1.0, |c| c.shown_size().0 / c.shown_size().1),
            _ => self.project.settings.aspect(),
        };
        let (w, h) = if aspect > 1.0 { (0.24 / aspect, 0.24) } else { (0.24, 0.24 * aspect) };
        self.follow.target.unwrap_or(Crop { x: 0.5 - w / 2.0, y: 0.5 - h / 2.0, w, h })
    }

    /// The box over the picture, to be put around something.
    pub(super) fn mark_on_picture(&mut self, ui: &mut Ui, frame: Rect, resp: &egui::Response) {
        let picture = match self.selection {
            // Its whole picture shows meanwhile.
            Selection::Clip(id) => {
                let Some(c) = self.project.clip(id) else { return };
                let (w, h) = c.shown_size();
                Rect::from_center_size(frame.center(), vec2(w, h) * (frame.width() / w).min(frame.height() / h))
            }
            _ => frame,
        };
        let now = self.follow_box();
        let to_screen = |c: Crop| Rect::from_min_size(picture.min + vec2(c.x, c.y) * picture.size(), vec2(c.w, c.h) * picture.size());
        if resp.drag_started() {
            if let Some(p) = ui.input(|i| i.pointer.press_origin()) {
                if let Some((x, y)) = box_part(to_screen(now), p, if self.wide { 14.0 } else { 26.0 }) {
                    self.preview_drag = PreviewDrag::Crop { x, y, from: now, at: p };
                }
            }
        }
        if let (PreviewDrag::Crop { x, y, from, at }, Some(p)) = (self.preview_drag, ui.input(|i| i.pointer.interact_pos())) {
            self.follow.target = Some(pulled(from, (x, y), (p - at) / picture.size(), 0.03));
        } else if let (true, Some(p)) = (resp.clicked(), resp.interact_pointer_pos()) {
            // A tap puts it there.
            let c = (p - picture.min) / picture.size();
            self.follow.target = Some(Crop { x: (c.x - now.w / 2.0).clamp(0.0, 1.0 - now.w), y: (c.y - now.h / 2.0).clamp(0.0, 1.0 - now.h), ..now });
        }
        if resp.drag_stopped() {
            self.preview_drag = PreviewDrag::None;
        }
        let part = to_screen(self.follow_box());
        let p = ui.painter().with_clip_rect(frame.expand(10.0));
        p.rect_stroke(part, 6, Stroke::new(3.5, Color32::from_black_alpha(110)), StrokeKind::Middle);
        p.rect_stroke(part, 6, Stroke::new(2.0, ACCENT), StrokeKind::Middle);
        let c = part.center();
        for d in [vec2(1.0, 0.0), vec2(-1.0, 0.0), vec2(0.0, 1.0), vec2(0.0, -1.0)] {
            p.line_segment([c + d * 4.0, c + d * 10.0], Stroke::new(2.0, ACCENT));
        }
        for at in [part.left_top(), part.right_top(), part.right_bottom(), part.left_bottom()] {
            p.circle_filled(at, 6.5, Color32::from_black_alpha(110));
            p.circle_filled(at, 5.0, Color32::WHITE);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use editor_core::{ClipKind, MediaInfo, Orientation, Project, Resolution, Settings};

    #[test]
    fn the_picture_never_leaves_its_frame() {
        let info = MediaInfo { duration: 5.0, width: 1920, height: 1080, has_video: true, has_audio: true };
        let mut p = Project::new("t", Settings::new(Resolution::K1, Orientation::Portrait));
        p.add_clip("a.mp4".into(), ClipKind::Video, &info, None);
        let c = &mut p.clips[0];
        c.fit = Fit::Fill;
        let aspect = 9.0 / 16.0;
        // A wide video fills an upright frame: it is 3.16 frames wide.
        assert_eq!(centred(c, aspect, 1.0, (0.5, 0.5), 0.5), (0.0, 0.0));
        let (x, y) = centred(c, aspect, 1.0, (0.6, 0.9), 0.5);
        assert!((x + 0.316).abs() < 1e-3 && y == 0.0, "{x} {y}");
        assert!((centred(c, aspect, 1.0, (0.0, 0.5), 0.5).0 - 1.0802).abs() < 1e-3);
        c.xform.mirror = true;
        assert!((centred(c, aspect, 1.0, (0.6, 0.5), 0.5).0 - 0.316).abs() < 1e-3);
        c.xform.mirror = false;
        for spot in [(0.0, 0.0), (1.0, 0.2), (0.7, 1.0)] {
            (c.xform.x, c.xform.y) = centred(c, aspect, 1.5, spot, 0.42);
            c.xform.scale = 1.5;
            assert!(editor_core::compose::covers_frame(c, 1080.0, 1920.0), "{spot:?}");
        }
    }
}
