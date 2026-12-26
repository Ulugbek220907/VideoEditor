//! The row under the phone's timeline: the whole video in small, to go to
//! any moment of it at once, with a button on either side to see more or
//! less of it, and one that splits. All of it works with one thumb.

use super::{Editor, Selection};
use crate::lang::t;
use crate::timeline::{Item, Track, MAP_H};
use crate::widgets::{self, gap, strong, Icon, ACCENT, DIM, FINGER, RAISED, TEXT};
use egui::{pos2, vec2, Color32, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};

/// How tall the video is drawn.
const STRIP: f32 = 30.0;

impl Editor {
    pub(super) fn map_ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), MAP_H), Sense::hover());
        let some = self.project.duration() > 0.0;

        // Splitting is what is done most: always in the same place.
        let word = ui.painter().layout_no_wrap(t("Split").to_owned(), strong(13.0), TEXT);
        let wide = word.size().x + 44.0;
        let wide = if row.width() >= 350.0 && wide <= 124.0 { wide } else { FINGER };
        let split = Rect::from_min_max(pos2(row.right() - wide - gap::XS, row.top()), pos2(row.right() - gap::XS, row.bottom()));
        let resp = ui.interact(split, ui.scope_id().with("split"), if some { Sense::click() } else { Sense::hover() });
        let ink = if some { TEXT } else { DIM.gamma_multiply(0.45) };
        ui.painter().rect_filled(split.shrink2(vec2(2.0, 6.0)), 10, if resp.is_pointer_button_down_on() { ACCENT.gamma_multiply(0.35) } else { RAISED });
        if wide > FINGER {
            Icon::Split.paint_sized(ui.painter(), split.left_center() + vec2(19.0, 0.0), ink, 0.8);
            ui.painter().galley_with_override_text_color(split.left_center() + vec2(33.0, -word.size().y / 2.0), word, ink);
        } else {
            Icon::Split.paint_sized(ui.painter(), split.center(), ink, 0.9);
        }
        if resp.clicked() {
            self.playing = false;
            let before = self.project.clips.len() + self.project.texts.len() + self.project.audio.len() + self.project.overlays.len();
            self.split(&ctx);
            let after = self.project.clips.len() + self.project.texts.len() + self.project.audio.len() + self.project.overlays.len();
            if after > before {
                crate::platform::haptic();
            }
        }

        let away = Rect::from_min_size(row.left_top(), Vec2::splat(FINGER));
        let closer = Rect::from_min_size(pos2(split.left() - FINGER, row.top()), Vec2::splat(FINGER));
        for (r, icon, name, factor) in [(away, Icon::ZoomOut, "Zoom out", 1.0 / 1.7), (closer, Icon::ZoomIn, "Zoom in", 1.7f32)] {
            let resp = ui.interact(r, ui.scope_id().with(name), if some { Sense::click() } else { Sense::hover() });
            let held = some && resp.is_pointer_button_down_on();
            if held {
                ui.painter().circle_filled(r.center(), 20.0, RAISED);
                // Held, it goes on.
                let (since, dt) = ctx.input(|i| (i.pointer.press_start_time().map_or(0.0, |s| i.time - s), i.stable_dt.min(0.05)));
                if since > 0.35 {
                    self.zoom_by(&ctx, factor.powf(dt * 4.0));
                }
                ctx.request_repaint();
            }
            icon.paint(ui.painter(), r.center(), ink);
            if resp.clicked() {
                self.zoom_by(&ctx, factor);
            }
        }

        let area = Rect::from_min_max(pos2(away.right(), row.top()), pos2(closer.left(), row.bottom()));
        self.strip_ui(ui, area.shrink2(vec2(2.0, 0.0)), row.width());
    }

    /// The whole video, what of it the timeline shows, and where the
    /// playhead is.
    fn strip_ui(&mut self, ui: &mut Ui, area: Rect, screen: f32) {
        let duration = self.project.duration();
        let strip = Rect::from_center_size(area.center(), vec2(area.width(), STRIP));
        let p = ui.painter().with_clip_rect(area);
        p.rect_filled(strip, 7, widgets::BG);
        if duration <= 0.0 {
            return;
        }
        let resp = ui.interact(area, ui.scope_id().with("whole video"), Sense::click_and_drag());
        let inner = strip.shrink2(vec2(5.0, 4.0));
        let x_of = |t: f64| inner.left() + (t / duration) as f32 * inner.width();
        if let Some(at) = resp.interact_pointer_pos().filter(|_| resp.clicked() || resp.dragged()) {
            let to = ((at.x - inner.left()) / inner.width()).clamp(0.0, 1.0) as f64 * duration;
            let ctx = ui.ctx().clone();
            if resp.clicked() {
                self.go_to(&ctx, to);
            } else {
                self.playing = false;
                self.time = to;
            }
        }

        // The clips over a thin line for everything that is on each track.
        let selected = Item::of(self.selection);
        let lines: Vec<_> = Track::ALL.into_iter().map(|k| (k.color(), self.items(k))).filter(|(_, items)| !items.is_empty()).collect();
        let clips = Rect::from_min_max(inner.min, pos2(inner.right(), inner.bottom() - lines.len() as f32 * 4.0));
        for (c, s) in self.project.clips.iter().zip(self.project.layout()) {
            let own = self.selection == Selection::Clip(c.id);
            let r = Rect::from_x_y_ranges(x_of(s.start)..=(x_of(s.end) - 1.0).max(x_of(s.start) + 0.5), clips.y_range());
            p.rect_filled(r, 2.0f32.min(r.width() / 3.0), if own { ACCENT } else { Color32::from_gray(112) });
        }
        for (k, (color, items)) in lines.iter().enumerate() {
            let y = clips.bottom() + 1.5 + k as f32 * 4.0;
            for (item, start, end) in items {
                let r = Rect::from_x_y_ranges(x_of(*start)..=x_of(end.min(duration)).max(x_of(*start) + 1.0), y..=y + 2.5);
                p.rect_filled(r, 1, if Some(*item) == selected { Color32::WHITE } else { *color });
            }
        }

        // What the timeline shows of it.
        let half = (screen / 2.0 / self.zoom) as f64;
        let window = Rect::from_x_y_ranges(x_of((self.time - half).max(0.0))..=x_of((self.time + half).min(duration)), strip.y_range()).expand2(vec2(2.0, 0.0));
        p.rect_filled(window, 6, Color32::from_white_alpha(if resp.dragged() { 44 } else { 22 }));
        p.rect_stroke(window, 6, Stroke::new(1.5, Color32::from_white_alpha(190)), StrokeKind::Inside);
        let x = x_of(self.time);
        p.rect_filled(Rect::from_x_y_ranges(x - 1.0..=x + 1.0, strip.y_range()), 1, Color32::WHITE);
    }
}
