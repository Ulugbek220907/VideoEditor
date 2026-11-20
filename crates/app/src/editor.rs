//! The editing screen: preview, transport, timeline, tools and export.

use crate::browser::{Browser, BrowserEvent, Pick};
use crate::platform::{self, Saved};
use crate::player::Player;
use crate::prefs::{Prefs, SaveTo};
use crate::sound::Sound;
use crate::thumbs::Thumbs;
use crate::timeline::{Action, TimelineState, Track};
use crate::tracks::DeskState;
use crate::widgets::{self, chip, fmt_time, icon_button, primary_button, tool_button, Icon, ACCENT, BG, DIM, PANEL, TEXT};
use crate::Shared;
use editor_core::compose::{clip_quad, cover_scale, covers_frame, Compositor};
use editor_core::export::{export, CANCELLED};
use editor_core::media::{is_audio, is_image, is_video};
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
    /// A corner of a picture: sizes it about its centre (screen point
    /// `center`), from `scale0` when the pointer was `dist0` from there.
    Scale { id: u64, center: egui::Pos2, dist0: f32, scale0: f32 },
    /// The handle under a picture: turns it about its centre, from `rot0`
    /// when the pointer was at angle `angle0` (degrees).
    Rotate { id: u64, center: egui::Pos2, angle0: f32, rot0: f32 },
    /// A corner of a text's box: sizes the text.
    TextScale { id: u64, center: egui::Pos2, dist0: f32, size0: f32 },
}

/// How close (points) the pointer must be to a handle to grab it.
const HANDLE_REACH: f32 = 14.0;
/// How far the rotation handle sits below a picture, in points.
const ROTATE_OFFSET: f32 = 28.0;

