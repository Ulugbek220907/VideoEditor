//! Marks on the beat of music: found by listening to it, or tapped in by
//! hand while it plays. Clips snap to them, or are cut to them all at once.

use crate::lang::{t, tf, tn};
use super::Editor;
use crate::platform::haptic;
use crate::widgets::{Hint, self, chip, gap, strong, ACCENT, CLICK, FINGER, ON_ACCENT, RAISED, TEXT};
use editor_core::beats::{every, find, Beat};
use editor_core::AudioClip;
use egui::{pos2, vec2, Color32, Rect, Sense, Ui};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

pub(crate) const BEAT: Color32 = Color32::from_rgb(250, 204, 21);
/// A tap this close (seconds) to a beat means that beat.
const REACH: f64 = 0.08;

type Found = Option<Arc<Vec<Beat>>>;

/// What was heard in each file. `None` while still listening.
pub(super) struct Beats {
    files: HashMap<PathBuf, Found>,
    /// Sounds whose beats were filled in when their page opened first.
    offered: HashSet<u64>,
    tx: Sender<(PathBuf, Vec<Beat>)>,
    rx: Receiver<(PathBuf, Vec<Beat>)>,
}

impl Default for Beats {
    fn default() -> Self {
        let (tx, rx) = channel();
        Beats { files: HashMap::new(), offered: HashSet::new(), tx, rx }
    }
}

impl Editor {
    /// The beats of a file, listening to it first when needed.
    pub(super) fn beats_of(&mut self, ctx: &egui::Context, path: &PathBuf) -> Found {
        while let Ok((file, beats)) = self.beats.rx.try_recv() {
            self.beats.files.insert(file, Some(Arc::new(beats)));
        }
        if let Some(found) = self.beats.files.get(path) {
            return found.clone();
        }
        self.beats.files.insert(path.clone(), None);
        let (tx, backend, path, ctx) = (self.beats.tx.clone(), self.backend.clone(), path.clone(), ctx.clone());
        std::thread::spawn(move || {
            let beats = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| find(backend.as_ref(), &path).unwrap_or_default())).unwrap_or_default();
            let _ = tx.send((path, beats));
            ctx.request_repaint();
        });
        None
    }

    /// Makes sure the music has beats marked on it for the effect `id` to
    /// follow; false while it is still being listened to.
    pub(super) fn mark_music(&mut self, ctx: &egui::Context, id: u64) -> bool {
        if self.project.has_beats() {
            return true;
        }
        let from = self.project.filter_item(id).map_or(0.0, |f| f.start);
        // The sound that plays with the effect, or else any.
        let sounds = &self.project.audio;
        let Some(a) = sounds.iter().find(|a| a.start <= from && a.start + a.duration() > from).or(sounds.first()) else { return true };
        let (sound, path) = (a.id, a.path.clone());
        let Some(found) = self.beats_of(ctx, &path) else { return false };
        if found.is_empty() {
            if let Some(f) = self.project.filter_item_mut(id) {
                f.on_beat = false;
            }
            self.say(ctx, "There is no steady beat in this music");
        } else if let Some(a) = self.project.audio_mut(sound) {
            a.beats = every(&found, 1);
            self.beats.offered.insert(sound);
        }
        true
    }

    pub(super) fn beats_ui(&mut self, ui: &mut Ui, id: u64) {
        let ctx = ui.ctx().clone();
        let Some(a) = self.project.audio.iter().find(|a| a.id == id) else { return };
        let path = a.path.clone();
        let found = self.beats_of(&ctx, &path);
        let time = self.time;
        let rows = found.as_ref().map(|b| [1, 2, 4].map(|n| every(b, n)));
        let first = rows.is_some() && self.beats.offered.insert(id);
        let Some(a) = self.project.audio_mut(id) else { return };
        if let (true, true, Some(rows)) = (first, a.beats.is_empty(), &rows) {
            a.beats = rows[0].clone();
        }
        let ready = rows.as_ref().is_some_and(|r| !r[0].is_empty());
        super::sheets::chip_rows(ui, !widgets::touch(ui.ctx()), "beats", |ui| {
            if chip(ui, a.beats.is_empty(), "None").clicked() {
                a.beats.clear();
            }
            for (i, name) in ["Every beat", "Every 2nd", "Every 4th"].into_iter().enumerate() {
                let own = rows.as_ref().map(|r| &r[i]);
                let on = ready && own.is_some_and(|r| *r == a.beats);
                if ui.add_enabled(ready, |ui: &mut Ui| chip(ui, on, name)).clicked() {
                    a.beats = own.cloned().unwrap_or_default();
                }
            }
        });
        let count = a.beats.len();
        let text = match (&found, count) {
            (None, _) => "Listening to the music…".to_owned(),
            (Some(b), 0) if b.is_empty() => "No steady beat here. Tap along while it plays to add your own.".to_owned(),
            (_, 0) => "Marks on the music that clips snap to".to_owned(),
            _ => tf!("{beats} · clips snap to them", beats = pace(a)),
        };
        widgets::note(ui, text);
        ui.add_space(gap::XS);
        // One button that adds a beat at the playhead or takes it away.
        let source = a.source_time(time);
        let over = time >= a.start && time <= a.start + a.duration();
        let near = a.beats.iter().position(|b| (b - source).abs() <= REACH);
        let height = if self.wide { CLICK } else { FINGER };
        let many = self.project.clips.len() > 1;
        let Some(a) = self.project.audio_mut(id) else { return };
        let cut = ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap::S;
            let half = (ui.available_width() - gap::S) / 2.0;
            let add = pill(ui, vec2(half, height), over, near.is_none(), if near.is_some() { "Remove beat" } else { "Add beat" }).clicked();
            if add {
                match near {
                    Some(i) => drop(a.beats.remove(i)),
                    None => {
                        let at = a.beats.partition_point(|b| *b < source);
                        a.beats.insert(at, source);
                    }
                }
                haptic();
            }
            pill(ui, vec2(half, height), many && count > 0, false, "Cut clips to beats").hint("Ends each clip of the main track on the nearest beat").clicked()
        });
        if cut.inner {
            let beats: Vec<f64> = a.beat_times().collect();
            let moved = self.project.cut_to_beats(&beats);
            self.say(&ctx, if moved > 0 { "The cuts are on the beat now" } else { "The cuts are on the beat already" });
        }
    }
}

