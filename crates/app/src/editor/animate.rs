//! Movement: how things arrive and leave, the slow moves of a whole clip,
//! and the pictures of the transitions. Every tile shows what it does.

use super::{Editor, Selection};
use crate::lang::{decimal, t, tf};
use crate::widgets::{self, chip, seconds, Slide, ACCENT, RAISED, TEXT};
use editor_core::compose::transition_frame;
use editor_core::motion::Pose;
use editor_core::{Anim, Anims, Frame, MediaBackend, Motion, TransitionKind};
use egui::{pos2, vec2, Color32, Rect, Sense, Stroke, StrokeKind, Ui};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

/// A tile showing something small in a pose.
fn moving_tile(ui: &mut Ui, on: bool, label: &str, none: bool, pose: Pose) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(66.0, 72.0), Sense::click());
    let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    p.rect_filled(rect, 12, if resp.hovered() { RAISED.gamma_multiply(1.25) } else { RAISED });
    let stage = Rect::from_min_size(rect.min, vec2(66.0, 52.0));
    let ink = if on { ACCENT } else { TEXT };
    if none {
        p.circle_stroke(stage.center(), 10.0, Stroke::new(2.0, ink));
        p.line_segment([stage.center() + vec2(-6.5, 6.5), stage.center() + vec2(6.5, -6.5)], Stroke::new(2.0, ink));
    } else {
        // The pose moves by shares of the frame: exaggerated, to be seen.
        let c = stage.center() + vec2(pose.dx, pose.dy) * 70.0;
        let half = vec2(13.0, 10.0) * pose.scale.clamp(0.0, 2.0);
        let (sin, cos) = pose.turn.to_radians().sin_cos();
        let corner = |x: f32, y: f32| c + vec2(x * half.x * cos - y * half.y * sin, x * half.x * sin + y * half.y * cos);
        let shown = pose.reveal.clamp(0.0, 1.0) * 2.0 - 1.0;
        let quad = vec![corner(-1.0, -1.0), corner(shown, -1.0), corner(shown, 1.0), corner(-1.0, 1.0)];
        p.with_clip_rect(stage.intersect(ui.clip_rect())).add(egui::Shape::convex_polygon(quad, ink.gamma_multiply(pose.alpha), Stroke::NONE));
    }
    widgets::caption(&p, pos2(rect.center().x, rect.bottom() - 7.0), label, 11.5, ink, rect.width() - 6.0);
    if on {
        p.rect_stroke(rect, 12, Stroke::new(1.5, ACCENT), StrokeKind::Inside);
    }
    widgets::named(&resp, ui, on, t(label));
    resp
}

impl Editor {
    fn anims_mut(&mut self) -> Option<&mut Anims> {
        match self.selection {
            Selection::Clip(id) | Selection::Overlay(id) => self.project.any_clip_mut(id).map(|c| &mut c.anim),
            Selection::Text(id) => self.project.text_mut(id).map(|t| &mut t.anim),
            Selection::Shape(id) => self.project.shape_mut(id).map(|s| &mut s.anim),
            _ => None,
        }
    }

    /// The project with the selected item standing still, when the playhead
    /// is paused where it is still coming in or already leaving: what is
    /// being edited has to be in sight.
    pub(super) fn rest_view(&self) -> Option<editor_core::Project> {
        if self.playing {
            return None;
        }
        let item = crate::timeline::Item::of(self.selection)?;
        let (start, end) = self.span_of(item)?;
        let p = &self.project;
        let anims = match self.selection {
            Selection::Clip(id) | Selection::Overlay(id) => p.any_clip(id)?.anim,
            Selection::Text(id) => p.texts.iter().find(|t| t.id == id)?.anim,
            Selection::Shape(id) => p.shape(id)?.anim,
            _ => return None,
        };
        let within = |t: f64| self.time >= t - 1e-6 && self.time <= t + anims.seconds + 1e-6;
        let moving = (anims.enter != Anim::None && within(start)) || (anims.exit != Anim::None && within(end - anims.seconds));
        if !moving {
            return None;
        }
        let mut still = p.clone();
        let anims = match self.selection {
            Selection::Clip(id) | Selection::Overlay(id) => &mut still.any_clip_mut(id)?.anim,
            Selection::Text(id) => &mut still.text_mut(id)?.anim,
            Selection::Shape(id) => &mut still.shape_mut(id)?.anim,
            _ => return None,
        };
        (anims.enter, anims.exit) = (Anim::None, Anim::None);
        Some(still)
    }

