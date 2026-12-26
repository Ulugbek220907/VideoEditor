//! All clips of the main track side by side, in tiles that are easy to hit:
//! to put them in order, and to change or delete several at once.

use super::Editor;
use crate::lang::{tf, tn};
use crate::platform::haptic;
use crate::widgets::{self, chip, fmt_clock, gap, note, strong, Hint, Icon, Slide, ACCENT, ON_ACCENT, PANEL, RAISED};
use editor_core::ClipKind;
use egui::{vec2, Align2, Color32, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};

/// A finger that rests this long on a clip picks it up.
const HOLD: f64 = 0.28;
/// How far a mouse goes before a click has become a drag.
const PULL: f32 = 6.0;

/// What the page remembers.
#[derive(Default)]
pub(super) struct ArrangePage {
    pub(super) chosen: Vec<u64>,
    /// The clip under the finger, where and when that went down on it, and
    /// whether it was picked up.
    held: Option<(u64, Pos2, f64, bool)>,
    /// Where the clips are, for the tests.
    #[cfg(test)]
    pub(super) places: Vec<Rect>,
    /// When the page was drawn last.
    pass: u64,
}

impl Editor {
    pub(super) fn arrange_ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let touch = widgets::touch(&ctx);
        // Opened anew, nothing is chosen.
        let pass = ctx.cumulative_pass_nr();
        if pass > self.arrange.pass + 1 {
            self.arrange = ArrangePage::default();
        }
        self.arrange.pass = pass;
        let clips = &self.project.clips;
        if clips.is_empty() {
            // The last one was deleted here.
            self.sheet = super::Sheet::None;
            return;
        }
        self.arrange.chosen.retain(|id| clips.iter().any(|c| c.id == *id));
        self.arrange_actions(ui);
        note(ui, if touch { "Tap clips to choose them. Hold one and move it to change the order." } else { "Click clips to choose them. Drag them to change the order." });
        ui.add_space(gap::S);

        let gap = gap::S;
        let side = widgets::cell(ui, if touch { 84.0 } else { 78.0 }, gap);
        let count = self.project.clips.len();
        let cols = (((ui.available_width() + gap) / (side + gap)).floor() as usize).max(1);
        let rows = count.div_ceil(cols);
        let (all, _) = ui.allocate_exact_size(vec2(ui.available_width(), rows as f32 * (side + gap) - gap), Sense::hover());
        let place = |i: usize| Rect::from_min_size(all.min + vec2((i % cols) as f32, (i / cols) as f32) * (side + gap), Vec2::splat(side));
        let (now, down) = ctx.input(|i| (i.time, i.pointer.primary_down()));
        let pointer = widgets::pointer(&ctx);
        let clip = ui.clip_rect();
        #[cfg(test)]
        {
            self.arrange.places = (0..count).map(place).collect();
        }

        // Before which clip those in hand would go.
        let lifted = self.arrange.held.filter(|h| h.3).map(|h| h.0);
        let target = lifted.zip(pointer).map(|(_, at)| {
            let row = (((at.y - all.top()) / (side + gap)).floor().max(0.0) as usize).min(rows - 1);
            let col = (((at.x - all.left()) / (side + gap) + 0.5).floor().max(0.0) as usize).min(cols);
            (row * cols + col).min(count)
        });
        let in_hand = |page: &ArrangePage, id: u64| if page.chosen.contains(&id) { page.chosen.clone() } else { vec![id] };
        let moving = lifted.map(|id| in_hand(&self.arrange, id)).unwrap_or_default();

        let mut tapped = None;
        for i in 0..count {
            let rect = place(i);
            if !clip.intersects(rect) {
                continue;
            }
            let c = &self.project.clips[i];
            let id = c.id;
            let resp = ui.interact(rect, ui.scope_id().with(("arrange", id)), Sense::click());
            if resp.clicked() && lifted.is_none() {
                tapped = Some(id);
            }
            if resp.is_pointer_button_down_on() && self.arrange.held.is_none() {
                if let Some(at) = pointer {
                    self.arrange.held = Some((id, at, now, false));
                }
            }
            let (path, at) = (c.path.clone(), if c.kind == ClipKind::Image { 0.0 } else { c.start + 0.1 });
            let length = c.duration();
            let p = ui.painter();
            p.rect_filled(rect, 12, RAISED);
            if let Some(tex) = self.thumbs.get(&ctx, &path, at, crate::thumbs::LARGE) {
                widgets::rounded_image(p, tex, rect, 12);
            }
            let badge = |at: Pos2, align: Align2, text: String| {
                let words = p.layout_no_wrap(text, strong(11.0), Color32::WHITE);
                let r = align.anchor_size(at, words.size() + vec2(8.0, 4.0));
                p.rect_filled(r, 5, Color32::from_black_alpha(170));
                p.galley(r.min + vec2(4.0, 2.0), words, Color32::WHITE);
            };
            badge(rect.left_top() + vec2(5.0, 5.0), Align2::LEFT_TOP, (i + 1).to_string());
            badge(rect.right_bottom() - vec2(5.0, 5.0), Align2::RIGHT_BOTTOM, if length < 10.0 { tf!("{n} s", n = format!("{length:.1}")) } else { fmt_clock(length) });
            if self.arrange.chosen.contains(&id) {
                p.rect_stroke(rect, 12, Stroke::new(3.0, ACCENT), StrokeKind::Inside);
                let c = rect.right_top() + vec2(-16.0, 16.0);
                p.circle_filled(c, 11.0, ACCENT);
                Icon::Check.paint(p, c, ON_ACCENT);
            }
            if moving.contains(&id) {
                p.rect_filled(rect, 12, PANEL.gamma_multiply(0.72));
            }
        }

