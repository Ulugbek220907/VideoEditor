//! Slow work the editor waits for, like reversing a clip: it runs in the
//! background while a small window shows how far it is.

use super::Editor;
use crate::widgets::{self, gap, strong, ACCENT, DIM, RAISED, TEXT};
use editor_core::export::CANCELLED;
use egui::{vec2, Align2, Rect, Sense};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;

/// What is done with the result, back in the editor.
pub(super) type Finish = Box<dyn FnOnce(&mut Editor, &egui::Context) + Send>;

pub(super) struct Job {
    title: &'static str,
    progress: Arc<AtomicU32>,
    cancel: Arc<AtomicBool>,
    rx: Receiver<Result<Finish, String>>,
}

impl Editor {
    /// Runs `work` in the background. It gets a function to tell how far it
    /// is (0..1) and a flag that asks it to stop.
    pub(super) fn start_job(&mut self, ctx: &egui::Context, title: &'static str, work: impl FnOnce(&(dyn Fn(f32) + Sync), &AtomicBool) -> Result<Finish, String> + Send + 'static) {
        self.playing = false;
        let (tx, rx) = channel();
        let (progress, cancel) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicBool::new(false)));
        let (p, c, ctx) = (progress.clone(), cancel.clone(), ctx.clone());
        std::thread::spawn(move || {
            let tell = |v: f32| {
                p.store(v.to_bits(), Ordering::Relaxed);
                ctx.request_repaint();
            };
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(&tell, &c)));
            let _ = tx.send(result.unwrap_or_else(|_| Err("Something went wrong inside the app".into())));
            ctx.request_repaint();
        });
        self.job = Some(Job { title, progress, cancel, rx });
    }

    pub(super) fn stop_job(&mut self) {
        if let Some(job) = &self.job {
            job.cancel.store(true, Ordering::Relaxed);
        }
    }

    /// Takes in the result when there is one, or shows how far it is.
    pub(super) fn job_ui(&mut self, ctx: &egui::Context) {
        let Some(job) = &self.job else { return };
        match job.rx.try_recv() {
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => self.job = None,
            Ok(result) => {
                let stopped = job.cancel.load(Ordering::Relaxed);
                self.job = None;
                match result {
                    Ok(finish) if !stopped => finish(self, ctx),
                    Ok(_) => {}
                    Err(e) if e == CANCELLED || stopped => {}
                    Err(e) => self.say(ctx, e),
                }
                return;
            }
        }
        let Some(job) = &self.job else { return };
        let p = f32::from_bits(job.progress.load(Ordering::Relaxed)).clamp(0.0, 1.0);
        let stopping = job.cancel.load(Ordering::Relaxed);
        let stop = widgets::dialog(ctx, "job", 280.0, |ui| {
            ui.vertical_centered(|ui| {
                ui.label(egui::RichText::new(job.title).font(strong(17.0)).color(TEXT));
                ui.add_space(gap::L);
                let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 6.0), Sense::hover());
                ui.painter().rect_filled(bar, 3, RAISED);
                let done = Rect::from_min_size(bar.min, vec2((bar.width() * p).max(6.0), bar.height()));
                ui.painter().rect_filled(done, 3, ACCENT);
                let (text, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
                let label = if stopping { "Stopping…".to_owned() } else { format!("{:.0}%", p * 100.0) };
                ui.painter().text(text.center(), Align2::CENTER_CENTER, label, strong(14.0), DIM);
                ui.add_space(gap::S);
                ui.add_enabled(!stopping, egui::Button::new("Cancel").min_size(vec2(120.0, widgets::FINGER)).corner_radius(24)).clicked()
            })
            .inner
        });
        if stop.inner {
            self.stop_job();
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(200));
    }
}