    pub(super) fn animate_ui(&mut self, ui: &mut Ui) {
        let wide = self.wide;
        let clip = match self.selection {
            Selection::Clip(id) | Selection::Overlay(id) => Some(id),
            _ => None,
        };
        let text = matches!(self.selection, Selection::Text(_));
        let names: &[&str] = if clip.is_some() { &["In", "Out", "Camera"] } else { &["In", "Out"] };
        self.anim_tab = self.anim_tab.min(names.len() - 1);
        let mut show = false;
        let length = |ui: &mut Ui, a: &mut editor_core::Anims| {
            let moving = !a.is_still();
            let slide = |ui: &mut Ui| {
                let r = Slide::new("Length", 0.1..=2.0, &seconds).neutral(0.5).ui(ui, &mut a.seconds);
                r.drag_stopped() || (r.changed() && r.clicked())
            };
            ui.add_enabled_ui(moving, slide).inner
        };
        let room = ui.available_width();
        // On phones the length is beside the names: less height for the sheet
        // is more for the picture.
        let beside = !wide && clip.is_none() && room > 330.0;
        let row = ui.cursor().min;
        let picked = if beside {
            ui.allocate_ui(egui::vec2(110.0, widgets::FINGER), |ui| widgets::tabs(ui, "animate", widgets::PANEL, names, self.anim_tab)).inner
        } else {
            widgets::tabs(ui, "animate", widgets::PANEL, names, self.anim_tab)
        };
        self.anim_tab = picked.unwrap_or(self.anim_tab);
        let tab = self.anim_tab;
        if beside {
            let rest = egui::Rect::from_min_size(row + egui::vec2(126.0, 0.0), egui::vec2(room - 126.0, widgets::FINGER));
            if let Some(a) = self.anims_mut() {
                show |= length(&mut ui.new_child(egui::UiBuilder::new().max_rect(rest)), a);
            }
        }
        let now = ui.input(|i| i.time);
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
        // Runs for 0.8 s, rests for 0.7 s.
        let p = ((now % 1.5) / 0.8).min(1.0) as f32;
        if let (2, Some(id)) = (tab, clip) {
            let Some(c) = self.project.any_clip_mut(id) else { return };
            super::sheets::chip_rows(ui, wide, "motions", |ui| {
                for m in Motion::ALL {
                    if moving_tile(ui, c.motion == m, m.label(), m == Motion::None, m.pose(now % 2.4, 2.4)).clicked() {
                        c.motion = m;
                        show = m != Motion::None;
                    }
                }
            });
            widgets::note(ui, "Moves slowly for as long as the clip lasts. Lovely on photos.");
        } else {
            let Some(a) = self.anims_mut() else { return };
            let side = if tab == 0 { &mut a.enter } else { &mut a.exit };
            super::sheets::chip_rows(ui, wide, "anims", |ui| {
                for kind in Anim::ALL.into_iter().filter(|k| text || *k != Anim::Type) {
                    let pose = kind.at(if tab == 0 { p } else { 1.0 - p });
                    if moving_tile(ui, *side == kind, kind.label(), kind == Anim::None, pose).clicked() {
                        *side = kind;
                        show = kind != Anim::None;
                    }
                }
            });
            if !beside {
                show |= length(ui, a);
            }
        }
        if show {
            self.show_movement(tab);
        }
    }

