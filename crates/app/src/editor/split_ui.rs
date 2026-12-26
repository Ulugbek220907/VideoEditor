//! Split screens: patterns that put the pictures seen at the playhead side by
//! side, and fill up empty places.

use super::preview::in_quad;
use super::{file_label, Editor, Selection, Sheet};
use crate::lang::{t, tn};
use crate::timeline::Item;
use crate::widgets::{self, chip, gap, note, wide_icon_button, Hint, Icon, Slide, ACCENT};
use editor_core::media::is_image;
use editor_core::{ClipKind, Split};
use egui::{Color32, Rect, Stroke, Ui};
use std::path::PathBuf;

/// What the page remembers.
#[derive(Default)]
pub(super) struct SplitPage {
    /// The pattern pictures are being picked for.
    pub(super) filling: Option<Split>,
    /// The pattern tapped last, and the clip in its first place. With places
    /// still empty, others look the same.
    chosen: Option<(u64, Split)>,
    /// The picture that is being moved in its place.
    held: Option<u64>,
    /// Asked for the picker.
    pub(super) ask: bool,
}

/// The pictures at the playhead that share the frame.
struct SharedFrame {
    /// Their clips, by place.
    ids: Vec<u64>,
    split: Split,
    gap: f32,
}

impl Editor {
    fn split_now(&self) -> Option<SharedFrame> {
        let ids = self.project.pictures_at(self.time);
        let first = *ids.first()?;
        let likely = self.split_page.chosen.filter(|(id, _)| *id == first).map(|(_, s)| s);
        // A clip that fills the frame is not waiting for one in its corner.
        let (split, order, gap) = self.project.split_of(&ids, likely).filter(|(s, _, _)| *s != Split::Corner || ids.len() > 1 || likely == Some(*s))?;
        let mut all: Vec<(usize, u64)> = order.into_iter().zip(ids).collect();
        all.sort();
        Some(SharedFrame { ids: all.into_iter().map(|(_, id)| id).collect(), split, gap })
    }

    /// While the page is open, fingers on the picture choose the part of it
    /// that shows in its place. Returns whether the frame is shared.
    pub(super) fn split_on_picture(&mut self, ui: &mut Ui, rect: Rect, resp: &egui::Response) -> bool {
        let Some(now) = self.split_now() else { return false };
        let ctx = ui.ctx().clone();
        // The clip of the main track, if it is one of them.
        let main = self.project.clip_at(self.time).map(|i| self.project.clips[i].id);
        let item = |id: u64| if main == Some(id) { Item::Clip(id) } else { Item::Overlay(id) };
        // The one in the corner is above the other.
        let places: Vec<(u64, [egui::Pos2; 4])> = now.ids.iter().rev().filter_map(|id| Some((*id, self.quad_of(item(*id), rect)?))).collect();
        let at = |p: egui::Pos2| places.iter().find(|(_, q)| in_quad(q, p)).map(|(id, _)| *id);
        if resp.drag_started() {
            self.playing = false;
            self.split_page.held = ctx.input(|i| i.pointer.press_origin()).and_then(at);
        }
        if resp.clicked() {
            let id = widgets::pointer(&ctx).and_then(at);
            self.selection = id.map_or(Selection::None, |id| item(id).selection());
        }
        let over = resp.hovered() || resp.dragged();
        let two = ctx.input(|i| i.multi_touch()).filter(|_| over);
        let closer = if over { ctx.input(|i| i.zoom_delta()) } else { 1.0 };
        let way = match two {
            Some(m) => m.translation_delta,
            None => resp.drag_delta(),
        };
        let held = self.split_page.held.or_else(|| widgets::pointer(&ctx).filter(|_| closer != 1.0).and_then(at));
        if let Some((id, q)) = held.and_then(|id| places.iter().find(|(i, _)| *i == id)) {
            let (right, down) = (q[1] - q[0], q[3] - q[0]);
            let by = (way.dot(right) / right.length_sq().max(1.0), way.dot(down) / down.length_sq().max(1.0));
            if by != (0.0, 0.0) || closer != 1.0 {
                self.project.move_inside(*id, by, closer);
                self.project.split(&now.ids, now.split, now.gap);
            }
        }
        for (id, q) in &places {
            let on = held == Some(*id) || (held.is_none() && Item::of(self.selection) == Some(item(*id)));
            if on && !self.playing {
                ui.painter().add(egui::Shape::closed_line(q.to_vec(), Stroke::new(2.0, if held.is_some() { ACCENT } else { Color32::WHITE })));
            }
        }
        if over {
            ctx.set_cursor_icon(if held.is_some() { egui::CursorIcon::Grabbing } else { egui::CursorIcon::Grab });
        }
        if resp.drag_stopped() || !ctx.input(|i| i.pointer.any_down()) {
            self.split_page.held = None;
        }
        true
    }

