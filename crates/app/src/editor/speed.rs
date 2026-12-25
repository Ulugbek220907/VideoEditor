//! The speed page: one speed for everything or a curve, and playing a clip
//! backwards.

use super::{graphs, Editor, Selection};
use crate::lang::{decimal, t, tf};
use crate::widgets::{self, chip, gap, picture_button, Slide, PANEL};
use crate::Shared;
use editor_core::reverse::{reverse, Part};
use editor_core::{Clip, Curve, Forward, Project, SpeedPoint, MAX_SPEED, MIN_SPEED};
use egui::{pos2, Color32, Pos2, Rect, Stroke, Ui};
use std::path::PathBuf;

const SPEEDS: [f64; 9] = [0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 2.0, 3.0, 4.0];
/// Kept around a reversed clip, so its ends can still be dragged out.
const MARGIN: f64 = 1.0;

/// Speed chips and slider; true when changed.
fn one_speed(ui: &mut Ui, speed: &mut f64) -> bool {
    let before = *speed;
    super::sheets::chip_rows(ui, !widgets::touch(ui.ctx()), "speeds", |ui| {
        for s in SPEEDS {
            if chip(ui, (*speed - s).abs() < 1e-6, &widgets::times(s)).clicked() {
                *speed = s;
            }
        }
    });
    if Slide::new("Speed", MIN_SPEED..=MAX_SPEED, &widgets::times).log().neutral(1.0).ui(ui, speed).changed() {
        // Speeds people can read.
        *speed = (*speed * 20.0).round() / 20.0;
    }
    *speed != before
}

/// Draws a speed curve given as places along the clip (0..1) and speeds.
fn paint_shape(p: &egui::Painter, r: Rect, points: impl Iterator<Item = (f64, f64)>, color: Color32) {
    let r = r.shrink2(egui::vec2(8.0, 7.0));
    let line: Vec<Pos2> = points.map(|(u, v)| pos2(r.left() + u as f32 * r.width(), r.center().y - (v.ln() / 5f64.ln()) as f32 * r.height() / 2.0)).collect();
    p.add(egui::Shape::line(line, Stroke::new(2.0, color)));
}

fn is_curve(points: &[SpeedPoint], curve: Curve, start: f64, end: f64) -> bool {
    let own = curve.points(start, end);
    own.len() == points.len() && own.iter().zip(points).all(|(a, b)| (a.t - b.t).abs() < 1e-3 && (a.speed - b.speed).abs() < 1e-6)
}

fn lasts(source: f64, after: f64) -> String {
    if (after - source).abs() < 0.05 {
        tf!("Lasts {a} s", a = decimal(source, 1))
    } else {
        tf!("{a} s becomes {b} s", a = decimal(source, 1), b = decimal(after, 1))
    }
}

impl Editor {
    /// Changes how a clip plays; the playhead stays on the same picture.
    fn repace(&mut self, id: u64, change: impl FnOnce(&mut Project)) {
        let start = self.clip_start(id);
        let source = self.project.any_clip(id).filter(|c| self.time > start && self.time < start + c.duration()).map(|c| c.source_at(self.time - start));
        change(&mut self.project);
        if let (Some(source), Some(c)) = (source, self.project.any_clip(id)) {
            self.time = self.clip_start(id) + c.local_at(source).max(0.0);
        }
    }

    pub(super) fn clip_speed_ui(&mut self, ui: &mut Ui, id: u64) {
        let Some(c) = self.project.any_clip(id) else { return };
        let curved = self.speed_page.filter(|(of, _)| *of == id).map_or(!c.curve.is_empty(), |(_, curved)| curved);
        if let Some(i) = widgets::tabs(ui, "speed-pages", PANEL, &["One speed", "Curve"], curved as usize) {
            self.speed_page = Some((id, i == 1));
        }
        if curved {
            self.curve_page(ui, id);
        } else {
            let mut speed = if c.curve.is_empty() { c.speed } else { 0.0 };
            // A curve has no one speed; the slider then stands at 1x.
            let shown = speed == 0.0;
            if shown {
                speed = 1.0;
            }
            if one_speed(ui, &mut speed) {
                self.repace(id, |p| p.set_speed(id, speed));
            }
        }
        let Some(c) = self.project.any_clip_mut(id) else { return };
        widgets::note(ui, lasts(c.end - c.start, c.duration()));
        if c.has_audio && !c.detached {
            widgets::switch(ui, "Keep the pitch", "Voices sound natural at any speed", &mut c.keep_pitch);
        }
    }

