//! Cutting out the moments in which nobody speaks.

use super::sheets::chip_rows;
use super::voice::paint_recording;
use super::{Editor, Selection, Sheet};
use crate::lang::{decimal, t, tf, tn};
use crate::platform::haptic;
use crate::widgets::{self, chip, gap, seconds, Icon, Slide};
use editor_core::pauses::{find, heard_alone, listen, shrunk, Wish};
use editor_core::{ClipKind, Project};
use egui::Ui;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

/// What was heard, and what is to be cut.
#[derive(Default)]
pub(super) struct Pauses {
    wish: Wish,
    /// All clips of the main track, not only the selected one.
    all: bool,
    /// What is or was listened to.
    alone: Option<Project>,
    heard: Option<Result<Vec<f32>, String>>,
    work: Option<Work>,
    /// Shown on the timeline.
    pub(super) marks: Vec<(f64, f64)>,
}

struct Work {
    rx: Receiver<Result<Option<Vec<f32>>, String>>,
    /// Thousandths that are done.
    done: Arc<AtomicU32>,
    stop: Arc<AtomicBool>,
}

impl Drop for Work {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Editor {
    pub(super) fn pauses_ui(&mut self, ui: &mut Ui, selection: Selection) {
        let ctx = ui.ctx().clone();
        let wide = self.wide;
        let heard = |c: &editor_core::Clip| c.kind == ClipKind::Video && c.has_audio && !c.detached && c.volume > 0.0;
        let many = self.project.clips.iter().filter(|c| heard(c)).count() > 1;
        let (id, sound) = match selection {
            Selection::Clip(id) => (Some(id), None),
            Selection::Audio(id) => (Some(id), Some(id)),
            _ => return self.sheet = Sheet::None,
        };
        let all = sound.is_none() && many && self.pauses.all;
        // From when to when it is about.
        let (from, to) = match (selection, id) {
            _ if all => (0.0, self.project.video_duration()),
            (Selection::Audio(_), Some(id)) => self.project.audio.iter().find(|a| a.id == id).map_or((0.0, 0.0), |a| (a.start, (a.start + a.duration()).min(self.project.duration()))),
            (_, Some(id)) => self.project.clip_index(id).map_or((0.0, 0.0), |i| (self.project.layout()[i].start, self.project.layout()[i].end)),
            _ => (0.0, 0.0),
        };
        self.hear_pauses(&ctx, if all { None } else { id });

        if sound.is_none() && many {
            chip_rows(ui, wide, "pauses-where", |ui| {
                if chip(ui, !all, "This clip").clicked() {
                    self.pauses.all = false;
                }
                if chip(ui, all, "All clips").clicked() {
                    self.pauses.all = true;
                }
            });
        }
        let wish = &mut self.pauses.wish;
        Slide::new("Longer than", 0.2..=2.0, &seconds).ui(ui, &mut wish.longer);
        Slide::new("Leave", 0.0..=0.4, &|v| tf!("{n} s", n = decimal(v, 2))).ui(ui, &mut wish.leave);

        let gaps = match &self.pauses.heard {
            Some(Ok(voice)) => find(voice, from, to, self.pauses.wish),
            _ => Vec::new(),
        };
        let long: f64 = gaps.iter().map(|g| g.1 - g.0).sum();
        let text = match (&self.pauses.heard, &self.pauses.work) {
            (Some(Err(e)), _) => e.clone(),
            (None, work) => {
                let done = work.as_ref().map_or(0, |w| w.done.load(Ordering::Relaxed) / 10);
                ctx.request_repaint_after(std::time::Duration::from_millis(150));
                tf!("Listening… {n}%", n = done)
            }
            (Some(Ok(v)), _) if !v.iter().any(|v| *v > 0.5) => t("Nobody can be heard speaking here").to_owned(),
            _ if gaps.is_empty() => t("There are no pauses this long").to_owned(),
            _ => tn!(gaps.len(), "{n} pause, {long} in all|{n} pauses, {long} in all", long = seconds(long)),
        };
        widgets::note(ui, text);
        ui.add_space(gap::XS);
        let cut = ui.add_enabled(!gaps.is_empty(), |ui: &mut Ui| widgets::wide_icon_button(ui, Some(Icon::Pauses), "Cut them out", true)).clicked();
        self.pauses.marks = gaps;
        if cut {
            let gaps = std::mem::take(&mut self.pauses.marks);
            let gone = self.project.cut_times(&gaps, sound);
            haptic();
            self.sheet = Sheet::None;
            if sound.is_some() {
                self.select(Selection::None);
            }
            self.time = shrunk(&gaps, self.time).min(self.project.duration());
            self.say(&ctx, tf!("The video is {n} shorter", n = seconds(gone)));
        }
    }

    /// Listens again whenever what is to be heard has changed.
    fn hear_pauses(&mut self, ctx: &egui::Context, id: Option<u64>) {
        let p = &mut self.pauses;
        let alone = heard_alone(&self.project, id);
        if p.alone.as_ref() != Some(&alone) {
            let (tx, rx) = channel();
            let (done, stop) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicBool::new(false)));
            p.work = Some(Work { rx, done: done.clone(), stop: stop.clone() });
            p.alone = Some(alone.clone());
            p.heard = None;
            let (backend, ctx) = (self.backend.clone(), ctx.clone());
            std::thread::spawn(move || {
                let mut carry_on = |p: f32| {
                    done.store((p * 1000.0) as u32, Ordering::Relaxed);
                    !stop.load(Ordering::Relaxed)
                };
                let heard = listen(&*backend, &alone, &mut carry_on);
                let _ = tx.send(heard);
                ctx.request_repaint();
            });
        }
        if let Some(Ok(result)) = p.work.as_ref().map(|w| w.rx.try_recv()) {
            p.work = None;
            p.heard = Some(result.map(Option::unwrap_or_default));
        }
    }

    /// The pauses that would go, over the timeline's clips.
    pub(crate) fn paint_pauses(&self, p: &egui::Painter, rows: egui::Rangef, x: impl Fn(f64) -> f32) {
        if self.sheet == Sheet::Pauses {
            for (a, b) in &self.pauses.marks {
                paint_recording(p, egui::Rect::from_x_y_ranges(x(*a)..=x(*b), rows));
            }
        }
    }
}
