//! Shaky videos made calm.

use super::sheets::chip_rows;
use super::Editor;
use crate::jobs::CANCELLED;
use crate::lang::tf;
use crate::platform::haptic;
use crate::widgets::{self, chip, gap, pct, Slide};
use egui::Ui;

/// The strengths to choose from.
const LEVELS: [(&str, f32); 3] = [("Slight", 0.15), ("Medium", 0.45), ("Strong", 1.0)];

impl Editor {
    pub(super) fn steady_ui(&mut self, ui: &mut Ui, id: u64) {
        let ctx = ui.ctx().clone();
        let wide = self.wide;
        let Some(c) = self.project.any_clip_mut(id) else { return };
        let now = c.steady.as_ref().map(|s| (s.strength, s.zoom));
        // A part that was not looked at came in since.
        let short = c.steady.as_ref().is_some_and(|s| !s.covers(c.start, c.end));
        let mut wish = None;
        chip_rows(ui, wide, "steady", |ui| {
            if chip(ui, now.is_none(), "Off").clicked() && now.is_some() {
                c.steady = None;
                haptic();
            }
            for (label, strength) in LEVELS {
                if chip(ui, now.is_some_and(|(s, _)| (s - strength).abs() < 0.01), label).clicked() {
                    wish = Some(strength);
                }
            }
        });
        if let Some((mut strength, zoom)) = now {
            ui.add_space(gap::XS);
            if Slide::new("Strength", 0.0..=1.0, &pct).ui(ui, &mut strength).changed() {
                wish = Some(strength);
            }
            let text = if short {
                "The clip is longer now. Choose a strength again to steady all of it.".to_owned()
            } else {
                tf!("{part} of the picture's edges are cut off for it", part = pct((1.0 - 1.0 / zoom) as f64))
            };
            widgets::note(ui, text);
        } else {
            widgets::note(ui, "Takes the trembling of the hand out of a video. The app looks at every picture of it once, which can take a moment.");
        }
        let Some(strength) = wish else { return };
        match &mut c.steady {
            Some(s) if !short => s.set(strength),
            _ => {
                let (path, start, end, length) = (c.path.clone(), c.start, c.end, c.src_duration);
                let backend = self.backend.clone();
                self.start_job(&ctx, "Watching the camera move", move |tell, stop| {
                    let mut carry_on = |p: f32| {
                        tell(p);
                        !stop.load(std::sync::atomic::Ordering::Relaxed)
                    };
                    let mut found = editor_core::steady::measure(backend.as_ref(), &path, start, end, length, &mut carry_on)?.ok_or(CANCELLED)?;
                    found.set(strength);
                    Ok(Box::new(move |editor: &mut Editor, ctx: &egui::Context| {
                        let calm = found.zoom < 1.004;
                        if let Some(c) = editor.project.any_clip_mut(id).filter(|c| c.path == path) {
                            c.steady = Some(found);
                        }
                        haptic();
                        editor.say(ctx, if calm { "The camera hardly moves in this clip" } else { "The picture is steady now" });
                    }))
                });
            }
        }
    }
}