    pub(super) fn split_ui(&mut self, ui: &mut Ui) {
        let ids = self.project.pictures_at(self.time);
        if ids.is_empty() {
            note(ui, "Move the playhead onto a video or photo first.");
            return;
        }
        let aspect = self.project.settings.aspect();
        let fitting: Vec<Split> = Split::ALL.into_iter().filter(|s| s.cells(aspect).len() >= ids.len()).collect();
        if fitting.is_empty() {
            note(ui, "There is room for up to four pictures at a time.");
            return;
        }
        let now = self.split_now();
        let gap_now = now.as_ref().map_or(0.0, |n| n.gap);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::Vec2::splat(gap::S);
            let side = widgets::cell(ui, 60.0, gap::S).min(76.0);
            for split in fitting {
                let on = now.as_ref().is_some_and(|n| n.split == split);
                if widgets::split_tile(ui, side, split, aspect, ids.len(), on).hint(split.label()).clicked() {
                    self.playing = false;
                    self.project.split(&ids, split, gap_now);
                    self.split_page.chosen = Some((ids[0], split));
                }
            }
        });
        ui.add_space(gap::S);
        let Some(SharedFrame { ids, split, mut gap }) = now else {
            note(ui, "Choose a pattern. The main video takes the first place.");
            return;
        };
        let cells = split.cells(aspect).len();
        let empty = cells - ids.len();
        if empty > 0 && wide_icon_button(ui, Some(Icon::Plus), &tn!(empty, "Fill the empty place|Fill {n} empty places"), true).clicked() {
            (self.split_page.filling, self.split_page.ask) = (Some(split), true);
        }
        if ids.len() > 1 {
            if split != Split::Corner && Slide::new("Gap", 0.0..=Split::MAX_GAP as f64, &|v| format!("{:.0}%", v * 100.0)).ui(ui, &mut gap).changed() {
                self.project.split(&ids, split, gap);
            }
            ui.horizontal_wrapped(|ui| {
                if chip(ui, false, "Swap places").clicked() {
                    // Everyone goes one place on.
                    let mut ids = ids.clone();
                    ids.rotate_right(1);
                    self.project.split(&ids, split, gap);
                }
            });
        }
        note(ui, "Drag a picture to choose the part that shows. Pinch to bring it closer.");
    }

    /// Puts picked files into the empty places of a split screen. They start
    /// with the clip of the main track and end with it.
    pub(super) fn fill_split(&mut self, ctx: &egui::Context, paths: Vec<PathBuf>, split: Split) {
        let Some(main) = self.project.clip_at(self.time) else { return };
        let span = self.project.layout()[main];
        let id = self.project.clips[main].id;
        let aspect = self.project.settings.aspect();
        let before = self.project.pictures_at(self.time);
        let gap = self.project.split_of(&before, Some(split)).map_or(0.0, |(_, _, g)| g);
        let room = split.cells(aspect).len().saturating_sub(before.len());
        let mut added = Vec::new();
        let mut problem = (paths.len() > room).then(|| t("There was no room for all of them in this pattern").to_owned());
        for path in paths.into_iter().take(room) {
            let kind = if is_image(&path) { ClipKind::Image } else { ClipKind::Video };
            match self.backend.probe(&path) {
                Ok(info) if info.has_video && (kind == ClipKind::Image || info.duration > 0.0) => {
                    added.push(self.project.add_overlay(path, kind, &info, span.start));
                }
                Ok(_) => problem = Some(crate::lang::tf!("{file} has no picture", file = file_label(&path))),
                Err(e) => problem = Some(e),
            }
        }
        // A photo stays for as long as the longest video beside it.
        let longest = added.iter().filter_map(|id| self.project.any_clip(*id)).filter(|c| c.kind == ClipKind::Video).map(|c| c.duration()).fold(0.0, f64::max);
        let mut length = span.end - span.start;
        if self.project.clips[main].kind == ClipKind::Image && longest > length {
            let c = &mut self.project.clips[main];
            c.end = c.start + longest;
            length = longest;
        }
        for id in &added {
            if let Some(c) = self.project.any_clip_mut(*id) {
                c.end = if c.kind == ClipKind::Image { c.start + length } else { c.end.min(c.start + length) };
            }
        }
        self.project.tidy_layers();
        if !added.is_empty() {
            self.time = span.start;
            self.project.split(&before.into_iter().chain(added).collect::<Vec<_>>(), split, gap);
            self.select(Selection::Clip(id));
            self.sheet = Sheet::Split;
        }
        if let Some(e) = problem {
            self.say(ctx, e);
        }
    }
}