        if let Some(id) = tapped {
            match self.arrange.chosen.iter().position(|c| *c == id) {
                Some(k) => {
                    self.arrange.chosen.remove(k);
                }
                None => self.arrange.chosen.push(id),
            }
            // The picture above shows which one it is.
            self.playing = false;
            self.time = self.clip_start(id);
        }

        if let Some((id, from, since, up)) = self.arrange.held {
            let far = pointer.map_or(0.0, |p| (p - from).length());
            if !down {
                self.arrange.held = None;
                if let (true, Some(before)) = (up, target) {
                    let ids = in_hand(&self.arrange, id);
                    if self.project.move_clips(&ids, before) {
                        haptic();
                        self.time = self.clip_start(id);
                    }
                }
            } else if !up {
                let ready = if touch { now - since >= HOLD } else { far > PULL };
                if ready {
                    haptic();
                    self.playing = false;
                    self.arrange.held = Some((id, from, since, true));
                    // The page does not scroll along.
                    ctx.set_dragged_id(ui.scope_id().with("arrange-held"));
                    ctx.request_repaint();
                } else if touch && far > PULL {
                    // The page is being scrolled.
                    self.arrange.held = Some((id, from, f64::INFINITY, false));
                } else if touch {
                    ctx.request_repaint_after_secs(0.05);
                }
            }
        }

        if let (Some(id), Some(at), Some(before)) = (lifted, pointer, target) {
            // Where they would go: at the end of a row rather than at the
            // start of the next one when the finger is there.
            let p = ui.painter();
            let after = before > 0 && (before == count || before % cols == 0) && at.x > all.left() + (side + gap) / 2.0;
            let x = if after { place(before - 1).right() + gap / 2.0 } else { place(before).left() - gap / 2.0 };
            let y = place(if after { before - 1 } else { before }).y_range();
            p.rect_filled(Rect::from_x_y_ranges(x - 2.0..=x + 2.0, y), 2, ACCENT);
            // Those in hand, under the finger.
            let above = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("arrange-hand")));
            let r = Rect::from_center_size(at - vec2(0.0, if touch { side * 0.4 } else { 0.0 }), Vec2::splat(side * 0.92));
            if moving.len() > 1 {
                above.rect_filled(r.translate(vec2(6.0, 6.0)), 12, RAISED);
            }
            if let Some(c) = self.project.clip(id) {
                let (path, at) = (c.path.clone(), if c.kind == ClipKind::Image { 0.0 } else { c.start + 0.1 });
                above.rect_filled(r, 12, RAISED);
                if let Some(tex) = self.thumbs.get(&ctx, &path, at, crate::thumbs::LARGE) {
                    widgets::rounded_image(&above, tex, r, 12);
                }
            }
            above.rect_stroke(r, 12, Stroke::new(2.0, Color32::WHITE), StrokeKind::Outside);
            if moving.len() > 1 {
                above.circle_filled(r.right_top(), 12.0, ACCENT);
                above.text(r.right_top(), Align2::CENTER_CENTER, moving.len(), strong(12.5), ON_ACCENT);
            }
            // More of the page comes into sight near its edges.
            let near = 36.0;
            let push = if at.y < clip.top() + near { 1.0 } else if at.y > clip.bottom() - near { -1.0 } else { 0.0 };
            if push != 0.0 {
                ui.scroll_with_delta_animation(vec2(0.0, push * 420.0 * ctx.input(|i| i.stable_dt).min(0.05)), egui::style::ScrollAnimation::none());
                ctx.request_repaint();
            }
        }
    }

    /// What can be done with the chosen clips.
    fn arrange_actions(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let chosen = self.arrange.chosen.clone();
        let count = self.project.clips.len();
        super::sheets::chip_rows(ui, self.wide, "arrange-actions", |ui| {
            let every = chosen.len() == count;
            if chip(ui, every, "All").clicked() {
                self.arrange.chosen = if every { Vec::new() } else { self.project.clips.iter().map(|c| c.id).collect() };
            }
            ui.add_enabled_ui(!chosen.is_empty(), |ui| {
                if chip(ui, false, "Duplicate").hint("Copies right after them").clicked() {
                    self.arrange.chosen = self.project.duplicate_clips(&chosen);
                    self.say(&ctx, tn!(chosen.len(), "{n} clip duplicated|{n} clips duplicated"));
                }
                if chip(ui, false, "Delete").clicked() {
                    chosen.iter().for_each(|id| {
                        self.project.remove_clip(*id);
                    });
                    self.arrange.chosen.clear();
                    self.fix_selection();
                    self.say(&ctx, tn!(chosen.len(), "{n} clip deleted|{n} clips deleted"));
                }
            });
            if chip(ui, false, "Shuffle").hint("Puts all clips in a random order").clicked() {
                let seed = ctx.input(|i| (i.time * 1000.0) as u64);
                self.project.shuffle_clips(seed);
                haptic();
            }
        });
        // Photos all shown for as long: the chosen ones, or every one.
        let photo = |c: &editor_core::Clip| c.kind == ClipKind::Image && (chosen.is_empty() || chosen.contains(&c.id));
        let lengths: Vec<f64> = self.project.clips.iter().filter(|c| photo(c)).map(|c| c.duration()).collect();
        if let Some(first) = lengths.first() {
            let mut length = *first as f32;
            let show = |v: f64| tf!("{n} s", n = format!("{v:.1}"));
            if Slide::new("Photos", 0.3..=10.0, &show).log().ui(ui, &mut length).changed() {
                for c in self.project.clips.iter_mut().filter(|c| photo(c)) {
                    c.end = c.start + length as f64 * c.speed;
                }
            }
        }
    }
}
