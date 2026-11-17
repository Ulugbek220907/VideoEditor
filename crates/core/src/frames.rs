//! Feeds the compositor with decoded frames, reusing sequential decoders
//! while playback moves forward and reopening them on seeks.

use crate::compose::FrameProvider;
use crate::media::{load_image, Frame, MediaBackend, VideoReader};
use crate::model::{Clip, ClipKind};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

/// Reading and discarding up to this many frames is cheaper than reopening
/// the decoder at a new position.
const MAX_SKIP: i64 = 45;

struct Entry {
    path: PathBuf,
    step: f64,
    /// Source time of frame index 0 of this reader.
    base: f64,
    /// Index of the next frame the reader will return.
    next: i64,
    reader: Option<Box<dyn VideoReader>>,
    last: Option<Arc<Frame>>,
}

pub struct ClipFrames {
    backend: Arc<dyn MediaBackend>,
    max_w: u32,
    max_h: u32,
    fps: f64,
    readers: HashMap<u64, Entry>,
    images: HashMap<PathBuf, Option<Arc<Frame>>>,
    used: Vec<u64>,
    /// First decode error, if any (missing file, unsupported codec, ...).
    pub error: Option<String>,
}

impl ClipFrames {
    /// Frames are decoded no larger than `max_w` x `max_h`.
    pub fn new(backend: Arc<dyn MediaBackend>, max_w: u32, max_h: u32, fps: u32) -> Self {
        ClipFrames {
            backend,
            max_w,
            max_h,
            fps: fps as f64,
            readers: HashMap::new(),
            images: HashMap::new(),
            used: Vec::new(),
            error: None,
        }
    }

    /// Closes decoders of clips that were not used since the last call.
    pub fn end_frame(&mut self) {
        let used = std::mem::take(&mut self.used);
        self.readers.retain(|id, _| used.contains(id));
    }
}

impl FrameProvider for ClipFrames {
    fn frame(&mut self, clip: &Clip, src_time: f64) -> Option<Arc<Frame>> {
        if clip.kind == ClipKind::Image {
            let (w, h) = (self.max_w, self.max_h);
            let error = &mut self.error;
            return self
                .images
                .entry(clip.path.clone())
                .or_insert_with(|| load_image(&clip.path, w, h).map_err(|e| error.get_or_insert(e).clone()).ok())
                .clone();
        }
        self.used.push(clip.id);
        let step = clip.speed / self.fps;
        let reusable = self.readers.get(&clip.id).is_some_and(|e| {
            let k = ((src_time - e.base) / e.step).round() as i64;
            e.path == clip.path && (e.step - step).abs() < 1e-9 && k >= e.next - 1 && k <= e.next + MAX_SKIP
        });
        if !reusable {
            let reader = self
                .backend
                .open_video(&clip.path, src_time, step, self.max_w, self.max_h)
                .map_err(|e| self.error.get_or_insert(e).clone())
                .ok();
            // Keep showing the previous picture until the new one arrives.
            let last = self.readers.remove(&clip.id).and_then(|e| e.last);
            self.readers
                .insert(clip.id, Entry { path: clip.path.clone(), step, base: src_time, next: 0, reader, last });
        }
        let e = self.readers.get_mut(&clip.id)?;
        let k = ((src_time - e.base) / e.step).round() as i64;
        while e.next <= k {
            match e.reader.as_mut().and_then(|r| r.next_frame()) {
                Some(f) => {
                    e.last = Some(Arc::new(f));
                    e.next += 1;
                }
                None => {
                    // End of stream: hold the last frame.
                    e.reader = None;
                    e.next = k + 1;
                }
            }
        }
        e.last.clone()
    }
}