    /// Plays the part of the video where the animation just chosen happens.
    fn show_movement(&mut self, tab: usize) {
        let Some((start, end)) = crate::timeline::Item::of(self.selection).and_then(|i| self.span_of(i)) else { return };
        let length = self.anims_mut().map_or(0.5, |a| a.seconds);
        let (from, to) = match tab {
            0 => (start, start + length + 0.4),
            1 => (end - length - 0.4, end),
            _ => (start, start + 3.0),
        };
        self.play_part(from.max(start), to.min(end));
    }

    /// The transition into a clip.
    pub(super) fn transition_ui(&mut self, ui: &mut Ui, id: u64) {
        let wide = self.wide;
        let ctx = ui.ctx().clone();
        let index = self.project.clip_index(id).unwrap_or(0);
        let layout = self.project.layout();
        let overlap = layout.get(index).map_or(0.0, |s| s.overlap);
        if index > 0 {
            let (a, b) = (&self.project.clips[index - 1], &self.project.clips[index]);
            self.transitions.want(&ctx, &self.backend, (a.path.clone(), (a.end - 0.1).max(a.start)), (b.path.clone(), b.start));
        }
        let transitions = &self.transitions;
        let mut show = false;
        let mut apply_all = None;
        let Some(c) = self.project.any_clip_mut(id) else { return };
        super::sheets::chip_rows(ui, wide, "transitions", |ui| {
            for k in TransitionKind::ALL {
                if transition_tile(ui, transitions.tile(k), c.transition.kind == k, k).clicked() {
                    c.transition.kind = k;
                    show = k != TransitionKind::None;
                }
            }
        });
        let on = c.transition.kind != TransitionKind::None;
        ui.add_enabled_ui(on, |ui| {
            let r = Slide::new("Length", 0.1..=2.0, &seconds).neutral(0.5).ui(ui, &mut c.transition.duration);
            show |= r.drag_stopped();
        });
        // Both clips must stay at least twice as long as the overlap.
        if on && overlap + 0.05 < c.transition.duration {
            widgets::note(ui, tf!("Shortened to {n} s to fit these clips", n = decimal(overlap as f64, 1)));
        }
        ui.horizontal_wrapped(|ui| {
            if chip(ui, false, "Use between all clips").clicked() {
                apply_all = Some(c.transition);
            }
        });
        if let Some(t) = apply_all {
            for clip in self.project.clips.iter_mut().skip(1) {
                clip.transition = t;
            }
            self.say(&ctx, if t.kind == TransitionKind::None { "Transitions removed everywhere" } else { "The same transition is now between all clips" });
        }
        if show {
            if let Some(s) = self.project.layout().get(index) {
                self.play_part(s.start - 0.5, s.start + s.overlap + 0.5);
            }
        }
    }
}

fn transition_tile(ui: &mut Ui, picture: Option<&egui::TextureHandle>, on: bool, kind: TransitionKind) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(66.0, 76.0), Sense::click());
    let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let pic = Rect::from_min_size(rect.min, vec2(66.0, 56.0));
    p.rect_filled(pic, 12, RAISED);
    let ink = if on { ACCENT } else { TEXT };
    match picture.filter(|_| kind != TransitionKind::None) {
        Some(tex) => widgets::rounded_image(&p, tex, pic, 12),
        None if kind == TransitionKind::None => {
            p.circle_stroke(pic.center(), 10.0, Stroke::new(2.0, ink));
            p.line_segment([pic.center() + vec2(-6.5, 6.5), pic.center() + vec2(6.5, -6.5)], Stroke::new(2.0, ink));
        }
        None => {}
    }
    widgets::caption(&p, pos2(rect.center().x, rect.bottom()), kind.label(), 11.5, ink, rect.width());
    if on || resp.hovered() {
        let stroke = if on { Stroke::new(2.5, ACCENT) } else { Stroke::new(1.5, Color32::from_white_alpha(120)) };
        p.rect_stroke(pic, 12, stroke, StrokeKind::Inside);
    }
    widgets::named(&resp, ui, on, t(kind.label()));
    resp
}

