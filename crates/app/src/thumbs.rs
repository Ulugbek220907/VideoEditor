//! Small still pictures of media files, made in the background.
//!
//! Two worker threads serve requests newest first, so whatever is on screen
//! right now loads before things that were scrolled past. Until a picture is
//! ready, the closest finished picture of the same file stands in: a clip
//! that was just cut or zoomed never shows up empty.

use editor_core::media::{is_image, load_thumbnail};
use editor_core::{Frame, MediaBackend};
use egui::TextureHandle;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};

/// Long side of timeline thumbnails, in pixels.
pub const SMALL: u16 = 160;
/// Long side of media picker thumbnails, in pixels.
pub const LARGE: u16 = 288;

const WORKERS: usize = 2;
/// Waiting requests beyond this many are dropped, oldest first; they are
/// asked for again if still on screen.
const MAX_QUEUE: usize = 48;
/// Texture memory the pictures may use before the least recently used go.
const BUDGET: usize = 48 << 20;
/// A picture that could not be made is tried again after this long (a
/// phone's decoders may just have been busy), at most `RETRIES` times.
const RETRY_AFTER: std::time::Duration = std::time::Duration::from_secs(2);
const RETRIES: u8 = 2;

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
struct Key {
    path: PathBuf,
    ms: i64,
    size: u16,
}

enum Slot {
    Loading,
    Ready { tex: TextureHandle, used: u64, bytes: usize },
    Failed { at: std::time::Instant, tries: u8 },
}

struct Done {
    key: Key,
    frame: Option<Frame>,
    duration: Option<f64>,
}

#[derive(Default)]
struct Jobs {
    queue: Vec<Key>,
    closed: bool,
}

#[derive(Default)]
struct Queue {
    jobs: Mutex<Jobs>,
    wake: Condvar,
}

pub struct Thumbs {
    queue: Arc<Queue>,
    rx: Receiver<Done>,
    slots: HashMap<Key, Slot>,
    /// Finished pictures of every file as `(ms, size)`, sorted.
    ready: HashMap<PathBuf, Vec<(i64, u16)>>,
    durations: HashMap<PathBuf, f64>,
    clock: u64,
    bytes: usize,
}

impl Thumbs {
    pub fn new(backend: Arc<dyn MediaBackend>, ctx: egui::Context) -> Self {
        let queue = Arc::new(Queue::default());
        let (tx, rx) = channel();
        for _ in 0..WORKERS {
            let (queue, backend, tx, ctx) = (queue.clone(), backend.clone(), tx.clone(), ctx.clone());
            std::thread::spawn(move || work(&queue, backend.as_ref(), &tx, &ctx));
        }
        Thumbs { queue, rx, slots: HashMap::new(), ready: HashMap::new(), durations: HashMap::new(), clock: 0, bytes: 0 }
    }

    /// A picture of `path` around `time` seconds, at most `size` pixels on
    /// its long side; until that one is ready, the nearest finished picture
    /// of the same file.
    pub fn get(&mut self, ctx: &egui::Context, path: &Path, time: f64, size: u16) -> Option<&TextureHandle> {
        self.receive(ctx);
        self.clock += 1;
        let key = Key { path: path.to_owned(), ms: (time * 1000.0).round() as i64, size };
        let exact = match self.slots.get_mut(&key) {
            Some(Slot::Ready { used, .. }) => {
                *used = self.clock;
                true
            }
            Some(Slot::Failed { at, tries }) if *tries <= RETRIES && at.elapsed() >= RETRY_AFTER => {
                let tries = *tries;
                self.request(key.clone());
                self.slots.insert(key.clone(), Slot::Failed { at: std::time::Instant::now(), tries: tries + 1 });
                false
            }
            Some(_) => false,
            None => {
                self.request(key.clone());
                false
            }
        };
        let (ms, size) = if exact { (key.ms, size) } else { self.nearest(path, key.ms)? };
        match self.slots.get(&Key { path: key.path, ms, size }) {
            Some(Slot::Ready { tex, .. }) => Some(tex),
            _ => None,
        }
    }

    /// Length of a video or sound file, once one of its pictures was made.
    pub fn duration(&self, path: &Path) -> Option<f64> {
        self.durations.get(path).copied()
    }

