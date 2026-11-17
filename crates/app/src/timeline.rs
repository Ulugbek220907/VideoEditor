//! The timeline: clips, text and audio scroll under a fixed centre playhead.

use crate::editor::{Editor, Selection};
use crate::widgets::{self, ACCENT, DIM, PANEL, TEXT};
use editor_core::{TransitionKind, MIN_CLIP};
use egui::{Align2, Color32, FontId, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};

/// What the current drag gesture on the timeline is doing.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Drag {
    None,
    Scrub,
    ClipStart(u64),
    ClipEnd(u64),
    TextMove(u64),
    TextStart(u64),
    TextEnd(u64),
    OverlayMove(u64),
    OverlayStart(u64),
    OverlayEnd(u64),
    AudioMove(u64),
    AudioStart(u64),
    AudioEnd(u64),
}

const RULER_H: f32 = 20.0;
const VIDEO_H: f32 = 58.0;
const SMALL_H: f32 = 28.0;
const GAP: f32 = 6.0;
pub const HEIGHT: f32 = RULER_H + VIDEO_H + SMALL_H * 3.0 + GAP * 4.0 + 4.0;
/// How far outside an item's edge a finger still grabs its trim handle.
const HANDLE_REACH: f32 = 24.0;

const TEXT_COLOR: Color32 = Color32::from_rgb(232, 121, 249);
const AUDIO_COLOR: Color32 = Color32::from_rgb(96, 165, 250);
const OVERLAY_COLOR: Color32 = Color32::from_rgb(251, 146, 60);

