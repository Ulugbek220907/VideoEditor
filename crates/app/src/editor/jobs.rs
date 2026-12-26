//! Slow work the editor waits for.

use super::Editor;
use crate::jobs::Job;
use std::sync::atomic::AtomicBool;

/// What is done with the result, back in the editor.
pub(super) type Finish = Box<dyn FnOnce(&mut Editor, &egui::Context) + Send>;

impl Editor {
    /// Runs `work` in the background. It gets a function to tell how far it
    /// is (0..1) and a flag that asks it to stop.
    pub(super) fn start_job(&mut self, ctx: &egui::Context, title: &'static str, work: impl FnOnce(&(dyn Fn(f32) + Sync), &AtomicBool) -> Result<Finish, String> + Send + 'static) {
        self.playing = false;
        self.job = Some(Job::start(ctx, title, work));
    }

    pub(super) fn stop_job(&mut self) {
        if let Some(job) = &self.job {
            job.stop();
        }
    }

    /// Takes in the result when there is one, or shows how far it is.
    pub(super) fn job_ui(&mut self, ctx: &egui::Context) {
        let Some(result) = self.job.as_ref().and_then(|j| j.ui(ctx)) else { return };
        self.job = None;
        match result {
            Ok(Some(finish)) => finish(self, ctx),
            Ok(None) => {}
            Err(e) => self.say(ctx, e),
        }
    }
}
