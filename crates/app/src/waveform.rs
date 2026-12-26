//! Waveforms of sound files: how loud each moment is, worked out in the
//! background and drawn on the timeline and in the volume editor.

use editor_core::media::{CHANNELS, SAMPLE_RATE};
use editor_core::MediaBackend;
use egui::{pos2, Color32, Rect, Stroke};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

/// Loudness values per second of sound.
pub const BINS_PER_SECOND: f64 = 100.0;

/// The loudest sample of every 10 ms of a file, 0..1.
pub struct Peaks {
    pub bins: Vec<f32>,
    /// The loudest of all, for drawing quiet files at a readable size.
    pub top: f32,
}

impl Peaks {
    /// The loudest value between source times `a` and `b` (seconds).
    pub fn max(&self, a: f64, b: f64) -> f32 {
        if self.bins.is_empty() {
            return 0.0;
        }
        let last = self.bins.len() - 1;
        let i0 = ((a.max(0.0) * BINS_PER_SECOND) as usize).min(last);
        let i1 = ((b.max(0.0) * BINS_PER_SECOND).ceil() as usize).clamp(i0 + 1, last + 1);
        self.bins[i0..i1].iter().copied().fold(0.0, f32::max)
    }
}

enum Slot {
    Loading,
    Ready(Arc<Peaks>),
    Failed,
}

pub struct Waveforms {
    slots: HashMap<PathBuf, Slot>,
    tx: Sender<PathBuf>,
    rx: Receiver<(PathBuf, Option<Peaks>)>,
}

impl Waveforms {
    pub fn new(backend: Arc<dyn MediaBackend>, ctx: egui::Context) -> Self {
        let (tx, jobs) = channel::<PathBuf>();
        let (done, rx) = channel();
        std::thread::Builder::new()
            .name("waveforms".into())
            .spawn(move || {
                while let Ok(path) = jobs.recv() {
                    let peaks = analyse(backend.as_ref(), &path);
                    if done.send((path, peaks)).is_err() {
                        break;
                    }
                    ctx.request_repaint();
                }
            })
            .ok();
        Waveforms { slots: HashMap::new(), tx, rx }
    }

    /// The waveform of `path`, once it has been worked out.
    pub fn get(&mut self, path: &Path) -> Option<Arc<Peaks>> {
        while let Ok((p, peaks)) = self.rx.try_recv() {
            self.slots.insert(p, peaks.map_or(Slot::Failed, |p| Slot::Ready(Arc::new(p))));
        }
        match self.slots.get(path) {
            Some(Slot::Ready(p)) => Some(p.clone()),
            Some(_) => None,
            None => {
                self.slots.insert(path.to_owned(), Slot::Loading);
                let _ = self.tx.send(path.to_owned());
                None
            }
        }
    }
}

fn analyse(backend: &dyn MediaBackend, path: &Path) -> Option<Peaks> {
    let mut reader = backend.open_audio(path, 0.0).ok()?;
    let per_bin = (SAMPLE_RATE as f64 / BINS_PER_SECOND) as usize * CHANNELS;
    let mut buf = vec![0f32; per_bin * 64];
    let mut bins = Vec::new();
    let (mut peak, mut filled) = (0f32, 0usize);
    loop {
        let n = reader.read(&mut buf);
        if n == 0 {
            break;
        }
        for s in &buf[..n] {
            peak = peak.max(s.abs());
            filled += 1;
            if filled == per_bin {
                bins.push(peak.min(1.0));
                (peak, filled) = (0.0, 0);
            }
        }
    }
    if filled > 0 {
        bins.push(peak.min(1.0));
    }
    let top = bins.iter().copied().fold(0.0, f32::max);
    (!bins.is_empty()).then_some(Peaks { bins, top })
}

/// Draws the part of a waveform from source time `from` to `to` across
/// `rect`, as bars mirrored around its middle. `gain` gives a factor per
/// source time (the volume).
#[allow(clippy::too_many_arguments)]
pub fn paint(painter: &egui::Painter, rect: Rect, clip: Rect, peaks: &Peaks, from: f64, to: f64, color: Color32, gain: &dyn Fn(f64) -> f32) {
    let per_x = (to - from) / rect.width().max(1.0) as f64;
    paint_along(painter, rect, clip, peaks, &|x| from + x as f64 * per_x, color, gain);
}

/// The same, for a sound that does not play at one speed: `source` tells
/// the source time so many points from the left.
pub fn paint_along(painter: &egui::Painter, rect: Rect, clip: Rect, peaks: &Peaks, source: &dyn Fn(f32) -> f64, color: Color32, gain: &dyn Fn(f64) -> f32) {
    let visible = rect.intersect(clip);
    if visible.width() <= 0.0 || rect.width() < 1.0 {
        return;
    }
    let step = 2.0f32;
    let mid = rect.center().y;
    let half = rect.height() / 2.0 - 1.0;
    let mut x = visible.left() - (visible.left() - rect.left()) % step;
    let mut a = source(x - rect.left());
    while x < visible.right() {
        let b = source(x + step - rect.left());
        // Drawn relative to the file's loudest moment, so quiet recordings
        // still show their shape; the volume still scales it.
        let v = (peaks.max(a, b) / peaks.top.max(0.05) * gain((a + b) / 2.0)).min(1.0);
        let h = (v * half).max(0.5);
        painter.line_segment([pos2(x + 0.5, mid - h), pos2(x + 0.5, mid + h)], Stroke::new(step * 0.75, color));
        (x, a) = (x + step, b);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loudest_in_a_stretch() {
        let p = Peaks { bins: vec![0.1, 0.5, 0.2, 0.9, 0.3], top: 0.9 };
        assert_eq!(p.max(0.0, 0.02), 0.5);
        assert_eq!(p.max(0.025, 0.035), 0.9);
        assert_eq!(p.max(0.0, 10.0), 0.9);
        // Past the end: the last value.
        assert_eq!(p.max(1.0, 2.0), 0.3);
        assert_eq!(Peaks { bins: vec![], top: 0.0 }.max(0.0, 1.0), 0.0);
    }
}