    fn curve_page(&mut self, ui: &mut Ui, id: u64) {
        let start = self.clip_start(id);
        let Some(c) = self.project.any_clip(id) else { return };
        let (from, to) = (c.start, c.end);
        let mut points = c.curve.clone();
        let playhead = c.source_at(self.time - start);
        let mut picked = false;
        widgets::swipe_row(ui, "curves", PANEL, |ui| {
            ui.spacing_mut().item_spacing.x = gap::S;
            if picture_button(ui, points.is_empty(), "None", |p, r, c| paint_shape(p, r, [(0.0, 1.0), (1.0, 1.0)].into_iter(), c)).clicked() {
                points.clear();
            }
            for curve in Curve::ALL {
                let on = is_curve(&points, curve, from, to);
                if picture_button(ui, on, curve.label(), |p, r, c| paint_shape(p, r, curve.shape().iter().copied(), c)).clicked() {
                    points = curve.points(from, to);
                    picked = true;
                }
            }
        });
        ui.add_space(gap::S);
        graphs::speed_editor(ui, &mut points, (from, to), Some(playhead), &mut self.curve_drag);
        ui.add(egui::Label::new(egui::RichText::new(t("Tap to add a point, drag to shape it, double tap to remove")).small().color(widgets::DIM)).wrap());
        if self.project.any_clip(id).is_some_and(|c| c.curve != points) {
            self.repace(id, |p| {
                if points.is_empty() {
                    p.set_speed(id, 1.0);
                }
                p.set_curve(id, points);
            });
        }
        if picked {
            let length = self.project.any_clip(id).map_or(0.0, Clip::duration);
            self.play_part(start, start + length);
        }
    }

    pub(super) fn sound_speed_ui(&mut self, ui: &mut Ui, id: u64) {
        let Some(a) = self.project.audio.iter().find(|a| a.id == id) else { return };
        let mut speed = a.speed;
        if one_speed(ui, &mut speed) {
            self.project.set_audio_speed(id, speed);
        }
        let Some(a) = self.project.audio_mut(id) else { return };
        widgets::note(ui, lasts(a.src_out - a.src_in, a.duration()));
        widgets::switch(ui, "Keep the pitch", "Voices and music sound natural at any speed", &mut a.keep_pitch);
    }

    /// Lets the selected clip play backwards, or forwards again.
    pub(super) fn reverse_selection(&mut self, ctx: &egui::Context, shared: &Shared) {
        let (Selection::Clip(id) | Selection::Overlay(id)) = self.selection else { return };
        let Some(c) = self.project.any_clip(id) else { return };
        if let Some(f) = c.forward.clone() {
            // Kept, in case it is turned around once more.
            self.reversed.retain(|(_, file)| *file != c.path);
            self.reversed.push((f, c.path.clone()));
            self.project.turn_around(id, None);
            self.say(ctx, "Plays forwards again");
            return;
        }
        let covers = |f: &Forward| f.path == c.path && f.from <= c.start + 1e-6 && f.to >= c.end - 1e-6;
        if let Some((f, file)) = self.reversed.iter().find(|(f, file)| covers(f) && file.exists()) {
            let part = (file.clone(), f.from, f.to);
            self.turned(ctx, id, part);
            return;
        }
        let (path, from, to) = (c.path.clone(), (c.start - MARGIN).max(0.0), (c.end + MARGIN).min(c.src_duration.max(c.end)));
        let audio = c.has_audio;
        let folder = self.prefs_path.with_file_name("reversed");
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
        let file = folder.join(format!("{stamp}.mp4"));
        let (w, h) = self.project.settings.size();
        let (side, fps) = (w.max(h), self.project.settings.fps.clamp(30, 60));
        let (backend, tmp) = (self.backend.clone(), shared.dirs.tmp.clone());
        self.start_job(ctx, "Reversing the clip", move |progress, cancel| {
            std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
            let _ = std::fs::create_dir_all(&tmp);
            // Some phones cannot write big videos: smaller ones still can.
            let mut result = Err(String::new());
            for max_side in [side, 1920, 1280].into_iter().filter(|s| *s <= side) {
                let part = Part { path: &path, from, to, fps, max_side, audio };
                result = reverse(&part, backend.as_ref(), &file, &tmp, progress, cancel);
                if result.is_ok() || cancel.load(std::sync::atomic::Ordering::Relaxed) {
                    break;
                }
            }
            result?;
            Ok(Box::new(move |editor: &mut Editor, ctx: &egui::Context| editor.turned(ctx, id, (file, from, to))))
        });
    }

    fn turned(&mut self, ctx: &egui::Context, id: u64, part: (PathBuf, f64, f64)) {
        if self.project.turn_around(id, Some(part)) {
            self.say(ctx, "Plays backwards. Tap Reverse again to undo that.");
        }
    }
}