impl Editor {
    pub(crate) fn timeline_ui(&mut self, ui: &mut Ui) {
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), HEIGHT), Sense::click_and_drag());
        let painter = ui.painter().with_clip_rect(rect);
        painter.rect_filled(rect, 0, PANEL);

        if resp.hovered() || resp.dragged() {
            let zoom = ui.input(|i| i.zoom_delta());
            if zoom != 1.0 {
                self.zoom = (self.zoom * zoom).clamp(8.0, 600.0);
            }
        }

        let zoom = self.zoom;
        let time = self.time;
        let cx = rect.center().x;
        let x_of = |t: f64| cx + ((t - time) as f32) * zoom;
        let video_y = rect.top() + RULER_H + GAP;
        let overlay_y = video_y + VIDEO_H + GAP;
        let text_y = overlay_y + SMALL_H + GAP;
        let audio_y = text_y + SMALL_H + GAP;
        let row = |y: f32, h: f32, t0: f64, t1: f64| Rect::from_min_max(egui::pos2(x_of(t0), y), egui::pos2(x_of(t1), y + h));

        let spans = self.project.layout();
        let duration = self.project.duration();

        // Item rectangles for hit testing and painting.
        let clips: Vec<(u64, Rect)> =
            self.project.clips.iter().zip(&spans).map(|(c, s)| (c.id, row(video_y, VIDEO_H, s.start, s.end))).collect();
        let overlays: Vec<(u64, Rect)> = self
            .project
            .overlays
            .iter()
            .map(|o| (o.clip.id, row(overlay_y, SMALL_H, o.start, o.start + o.clip.duration())))
            .collect();
        let texts: Vec<(u64, Rect)> =
            self.project.texts.iter().map(|t| (t.id, row(text_y, SMALL_H, t.start, t.start + t.duration))).collect();
        let audios: Vec<(u64, Rect)> =
            self.project.audio.iter().map(|a| (a.id, row(audio_y, SMALL_H, a.start, a.start + a.duration()))).collect();
        let find = |list: &[(u64, Rect)], id: u64| list.iter().find(|(i, _)| *i == id).map(|(_, r)| *r);

        // --- gestures ---
        if resp.drag_started() {
            let pos = ui.input(|i| i.pointer.press_origin()).unwrap_or(rect.center());
            // Which part of the selected item, if any, was grabbed.
            let part = |r: Rect| -> Option<u8> {
                if !r.expand2(Vec2::new(HANDLE_REACH, 4.0)).contains(pos) {
                    return None;
                }
                let grab = (r.width() / 3.0).min(HANDLE_REACH);
                Some(if pos.x < r.left() + grab {
                    0
                } else if pos.x > r.right() - grab {
                    2
                } else {
                    1
                })
            };
            self.drag = match self.selection {
                Selection::Clip(id) => match find(&clips, id).and_then(part) {
                    Some(0) => Drag::ClipStart(id),
                    Some(2) => Drag::ClipEnd(id),
                    _ => Drag::Scrub,
                },
                Selection::Text(id) => match find(&texts, id).and_then(part) {
                    Some(0) => Drag::TextStart(id),
                    Some(1) => Drag::TextMove(id),
                    Some(2) => Drag::TextEnd(id),
                    _ => Drag::Scrub,
                },
                Selection::Overlay(id) => match find(&overlays, id).and_then(part) {
                    Some(0) => Drag::OverlayStart(id),
                    Some(1) => Drag::OverlayMove(id),
                    Some(2) => Drag::OverlayEnd(id),
                    _ => Drag::Scrub,
                },
                Selection::Audio(id) => match find(&audios, id).and_then(part) {
                    Some(0) => Drag::AudioStart(id),
                    Some(1) => Drag::AudioMove(id),
                    Some(2) => Drag::AudioEnd(id),
                    _ => Drag::Scrub,
                },
                Selection::None => Drag::Scrub,
            };
        }
        if resp.dragged() {
            let dt = (resp.drag_delta().x / zoom) as f64;
            let p = &mut self.project;
            match self.drag {
                Drag::None => {}
                Drag::Scrub => {
                    self.playing = false;
                    self.time = (self.time - dt).clamp(0.0, duration);
                }
                Drag::ClipStart(id) => {
                    if let Some(c) = p.clip(id) {
                        let (start, end, speed) = (c.start, c.end, c.speed);
                        let before = c.duration();
                        p.trim_clip(id, start + dt * speed, end);
                        // Keep the rest of the timeline still under the finger.
                        let change = p.clip(id).map_or(0.0, |c| c.duration()) - before;
                        self.time = (self.time + change).max(0.0);
                    }
                }
                Drag::ClipEnd(id) => {
                    if let Some(c) = p.clip(id) {
                        let (start, end, speed) = (c.start, c.end, c.speed);
                        p.trim_clip(id, start, end + dt * speed);
                    }
                }
                Drag::TextMove(id) => {
                    if let Some(t) = p.text_mut(id) {
                        t.start = (t.start + dt).max(0.0);
                    }
                }
                Drag::TextStart(id) => {
                    if let Some(t) = p.text_mut(id) {
                        let d = dt.clamp(-t.start, t.duration - MIN_CLIP);
                        t.start += d;
                        t.duration -= d;
                    }
                }
                Drag::TextEnd(id) => {
                    if let Some(t) = p.text_mut(id) {
                        t.duration = (t.duration + dt).max(MIN_CLIP);
                    }
                }
                Drag::OverlayMove(id) => {
                    if let Some(o) = p.overlay_mut(id) {
                        o.start = (o.start + dt).max(0.0);
                    }
                }
                Drag::OverlayStart(id) => {
                    if let Some(c) = p.any_clip(id) {
                        let (start, end, speed, before) = (c.start, c.end, c.speed, c.duration());
                        p.trim_clip(id, start + dt * speed, end);
                        let change = before - p.any_clip(id).map_or(before, |c| c.duration());
                        if let Some(o) = p.overlay_mut(id) {
                            o.start = (o.start + change).max(0.0);
                        }
                    }
                }
                Drag::OverlayEnd(id) => {
                    if let Some(c) = p.any_clip(id) {
                        let (start, end, speed) = (c.start, c.end, c.speed);
                        p.trim_clip(id, start, end + dt * speed);
                    }
                }
                Drag::AudioMove(id) => {
                    if let Some(a) = p.audio_mut(id) {
                        a.start = (a.start + dt).max(0.0);
                    }
                }
                Drag::AudioStart(id) => {
                    if let Some(a) = p.audio_mut(id) {
                        let d = dt.clamp((-a.src_in).max(-a.start), a.duration() - MIN_CLIP);
                        a.src_in += d;
                        a.start += d;
                    }
                }
                Drag::AudioEnd(id) => {
                    if let Some(a) = p.audio_mut(id) {
                        a.src_out = (a.src_out + dt).clamp(a.src_in + MIN_CLIP, a.src_duration.max(a.src_in + MIN_CLIP));
                    }
                }
            }
        }
        if resp.drag_stopped() {
            self.drag = Drag::None;
        }
        if resp.clicked() {
            if let Some(pos) = resp.interact_pointer_pos() {
                let hit = |list: &[(u64, Rect)]| list.iter().rev().find(|(_, r)| r.contains(pos)).map(|(id, _)| *id);
                let new = if let Some(id) = hit(&texts) {
                    Selection::Text(id)
                } else if let Some(id) = hit(&overlays) {
                    Selection::Overlay(id)
                } else if let Some(id) = hit(&audios) {
                    Selection::Audio(id)
                } else if let Some(id) = hit(&clips) {
                    Selection::Clip(id)
                } else {
                    Selection::None
                };
                self.select(if new == self.selection { Selection::None } else { new });
            }
        }

        // --- ruler ---
        let step = [0.5, 1.0, 2.0, 5.0, 10.0, 30.0, 60.0, 300.0].into_iter().find(|s| *s as f32 * zoom >= 64.0).unwrap_or(600.0);
        let first = ((time - (cx - rect.left()) as f64 / zoom as f64) / step).floor().max(0.0) as i64;
        for n in first.. {
            let t = n as f64 * step;
            let x = x_of(t);
            if x > rect.right() {
                break;
            }
            painter.line_segment([egui::pos2(x, rect.top() + 13.0), egui::pos2(x, rect.top() + RULER_H)], Stroke::new(1.0, DIM));
            let label = if step < 1.0 { widgets::fmt_time(t) } else { format!("{}:{:02}", (t / 60.0) as u32, (t % 60.0) as u32) };
            painter.text(egui::pos2(x + 3.0, rect.top() + 1.0), Align2::LEFT_TOP, label, FontId::proportional(10.0), DIM);
        }

        // --- video clips ---
        if self.project.clips.is_empty() {
            painter.text(egui::pos2(cx + 10.0, video_y + VIDEO_H / 2.0), Align2::LEFT_CENTER, "Tap Media to add", FontId::proportional(13.0), DIM);
        }
        for ((clip, (id, r)), span) in self.project.clips.iter().zip(&clips).zip(&spans) {
            if r.right() < rect.left() || r.left() > rect.right() {
                continue;
            }
            let selected = self.selection == Selection::Clip(*id);
            let inner = r.shrink2(Vec2::new(1.0, 0.0));
            painter.rect_filled(inner, 6, Color32::from_rgb(52, 56, 66));
            if let Some(tex) = self.thumbs.get(ui.ctx(), &clip.path, clip.start) {
                let [w, h] = tex.size();
                let tile_w = VIDEO_H * w as f32 / h as f32;
                let tiles = painter.with_clip_rect(inner.intersect(rect));
                let mut x = inner.left();
                while x < inner.right().min(rect.right()) {
                    if x + tile_w > rect.left() {
                        let tile = Rect::from_min_size(egui::pos2(x, inner.top()), Vec2::new(tile_w, VIDEO_H));
                        tiles.image(tex.id(), tile, Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
                    }
                    x += tile_w;
                }
            }
            let label = format!("{:.1}s{}", clip.duration(), if clip.speed != 1.0 { format!("  {}x", clip.speed) } else { String::new() });
            let labels = painter.with_clip_rect(inner.intersect(rect));
            let pos = inner.left_bottom() + Vec2::new(5.0, -4.0);
            labels.text(pos + Vec2::splat(1.0), Align2::LEFT_BOTTOM, &label, FontId::proportional(10.5), Color32::BLACK);
            labels.text(pos, Align2::LEFT_BOTTOM, &label, FontId::proportional(10.5), Color32::WHITE);
            if clip.transition.kind != TransitionKind::None && span.overlap > 0.0 {
                // A diamond marks the transition into this clip.
                let c = egui::pos2(r.left() + span.overlap as f32 * zoom / 2.0, r.center().y);
                let d = 7.0;
                let diamond = vec![c + Vec2::new(0.0, -d), c + Vec2::new(d, 0.0), c + Vec2::new(0.0, d), c + Vec2::new(-d, 0.0)];
                painter.add(egui::Shape::convex_polygon(diamond, Color32::WHITE, Stroke::new(1.5, Color32::BLACK)));
            }
            if selected {
                paint_selection(&painter, *r, ACCENT);
            }
        }

        // --- text and audio rows ---
        for (t, (id, r)) in self.project.texts.iter().zip(&texts) {
            let label = t.text.replace('\n', " ");
            paint_item(&painter, rect, *r, TEXT_COLOR, &label, self.selection == Selection::Text(*id));
        }
        for (o, (id, r)) in self.project.overlays.iter().zip(&overlays) {
            let name = o.clip.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            paint_item(&painter, rect, *r, OVERLAY_COLOR, &name, self.selection == Selection::Overlay(*id));
        }
        for (a, (id, r)) in self.project.audio.iter().zip(&audios) {
            let name = a.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            paint_item(&painter, rect, *r, AUDIO_COLOR, &name, self.selection == Selection::Audio(*id));
        }

        // End of video marker and the playhead.
        if duration > 0.0 {
            let x = x_of(duration);
            painter.line_segment([egui::pos2(x, video_y), egui::pos2(x, rect.bottom())], Stroke::new(1.0, DIM.gamma_multiply(0.5)));
        }
        painter.line_segment([egui::pos2(cx, rect.top()), egui::pos2(cx, rect.bottom())], Stroke::new(2.0, TEXT));
        painter.circle_filled(egui::pos2(cx, rect.top() + 3.0), 4.0, TEXT);
    }
}

fn paint_selection(painter: &egui::Painter, r: Rect, color: Color32) {
    painter.rect_stroke(r, 6, Stroke::new(2.5, color), StrokeKind::Inside);
    // Grab handles on both edges.
    for x in [r.left(), r.right()] {
        let handle = Rect::from_center_size(egui::pos2(x, r.center().y), Vec2::new(8.0, (r.height() * 0.6).max(14.0)));
        painter.rect_filled(handle, 4, Color32::WHITE);
    }
}

fn paint_item(painter: &egui::Painter, bounds: Rect, r: Rect, color: Color32, label: &str, selected: bool) {
    if r.right() < bounds.left() || r.left() > bounds.right() {
        return;
    }
    painter.rect_filled(r, 6, color.gamma_multiply(0.45));
    painter.rect_stroke(r, 6, Stroke::new(1.0, color), StrokeKind::Inside);
    let clip = painter.with_clip_rect(r.shrink(3.0).intersect(bounds));
    clip.text(r.left_center() + Vec2::new(7.0, 0.0), Align2::LEFT_CENTER, label, FontId::proportional(11.5), Color32::WHITE);
    if selected {
        paint_selection(painter, r, Color32::WHITE);
    }
}