    /// Whether no picture could be made of `path` (after retrying).
    pub fn failed(&self, path: &Path, time: f64, size: u16) -> bool {
        let key = Key { path: path.to_owned(), ms: (time * 1000.0).round() as i64, size };
        matches!(self.slots.get(&key), Some(Slot::Failed { tries, .. }) if *tries > RETRIES)
    }

    /// Drops waiting requests, e.g. when the media picker closes.
    pub fn cancel_pending(&mut self) {
        let dropped = std::mem::take(&mut self.queue.jobs.lock().unwrap().queue);
        for key in dropped {
            self.slots.remove(&key);
        }
    }

    fn nearest(&self, path: &Path, ms: i64) -> Option<(i64, u16)> {
        let list = self.ready.get(path)?;
        let i = list.partition_point(|(t, _)| *t < ms);
        [i.checked_sub(1), Some(i)].into_iter().flatten().filter_map(|j| list.get(j)).min_by_key(|(t, _)| (t - ms).abs()).copied()
    }

    fn request(&mut self, key: Key) {
        self.slots.insert(key.clone(), Slot::Loading);
        let mut jobs = self.queue.jobs.lock().unwrap();
        jobs.queue.push(key);
        if jobs.queue.len() > MAX_QUEUE {
            let old = jobs.queue.remove(0);
            self.slots.remove(&old);
        }
        drop(jobs);
        self.queue.wake.notify_one();
    }

    fn receive(&mut self, ctx: &egui::Context) {
        while let Ok(done) = self.rx.try_recv() {
            if let Some(d) = done.duration {
                self.durations.insert(done.key.path.clone(), d);
            }
            let tries = match self.slots.get(&done.key) {
                Some(Slot::Ready { .. }) => continue,
                Some(Slot::Failed { tries, .. }) => *tries,
                _ => 0,
            };
            let slot = match done.frame {
                Some(f) => {
                    let image = egui::ColorImage::from_rgba_unmultiplied([f.width as usize, f.height as usize], &f.data);
                    let tex = ctx.load_texture("thumb", image, egui::TextureOptions::LINEAR);
                    let list = self.ready.entry(done.key.path.clone()).or_default();
                    let entry = (done.key.ms, done.key.size);
                    let at = list.partition_point(|x| *x < entry);
                    list.insert(at, entry);
                    self.bytes += f.data.len();
                    Slot::Ready { tex, used: self.clock, bytes: f.data.len() }
                }
                None => Slot::Failed { at: std::time::Instant::now(), tries: tries.max(1) },
            };
            self.slots.insert(done.key, slot);
        }
        if self.bytes > BUDGET {
            self.evict();
        }
    }

    /// Frees the least recently used pictures.
    fn evict(&mut self) {
        let mut ready: Vec<(u64, Key)> = self
            .slots
            .iter()
            .filter_map(|(k, s)| match s {
                Slot::Ready { used, .. } => Some((*used, k.clone())),
                _ => None,
            })
            .collect();
        ready.sort_by_key(|(used, _)| *used);
        for (_, key) in ready {
            if self.bytes <= BUDGET * 3 / 4 {
                break;
            }
            if let Some(Slot::Ready { bytes, .. }) = self.slots.remove(&key) {
                self.bytes -= bytes;
                if let Some(list) = self.ready.get_mut(&key.path) {
                    list.retain(|x| *x != (key.ms, key.size));
                }
            }
        }
    }
}

impl Drop for Thumbs {
    fn drop(&mut self) {
        self.queue.jobs.lock().unwrap().closed = true;
        self.queue.wake.notify_all();
    }
}

fn work(queue: &Queue, backend: &dyn MediaBackend, tx: &Sender<Done>, ctx: &egui::Context) {
    loop {
        let key = {
            let mut jobs = queue.jobs.lock().unwrap();
            loop {
                if jobs.closed {
                    return;
                }
                // Newest first: that is what is on screen now.
                if let Some(key) = jobs.queue.pop() {
                    break key;
                }
                jobs = queue.wake.wait(jobs).unwrap();
            }
        };
        let size = key.size as u32;
        let (frame, duration) = if is_image(&key.path) {
            (load_thumbnail(&key.path, size).ok(), None)
        } else {
            let frame = backend.thumbnail(&key.path, key.ms as f64 / 1000.0, size, size).ok();
            (frame, backend.probe(&key.path).ok().map(|i| i.duration))
        };
        if tx.send(Done { key, frame, duration }).is_err() {
            return;
        }
        ctx.request_repaint();
    }
}