type Pictures = Vec<(TransitionKind, Frame)>;
type Moment = (PathBuf, f64);

/// Every transition caught in the middle, between the two clips it joins;
/// made in the background when a cut is opened.
#[derive(Default)]
pub(crate) struct TransitionTiles {
    key: Option<(Moment, Moment)>,
    rx: Option<Receiver<Pictures>>,
    tiles: Vec<(TransitionKind, egui::TextureHandle)>,
}

impl TransitionTiles {
    fn want(&mut self, ctx: &egui::Context, backend: &Arc<dyn MediaBackend>, a: Moment, b: Moment) {
        if let Some(done) = self.rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.rx = None;
            self.tiles = done
                .into_iter()
                .map(|(k, f)| {
                    let image = egui::ColorImage::from_rgba_unmultiplied([f.width as usize, f.height as usize], &f.data);
                    (k, ctx.load_texture(format!("transition-{k:?}"), image, egui::TextureOptions::LINEAR))
                })
                .collect();
        }
        let key = (a, b);
        if self.key.as_ref() == Some(&key) {
            return;
        }
        self.key = Some(key.clone());
        let (tx, rx) = channel();
        self.rx = Some(rx);
        let (backend, ctx) = (backend.clone(), ctx.clone());
        std::thread::spawn(move || {
            let small = |(path, t): &Moment, spare: [u8; 3]| -> Frame {
                let read = if editor_core::media::is_image(path) {
                    editor_core::media::load_thumbnail(path, 200).ok()
                } else {
                    backend.thumbnail(path, *t, 200, 200).ok()
                };
                square(read, 132, 112, spare)
            };
            let (a, b) = (small(&key.0, [70, 78, 96]), small(&key.1, [150, 158, 175]));
            let pictures = TransitionKind::ALL
                .into_iter()
                .map(|k| {
                    // A dip is all black (white) half way through.
                    let p = if matches!(k, TransitionKind::DipToBlack | TransitionKind::DipToWhite) { 0.3 } else { 0.45 };
                    (k, transition_frame(k, p, &a, &b))
                })
                .collect();
            let _ = tx.send(pictures);
            ctx.request_repaint();
        });
    }

    fn tile(&self, kind: TransitionKind) -> Option<&egui::TextureHandle> {
        self.tiles.iter().find(|(k, _)| *k == kind).map(|(_, t)| t)
    }
}

/// The middle of a picture at the given size (or one colour without one).
pub(super) fn square(src: Option<Frame>, w: u32, h: u32, spare: [u8; 3]) -> Frame {
    let mut out = Frame::new(w, h);
    let src = src.filter(|s| s.width > 0 && s.height > 0);
    for y in 0..h {
        for x in 0..w {
            let c = match &src {
                Some(s) => {
                    let k = (s.width as f32 / w as f32).min(s.height as f32 / h as f32);
                    let sx = s.width as f32 / 2.0 + (x as f32 + 0.5 - w as f32 / 2.0) * k;
                    let sy = s.height as f32 / 2.0 + (y as f32 + 0.5 - h as f32 / 2.0) * k;
                    let px = s.pixel((sx.max(0.0) as u32).min(s.width - 1), (sy.max(0.0) as u32).min(s.height - 1));
                    [px[0], px[1], px[2]]
                }
                None => spare,
            };
            let i = ((y * w + x) * 4) as usize;
            out.data[i..i + 3].copy_from_slice(&c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_for_the_tiles() {
        let mut wide = Frame::new(300, 100);
        for (i, px) in wide.data.chunks_exact_mut(4).enumerate() {
            let middle = (100..200).contains(&(i % 300));
            px[0] = if middle { 200 } else { 0 };
        }
        let f = square(Some(wide), 50, 50, [0, 0, 0]);
        assert!(f.data.chunks_exact(4).all(|p| p[0] == 200), "the middle of it");
        assert_eq!(square(None, 4, 4, [1, 2, 3]).pixel(2, 2), [1, 2, 3, 255]);
    }
}
