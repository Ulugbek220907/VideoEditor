//! Slow work that has to be waited for, like reversing a clip: it runs in
//! the background while a small window shows how far it is.

use crate::lang::t;
use crate::widgets::{self, gap, strong, ACCENT, DIM, RAISED, TEXT};
use egui::{vec2, Align2, Rect, Sense};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;

pub(crate) use editor_core::export::CANCELLED;

pub(crate) struct Job<T> {
    title: &'static str,
    progress: Arc<AtomicU32>,
    cancel: Arc<AtomicBool>,
    rx: Receiver<Result<T, String>>,
}

impl<T: Send + 'static> Job<T> {
    /// Runs `work` in the background. It gets a function to tell how far it
    /// is (0..1) and a flag that asks it to stop; then it returns
    /// [`CANCELLED`].
    pub fn start(ctx: &egui::Context, title: &'static str, work: impl FnOnce(&(dyn Fn(f32) + Sync), &AtomicBool) -> Result<T, String> + Send + 'static) -> Self {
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
        Job { title, progress, cancel, rx }
    }

    pub fn stop(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    /// Shows how far it is. Once it is over returns the result, or
    /// `Ok(None)` when it was stopped.
    pub fn ui(&self, ctx: &egui::Context) -> Option<Result<Option<T>, String>> {
        let stopping = self.cancel.load(Ordering::Relaxed);
        match self.rx.try_recv() {
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => return Some(Ok(None)),
            Ok(Ok(result)) => return Some(Ok(Some(result).filter(|_| !stopping))),
            Ok(Err(e)) => return Some(if e == CANCELLED || stopping { Ok(None) } else { Err(e) }),
        }
        let p = f32::from_bits(self.progress.load(Ordering::Relaxed)).clamp(0.0, 1.0);
        let stop = widgets::dialog(ctx, "job", 280.0, |ui| {
            ui.vertical_centered(|ui| {
                ui.label(egui::RichText::new(t(self.title)).font(strong(17.0)).color(TEXT));
                ui.add_space(gap::L);
                let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 6.0), Sense::hover());
                ui.painter().rect_filled(bar, 3, RAISED);
                let done = Rect::from_min_size(bar.min, vec2((bar.width() * p).max(6.0), bar.height()));
                ui.painter().rect_filled(done, 3, ACCENT);
                let (text, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
                let label = if stopping { t("Stopping…").to_owned() } else { format!("{:.0}%", p * 100.0) };
                ui.painter().text(text.center(), Align2::CENTER_CENTER, label, strong(14.0), DIM);
                ui.add_space(gap::S);
                ui.add_enabled(!stopping, egui::Button::new(t("Cancel")).min_size(vec2(120.0, widgets::FINGER)).corner_radius(24)).clicked()
            })
            .inner
        });
        if stop.inner {
            self.stop();
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(200));
        None
    }
}