/// Where the rotation handle of a picture with screen corners `q` (top-left,
/// top-right, bottom-right, bottom-left) is, and the middle of the edge it
/// hangs from: under the picture, or above it (or just inside it) when that
/// would leave the visible area `bounds`.
fn rotate_handle(q: &[egui::Pos2; 4], bounds: Rect) -> (egui::Pos2, egui::Pos2) {
    let bottom = q[2] + (q[3] - q[2]) * 0.5;
    let top = q[0] + (q[1] - q[0]) * 0.5;
    let down = (bottom - top).normalized();
    let down = if down.is_finite() { down } else { Vec2::new(0.0, 1.0) };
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
fn inside_part(a: egui::Pos2, b: egui::Pos2, q: &[egui::Pos2; 4]) -> Option<(f32, f32)> {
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
fn hatch_outside(painter: &egui::Painter, frame: Rect, q: &[egui::Pos2; 4], stroke: Stroke) {
    let h = frame.height();
    let mut x = frame.left() - h;
    while x < frame.right() {
        let (a, b) = (egui::pos2(x, frame.bottom()), egui::pos2(x + h, frame.top()));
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

impl Sheet {
    fn title(self) -> &'static str {
        match self {
            Sheet::None => "",
            Sheet::Transform => "Position",
            Sheet::Adjust => "Adjust",
            Sheet::Speed => "Speed",
            Sheet::Volume | Sheet::AudioVolume => "Volume",
            Sheet::Fit => "Fit",
            Sheet::Filter => "Filter",
            Sheet::Transition => "Transition",
            Sheet::Text => "Text",
            Sheet::AudioFade => "Fade",
            Sheet::Opacity => "Opacity",
            Sheet::Cutout => "Remove background",
            Sheet::Settings => "Video format",
        }
    }
}

/// Width of the side panel in the wide (landscape) layout, for a window
/// `width` points wide.
fn inspector_width(width: f32) -> f32 {
    (width * 0.22).clamp(320.0, 420.0)
}

/// Chips in a row that scrolls sideways (phones) or wraps onto more lines
/// (the side panel), so it never gets wider than its panel.
fn chip_rows(ui: &mut Ui, wrap: bool, id: &str, add: impl FnOnce(&mut Ui)) {
    if wrap {
        ui.horizontal_wrapped(add);
    } else {
        egui::ScrollArea::horizontal().id_salt(id).show(ui, |ui| ui.horizontal(add));
    }
}

/// What Ctrl+C / Ctrl+X put aside for Ctrl+V.
#[derive(Clone)]
enum Clipboard {
    /// A main track clip.
    Clip(Clip),
    /// A picture from a layer, and its layer.
    Layer(Clip, u32),
    Text(editor_core::TextOverlay),
    Audio(editor_core::AudioClip),
}

/// Put on the system clipboard by Copy, so that Ctrl+V (which only arrives
/// while the clipboard holds something) reaches the editor.
const CLIPBOARD_MARK: &str = "[video editor item]";

enum ExportState {
    Idle,
    Confirm,
    Running { progress: Arc<AtomicU32>, cancel: Arc<AtomicBool>, done: Receiver<Result<Saved, String>> },
    Finished(Result<Saved, String>),
}

/// Around the preview frame; lighter than black so the frame's edges show.
const BACKDROP: Color32 = Color32::from_rgb(33, 35, 41);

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
    pub(crate) tl: TimelineState,
    /// The desktop timeline's state.
    pub(crate) desk: DeskState,
    /// Share of the window's height the desktop timeline takes, and the
    /// height it is a share of.
    pub(crate) timeline_share: f32,
    pub(crate) layout_height: f32,
    pub(crate) prefs: Prefs,
    prefs_path: PathBuf,
    /// A hint to show once as a toast.
    pub(crate) tip: Option<String>,
    preview_drag: PreviewDrag,
    /// The picture's placement before snapping, while a gesture is going on.
    raw_xform: Option<Transform>,
    want_back: bool,
    player: Player,
    /// Sound while playing; it also keeps the time.
    sound: Sound,
    /// The project the sound was started with, when it was (re)started and
    /// the time playback reached last frame.
    sound_for: Option<Arc<Project>>,
    sound_started: f64,
    play_clock: f64,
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
    /// Which frame edges the picture snapped to in the current gesture:
    /// left, right, top, bottom.
    edge_snap: [bool; 4],
    /// Laid out for a landscape window (settings in a side panel).
    wide: bool,
    clipboard: Option<Clipboard>,
}

impl Editor {
    pub fn open(path: &Path, backend: Arc<dyn MediaBackend>, ctx: &egui::Context, prefs_path: PathBuf) -> Result<Self, String> {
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
            tl: TimelineState::default(),
            desk: DeskState::default(),
            timeline_share: 0.36,
            layout_height: 800.0,
            prefs: Prefs::load(&prefs_path),
            prefs_path,
            tip: None,
            preview_drag: PreviewDrag::None,
            raw_xform: None,
            want_back: false,
            player: Player::new(backend.clone(), ctx.clone()),
            sound: Sound::new(backend.clone()),
            sound_for: None,
            sound_started: 0.0,
            play_clock: 0.0,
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
            edge_snap: [false; 4],
            wide: false,
            clipboard: None,
            backend,
        })
    }

    pub(crate) fn save_prefs(&self) {
        self.prefs.save(&self.prefs_path);
    }

    pub(crate) fn select(&mut self, selection: Selection) {
        if selection != self.selection {
            self.picking_key = false;
            self.selection = selection;
            self.sheet = Sheet::None;
        }
    }

    pub(crate) fn say(&mut self, ctx: &egui::Context, message: impl Into<String>) {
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
            // The sound starts again from the playhead when playback starts,
            // when the playhead was moved, and (at most a few times a second)
            // while the project is being changed.
            let now = ctx.input(|i| i.time);
            let moved = (self.time - self.play_clock).abs() > 1e-6;
            let changed = self.sound_for.as_ref().is_some_and(|p| !Arc::ptr_eq(p, &self.snapshot));
            if self.sound_for.is_none() || moved || (changed && now - self.sound_started > 0.3) {
                self.sound.play(self.snapshot.clone(), self.time);
                self.sound_for = Some(self.snapshot.clone());
                self.sound_started = now;
            }
            // The sound keeps the time; without a sound device, the clock.
            self.time = match self.sound.position() {
                Some(t) => t,
                None => self.time + ctx.input(|i| i.stable_dt).min(0.1) as f64,
            };
            if self.time >= duration {
                self.time = duration;
                self.playing = false;
            }
            self.play_clock = self.time;
            ctx.request_repaint();
        }
        if !self.playing && self.sound_for.take().is_some() {
            self.sound.stop();
        }
        self.time = self.time.clamp(0.0, duration);

        // An edit is finished once the finger / mouse is up.
        if self.project != self.committed && !ctx.input(|i| i.pointer.any_down()) {
            self.project.tidy_layers();
            self.fix_selection();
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
            self.player.request(self.snapshot.clone(), self.time, self.playing);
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
        if let Some(tip) = self.tip.take() {
            self.toast = Some((tip, ctx.input(|i| i.time) + 5.0));
        }
        if back && matches!(self.export, ExportState::Idle) {
            if self.browser.take().is_some() {
                self.thumbs.cancel_pending();
            } else if self.sheet != Sheet::None {
                self.sheet = Sheet::None;
            } else if self.selection != Selection::None {
                self.selection = Selection::None;
            } else {
                self.save();
                self.want_back = true;
            }
        }

        if !ctx.text_edit_focused() && self.browser.is_none() && matches!(self.export, ExportState::Idle) {
            self.shortcuts(ctx);
        }
    }

    /// Keyboard shortcuts (desktop), much like other video editors.
    fn shortcuts(&mut self, ctx: &egui::Context) {
        use egui::{Key, Modifiers};
        let key = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_key(m, k));
        if key(Modifiers::NONE, Key::Space) {
            self.toggle_play();
        }
        if key(Modifiers::NONE, Key::Delete) || key(Modifiers::NONE, Key::Backspace) {
            self.delete_selection();
        }
        if key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z) || key(Modifiers::COMMAND, Key::Y) {
            self.step_history(false);
        } else if key(Modifiers::COMMAND, Key::Z) {
            self.step_history(true);
        }
        // Copy, cut and paste arrive as their own events (Ctrl+C / X / V).
        let (copy, cut, paste) = ctx.input(|i| {
            i.events.iter().fold((false, false, false), |(c, x, v), e| match e {
                egui::Event::Copy => (true, x, v),
                egui::Event::Cut => (c, true, v),
                egui::Event::Paste(_) | egui::Event::PasteImage(_) => (c, x, true),
                _ => (c, x, v),
            })
        });
        if copy || cut {
            self.copy_selection(ctx, cut);
        }
        if paste || key(Modifiers::COMMAND, Key::V) {
            self.paste(ctx);
        }
        if key(Modifiers::COMMAND, Key::D) {
            self.duplicate_selection(ctx);
        }
        if key(Modifiers::COMMAND, Key::B) || key(Modifiers::NONE, Key::S) {
            self.split(ctx);
        }
        // The playhead: a frame at a time, a second with Shift, or to either
        // end; Up / Down jump between cuts.
        let frame = 1.0 / self.project.settings.fps.max(1) as f64;
        let duration = self.project.duration();
        let step = if key(Modifiers::SHIFT, Key::ArrowLeft) {
            -1.0
        } else if key(Modifiers::SHIFT, Key::ArrowRight) {
            1.0
        } else if key(Modifiers::NONE, Key::ArrowLeft) {
            -frame
        } else if key(Modifiers::NONE, Key::ArrowRight) {
            frame
        } else {
            0.0
        };
        if step != 0.0 {
            self.playing = false;
            self.time = (self.time + step).clamp(0.0, duration);
        }
        if key(Modifiers::NONE, Key::Home) {
            self.time = 0.0;
        }
        if key(Modifiers::NONE, Key::End) {
            self.playing = false;
            self.time = duration;
        }
        let up = key(Modifiers::NONE, Key::ArrowUp);
        let down = key(Modifiers::NONE, Key::ArrowDown);
        if up || down {
            let mut cuts: Vec<f64> = self.project.layout().iter().flat_map(|s| [s.start, s.end]).collect();
            cuts.push(0.0);
            let next = if down {
                cuts.into_iter().filter(|c| *c > self.time + 1e-6).fold(f64::INFINITY, f64::min)
            } else {
                cuts.into_iter().filter(|c| *c < self.time - 1e-6).fold(f64::NEG_INFINITY, f64::max)
            };
            if next.is_finite() {
                self.playing = false;
                self.time = next.clamp(0.0, duration);
            }
        }
    }

    /// Ctrl+C (or Ctrl+X with `cut`): keeps a copy of the selected item.
    pub(crate) fn copy_selection(&mut self, ctx: &egui::Context, cut: bool) {
        let p = &self.project;
        let item = match self.selection {
            Selection::None => None,
            Selection::Clip(id) => p.clip(id).cloned().map(Clipboard::Clip),
            Selection::Overlay(id) => p.overlay(id).map(|o| Clipboard::Layer(o.clip.clone(), o.layer)),
            Selection::Text(id) => p.texts.iter().find(|t| t.id == id).cloned().map(Clipboard::Text),
            Selection::Audio(id) => p.audio.iter().find(|a| a.id == id).cloned().map(Clipboard::Audio),
        };
        let Some(item) = item else {
            self.say(ctx, "Select something on the timeline to copy it");
            return;
        };
        self.clipboard = Some(item);
        ctx.copy_text(CLIPBOARD_MARK.to_owned());
        if cut {
            self.delete_selection();
            self.say(ctx, "Cut · Ctrl+V puts it at the playhead");
        } else {
            self.say(ctx, "Copied · Ctrl+V puts it at the playhead");
        }
    }

    pub(crate) fn has_clipboard(&self) -> bool {
        self.clipboard.is_some()
    }

    /// Lifts a main track clip onto a new layer on top, where it stays at
    /// the same time.
    pub(crate) fn clip_to_new_layer(&mut self, ctx: &egui::Context, id: u64) {
        let Some(index) = self.project.clip_index(id) else { return };
        let start = self.project.layout()[index].start;
        let top = self.project.layer_count();
        if self.project.clip_to_layer(id, start, top, false) {
            self.selection = Selection::Overlay(id);
            self.say(ctx, "Moved onto a layer above the main track");
        }
    }

    /// Puts a layer's picture into the main track, at the cut nearest to
    /// where it starts.
    pub(crate) fn layer_to_main_track(&mut self, ctx: &egui::Context, id: u64) {
        let Some(start) = self.project.overlay(id).map(|o| o.start) else { return };
        let layout = self.project.layout();
        let end = self.project.video_duration();
        let at = |i: usize| layout.get(i).map_or(end, |s| s.start);
        let index = (0..=layout.len()).min_by(|a, b| (at(*a) - start).abs().total_cmp(&(at(*b) - start).abs())).unwrap_or(0);
        if self.project.layer_to_main(id, index) {
            self.selection = Selection::Clip(id);
            self.say(ctx, "Moved into the main track");
        }
    }

    /// Ctrl+V: puts a copy of what was copied at the playhead.
    pub(crate) fn paste(&mut self, ctx: &egui::Context) {
        let Some(item) = self.clipboard.clone() else {
            self.say(ctx, "Nothing copied yet: select an item and press Ctrl+C");
            return;
        };
        self.playing = false;
        let t = self.time;
        let p = &mut self.project;
        self.selection = match item {
            Clipboard::Clip(clip) => {
                // After the clip under the playhead.
                let index = p.clip_at(t).map_or(p.clips.len(), |i| i + 1);
                Selection::Clip(p.insert_clip(clip, index))
            }
            Clipboard::Layer(clip, layer) => Selection::Overlay(p.insert_overlay(clip, t, layer)),
            Clipboard::Text(text) => Selection::Text(p.insert_text(editor_core::TextOverlay { start: t, ..text })),
            Clipboard::Audio(audio) => Selection::Audio(p.insert_audio(editor_core::AudioClip { start: t, ..audio })),
        };
        self.sheet = Sheet::None;
        self.say(ctx, "Pasted");
    }

    /// Ctrl+D: a copy of the selected item, right after it.
    pub(crate) fn duplicate_selection(&mut self, ctx: &egui::Context) {
        let p = &mut self.project;
        let copy = match self.selection {
            Selection::Clip(id) => p.duplicate_clip(id).map(Selection::Clip),
            Selection::Overlay(id) => {
                p.overlay(id).cloned().map(|o| Selection::Overlay(p.insert_overlay(o.clip.clone(), o.end(), o.layer)))
            }
            Selection::Text(id) => p
                .texts
                .iter()
                .find(|x| x.id == id)
                .cloned()
                .map(|x| Selection::Text(p.insert_text(editor_core::TextOverlay { start: x.start + x.duration, ..x }))),
            Selection::Audio(id) => p
                .audio
                .iter()
                .find(|a| a.id == id)
                .cloned()
                .map(|a| Selection::Audio(p.insert_audio(editor_core::AudioClip { start: a.start + a.duration(), ..a }))),
            Selection::None => None,
        };
        match copy {
            Some(selection) => {
                self.selection = selection;
                self.sheet = Sheet::None;
            }
            None => self.say(ctx, "Select something on the timeline to duplicate it"),
        }
    }

    /// Splits the selected item at the playhead (the main track clip there
    /// when nothing, or a main track clip, is selected).
    pub(crate) fn split(&mut self, ctx: &egui::Context) {
        let t = self.time;
        let p = &mut self.project;
        let done = match self.selection {
            Selection::Overlay(id) => p.split_overlay(id, t),
            Selection::Text(id) => p.split_text(id, t),
            Selection::Audio(id) => p.split_audio(id, t),
            Selection::Clip(_) | Selection::None => p.split_at(t),
        };
        if done.is_none() {
            self.say(ctx, "Move the playhead inside the item to split it there");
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

    pub(crate) fn delete_selection(&mut self) {
        match self.selection {
            Selection::Clip(id) => self.project.remove_clip(id),
            Selection::Text(id) => self.project.remove_text(id),
            Selection::Audio(id) => self.project.remove_audio(id),
            Selection::None => false,
            Selection::Overlay(id) => self.project.remove_overlay(id),
        };
        self.fix_selection();
    }

    /// Adds what was picked, in the order it was picked: clips go after the
    /// clip under the playhead, pictures for a layer and sounds are laid one
    /// after another from the playhead.
    fn add_picked(&mut self, ctx: &egui::Context, paths: Vec<PathBuf>, pick: Pick) {
        let total = paths.len();
        let mut added = 0;
        let mut problem = None;
        let mut audio_at = self.time;
        let mut layer_at = self.time;
        let mut layer = None;
        for path in paths {
            let info = match self.backend.probe(&path) {
                Ok(info) => info,
                Err(e) => {
                    problem = Some(e);
                    continue;
                }
            };
            let kind = if is_image(&path) { ClipKind::Image } else { ClipKind::Video };
            let has_picture = info.has_video && (kind == ClipKind::Image || (is_video(&path) && info.duration > 0.0));
            match pick {
                Pick::Media | Pick::Overlay if !has_picture => {
                    problem = Some(format!("{} has no picture", file_label(&path)));
                    continue;
                }
                Pick::Media => {
                    self.project.add_clip(path, kind, &info, self.insert_at);
                    self.insert_at = self.insert_at.map(|i| i + 1);
                }
                Pick::Overlay => {
                    let id = self.project.add_overlay(path, kind, &info, layer_at);
                    let p = &mut self.project;
                    let (end, own) = p.overlay(id).map_or((layer_at, 0), |o| (o.end(), o.layer));
                    // Keep the pictures of one pick together on one layer.
                    match layer {
                        Some(l) if p.layer_free(l, layer_at, end, Some(id)) => {
                            if let Some(o) = p.overlay_mut(id) {
                                o.layer = l;
                            }
                        }
                        _ => layer = Some(own),
                    }
                    p.tidy_layers();
                    layer_at = end;
                    self.selection = Selection::Overlay(id);
                    self.sheet = Sheet::None;
                }
                Pick::Audio => {
                    if !info.has_audio || info.duration <= 0.0 || !(is_audio(&path) || is_video(&path)) {
                        problem = Some(format!("{} has no sound", file_label(&path)));
                        continue;
                    }
                    self.project.add_audio(path, info.duration, audio_at);
                    audio_at += info.duration;
                }
            }
            added += 1;
        }
        let what = match pick {
            Pick::Media => "clip",
            Pick::Overlay => "picture on a layer",
            Pick::Audio => "sound",
        };
        let message = match (added, problem) {
            (0, Some(e)) => e,
            (n, Some(e)) => format!("Added {n} of {total}. {e}"),
            (1, None) => format!("Added 1 {what}"),
            (n, None) if pick == Pick::Overlay => format!("Added {n} pictures on a layer"),
            (n, None) => format!("Added {n} {what}s"),
        };
        self.say(ctx, message);
    }

    /// Adds files given from outside the app (dropped onto the window):
    /// videos and photos after the clip under the playhead, sounds from the
    /// playhead on.
    pub fn add_files(&mut self, ctx: &egui::Context, paths: Vec<PathBuf>) {
        self.playing = false;
        let (pictures, rest): (Vec<_>, Vec<_>) = paths.into_iter().partition(|p| is_video(p) || is_image(p));
        let (sounds, other): (Vec<_>, Vec<_>) = rest.into_iter().partition(|p| is_audio(p));
        if !pictures.is_empty() {
            self.insert_at = self.project.clip_at(self.time).map(|i| i + 1);
            self.add_picked(ctx, pictures, Pick::Media);
        }
        if !sounds.is_empty() {
            self.add_picked(ctx, sounds, Pick::Audio);
        }
        if let Some(p) = other.first() {
            self.say(ctx, format!("{} is not a video, photo or sound file", file_label(p)));
        }
    }

    /// Draws the screen. Returns true when the user leaves the editor.
    pub fn ui(&mut self, ui: &mut Ui, shared: &Shared) -> bool {
        let ctx = ui.ctx().clone();
        self.tick(&ctx);
        if let Some(files) = widgets::dropped_files(&ctx, "Drop to add videos, photos and music") {
            if self.browser.take().is_some() {
                self.thumbs.cancel_pending();
            }
            self.add_files(&ctx, files);
        }

        if let Some(mut browser) = self.browser.take() {
            let event = egui::Frame::new().inner_margin(egui::Margin::symmetric(12, 8)).show(ui, |ui| browser.ui(ui, shared, &mut self.thumbs)).inner;
            match event {
                BrowserEvent::Close => self.thumbs.cancel_pending(),
                BrowserEvent::Add(paths) => {
                    self.thumbs.cancel_pending();
                    self.add_picked(&ctx, paths, browser.pick);
                }
                BrowserEvent::None => self.browser = Some(browser),
            }
            self.toast_ui(&ctx);
            return false;
        }

        let mut back = false;
        let bar = |fill: Color32, x: i8, y: i8| egui::Frame::new().fill(fill).inner_margin(egui::Margin::symmetric(x, y));
        // Landscape windows (laptops, desktops) get the timeline across the
        // bottom, the preview in the middle and tools on the right; tall
        // ones (phones) stack everything.
        let wide = ui.available_width() >= 760.0 && ui.available_width() > ui.available_height() * 1.15;
        self.wide = wide;
        Panel::top("top").frame(bar(BG, 8, 6)).show_separator_line(false).show(ui, |ui| self.top_bar(ui, &mut back));
        let action = if wide {
            // Its height follows the window (dragging its top edge changes
            // the share).
            let height = ui.available_height();
            self.layout_height = height;
            let size = (height * self.timeline_share).clamp(170.0f32.min(height * 0.5), (height * 0.7).max(170.0));
            let action = Panel::bottom("desk-timeline")
                .frame(bar(PANEL, 0, 0))
                .show_separator_line(false)
                .resizable(false)
                .exact_size(size)
                .show(ui, |ui| self.desk_timeline_ui(ui))
                .inner;
            Panel::right("inspector")
                .frame(bar(PANEL, 14, 12))
                .show_separator_line(false)
                .resizable(false)
                .exact_size(inspector_width(ui.available_width()))
                .show(ui, |ui| self.inspector(ui, shared));
            action
        } else {
            Panel::bottom("tools").frame(bar(BG, 6, 6)).show_separator_line(false).show(ui, |ui| self.toolbar(ui, shared, false));
            if self.sheet != Sheet::None {
                Panel::bottom("sheet").frame(bar(PANEL, 14, 12)).show_separator_line(false).show(ui, |ui| self.sheet_ui(ui));
            }
            Panel::bottom("timeline").frame(bar(PANEL, 0, 0)).show_separator_line(false).show(ui, |ui| self.timeline_ui(ui)).inner
        };
        match action {
            Some(Action::Add(Track::Overlay)) => self.open_browser(Pick::Overlay, shared),
            Some(Action::Add(Track::Audio)) => self.open_browser(Pick::Audio, shared),
            Some(Action::Add(Track::Text)) => self.add_text(),
            Some(Action::Transition(id)) => {
                self.select(Selection::Clip(id));
                self.sheet = Sheet::Transition;
            }
            None => {}
        }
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

        // Round buttons from the right: zoom (when there is room), the
        // positioning grid and the timeline magnet.
        let slot = |k: usize| Rect::from_center_size(rect.right_center() - Vec2::new(18.0 + k as f32 * 40.0, 0.0), Vec2::splat(36.0));
        let room = rect.right() - play.right() - 6.0;
        let mut k = 0;
        if room >= 4.0 * 40.0 {
            for (text, factor) in [("+", 1.4), ("−", 1.0 / 1.4)] {
                if ui.put(slot(k), egui::Button::new(egui::RichText::new(text).size(18.0)).corner_radius(18)).clicked() {
                    self.zoom = (self.zoom * factor).clamp(8.0, 600.0);
                }
                k += 1;
            }
        }
        let toggle = |ui: &mut Ui, r: Rect, icon: Icon, on: bool, name: &str| {
            let resp = ui.interact(r, ui.scope_id().with(name), Sense::click());
            if on || resp.hovered() {
                ui.painter().circle_filled(r.center(), 18.0, widgets::RAISED);
            }
            icon.paint(ui.painter(), r.center(), if on { ACCENT } else { DIM });
            resp.clicked()
        };
        if toggle(ui, slot(k), Icon::Grid, self.grid, "grid") {
            self.grid = !self.grid;
        }
        if toggle(ui, slot(k + 1), Icon::Magnet, self.prefs.snap, "magnet") {
            self.prefs.snap = !self.prefs.snap;
            self.save_prefs();
            let ctx = ui.ctx().clone();
            self.say(&ctx, if self.prefs.snap { "Snapping on: items lock to the playhead and to each other" } else { "Snapping off: items go exactly where you drop them" });
        }
    }

    fn preview_ui(&mut self, ui: &mut Ui) {
        let full = ui.available_rect_before_wrap();
        // A grey backdrop, so the frame's black edges stand out from it.
        ui.painter().rect_filled(full.expand2(Vec2::new(12.0, 4.0)), 0, BACKDROP);
        let avail = full.shrink(6.0);
        let aspect = self.project.settings.aspect();
        let size = if avail.width() / avail.height().max(1.0) > aspect {
            Vec2::new(avail.height() * aspect, avail.height())
        } else {
            Vec2::new(avail.width(), avail.width() / aspect)
        };
        let rect = Rect::from_center_size(avail.center(), size);
        let resp = ui.interact(full, ui.scope_id().with("preview"), Sense::click_and_drag());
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
            let p = &self.project;
            p.overlay_order()
                .into_iter()
                .rev()
                .map(|i| &p.overlays[i])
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

        // The handles of the selection: corners size it, the knob under a
        // picture turns it.
        let shown_quad = shown_clip.and_then(|id| self.project.any_clip(id)).map(|c| to_screen(clip_quad(c, rect.width(), rect.height())));
        let handle_at = |pos: egui::Pos2| -> Option<PreviewDrag> {
            if let (Some(id), Some(q)) = (shown_clip, shown_quad) {
                let center = q[0] + (q[2] - q[0]) * 0.5;
                let c = self.project.any_clip(id)?;
                if q.iter().any(|corner| (*corner - pos).length() <= HANDLE_REACH) {
                    return Some(PreviewDrag::Scale { id, center, dist0: (pos - center).length().max(1.0), scale0: c.xform.scale });
                }
                if (rotate_handle(&q, full).0 - pos).length() <= HANDLE_REACH {
                    return Some(PreviewDrag::Rotate { id, center, angle0: angle_of(pos - center), rot0: c.xform.rotation });
                }
            }
            if let (Selection::Text(id), Some(r)) = (self.selection, text_outline) {
                let t = self.project.texts.iter().find(|t| t.id == id)?;
                if [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()].iter().any(|corner| (*corner - pos).length() <= HANDLE_REACH) {
                    return Some(PreviewDrag::TextScale { id, center: r.center(), dist0: (pos - r.center()).length().max(1.0), size0: t.size });
                }
            }
            None
        };
        let press = ui.input(|i| i.pointer.press_origin());
        let hover = ui.input(|i| i.pointer.hover_pos()).filter(|p| full.contains(*p));
        let (press_handle, hover_handle) = (press.and_then(&handle_at), hover.and_then(&handle_at));
        if resp.drag_started() {
            let inside = press.is_some_and(|p| rect.contains(p) || shown_quad.is_some_and(|q| in_quad(&q, p)));
            self.preview_drag = match (press_handle, pressed_text, shown_clip) {
                (Some(h), _, _) => h,
                (None, Some(id), _) => PreviewDrag::Text(id),
                (None, None, Some(id)) if inside => PreviewDrag::Clip(id),
                _ => PreviewDrag::None,
            };
            if let PreviewDrag::Text(id) = self.preview_drag {
                self.select(Selection::Text(id));
            }
        }
        // Pointer feedback for the handles.
        if self.preview_drag == PreviewDrag::None {
            if let Some(h) = hover_handle {
                ui.ctx().set_cursor_icon(match h {
                    PreviewDrag::Rotate { .. } => egui::CursorIcon::Alias,
                    _ => egui::CursorIcon::ResizeNwSe,
                });
            } else if hover.is_some_and(|p| shown_quad.is_some_and(|q| in_quad(&q, p)) || text_outline.is_some_and(|r| r.contains(p))) {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Move);
            }
        } else {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        }
        let pointer = ui.input(|i| i.pointer.interact_pos());
        let over = resp.hovered() || resp.dragged();
        let zoom = if over { ui.input(|i| i.zoom_delta()) } else { 1.0 };
        let twist = if over { ui.input(|i| i.multi_touch()).map_or(0.0, |m| m.rotation_delta.to_degrees()) } else { 0.0 };
        let moved = if resp.dragged() { resp.drag_delta() / rect.size() } else { Vec2::ZERO };

        let (out_w, out_h) = self.project.settings.size();
        let (fw, fh) = (out_w as f32, out_h as f32);
        let mut gesture = false;
        match (self.selection, self.preview_drag) {
            (Selection::Text(id), PreviewDrag::TextScale { id: drag_id, center, dist0, size0 }) if drag_id == id => {
                if let (Some(t), Some(p)) = (self.project.text_mut(id), pointer) {
                    gesture = true;
                    t.size = (size0 * (p - center).length() / dist0).clamp(0.02, 0.4);
                }
            }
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
                let handle = match drag {
                    PreviewDrag::Scale { id: h, .. } | PreviewDrag::Rotate { id: h, .. } => h == id,
                    _ => false,
                };
                if dragging || handle || zoom != 1.0 || twist != 0.0 {
                    gesture = true;
                    if let Some(c) = self.project.any_clip_mut(id) {
                        let raw = self.raw_xform.get_or_insert(c.xform);
                        if dragging {
                            raw.x = (raw.x + moved.x).clamp(-1.5, 1.5);
                            raw.y = (raw.y + moved.y).clamp(-1.5, 1.5);
                        }
                        match (drag, pointer) {
                            (PreviewDrag::Scale { center, dist0, scale0, .. }, Some(p)) => {
                                raw.scale = (scale0 * (p - center).length() / dist0).clamp(0.05, 10.0);
                            }
                            (PreviewDrag::Rotate { center, angle0, rot0, .. }, Some(p)) => {
                                raw.rotation = (rot0 + angle_of(p - center) - angle0 + 180.0).rem_euclid(360.0) - 180.0;
                            }
                            _ => {}
                        }
                        raw.scale = (raw.scale * zoom).clamp(0.05, 10.0);
                        raw.rotation = (raw.rotation + twist + 180.0).rem_euclid(360.0) - 180.0;
                        let shape = c.clone();
                        let half = |t: &Transform| {
                            let q = clip_quad(&Clip { xform: Transform { x: 0.0, y: 0.0, ..*t }, ..shape.clone() }, fw, fh);
                            let span = |k: usize, size: f32| q.iter().map(|p| p[k]).fold(f32::MIN, f32::max) / size - 0.5;
                            (span(0, fw), span(1, fh))
                        };
                        let (snapped, edges) = snap(*raw, grid, half);
                        c.xform = Transform { mirror: c.xform.mirror, ..snapped };
                        self.edge_snap = edges;
                    }
                }
            }
            _ => {}
        }
        if !gesture {
            self.edge_snap = [false; 4];
        }

        // Outline of the selection, snap guides and its coordinates.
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
            let corners = ui.painter().with_clip_rect(full.expand(8.0));
            for corner in [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()] {
                corners.circle_filled(corner, 5.0, Color32::WHITE);
                corners.circle_stroke(corner, 5.0, Stroke::new(1.5, ACCENT));
            }
        }
        if let Selection::Text(id) = self.selection {
            if let Some(t) = self.project.texts.iter().find(|t| t.id == id) {
                if gesture {
                    guides(t.x, t.y);
                }
                readout = Some(format!("X {:.0}  Y {:.0}", t.x * fw, t.y * fh));
            }
        }
        // The frame itself: a clear border, lit up on the sides the picture
        // was snapped flush to.
        let border = ui.painter().with_clip_rect(full);
        border.rect_stroke(rect, 0, Stroke::new(1.0, Color32::from_white_alpha(90)), StrokeKind::Outside);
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
        let mut fill_frame = None;
        if let Some(clip) = shown_clip.and_then(|id| self.project.any_clip(id)) {
            let quad = to_screen(clip_quad(clip, rect.width(), rect.height()));
            // The part of the picture outside the frame, faintly, so its
            // full size is visible.
            for strip in [
                Rect::from_min_max(full.min, egui::pos2(rect.left(), full.bottom())),
                Rect::from_min_max(egui::pos2(rect.right(), full.top()), full.max),
                Rect::from_min_max(egui::pos2(rect.left(), full.top()), egui::pos2(rect.right(), rect.top())),
                Rect::from_min_max(egui::pos2(rect.left(), rect.bottom()), egui::pos2(rect.right(), full.bottom())),
            ] {
                ui.painter().with_clip_rect(strip).add(egui::Shape::convex_polygon(quad.to_vec(), Color32::from_white_alpha(18), Stroke::NONE));
            }
            // Main track clips that used to fill the frame but no longer do
            // leave black edges in the video: point them out.
            let main = matches!(self.selection, Selection::Clip(_));
            let at_rest = Clip { xform: Transform::default(), ..clip.clone() };
            if main && clip.fit != Fit::Blur && !covers_frame(clip, fw, fh) && covers_frame(&at_rest, fw, fh) {
                if gesture {
                    hatch_outside(&painter, rect, &quad, Stroke::new(1.5, Color32::from_rgba_unmultiplied(250, 204, 21, 150)));
                }
                fill_frame = Some(clip.id);
            }
            // Drawn past the picture's edge so the frame stays visible when
            // the clip is larger than the screen.
            let frame = ui.painter().with_clip_rect(full.expand(8.0));
            frame.add(egui::Shape::closed_line(quad.to_vec(), Stroke::new(2.0, ACCENT)));
            for corner in quad {
                frame.circle_filled(corner, 6.0, Color32::WHITE);
                frame.circle_stroke(corner, 6.0, Stroke::new(1.5, ACCENT));
            }
            // The rotation knob, hanging under the picture.
            let (knob, hang) = rotate_handle(&quad, full);
            frame.line_segment([hang, knob], Stroke::new(1.5, ACCENT));
            frame.circle_filled(knob, 9.0, Color32::WHITE);
            frame.circle_stroke(knob, 9.0, Stroke::new(1.5, ACCENT));
            let arc: Vec<egui::Pos2> = (0..=10).map(|k| {
                let a = (-200.0 + k as f32 * 22.0f32).to_radians();
                knob + Vec2::new(a.cos(), a.sin()) * 4.5
            }).collect();
            let tip = *arc.last().unwrap_or(&knob);
            frame.add(egui::Shape::line(arc, Stroke::new(1.5, Color32::from_rgb(30, 32, 38))));
            frame.line_segment([tip, tip + Vec2::new(-2.5, -2.0)], Stroke::new(1.5, Color32::from_rgb(30, 32, 38)));
            let t = clip.xform;
            if gesture {
                guides(0.5 + t.x, 0.5 + t.y);
            }
            readout = Some(format!("X {:.0}  Y {:.0}  ·  {:.0}%  ·  {:.0}°", (0.5 + t.x) * fw, (0.5 + t.y) * fh, t.scale * 100.0, t.rotation));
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
        // A warning with a one tap fix while the picture leaves black edges.
        if let (Some(id), false) = (fill_frame, gesture) {
            let chip_rect = Rect::from_center_size(rect.center_bottom() - Vec2::new(0.0, 26.0), Vec2::new(184.0f32.min(rect.width() - 8.0), 34.0));
            let chip_resp = ui.interact(chip_rect, ui.scope_id().with("fill-frame"), Sense::click());
            let p = ui.painter().with_clip_rect(rect);
            p.rect_filled(chip_rect, 17, Color32::from_black_alpha(200));
            p.rect_stroke(chip_rect, 17, Stroke::new(1.0, Color32::from_rgb(250, 204, 21)), StrokeKind::Inside);
            Icon::Warning.paint(&p, chip_rect.left_center() + Vec2::new(20.0, 0.0), Color32::from_rgb(250, 204, 21));
            p.text(chip_rect.left_center() + Vec2::new(34.0, 0.0), Align2::LEFT_CENTER, "Black edges", FontId::proportional(13.0), Color32::WHITE);
            let fill = Rect::from_min_max(chip_rect.right_top() + Vec2::new(-58.0, 4.0), chip_rect.right_bottom() - Vec2::new(4.0, 4.0));
            p.rect_filled(fill, 13, if chip_resp.hovered() { ACCENT.gamma_multiply(0.85) } else { ACCENT });
            p.text(fill.center(), Align2::CENTER_CENTER, "Fill", FontId::proportional(13.0), Color32::BLACK);
            if chip_resp.clicked() {
                if let Some(c) = self.project.any_clip_mut(id) {
                    // Centred, turned as it is, just big enough to cover.
                    let scale = cover_scale(c, fw, fh);
                    c.xform = Transform { x: 0.0, y: 0.0, scale, ..c.xform };
                }
            }
            if chip_resp.clicked() || chip_resp.hovered() {
                // The chip, not the picture under it, took this tap.
                if !ui.input(|i| i.pointer.any_down()) {
                    self.raw_xform = None;
                    self.raw_text = None;
                }
                if resp.drag_stopped() {
                    self.preview_drag = PreviewDrag::None;
                }
                return;
            }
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
                if let (Some(color), Selection::Clip(id) | Selection::Overlay(id)) = (color, self.selection) {
                    if let Some(c) = self.project.any_clip_mut(id) {
                        let tolerance = c.key.map_or(0.2, |k| k.tolerance);
                        c.key = Some(editor_core::ChromaKey { color, tolerance });
                    }
                }
            } else {
                // Click a text, a layer's picture or the picture to select it;
                // click around the frame to let go.
                let in_frame = tap.is_some_and(|p| rect.contains(p));
                let on_selected = tap.is_some_and(|p| shown_quad.is_some_and(|q| in_quad(&q, p)));
                let target = match (tapped_text, tapped_overlay, clip_here) {
                    (Some(id), _, _) => Selection::Text(id),
                    (None, Some(id), _) => Selection::Overlay(id),
                    _ if on_selected => self.selection,
                    (None, None, Some(id)) if in_frame => Selection::Clip(id),
                    _ => Selection::None,
                };
                self.select(target);
            }
        }
    }

    fn open_browser(&mut self, pick: Pick, shared: &Shared) {
        self.playing = false;
        // New clips go after the one under the playhead.
        self.insert_at = self.project.clip_at(self.time).map(|i| i + 1);
        self.browser = Some(Browser::new(pick, shared));
    }

    fn add_text(&mut self) {
        let id = self.project.add_text("Your text", self.time);
        self.selection = Selection::Text(id);
        self.sheet = Sheet::Text;
    }

    /// The side panel of the wide layout: the tools for the selection, then
    /// the settings of the chosen tool.
    fn inspector(&mut self, ui: &mut Ui, shared: &Shared) {
        egui::ScrollArea::vertical().id_salt("inspector").auto_shrink(false).show(ui, |ui| {
            let heading = match self.selection {
                Selection::None => "Add to your video".to_owned(),
                Selection::Clip(_) => "Clip · main track".to_owned(),
                Selection::Overlay(id) => format!("Clip · layer {}", self.project.overlay(id).map_or(1, |o| o.layer + 1)),
                Selection::Text(_) => "Text".to_owned(),
                Selection::Audio(_) => "Sound".to_owned(),
            };
            ui.label(egui::RichText::new(heading).size(13.0).color(DIM));
            self.toolbar(ui, shared, true);
            ui.add_space(4.0);
            ui.separator();
            ui.add_space(4.0);
            if self.sheet == Sheet::None {
                let tip = match self.selection {
                    Selection::None => "Add videos, photos, text or music with the buttons above, or drop files from your computer onto the window.\n\nClick an item on the timeline to edit it, drag it to move it, and drag its edges to trim it. Drag a clip above the main track to lay it over the others.\n\nSpace plays · Ctrl+C / Ctrl+V copy and paste · Ctrl+D duplicates · Ctrl+B splits · Delete removes · Ctrl+Z undoes",
                    _ => "Choose a tool above to change this item.\n\nOn the timeline, drag it to move it and drag its edges to trim it. Ctrl+C / Ctrl+V copy and paste it, Ctrl+D duplicates it.",
                };
                ui.label(egui::RichText::new(tip).color(DIM).size(13.0));
            } else {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(self.sheet.title()).size(17.0).color(TEXT));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if icon_button(ui, Icon::Close, 32.0).clicked() {
                            self.sheet = Sheet::None;
                        }
                    });
                });
                ui.add_space(2.0);
                if self.sheet != Sheet::None {
                    self.sheet_ui(ui);
                }
            }
        });
    }

    /// The tools for the selection: a row to swipe through, or (`wrap`)
    /// lines of buttons in the side panel of the wide layout.
    fn toolbar(&mut self, ui: &mut Ui, shared: &Shared, wrap: bool) {
        if wrap {
            ui.horizontal_wrapped(|ui| self.tools(ui, shared));
        } else {
            egui::ScrollArea::horizontal().id_salt("tools").show(ui, |ui| ui.horizontal(|ui| self.tools(ui, shared)));
        }
    }

    fn tools(&mut self, ui: &mut Ui, shared: &Shared) {
        let ctx = ui.ctx().clone();
        ui.spacing_mut().item_spacing.x = 2.0;
        // `add_enabled` greys out just this button, keeping it in line with
        // the others (a nested `add_enabled_ui` would break the wrapping).
        let sheet_button = |ui: &mut Ui, sheet_now: &mut Sheet, icon, label, sheet, enabled: bool| {
            let active = *sheet_now == sheet;
            if ui.add_enabled(enabled, move |ui: &mut Ui| tool_button(ui, icon, label, active)).clicked() {
                *sheet_now = if active { Sheet::None } else { sheet };
            }
        };
        match self.selection {
            Selection::None => {
                if tool_button(ui, Icon::Plus, "Media", false).clicked() {
                    self.open_browser(Pick::Media, shared);
                }
                if tool_button(ui, Icon::Text, "Text", false).clicked() {
                    self.add_text();
                }
                if tool_button(ui, Icon::Music, "Audio", false).clicked() {
                    self.open_browser(Pick::Audio, shared);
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
                sheet_button(ui, &mut self.sheet, Icon::Transform, "Position", Sheet::Transform, true);
                sheet_button(ui, &mut self.sheet, Icon::Adjust, "Adjust", Sheet::Adjust, true);
                sheet_button(ui, &mut self.sheet, Icon::Speed, "Speed", Sheet::Speed, is_video);
                sheet_button(ui, &mut self.sheet, Icon::Volume, "Volume", Sheet::Volume, is_video);
                sheet_button(ui, &mut self.sheet, Icon::Fit, "Fit", Sheet::Fit, true);
                sheet_button(ui, &mut self.sheet, Icon::Filter, "Filter", Sheet::Filter, true);
                sheet_button(ui, &mut self.sheet, Icon::Transition, "Transition", Sheet::Transition, index > 0);
                sheet_button(ui, &mut self.sheet, Icon::Opacity, "Opacity", Sheet::Opacity, true);
                sheet_button(ui, &mut self.sheet, Icon::Cutout, "Remove BG", Sheet::Cutout, true);
                if tool_button(ui, Icon::Copy, "Duplicate", false).clicked() {
                    self.duplicate_selection(&ctx);
                }
                if ui.add_enabled(index > 0, |ui: &mut Ui| tool_button(ui, Icon::Left, "Earlier", false)).clicked() {
                    self.project.move_clip(id, index - 1);
                }
                let last = index + 1 >= self.project.clips.len();
                if ui.add_enabled(!last, |ui: &mut Ui| tool_button(ui, Icon::Right, "Later", false)).clicked() {
                    self.project.move_clip(id, index + 1);
                }
                if tool_button(ui, Icon::Layers, "To layer", false).clicked() {
                    self.clip_to_new_layer(&ctx, id);
                }
                if tool_button(ui, Icon::Trash, "Delete", false).clicked() {
                    self.delete_selection();
                }
            }
            Selection::Text(_) => {
                sheet_button(ui, &mut self.sheet, Icon::Text, "Edit", Sheet::Text, true);
                if tool_button(ui, Icon::Split, "Split", false).clicked() {
                    self.split(&ctx);
                }
                if tool_button(ui, Icon::Copy, "Duplicate", false).clicked() {
                    self.duplicate_selection(&ctx);
                }
                if tool_button(ui, Icon::Trash, "Delete", false).clicked() {
                    self.delete_selection();
                }
            }
            Selection::Overlay(id) => {
                let is_video = self.project.any_clip(id).is_some_and(|c| c.kind == ClipKind::Video);
                sheet_button(ui, &mut self.sheet, Icon::Transform, "Position", Sheet::Transform, true);
                sheet_button(ui, &mut self.sheet, Icon::Opacity, "Opacity", Sheet::Opacity, true);
                sheet_button(ui, &mut self.sheet, Icon::Cutout, "Remove BG", Sheet::Cutout, true);
                sheet_button(ui, &mut self.sheet, Icon::Adjust, "Adjust", Sheet::Adjust, true);
                sheet_button(ui, &mut self.sheet, Icon::Filter, "Filter", Sheet::Filter, true);
                sheet_button(ui, &mut self.sheet, Icon::Speed, "Speed", Sheet::Speed, is_video);
                sheet_button(ui, &mut self.sheet, Icon::Volume, "Volume", Sheet::Volume, is_video);
                if tool_button(ui, Icon::Split, "Split", false).clicked() {
                    self.split(&ctx);
                }
                if tool_button(ui, Icon::Copy, "Duplicate", false).clicked() {
                    self.duplicate_selection(&ctx);
                }
                if tool_button(ui, Icon::Front, "Layer up", false).clicked() && !self.project.raise_overlay(id, true) {
                    self.say(&ctx, "Already on the top layer");
                }
                if tool_button(ui, Icon::Backward, "Layer down", false).clicked() && !self.project.raise_overlay(id, false) {
                    self.say(&ctx, "Already on the lowest layer");
                }
                if tool_button(ui, Icon::Film, "To main track", false).clicked() {
                    self.layer_to_main_track(&ctx, id);
                }
                if tool_button(ui, Icon::Trash, "Delete", false).clicked() {
                    self.delete_selection();
                }
            }
            Selection::Audio(id) => {
                sheet_button(ui, &mut self.sheet, Icon::Volume, "Volume", Sheet::AudioVolume, true);
                sheet_button(ui, &mut self.sheet, Icon::Fade, "Fade", Sheet::AudioFade, true);
                if tool_button(ui, Icon::Split, "Split", false).clicked() && self.project.split_audio(id, self.time).is_none() {
                    self.say(&ctx, "Move the playhead inside the audio to split it");
                }
                if tool_button(ui, Icon::Copy, "Duplicate", false).clicked() {
                    self.duplicate_selection(&ctx);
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
    }

    fn sheet_ui(&mut self, ui: &mut Ui) {
        ui.spacing_mut().slider_width = (ui.available_width() - 170.0).clamp(110.0, 420.0);
        let percent = |v: f64, _: std::ops::RangeInclusive<usize>| format!("{:.0}%", v * 100.0);
        let wide = self.wide;
        let p = &mut self.project;
        let (out_w, out_h) = p.settings.size();
        match (self.sheet, self.selection) {
            (Sheet::Settings, _) => {
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(DIM, "Shape");
                    for o in Orientation::ALL {
                        if chip(ui, p.settings.orientation == o, o.label()).clicked() {
                            p.settings.orientation = o;
                        }
                    }
                });
                ui.horizontal_wrapped(|ui| {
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
                            ui.spacing_mut().slider_width = (ui.available_width() - 80.0).clamp(60.0, 330.0);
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
                    ui.horizontal_wrapped(|ui| {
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
                    // The side panel scrolls as a whole; the bottom sheet keeps it short.
                    let height = if self.wide { f32::INFINITY } else { 150.0 };
                    egui::ScrollArea::vertical().max_height(height).id_salt("adjust").show(ui, |ui| {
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
                ui.horizontal_wrapped(|ui| {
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
                    ui.horizontal_wrapped(|ui| {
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
                    chip_rows(ui, wide, "filters", |ui| {
                        for f in Filter::ALL {
                            if chip(ui, c.filter == f, f.label()).clicked() {
                                c.filter = f;
                            }
                        }
                    });
                }
            }
            (Sheet::Transition, Selection::Clip(id)) => {
                let index = p.clip_index(id).unwrap_or(0);
                let overlap = p.layout().get(index).map_or(0.0, |s| s.overlap);
                let mut apply_all = None;
                if let Some(c) = p.any_clip_mut(id) {
                    ui.colored_label(DIM, format!("From clip {} into clip {}", index, index + 1));
                    chip_rows(ui, wide, "transitions", |ui| {
                        for k in TransitionKind::ALL {
                            if chip(ui, c.transition.kind == k, k.label()).clicked() {
                                c.transition.kind = k;
                            }
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.add_enabled(
                            c.transition.kind != TransitionKind::None,
                            egui::Slider::new(&mut c.transition.duration, 0.1..=2.0).fixed_decimals(1).suffix(" s"),
                        );
                        if chip(ui, false, "Apply to all").clicked() {
                            apply_all = Some(c.transition);
                        }
                    });
                    // Both clips must stay at least twice as long as the overlap.
                    if c.transition.kind != TransitionKind::None && overlap + 0.05 < c.transition.duration {
                        ui.colored_label(DIM, format!("Shortened to {overlap:.1} s to fit these clips"));
                    }
                }
                if let Some(t) = apply_all {
                    for clip in p.clips.iter_mut().skip(1) {
                        clip.transition = t;
                    }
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
                    ui.horizontal_wrapped(|ui| {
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
            (Sheet::Opacity, Selection::Clip(id) | Selection::Overlay(id)) => {
                if let Some(c) = p.any_clip_mut(id) {
                    ui.add(egui::Slider::new(&mut c.opacity, 0.0..=1.0).custom_formatter(percent));
                }
            }
            (Sheet::Cutout, Selection::Clip(id) | Selection::Overlay(id)) => {
                if let Some(c) = p.any_clip_mut(id) {
                    ui.colored_label(DIM, "Makes one colour see-through (green screen, plain backgrounds)");
                    let tolerance = c.key.map_or(0.2, |k| k.tolerance);
                    chip_rows(ui, wide, "keys", |ui| {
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
        let name: String = self.project.name.chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let output = platform::export_file(&shared.dirs, &format!("{name}-{stamp}.mp4"));
        if let Some(dir) = output.parent() {
            if let Err(e) = std::fs::create_dir_all(dir) {
                self.export = ExportState::Finished(Err(format!("Can't write to {}: {e}", dir.display())));
                return;
            }
        }
        let progress = Arc::new(AtomicU32::new(0));
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, done) = std::sync::mpsc::channel();
        let (project, backend, tmp, save_to) = (self.project.clone(), self.backend.clone(), shared.dirs.tmp.clone(), self.prefs.save_to);
        let (progress2, cancel2, ctx) = (progress.clone(), cancel.clone(), ctx.clone());
        std::thread::spawn(move || {
            let report = |p: f32| progress2.store(p.to_bits(), Ordering::Relaxed);
            let result = export(&project, &backend, &output, &tmp, &report, &cancel2).and_then(|()| platform::publish(&output, save_to));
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
        let mut failed = None;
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
                    ui.add_space(6.0);
                    if platform::CAN_SHARE {
                        ui.colored_label(DIM, "Save to");
                        ui.horizontal_wrapped(|ui| {
                            for (to, label) in [(SaveTo::CameraRoll, "Camera roll".to_owned()), (SaveTo::Album, format!("{} album", crate::APP_NAME))] {
                                if chip(ui, self.prefs.save_to == to, &label).clicked() {
                                    self.prefs.save_to = to;
                                    self.save_prefs();
                                }
                            }
                        });
                    } else {
                        ui.colored_label(DIM, format!("Saved to {}", shared.dirs.exports.display()));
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
                    ui.heading(if p >= 1.0 { "Saving to gallery…" } else { "Exporting…" });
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
                        Ok(saved) => {
                            ui.horizontal(|ui| {
                                let (r, _) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::hover());
                                ui.painter().circle_filled(r.center(), 13.0, ACCENT);
                                Icon::Check.paint(ui.painter(), r.center(), Color32::BLACK);
                                ui.heading(if platform::CAN_SHARE { "Saved to your gallery" } else { "Saved" });
                            });
                            ui.colored_label(DIM, &saved.place);
                            ui.add_space(8.0);
                            ui.horizontal_wrapped(|ui| {
                                if (saved.shareable || !platform::CAN_SHARE) && ui.button("Open").clicked() {
                                    failed = platform::open(&saved.target).err();
                                }
                                if saved.shareable && ui.button("Share").clicked() {
                                    failed = platform::share(&saved.target).err();
                                }
                                if !platform::CAN_SHARE && ui.button("Show folder").clicked() {
                                    failed = platform::reveal(&saved.target).err();
                                }
                            });
                        }
                        Err(e) => {
                            ui.heading("Export failed");
                            ui.colored_label(widgets::DANGER, e);
                        }
                    }
                    ui.add_space(8.0);
                    ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                        if primary_button(ui, "Done").clicked() {
                            next = Some(ExportState::Idle);
                        }
                    });
                }
            }
        });
        if let Some(e) = failed {
            self.say(ctx, e);
        }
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

fn file_label(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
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
        let q = [egui::pos2(0.0, 0.0), egui::pos2(10.0, 0.0), egui::pos2(10.0, 10.0), egui::pos2(0.0, 10.0)];
        let (a, b) = inside_part(egui::pos2(-10.0, 5.0), egui::pos2(20.0, 5.0), &q).unwrap();
        assert!((a - 1.0 / 3.0).abs() < 1e-5 && (b - 2.0 / 3.0).abs() < 1e-5, "{a} {b}");
        assert!(inside_part(egui::pos2(-10.0, 20.0), egui::pos2(20.0, 20.0), &q).is_none());
    }
}
