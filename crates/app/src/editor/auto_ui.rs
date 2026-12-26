//! Light and colours set in one tap, clip by clip.

use super::Editor;
use crate::lang::tn;
use crate::platform::haptic;
use editor_core::media::{is_image, load_thumbnail};
use editor_core::{Adjust, Clip, ClipKind, Frame, MediaBackend};
use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver};

type Found = Vec<(u64, Adjust)>;

#[derive(Default)]
pub(super) struct Autos {
    rx: Option<Receiver<Found>>,
    /// What each clip had before, and what it was given.
    done: HashMap<u64, (Adjust, Adjust)>,
}

/// Some pictures of a clip, small ones.
fn pictures(backend: &dyn MediaBackend, c: &Clip) -> Vec<Frame> {
    if c.kind == ClipKind::Image || is_image(&c.path) {
        return load_thumbnail(&c.path, 200).into_iter().collect();
    }
    let at = |part: f64| backend.thumbnail(&c.path, c.start + (c.end - c.start) * part, 200, 200).ok();
    [0.15, 0.5, 0.85].into_iter().filter_map(at).collect()
}

impl Editor {
    /// Whether a clip has its settings from here.
    pub(super) fn is_auto(&self, c: &Clip) -> bool {
        self.autos.done.get(&c.id).is_some_and(|(_, made)| *made == c.adjust && !made.is_identity())
    }

    pub(super) fn auto_busy(&self) -> bool {
        self.autos.rx.is_some()
    }

    /// Sets the clip `id`, or puts back what it had before.
    pub(super) fn auto_one(&mut self, ctx: &egui::Context, id: u64) {
        let Some(c) = self.project.any_clip(id) else { return };
        if self.is_auto(c) {
            let before = self.autos.done.remove(&id).map_or(Adjust::default(), |(before, _)| before);
            if let Some(c) = self.project.any_clip_mut(id) {
                c.adjust = before;
            }
        } else {
            self.auto(ctx, vec![c.clone()]);
        }
    }

    /// Sets every clip of the main track, each as it needs it.
    pub(super) fn auto_all(&mut self, ctx: &egui::Context) {
        let clips = self.project.clips.clone();
        self.auto(ctx, clips);
    }

    fn auto(&mut self, ctx: &egui::Context, clips: Vec<Clip>) {
        let (tx, rx) = channel();
        self.autos.rx = Some(rx);
        let (backend, ctx) = (self.backend.clone(), ctx.clone());
        std::thread::spawn(move || {
            let one = |c: &Clip| (c.id, editor_core::look::auto(&pictures(backend.as_ref(), c)));
            let _ = tx.send(clips.iter().map(one).collect());
            ctx.request_repaint();
        });
    }

    /// Takes in what was found. Once per frame.
    pub(super) fn take_autos(&mut self, ctx: &egui::Context) {
        use std::sync::mpsc::TryRecvError;
        let found = match self.autos.rx.as_ref().map(|rx| rx.try_recv()) {
            Some(Ok(found)) => found,
            Some(Err(TryRecvError::Disconnected)) => Vec::new(),
            _ => return,
        };
        self.autos.rx = None;
        let many = found.len() > 1;
        let mut changed = 0;
        for (id, a) in found {
            let Some(c) = self.project.any_clip_mut(id) else { continue };
            // What is a matter of taste stays.
            let made = Adjust { sharpness: c.adjust.sharpness, fade: c.adjust.fade, vignette: c.adjust.vignette, grain: c.adjust.grain, colors: c.adjust.colors, ..a };
            if made != c.adjust {
                self.autos.done.insert(id, (c.adjust, made));
                c.adjust = made;
                changed += 1;
            }
        }
        haptic();
        if changed == 0 {
            self.say(ctx, "Light and colours are fine already");
        } else if many {
            self.say(ctx, tn!(changed, "{n} clip looks better now|{n} clips look better now"));
        }
    }
}