/// How many beats, and how fast.
fn pace(a: &AudioClip) -> String {
    let mut gaps: Vec<f64> = a.beats.windows(2).map(|w| w[1] - w[0]).collect();
    gaps.sort_by(f64::total_cmp);
    match gaps.get(gaps.len() / 2) {
        Some(gap) if gaps.len() > 3 => tn!(a.beats.len(), "{n} beat, {speed} a minute|{n} beats, {speed} a minute", speed = format!("{:.0}", 60.0 / gap * a.speed)),
        _ => tn!(a.beats.len(), "{n} beat|{n} beats"),
    }
}

fn pill(ui: &mut Ui, size: egui::Vec2, on: bool, filled: bool, label: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(size, if on { Sense::click() } else { Sense::hover() });
    let (fill, ink) = match (on, filled) {
        (true, true) => (ACCENT, ON_ACCENT),
        (true, false) => (RAISED, TEXT),
        _ => (RAISED.gamma_multiply(0.6), widgets::DIM),
    };
    ui.painter().rect_filled(rect, size.y / 2.0, if resp.is_pointer_button_down_on() { fill.gamma_multiply(0.8) } else { fill });
    let galley = widgets::fitting(ui.painter(), t(label), strong(14.0), ink, rect.width() - gap::M);
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, ink);
    resp
}

/// The beats of a sound as dots along the bottom of its box.
pub(crate) fn paint_beats(p: &egui::Painter, a: &AudioClip, r: Rect, x: impl Fn(f64) -> f32) {
    let mut last = f32::NEG_INFINITY;
    for t in a.beat_times() {
        let c = pos2(x(t), r.bottom() - 6.0);
        // Too close together, they would only be a line.
        if c.x - last >= 5.0 && c.x > r.left() + 2.0 && c.x < r.right() - 2.0 {
            p.circle_filled(c, 2.4, Color32::from_black_alpha(150));
            p.circle_filled(c, 1.8, BEAT);
            last = c.x;
        }
    }
}
