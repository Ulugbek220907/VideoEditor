//! The editing screen: preview, transport, timeline, tools and export.

use crate::browser::{Browser, BrowserEvent, Pick};
use crate::player::Player;
use crate::thumbs::Thumbs;
use crate::timeline::Drag;
use crate::widgets::{self, chip, fmt_time, icon_button, primary_button, tool_button, Icon, ACCENT, BG, DIM, PANEL, TEXT};
use crate::Shared;
use editor_core::compose::{clip_quad, Compositor};
use editor_core::export::{export, CANCELLED};
use editor_core::media::{is_image, is_video};
use editor_core::{Adjust, Clip, ClipKind, Filter, Fit, MediaBackend, Orientation, Project, Resolution, Transform, TransitionKind};
use egui::{Align, Align2, Color32, FontId, Layout, Panel, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::Arc;

/// What a drag on the preview is moving.
#[derive(Clone, Copy, PartialEq)]
enum PreviewDrag {
    None,
    Text(u64),
    Clip(u64),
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

/// Pulls a hand-placed picture onto the obvious positions: grid lines,
/// upright, original size.
fn snap(raw: Transform, grid: bool) -> Transform {
    let mut t = raw;
    t.x = snap_to(t.x, offset_lines(grid));
    t.y = snap_to(t.y, offset_lines(grid));
    if (t.scale - 1.0).abs() < 0.03 {
        t.scale = 1.0;
    }
    let quarter = (t.rotation / 90.0).round() * 90.0;
    if (t.rotation - quarter).abs() < 3.0 {
        t.rotation = quarter;
    }
    t
}

/// Whether `p` lies inside the convex quadrilateral `q`.
fn in_quad(q: &[egui::Pos2; 4], p: egui::Pos2) -> bool {
    let side = |a: egui::Pos2, b: egui::Pos2| (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x);
    let s: Vec<f32> = (0..4).map(|i| side(q[i], q[(i + 1) % 4])).collect();
    s.iter().all(|v| *v >= 0.0) || s.iter().all(|v| *v <= 0.0)
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Selection {
    None,
    Clip(u64),
    Text(u64),
    Audio(u64),
    Overlay(u64),
}

/// The options panel shown above the toolbar.
#[derive(Clone, Copy, PartialEq)]
enum Sheet {
    None,
    Transform,
    Adjust,
    Speed,
    Volume,
    Fit,
    Filter,
    Transition,
    Text,
    AudioVolume,
    AudioFade,
    Opacity,
    Cutout,
    Settings,
}

enum ExportState {
    Idle,
    Confirm,
    Running { progress: Arc<AtomicU32>, cancel: Arc<AtomicBool>, done: Receiver<Result<PathBuf, String>> },
    Finished(Result<PathBuf, String>),
}

/// Gap kept between an aligned item and the frame edge, as a fraction of
/// the frame.
const ALIGN_MARGIN: f32 = 0.04;

const TEXT_COLORS: [[u8; 3]; 8] = [
    [255, 255, 255],
    [0, 0, 0],
    [250, 204, 21],
    [248, 113, 113],
    [45, 212, 191],
    [96, 165, 250],
    [232, 121, 249],
    [74, 222, 128],
];

pub struct Editor {
    pub(crate) project: Project,
    path: PathBuf,
    backend: Arc<dyn MediaBackend>,
    /// The project as of the last finished edit, for undo.
    committed: Project,
    undo: Vec<Project>,
    redo: Vec<Project>,
    /// Snapshot handed to the preview thread.
    snapshot: Arc<Project>,
    requested: Option<(Arc<Project>, f64)>,
    pub(crate) time: f64,
    pub(crate) playing: bool,
    pub(crate) selection: Selection,
    sheet: Sheet,
    /// Timeline scale in points per second.
    pub(crate) zoom: f32,
    pub(crate) drag: Drag,
    preview_drag: PreviewDrag,
    /// The picture's placement before snapping, while a gesture is going on.
    raw_xform: Option<Transform>,
    want_back: bool,
    player: Player,
    preview: Option<egui::TextureHandle>,
    preview_error: Option<String>,
    pub(crate) thumbs: Thumbs,
    browser: Option<Browser>,
    /// Where the next picked clip goes, so several picks keep their order.
    insert_at: Option<usize>,
    export: ExportState,
    compositor: Compositor,
    /// Brief message and the time it disappears.
    toast: Option<(String, f64)>,
    /// Show the positioning grid over the preview.
    grid: bool,
    raw_text: Option<(f32, f32)>,
    /// The next tap on the preview picks the colour to remove.
    picking_key: bool,
    preview_pixels: Option<editor_core::Frame>,
}

impl Editor {
    pub fn open(path: &Path, backend: Arc<dyn MediaBackend>, ctx: &egui::Context) -> Result<Self, String> {
        let json = std::fs::read_to_string(path).map_err(|e| format!("Could not open the project: {e}"))?;
        let project = Project::from_json(&json).map_err(|e| format!("The project file is damaged: {e}"))?;
        Ok(Editor {
            committed: project.clone(),
            snapshot: Arc::new(project.clone()),
            project,
            path: path.to_owned(),
            undo: Vec::new(),
            redo: Vec::new(),
            requested: None,
            time: 0.0,
            playing: false,
            selection: Selection::None,
            sheet: Sheet::None,
            zoom: 60.0,
            drag: Drag::None,
            preview_drag: PreviewDrag::None,
            raw_xform: None,
            want_back: false,
            player: Player::new(backend.clone(), ctx.clone()),
            preview: None,
            preview_error: None,
            thumbs: Thumbs::new(backend.clone(), ctx.clone()),
            browser: None,
            insert_at: None,
            export: ExportState::Idle,
            compositor: Compositor::new(),
            toast: None,
            grid: false,
            raw_text: None,
            picking_key: false,
            preview_pixels: None,
            backend,
        })
    }

    pub(crate) fn select(&mut self, selection: Selection) {
        if selection != self.selection {
            self.picking_key = false;
            self.selection = selection;
            self.sheet = Sheet::None;
        }
    }

    fn say(&mut self, ctx: &egui::Context, message: impl Into<String>) {
        self.toast = Some((message.into(), ctx.input(|i| i.time) + 3.5));
    }

    fn save(&self) {
        if let Err(e) = std::fs::write(&self.path, self.project.to_json()) {
            log::error!("saving {}: {e}", self.path.display());
        }
    }

    /// Drops a selection whose item no longer exists.
    fn fix_selection(&mut self) {
        let p = &self.project;
        let alive = match self.selection {
            Selection::None => true,
            Selection::Overlay(id) => p.overlays.iter().any(|o| o.clip.id == id),
            Selection::Clip(id) => p.clip(id).is_some(),
            Selection::Text(id) => p.texts.iter().any(|t| t.id == id),
            Selection::Audio(id) => p.audio.iter().any(|a| a.id == id),
        };
        if !alive {
            self.selection = Selection::None;
            self.sheet = Sheet::None;
        }
    }

    fn step_history(&mut self, back: bool) {
        let (from, to) = if back { (&mut self.undo, &mut self.redo) } else { (&mut self.redo, &mut self.undo) };
        if let Some(p) = from.pop() {
            to.push(std::mem::replace(&mut self.project, p));
            self.committed = self.project.clone();
            self.fix_selection();
            self.save();
        }
    }

    /// Per-frame housekeeping: playback clock, undo history, autosave and
    /// preview requests.
    fn tick(&mut self, ctx: &egui::Context) {
        let duration = self.project.duration();
        if self.playing {
            self.time += ctx.input(|i| i.stable_dt).min(0.1) as f64;
            if self.time >= duration {
                self.time = duration;
                self.playing = false;
            }
            ctx.request_repaint();
        }
        self.time = self.time.clamp(0.0, duration);

        // An edit is finished once the finger / mouse is up.
        if self.project != self.committed && !ctx.input(|i| i.pointer.any_down()) {
            self.undo.push(std::mem::replace(&mut self.committed, self.project.clone()));
            if self.undo.len() > 100 {
                self.undo.remove(0);
            }
            self.redo.clear();
            self.save();
        }

        if *self.snapshot != self.project {
            self.snapshot = Arc::new(self.project.clone());
        }
        let stale = self.requested.as_ref().is_none_or(|(p, t)| !Arc::ptr_eq(p, &self.snapshot) || (*t - self.time).abs() > 1e-4);
        if stale {
            self.player.request(self.snapshot.clone(), self.time);
            self.requested = Some((self.snapshot.clone(), self.time));
        }
        if let Some(r) = self.player.poll() {
            let image = egui::ColorImage::from_rgba_unmultiplied([r.frame.width as usize, r.frame.height as usize], &r.frame.data);
            match &mut self.preview {
                Some(tex) => tex.set(image, egui::TextureOptions::LINEAR),
                None => self.preview = Some(ctx.load_texture("preview", image, egui::TextureOptions::LINEAR)),
            }
            self.preview_error = r.error;
            self.preview_pixels = Some(r.frame);
        }

        // The system back button (Escape on desktop) closes the innermost
        // open thing first.
        let back = ctx.input_mut(|i| {
            i.consume_key(egui::Modifiers::NONE, egui::Key::BrowserBack) | i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)
        });
        if back && matches!(self.export, ExportState::Idle) {
            if self.browser.take().is_some() {
            } else if self.sheet != Sheet::None {
                self.sheet = Sheet::None;
            } else if self.selection != Selection::None {
                self.selection = Selection::None;
            } else {
                self.save();
                self.want_back = true;
            }
        }

        if !ctx.text_edit_focused() {
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Space)) {
                self.toggle_play();
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Delete)) {
                self.delete_selection();
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::Z)) {
                self.step_history(false);
            } else if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Z)) {
                self.step_history(true);
            }
        }
    }

    fn toggle_play(&mut self) {
        let duration = self.project.duration();
        if duration <= 0.0 {
            return;
        }
        self.playing = !self.playing;
        if self.playing && self.time >= duration - 0.05 {
            self.time = 0.0;
        }
    }

    fn delete_selection(&mut self) {
        match self.selection {
            Selection::Clip(id) => self.project.remove_clip(id),
            Selection::Text(id) => self.project.remove_text(id),
            Selection::Audio(id) => self.project.remove_audio(id),
            Selection::None => false,
            Selection::Overlay(id) => self.project.remove_overlay(id),
        };
        self.fix_selection();
    }

    fn add_media(&mut self, ctx: &egui::Context, path: PathBuf, pick: Pick) -> bool {
        let info = match self.backend.probe(&path) {
            Ok(info) => info,
            Err(e) => {
                self.say(ctx, e);
                return false;
            }
        };
        match pick {
            Pick::Media => {
                let kind = if is_image(&path) { ClipKind::Image } else { ClipKind::Video };
                if !info.has_video || (kind == ClipKind::Video && (!is_video(&path) || info.duration <= 0.0)) {
                    self.say(ctx, "This file has no picture");
                    return false;
                }
                self.project.add_clip(path, kind, &info, self.insert_at);
                self.insert_at = self.insert_at.map(|i| i + 1);
            }
            Pick::Overlay => {
                let kind = if is_image(&path) { ClipKind::Image } else { ClipKind::Video };
                if !info.has_video || (kind == ClipKind::Video && (!is_video(&path) || info.duration <= 0.0)) {
                    self.say(ctx, "This file has no picture");
                    return false;
                }
                let id = self.project.add_overlay(path, kind, &info, self.time);
                self.selection = Selection::Overlay(id);
                self.sheet = Sheet::None;
            }
            Pick::Audio => {
                if !info.has_audio || info.duration <= 0.0 {
                    self.say(ctx, "This file has no sound");
                    return false;
                }
                self.project.add_audio(path, info.duration, self.time);
            }
        }
        true
    }

    /// Draws the screen. Returns true when the user leaves the editor.
    pub fn ui(&mut self, ui: &mut Ui, shared: &Shared) -> bool {
        let ctx = ui.ctx().clone();
        self.tick(&ctx);

        if let Some(mut browser) = self.browser.take() {
            let event = egui::Frame::new().inner_margin(12).show(ui, |ui| browser.ui(ui, shared, &mut self.thumbs)).inner;
            match event {
                BrowserEvent::Close => {}
                BrowserEvent::Picked(path) => {
                    if self.add_media(&ctx, path, browser.pick) {
                        browser.added += 1;
                    }
                    self.browser = Some(browser);
                }
                BrowserEvent::None => self.browser = Some(browser),
            }
            self.toast_ui(&ctx);
            return false;
        }

        let mut back = false;
        let bar = |fill: Color32, x: i8, y: i8| egui::Frame::new().fill(fill).inner_margin(egui::Margin::symmetric(x, y));
        Panel::top("top").frame(bar(BG, 8, 6)).show_separator_line(false).show(ui, |ui| self.top_bar(ui, &mut back));
        Panel::bottom("tools").frame(bar(BG, 6, 6)).show_separator_line(false).show(ui, |ui| self.toolbar(ui, shared));
        if self.sheet != Sheet::None {
            Panel::bottom("sheet").frame(bar(PANEL, 14, 12)).show_separator_line(false).show(ui, |ui| self.sheet_ui(ui));
        }
        Panel::bottom("timeline").frame(bar(PANEL, 0, 0)).show_separator_line(false).show(ui, |ui| self.timeline_ui(ui));
        Panel::bottom("transport").frame(bar(BG, 12, 4)).show_separator_line(false).show(ui, |ui| self.transport(ui));
        egui::CentralPanel::default().frame(bar(BG, 12, 4)).show(ui, |ui| self.preview_ui(ui));

        self.export_ui(&ctx, shared);
        self.toast_ui(&ctx);
        back || std::mem::take(&mut self.want_back)
    }

    fn top_bar(&mut self, ui: &mut Ui, back: &mut bool) {
        ui.horizontal(|ui| {
            if icon_button(ui, Icon::Back, 40.0).clicked() {
                self.save();
                *back = true;
            }
            ui.add(egui::Label::new(egui::RichText::new(&self.project.name).size(16.0)).truncate());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add_enabled_ui(self.project.duration() > 0.0, |ui| primary_button(ui, "Export")).inner.clicked() {
                    self.playing = false;
                    self.export = ExportState::Confirm;
                }
                let s = self.project.settings;
                let label = format!("{} · {}", s.orientation.label(), s.resolution.label());
                if chip(ui, self.sheet == Sheet::Settings, &label).clicked() {
                    self.sheet = if self.sheet == Sheet::Settings { Sheet::None } else { Sheet::Settings };
                }
                if ui.add_enabled_ui(!self.redo.is_empty(), |ui| icon_button(ui, Icon::Redo, 36.0)).inner.clicked() {
                    self.step_history(false);
                }
                if ui.add_enabled_ui(!self.undo.is_empty(), |ui| icon_button(ui, Icon::Undo, 36.0)).inner.clicked() {
                    self.step_history(true);
                }
            });
        });
    }

    fn transport(&mut self, ui: &mut Ui) {
        let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 44.0), Sense::hover());
        let label = format!("{} / {}", fmt_time(self.time), fmt_time(self.project.duration()));
        ui.painter().text(rect.left_center(), Align2::LEFT_CENTER, label, FontId::monospace(13.0), DIM);

        let play = Rect::from_center_size(rect.center(), Vec2::splat(44.0));
        let resp = ui.interact(play, ui.scope_id().with("play"), Sense::click());
        ui.painter().circle_filled(play.center(), 21.0, if resp.hovered() { widgets::RAISED } else { PANEL });
        let icon = if self.playing { Icon::Pause } else { Icon::Play };
        icon.paint(ui.painter(), play.center(), TEXT);
        if resp.clicked() {
            self.toggle_play();
        }

        // Positioning grid on / off.
        let grid = Rect::from_center_size(rect.right_center() - Vec2::new(20.0 + 2.0 * 44.0 + 4.0, 0.0), Vec2::splat(36.0));
        let grid_resp = ui.interact(grid, ui.scope_id().with("grid"), Sense::click());
        if self.grid || grid_resp.hovered() {
            ui.painter().circle_filled(grid.center(), 18.0, widgets::RAISED);
        }
        Icon::Grid.paint(ui.painter(), grid.center(), if self.grid { ACCENT } else { DIM });
        if grid_resp.clicked() {
            self.grid = !self.grid;
        }

        // Timeline zoom, for devices where pinching is awkward.
        for (i, (text, factor)) in [("+", 1.4), ("−", 1.0 / 1.4)].into_iter().enumerate() {
            let r = Rect::from_center_size(rect.right_center() - Vec2::new(20.0 + i as f32 * 44.0, 0.0), Vec2::splat(36.0));
            if ui.put(r, egui::Button::new(egui::RichText::new(text).size(18.0)).corner_radius(18)).clicked() {
                self.zoom = (self.zoom * factor).clamp(8.0, 600.0);
            }
        }
    }

    fn preview_ui(&mut self, ui: &mut Ui) {
        let avail = ui.available_rect_before_wrap();
        let aspect = self.project.settings.aspect();
        let size = if avail.width() / avail.height().max(1.0) > aspect {
            Vec2::new(avail.height() * aspect, avail.height())
        } else {
            Vec2::new(avail.width(), avail.width() / aspect)
        };
        let rect = Rect::from_center_size(avail.center(), size);
        let resp = ui.interact(rect, ui.scope_id().with("preview"), Sense::click_and_drag());
        let painter = ui.painter().with_clip_rect(rect);
        painter.rect_filled(rect, 0, Color32::BLACK);
        if let Some(tex) = &self.preview {
            painter.image(tex.id(), rect, Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
        }
        if self.project.duration() <= 0.0 {
            painter.text(rect.center(), Align2::CENTER_CENTER, "Add a video or photo to begin", FontId::proportional(14.0), DIM);
        }
        if let Some(e) = &self.preview_error {
            let galley = painter.layout(e.clone(), FontId::proportional(12.0), widgets::DANGER, rect.width() - 16.0);
            painter.galley(rect.left_bottom() + Vec2::new(8.0, -galley.size().y - 8.0), galley, widgets::DANGER);
        }

        // Texts, overlays and the selected clip can be handled right on the
        // picture: drag to move, pinch to resize, twist to rotate.
        let time = self.time;
        let grid = self.grid;
        let to_screen = |q: [[f32; 2]; 4]| q.map(|c| rect.min + Vec2::new(c[0], c[1]));
        let bounds = |text: &editor_core::TextOverlay| {
            let b = self.compositor.text_bounds(text, rect.width().round() as u32, rect.height().round() as u32);
            Rect::from_min_max(rect.min + Vec2::new(b[0], b[1]), rect.min + Vec2::new(b[2], b[3])).expand(6.0)
        };
        let text_at = |pos: egui::Pos2| {
            self.project
                .texts
                .iter()
                .rev()
                .find(|t| time >= t.start && time < t.start + t.duration && bounds(t).contains(pos))
                .map(|t| t.id)
        };
        let overlay_on = |o: &editor_core::Overlay| time >= o.start && time < o.start + o.clip.duration();
        let overlay_at = |pos: egui::Pos2| {
            self.project
                .overlays
                .iter()
                .rev()
                .find(|o| overlay_on(o) && in_quad(&to_screen(clip_quad(&o.clip, rect.width(), rect.height())), pos))
                .map(|o| o.clip.id)
        };
        let text_outline = match self.selection {
            Selection::Text(id) => {
                self.project.texts.iter().find(|t| t.id == id && time >= t.start && time < t.start + t.duration).map(&bounds)
            }
            _ => None,
        };
        let pressed_text = ui.input(|i| i.pointer.press_origin()).and_then(&text_at);
        let tap = resp.interact_pointer_pos();
        let (tapped_text, tapped_overlay) = (tap.and_then(&text_at), tap.and_then(&overlay_at));
        let clip_here = self.project.clip_at(time).map(|i| self.project.clips[i].id);
        // The selected clip or overlay, if it is on screen right now.
        let shown_clip = match self.selection {
            Selection::Clip(id) if clip_here == Some(id) => Some(id),
            Selection::Overlay(id) if self.project.overlays.iter().any(|o| o.clip.id == id && overlay_on(o)) => Some(id),
            _ => None,
        };

        if grid {
            let faint = Stroke::new(1.0, Color32::from_white_alpha(70));
            let label = |pos: egui::Pos2, anchor: Align2, text: &str| {
                painter.text(pos, anchor, text, FontId::proportional(9.5), Color32::from_white_alpha(150));
            };
            for (f, name) in [(1.0 / 3.0, "33%"), (0.5, "50%"), (2.0 / 3.0, "67%")] {
                let stroke = if f == 0.5 { Stroke::new(1.0, Color32::from_white_alpha(40)) } else { faint };
                let (x, y) = (rect.left() + rect.width() * f, rect.top() + rect.height() * f);
                painter.line_segment([egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())], stroke);
                painter.line_segment([egui::pos2(rect.left(), y), egui::pos2(rect.right(), y)], stroke);
                label(egui::pos2(x + 3.0, rect.bottom() - 3.0), Align2::LEFT_BOTTOM, name);
                label(egui::pos2(rect.right() - 3.0, y - 2.0), Align2::RIGHT_BOTTOM, name);
            }
        }

        if resp.drag_started() {
            self.preview_drag = match (pressed_text, shown_clip) {
                (Some(id), _) => PreviewDrag::Text(id),
                (None, Some(id)) => PreviewDrag::Clip(id),
                _ => PreviewDrag::None,
            };
            if let PreviewDrag::Text(id) = self.preview_drag {
                self.select(Selection::Text(id));
            }
        }
        let over = resp.hovered() || resp.dragged();
        let zoom = if over { ui.input(|i| i.zoom_delta()) } else { 1.0 };
        let twist = if over { ui.input(|i| i.multi_touch()).map_or(0.0, |m| m.rotation_delta.to_degrees()) } else { 0.0 };
        let moved = if resp.dragged() { resp.drag_delta() / rect.size() } else { Vec2::ZERO };

        let mut gesture = false;
        match (self.selection, self.preview_drag) {
            (Selection::Text(id), drag) => {
                if let Some(t) = self.project.text_mut(id) {
                    if drag == PreviewDrag::Text(id) {
                        gesture = true;
                        let raw = self.raw_text.get_or_insert((t.x, t.y));
                        raw.0 = (raw.0 + moved.x).clamp(0.0, 1.0);
                        raw.1 = (raw.1 + moved.y).clamp(0.0, 1.0);
                        let lines: &[f32] = if grid { &[0.5, 1.0 / 3.0, 2.0 / 3.0] } else { &[0.5] };
                        t.x = snap_to(raw.0, lines);
                        t.y = snap_to(raw.1, lines);
                    }
                    t.size = (t.size * zoom).clamp(0.02, 0.4);
                }
            }
            (Selection::Clip(id) | Selection::Overlay(id), drag) if shown_clip == Some(id) => {
                let dragging = drag == PreviewDrag::Clip(id);
                if dragging || zoom != 1.0 || twist != 0.0 {
                    gesture = true;
                    if let Some(c) = self.project.any_clip_mut(id) {
                        let raw = self.raw_xform.get_or_insert(c.xform);
                        if dragging {
                            raw.x = (raw.x + moved.x).clamp(-1.5, 1.5);
                            raw.y = (raw.y + moved.y).clamp(-1.5, 1.5);
                        }
                        raw.scale = (raw.scale * zoom).clamp(0.05, 10.0);
                        raw.rotation = (raw.rotation + twist + 180.0).rem_euclid(360.0) - 180.0;
                        c.xform = Transform { mirror: c.xform.mirror, ..snap(*raw, grid) };
                    }
                }
            }
            _ => {}
        }

        // Outline of the selection, snap guides and its coordinates.
        let (out_w, out_h) = self.project.settings.size();
        let guide = Stroke::new(1.0, Color32::from_rgb(250, 204, 21));
        let guides = |cx: f32, cy: f32| {
            // `cx`, `cy`: the item's centre as a fraction of the frame.
            for line in [0.5, 1.0 / 3.0, 2.0 / 3.0] {
                if (cx - line).abs() < 1e-4 {
                    let x = rect.left() + rect.width() * line;
                    painter.line_segment([egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())], guide);
                }
                if (cy - line).abs() < 1e-4 {
                    let y = rect.top() + rect.height() * line;
                    painter.line_segment([egui::pos2(rect.left(), y), egui::pos2(rect.right(), y)], guide);
                }
            }
        };
        let mut readout = None;
        if let Some(r) = text_outline {
            painter.rect_stroke(r, 4, Stroke::new(1.5, Color32::WHITE), StrokeKind::Outside);
        }
        if let Selection::Text(id) = self.selection {
            if let Some(t) = self.project.texts.iter().find(|t| t.id == id) {
                if gesture {
                    guides(t.x, t.y);
                }
                readout = Some(format!("X {:.0}  Y {:.0}", t.x * out_w as f32, t.y * out_h as f32));
            }
        }
        if let Some(clip) = shown_clip.and_then(|id| self.project.any_clip(id)) {
            let quad = to_screen(clip_quad(clip, rect.width(), rect.height()));
            // Drawn past the picture's edge so the frame stays visible when
            // the clip is larger than the screen.
            let frame = ui.painter().with_clip_rect(avail.expand(8.0));
            frame.add(egui::Shape::closed_line(quad.to_vec(), Stroke::new(2.0, ACCENT)));
            for corner in quad {
                frame.circle_filled(corner, 5.0, Color32::WHITE);
                frame.circle_stroke(corner, 5.0, Stroke::new(1.5, ACCENT));
            }
            let t = clip.xform;
            if gesture {
                guides(0.5 + t.x, 0.5 + t.y);
            }
            readout = Some(format!(
                "X {:.0}  Y {:.0}  ·  {:.0}%  ·  {:.0}°",
                (0.5 + t.x) * out_w as f32,
                (0.5 + t.y) * out_h as f32,
                t.scale * 100.0,
                t.rotation
            ));
        }
        if let Some(text) = readout.filter(|_| grid || gesture) {
            let galley = painter.layout_no_wrap(text, FontId::monospace(11.0), Color32::WHITE);
            let pill = Rect::from_min_size(rect.min + Vec2::splat(6.0), galley.size() + Vec2::new(12.0, 6.0));
            painter.rect_filled(pill, 6, Color32::from_black_alpha(170));
            painter.galley(pill.min + Vec2::new(6.0, 3.0), galley, Color32::WHITE);
        }
        if self.picking_key {
            painter.text(rect.center_bottom() - Vec2::new(0.0, 10.0), Align2::CENTER_BOTTOM, "Tap the colour to remove", FontId::proportional(13.0), Color32::WHITE);
        }

        if !ui.input(|i| i.pointer.any_down()) {
            self.raw_xform = None;
            self.raw_text = None;
        }
        if resp.drag_stopped() {
            self.preview_drag = PreviewDrag::None;
        }
        if resp.clicked() {
            if self.picking_key {
                // Read the tapped colour from the picture on screen.
                self.picking_key = false;
                let color = tap.zip(self.preview_pixels.as_ref()).map(|(pos, f)| {
                    let u = ((pos.x - rect.left()) / rect.width()).clamp(0.0, 0.999);
                    let v = ((pos.y - rect.top()) / rect.height()).clamp(0.0, 0.999);
                    let px = f.pixel((u * f.width as f32) as u32, (v * f.height as f32) as u32);
                    [px[0], px[1], px[2]]
                });
                if let (Some(color), Selection::Overlay(id)) = (color, self.selection) {
                    if let Some(c) = self.project.any_clip_mut(id) {
                        let tolerance = c.key.map_or(0.2, |k| k.tolerance);
                        c.key = Some(editor_core::ChromaKey { color, tolerance });
                    }
                }
            } else {
                // Tap a text, overlay or the picture to select it; tap again
                // to let go.
                let target = match (tapped_text, tapped_overlay, clip_here) {
                    (Some(id), _, _) => Selection::Text(id),
                    (None, Some(id), _) => Selection::Overlay(id),
                    (None, None, Some(id)) => Selection::Clip(id),
                    _ => Selection::None,
                };
                self.select(if target == self.selection { Selection::None } else { target });
            }
        }
    }

    fn toolbar(&mut self, ui: &mut Ui, shared: &Shared) {
        let ctx = ui.ctx().clone();
        egui::ScrollArea::horizontal().id_salt("tools").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                let sheet_button = |ui: &mut Ui, sheet_now: &mut Sheet, icon, label, sheet| {
                    if tool_button(ui, icon, label, *sheet_now == sheet).clicked() {
                        *sheet_now = if *sheet_now == sheet { Sheet::None } else { sheet };
                    }
                };
                match self.selection {
                    Selection::None => {
                        if tool_button(ui, Icon::Plus, "Media", false).clicked() {
                            self.playing = false;
                            // New clips go after the one under the playhead.
                            self.insert_at = self.project.clip_at(self.time).map(|i| i + 1);
                            self.browser = Some(Browser::new(Pick::Media, shared));
                        }
                        if tool_button(ui, Icon::Layers, "Overlay", false).clicked() {
                            self.playing = false;
                            self.browser = Some(Browser::new(Pick::Overlay, shared));
                        }
                        if tool_button(ui, Icon::Text, "Text", false).clicked() {
                            let id = self.project.add_text("Your text", self.time);
                            self.selection = Selection::Text(id);
                            self.sheet = Sheet::Text;
                        }
                        if tool_button(ui, Icon::Music, "Audio", false).clicked() {
                            self.playing = false;
                            self.browser = Some(Browser::new(Pick::Audio, shared));
                        }
                        if tool_button(ui, Icon::Split, "Split", false).clicked() && self.project.split_at(self.time).is_none() {
                            self.say(&ctx, "Move the playhead inside a clip to split it");
                        }
                    }
                    Selection::Clip(id) => {
                        let index = self.project.clip_index(id).unwrap_or(0);
                        let is_video = self.project.clip(id).is_some_and(|c| c.kind == ClipKind::Video);
                        if tool_button(ui, Icon::Split, "Split", false).clicked() && self.project.split_at(self.time).is_none() {
                            self.say(&ctx, "Move the playhead inside a clip to split it");
                        }
                        sheet_button(ui, &mut self.sheet, Icon::Transform, "Position", Sheet::Transform);
                        sheet_button(ui, &mut self.sheet, Icon::Adjust, "Adjust", Sheet::Adjust);
                        ui.add_enabled_ui(is_video, |ui| {
                            sheet_button(ui, &mut self.sheet, Icon::Speed, "Speed", Sheet::Speed);
                            sheet_button(ui, &mut self.sheet, Icon::Volume, "Volume", Sheet::Volume);
                        });
                        sheet_button(ui, &mut self.sheet, Icon::Fit, "Fit", Sheet::Fit);
                        sheet_button(ui, &mut self.sheet, Icon::Filter, "Filter", Sheet::Filter);
                        ui.add_enabled_ui(index > 0, |ui| {
                            sheet_button(ui, &mut self.sheet, Icon::Transition, "Transition", Sheet::Transition);
                        });
                        if tool_button(ui, Icon::Copy, "Copy", false).clicked() {
                            self.project.duplicate_clip(id);
                        }
                        if ui.add_enabled_ui(index > 0, |ui| tool_button(ui, Icon::Left, "Earlier", false)).inner.clicked() {
                            self.project.move_clip(id, index - 1);
                        }
                        let last = index + 1 >= self.project.clips.len();
                        if ui.add_enabled_ui(!last, |ui| tool_button(ui, Icon::Right, "Later", false)).inner.clicked() {
                            self.project.move_clip(id, index + 1);
                        }
                        if tool_button(ui, Icon::Trash, "Delete", false).clicked() {
                            self.delete_selection();
                        }
                    }
                    Selection::Text(_) => {
                        sheet_button(ui, &mut self.sheet, Icon::Text, "Edit", Sheet::Text);
                        if tool_button(ui, Icon::Trash, "Delete", false).clicked() {
                            self.delete_selection();
                        }
                    }
                    Selection::Overlay(id) => {
                        let is_video = self.project.any_clip(id).is_some_and(|c| c.kind == ClipKind::Video);
                        sheet_button(ui, &mut self.sheet, Icon::Transform, "Position", Sheet::Transform);
                        sheet_button(ui, &mut self.sheet, Icon::Opacity, "Opacity", Sheet::Opacity);
                        sheet_button(ui, &mut self.sheet, Icon::Cutout, "Remove BG", Sheet::Cutout);
                        sheet_button(ui, &mut self.sheet, Icon::Adjust, "Adjust", Sheet::Adjust);
                        sheet_button(ui, &mut self.sheet, Icon::Filter, "Filter", Sheet::Filter);
                        ui.add_enabled_ui(is_video, |ui| {
                            sheet_button(ui, &mut self.sheet, Icon::Speed, "Speed", Sheet::Speed);
                            sheet_button(ui, &mut self.sheet, Icon::Volume, "Volume", Sheet::Volume);
                        });
                        if tool_button(ui, Icon::Front, "Forward", false).clicked() && !self.project.raise_overlay(id, true) {
                            self.say(&ctx, "Already in front");
                        }
                        if tool_button(ui, Icon::Backward, "Backward", false).clicked() && !self.project.raise_overlay(id, false) {
                            self.say(&ctx, "Already at the back of the overlays");
                        }
                        if tool_button(ui, Icon::Trash, "Delete", false).clicked() {
                            self.delete_selection();
                        }
                    }
                    Selection::Audio(id) => {
                        sheet_button(ui, &mut self.sheet, Icon::Volume, "Volume", Sheet::AudioVolume);
                        sheet_button(ui, &mut self.sheet, Icon::Fade, "Fade", Sheet::AudioFade);
                        if tool_button(ui, Icon::Split, "Split", false).clicked() && self.project.split_audio(id, self.time).is_none() {
                            self.say(&ctx, "Move the playhead inside the audio to split it");
                        }
                        if tool_button(ui, Icon::Trash, "Delete", false).clicked() {
                            self.delete_selection();
                        }
                    }
                }
                if self.selection != Selection::None {
                    ui.add_space(6.0);
                    if ui.add(egui::Button::new("Done").min_size(Vec2::new(60.0, 44.0))).clicked() {
                        self.select(Selection::None);
                    }
                }
            });
        });
    }

    fn sheet_ui(&mut self, ui: &mut Ui) {
        ui.spacing_mut().slider_width = (ui.available_width() - 170.0).clamp(110.0, 420.0);
        let percent = |v: f64, _: std::ops::RangeInclusive<usize>| format!("{:.0}%", v * 100.0);
        let p = &mut self.project;
        let (out_w, out_h) = p.settings.size();
        match (self.sheet, self.selection) {
            (Sheet::Settings, _) => {
                ui.horizontal(|ui| {
                    ui.colored_label(DIM, "Shape");
                    for o in Orientation::ALL {
                        if chip(ui, p.settings.orientation == o, o.label()).clicked() {
                            p.settings.orientation = o;
                        }
                    }
                });
                ui.horizontal(|ui| {
                    ui.colored_label(DIM, "Quality");
                    for r in Resolution::ALL {
                        if chip(ui, p.settings.resolution == r, r.label()).clicked() {
                            p.settings.resolution = r;
                        }
                    }
                    let (w, h) = p.settings.size();
                    ui.colored_label(DIM, format!("{w} × {h}"));
                });
            }
            (Sheet::Transform, Selection::Clip(id) | Selection::Overlay(id)) => {
                if let Some(c) = p.any_clip_mut(id) {
                    let (out_w, out_h) = (out_w as f32, out_h as f32);
                    ui.horizontal(|ui| {
                        // Tap a target to snap the picture to that corner,
                        // edge or the centre, keeping a small margin.
                        if let Some((col, row)) = widgets::align_pad(ui) {
                            let centred = Clip { xform: Transform { x: 0.0, y: 0.0, ..c.xform }, ..c.clone() };
                            let q = clip_quad(&centred, out_w, out_h);
                            let half = |k: usize, span: f32| {
                                let (lo, hi) = q.iter().fold((f32::MAX, f32::MIN), |(lo, hi), p| (lo.min(p[k]), hi.max(p[k])));
                                (hi - lo) / span / 2.0
                            };
                            let place = |side: i8, half: f32| (side as f32 * (0.5 - ALIGN_MARGIN - half)).clamp(-0.5, 0.5) * (half < 0.5 - ALIGN_MARGIN) as i32 as f32;
                            c.xform.x = place(col, half(0, out_w));
                            c.xform.y = place(row, half(1, out_h));
                        }
                        ui.vertical(|ui| {
                            ui.spacing_mut().slider_width -= 90.0;
                            for (label, value, span) in [("X", &mut c.xform.x, out_w), ("Y", &mut c.xform.y, out_h)] {
                                ui.horizontal(|ui| {
                                    ui.add_sized([22.0, 20.0], egui::Label::new(egui::RichText::new(label).color(DIM)));
                                    // Shown as the centre's position in output pixels.
                                    let pixels = move |v: f64, _: std::ops::RangeInclusive<usize>| format!("{:.0}", (0.5 + v) * span as f64);
                                    ui.add(egui::Slider::new(value, -1.0..=1.0).custom_formatter(pixels));
                                });
                            }
                        });
                    });
                    ui.horizontal(|ui| {
                        ui.add_sized([58.0, 20.0], egui::Label::new(egui::RichText::new("Size").color(DIM)));
                        ui.add(egui::Slider::new(&mut c.xform.scale, 0.1..=5.0).logarithmic(true).custom_formatter(percent));
                    });
                    ui.horizontal(|ui| {
                        ui.add_sized([58.0, 20.0], egui::Label::new(egui::RichText::new("Rotate").color(DIM)));
                        ui.add(egui::Slider::new(&mut c.xform.rotation, -180.0..=180.0).fixed_decimals(0).suffix("°"));
                    });
                    ui.horizontal(|ui| {
                        if chip(ui, c.xform.mirror, "Mirror").clicked() {
                            c.xform.mirror = !c.xform.mirror;
                        }
                        if chip(ui, false, "Rotate 90°").clicked() {
                            let r = ((c.xform.rotation / 90.0).round() * 90.0 + 90.0 + 180.0).rem_euclid(360.0) - 180.0;
                            c.xform.rotation = r;
                        }
                        if chip(ui, false, "Centre").clicked() {
                            (c.xform.x, c.xform.y) = (0.0, 0.0);
                        }
                        if chip(ui, false, "Reset").clicked() {
                            c.xform = Transform::default();
                        }
                    });
                }
            }
            (Sheet::Adjust, Selection::Clip(id) | Selection::Overlay(id)) => {
                if let Some(c) = p.any_clip_mut(id) {
                    let a = &mut c.adjust;
                    let signed = |v: f64, _: std::ops::RangeInclusive<usize>| format!("{:+.0}", v * 100.0);
                    egui::ScrollArea::vertical().max_height(150.0).id_salt("adjust").show(ui, |ui| {
                        for (label, value) in [
                            ("Brightness", &mut a.brightness),
                            ("Contrast", &mut a.contrast),
                            ("Saturation", &mut a.saturation),
                            ("Warmth", &mut a.warmth),
                            ("Tint", &mut a.tint),
                            ("Highlights", &mut a.highlights),
                            ("Shadows", &mut a.shadows),
                        ] {
                            ui.horizontal(|ui| {
                                ui.add_sized([78.0, 20.0], egui::Label::new(egui::RichText::new(label).color(DIM)));
                                let r = ui.add(egui::Slider::new(value, -1.0..=1.0).custom_formatter(signed));
                                // Double tap puts a slider back to neutral.
                                if r.double_clicked() {
                                    *value = 0.0;
                                }
                            });
                        }
                    });
                    if ui.add_enabled_ui(!a.is_identity(), |ui| chip(ui, false, "Reset all")).inner.clicked() {
                        *a = Adjust::default();
                    }
                }
            }
            (Sheet::Speed, Selection::Clip(id) | Selection::Overlay(id)) => {
                let mut speed = p.any_clip(id).map_or(1.0, |c| c.speed);
                let before = speed;
                ui.horizontal(|ui| {
                    for s in [0.25, 0.5, 1.0, 1.5, 2.0, 4.0] {
                        if chip(ui, speed == s, &format!("{s}x")).clicked() {
                            speed = s;
                        }
                    }
                });
                ui.add(egui::Slider::new(&mut speed, 0.25..=4.0).logarithmic(true).fixed_decimals(2).suffix("x"));
                if speed != before {
                    p.set_speed(id, speed);
                }
            }
            (Sheet::Volume, Selection::Clip(id) | Selection::Overlay(id)) => {
                if let Some(c) = p.any_clip_mut(id) {
                    if c.has_audio {
                        ui.horizontal(|ui| {
                            ui.add(egui::Slider::new(&mut c.volume, 0.0..=2.0).custom_formatter(percent));
                            if chip(ui, c.volume == 0.0, "Mute").clicked() {
                                c.volume = if c.volume == 0.0 { 1.0 } else { 0.0 };
                            }
                        });
                    } else {
                        ui.colored_label(DIM, "This clip has no sound");
                    }
                }
            }
            (Sheet::Fit, Selection::Clip(id)) => {
                if let Some(c) = p.any_clip_mut(id) {
                    ui.horizontal(|ui| {
                        for f in Fit::ALL {
                            if chip(ui, c.fit == f, f.label()).clicked() {
                                c.fit = f;
                            }
                        }
                    });
                    ui.colored_label(DIM, match c.fit {
                        Fit::Fit => "Whole picture, black bars",
                        Fit::Fill => "Fills the frame, edges cropped",
                        Fit::Blur => "Whole picture over a blurred background",
                    });
                }
            }
            (Sheet::Filter, Selection::Clip(id) | Selection::Overlay(id)) => {
                if let Some(c) = p.any_clip_mut(id) {
                    egui::ScrollArea::horizontal().id_salt("filters").show(ui, |ui| {
                        ui.horizontal(|ui| {
                            for f in Filter::ALL {
                                if chip(ui, c.filter == f, f.label()).clicked() {
                                    c.filter = f;
                                }
                            }
                        });
                    });
                }
            }
            (Sheet::Transition, Selection::Clip(id)) => {
                if let Some(c) = p.any_clip_mut(id) {
                    ui.colored_label(DIM, "From the previous clip into this one");
                    egui::ScrollArea::horizontal().id_salt("transitions").show(ui, |ui| {
                        ui.horizontal(|ui| {
                            for k in TransitionKind::ALL {
                                if chip(ui, c.transition.kind == k, k.label()).clicked() {
                                    c.transition.kind = k;
                                }
                            }
                        });
                    });
                    ui.add_enabled(
                        c.transition.kind != TransitionKind::None,
                        egui::Slider::new(&mut c.transition.duration, 0.1..=2.0).fixed_decimals(1).suffix(" s"),
                    );
                }
            }
            (Sheet::Text, Selection::Text(id)) => {
                let compositor = &self.compositor;
                if let Some(t) = p.text_mut(id) {
                    ui.add(egui::TextEdit::multiline(&mut t.text).desired_rows(2).desired_width(f32::INFINITY).hint_text("Type here"));
                    ui.horizontal(|ui| {
                        if let Some((col, row)) = widgets::align_pad(ui) {
                            let b = compositor.text_bounds(t, out_w, out_h);
                            let (hw, hh) = ((b[2] - b[0]) / out_w as f32 / 2.0, (b[3] - b[1]) / out_h as f32 / 2.0);
                            let place = |side: i8, half: f32| 0.5 + side as f32 * (0.5 - ALIGN_MARGIN - half).max(0.0);
                            t.x = place(col, hw);
                            t.y = place(row, hh);
                        }
                        ui.vertical(|ui| {
                            ui.colored_label(DIM, "Position");
                            ui.label(egui::RichText::new(format!("X {:.0}\nY {:.0}", t.x * out_w as f32, t.y * out_h as f32)).monospace());
                        });
                    });
                    ui.horizontal(|ui| {
                        ui.colored_label(DIM, "Size");
                        ui.add(egui::Slider::new(&mut t.size, 0.02..=0.25).show_value(false));
                    });
                    ui.horizontal(|ui| {
                        for color in TEXT_COLORS {
                            let (rect, resp) = ui.allocate_exact_size(Vec2::splat(34.0), Sense::click());
                            let c = Color32::from_rgb(color[0], color[1], color[2]);
                            ui.painter().circle_filled(rect.center(), 13.0, c);
                            let ring = if t.color == color { Stroke::new(2.5, ACCENT) } else { Stroke::new(1.0, DIM) };
                            ui.painter().circle_stroke(rect.center(), 15.0, ring);
                            if resp.clicked() {
                                t.color = color;
                            }
                        }
                    });
                    if chip(ui, t.background, "Background box").clicked() {
                        t.background = !t.background;
                    }
                }
            }
            (Sheet::AudioVolume, Selection::Audio(id)) => {
                if let Some(a) = p.audio_mut(id) {
                    ui.add(egui::Slider::new(&mut a.volume, 0.0..=2.0).custom_formatter(percent));
                }
            }
            (Sheet::Opacity, Selection::Overlay(id)) => {
                if let Some(c) = p.any_clip_mut(id) {
                    ui.add(egui::Slider::new(&mut c.opacity, 0.0..=1.0).custom_formatter(percent));
                }
            }
            (Sheet::Cutout, Selection::Overlay(id)) => {
                if let Some(c) = p.any_clip_mut(id) {
                    ui.colored_label(DIM, "Makes one colour see-through (green screen, plain backgrounds)");
                    let tolerance = c.key.map_or(0.2, |k| k.tolerance);
                    egui::ScrollArea::horizontal().id_salt("keys").show(ui, |ui| {
                        ui.horizontal(|ui| {
                            if chip(ui, c.key.is_none(), "Off").clicked() {
                                c.key = None;
                            }
                            if chip(ui, self.picking_key, "Pick colour").clicked() {
                                self.picking_key = !self.picking_key;
                            }
                            for (name, color) in [("Green", [0, 200, 0]), ("Blue", [0, 60, 220]), ("White", [255, 255, 255]), ("Black", [0, 0, 0])] {
                                if chip(ui, c.key.is_some_and(|k| k.color == color), name).clicked() {
                                    c.key = Some(editor_core::ChromaKey { color, tolerance });
                                }
                            }
                        });
                    });
                    if let Some(key) = &mut c.key {
                        ui.horizontal(|ui| {
                            let (swatch, _) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::hover());
                            let col = Color32::from_rgb(key.color[0], key.color[1], key.color[2]);
                            ui.painter().circle_filled(swatch.center(), 11.0, col);
                            ui.painter().circle_stroke(swatch.center(), 12.0, Stroke::new(1.0, DIM));
                            ui.colored_label(DIM, "Strength");
                            ui.add(egui::Slider::new(&mut key.tolerance, 0.02..=0.7).show_value(false));
                        });
                    }
                }
            }
            (Sheet::AudioFade, Selection::Audio(id)) => {
                if let Some(a) = p.audio_mut(id) {
                    ui.horizontal(|ui| {
                        ui.colored_label(DIM, "In  ");
                        ui.add(egui::Slider::new(&mut a.fade_in, 0.0..=5.0).fixed_decimals(1).suffix(" s"));
                    });
                    ui.horizontal(|ui| {
                        ui.colored_label(DIM, "Out");
                        ui.add(egui::Slider::new(&mut a.fade_out, 0.0..=5.0).fixed_decimals(1).suffix(" s"));
                    });
                }
            }
            _ => self.sheet = Sheet::None,
        }
    }

    fn start_export(&mut self, ctx: &egui::Context, shared: &Shared) {
        let dir = shared.dirs.exports.clone();
        if let Err(e) = std::fs::create_dir_all(&dir) {
            self.export = ExportState::Finished(Err(format!("Can't write to {}: {e}", dir.display())));
            return;
        }
        let name: String = self.project.name.chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let output = dir.join(format!("{name}-{stamp}.mp4"));
        let progress = Arc::new(AtomicU32::new(0));
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, done) = std::sync::mpsc::channel();
        let (project, backend, tmp) = (self.project.clone(), self.backend.clone(), shared.dirs.tmp.clone());
        let (progress2, cancel2, ctx) = (progress.clone(), cancel.clone(), ctx.clone());
        std::thread::spawn(move || {
            let report = |p: f32| progress2.store(p.to_bits(), Ordering::Relaxed);
            let result = export(&project, &backend, &output, &tmp, &report, &cancel2).map(|()| output);
            let _ = tx.send(result);
            ctx.request_repaint();
        });
        self.export = ExportState::Running { progress, cancel, done };
    }

    fn export_ui(&mut self, ctx: &egui::Context, shared: &Shared) {
        if matches!(self.export, ExportState::Idle) {
            return;
        }
        let (w, h) = self.project.settings.size();
        let mut next: Option<ExportState> = None;
        let mut start = false;
        egui::Modal::new(egui::Id::unique("export")).frame(egui::Frame::popup(&ctx.global_style()).inner_margin(18)).show(ctx, |ui| {
            ui.set_width(300.0f32.min(ctx.content_rect().width() - 64.0));
            match &self.export {
                ExportState::Idle => {}
                ExportState::Confirm => {
                    ui.heading("Export video");
                    ui.label(format!("{w} × {h} · {} fps · MP4 (H.264)", self.project.settings.fps));
                    ui.colored_label(DIM, format!("Length {}", fmt_time(self.project.duration())));
                    if self.project.settings.resolution == Resolution::K4 {
                        ui.colored_label(DIM, "4K takes a while and needs a lot of free storage.");
                    }
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button("Cancel").clicked() {
                            next = Some(ExportState::Idle);
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| start = primary_button(ui, "Export").clicked());
                    });
                }
                ExportState::Running { progress, cancel, done } => {
                    let p = f32::from_bits(progress.load(Ordering::Relaxed));
                    ui.heading("Exporting…");
                    ui.add(egui::ProgressBar::new(p).show_percentage());
                    ui.colored_label(DIM, "Keep the app open until this finishes.");
                    ui.add_space(8.0);
                    if ui.add_enabled(!cancel.load(Ordering::Relaxed), egui::Button::new("Cancel")).clicked() {
                        cancel.store(true, Ordering::Relaxed);
                    }
                    if let Ok(result) = done.try_recv() {
                        next = Some(match result {
                            Err(e) if e == CANCELLED => ExportState::Idle,
                            other => ExportState::Finished(other),
                        });
                    }
                    ctx.request_repaint_after(std::time::Duration::from_millis(100));
                }
                ExportState::Finished(result) => {
                    match result {
                        Ok(path) => {
                            ui.heading("Saved");
                            ui.label(path.to_string_lossy());
                        }
                        Err(e) => {
                            ui.heading("Export failed");
                            ui.colored_label(widgets::DANGER, e);
                        }
                    }
                    ui.add_space(8.0);
                    ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                        if primary_button(ui, "OK").clicked() {
                            next = Some(ExportState::Idle);
                        }
                    });
                }
            }
        });
        if start {
            self.start_export(ctx, shared);
        } else if let Some(state) = next {
            self.export = state;
        }
    }

    fn toast_ui(&mut self, ctx: &egui::Context) {
        let Some((message, until)) = &self.toast else { return };
        if ctx.input(|i| i.time) > *until {
            self.toast = None;
            return;
        }
        egui::Area::new(egui::Id::unique("toast"))
            .order(egui::Order::Tooltip)
            .anchor(Align2::CENTER_TOP, [0.0, 64.0])
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::new().fill(Color32::from_rgb(55, 58, 68)).corner_radius(12).inner_margin(12).show(ui, |ui| {
                    ui.set_max_width(ctx.content_rect().width() - 64.0);
                    ui.label(message);
                });
            });
        ctx.request_repaint_after(std::time::Duration::from_millis(250));
    }
}
