//! Feeds the compositor with decoded frames, reusing sequential decoders
//! while playback moves forward and reopening them on seeks.
//!
//! A few things keep the picture from going black or stalling at cuts:
//! * when a clip is split, the half under the playhead takes over the
//!   decoder that was already reading that spot of the file;
//! * decoders for clips that are about to start are opened ahead of time on
//!   a background thread ([`ClipFrames::prefetch_upcoming`]);
//! * a clip's old decoder is closed before a new one opens, as some phones
//!   only allow a few at a time;
//! * while playing, every decoder works on a thread of its own, a few
//!   pictures ahead ([`ClipFrames::read_ahead`]);
//! * while a decoder (re)opens, or after it failed, the last picture of the
//!   same file stays up and opening is retried shortly after.

use crate::compose::FrameProvider;
use crate::media::{picture_slack, load_image, Frame, MediaBackend, VideoReader};
use crate::model::{Clip, ClipKind, Project};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{channel, sync_channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Reading and discarding up to this many frames is cheaper than reopening
/// the decoder at a new position.
const MAX_SKIP: i64 = 45;
/// After a decoder failed, wait this long before trying again (doubling
/// with every further failure).
const RETRY_AFTER: Duration = Duration::from_millis(400);
/// A decoder opened ahead of time is closed if its clip did not start
/// within this long.
const PREFETCH_KEEP: Duration = Duration::from_secs(5);
/// How many files' latest pictures are kept to cover decoder reopens.
const RECENT: usize = 6;

/// A reader that goes on on a thread of its own while its last picture is
/// still being used, so that decoding and drawing take place at once.
pub(crate) struct Ahead {
    pictures: Option<Receiver<(u64, Frame)>>,
    /// The first picture anyone still wants.
    want: Arc<AtomicU64>,
    next: u64,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Ahead {
    /// Keeps up to `queue` + 1 pictures ready.
    pub fn start(mut reader: Box<dyn VideoReader>, queue: usize) -> Option<Ahead> {
        let (tx, rx) = sync_channel(queue);
        let want = Arc::new(AtomicU64::new(0));
        let wanted = want.clone();
        let work = move || {
            let mut at = 0;
            loop {
                let to = wanted.load(Relaxed);
                if to > at {
                    reader.skip((to - at) as usize);
                    at = to;
                }
                // It ends with the video, or when nobody listens any more.
                let Some(f) = reader.next_frame() else { break };
                if tx.send((at, f)).is_err() {
                    break;
                }
                at += 1;
            }
        };
        let thread = std::thread::Builder::new().name("decode".into()).spawn(work).ok()?;
        Some(Ahead { pictures: Some(rx), want, next: 0, thread: Some(thread) })
    }
}

impl VideoReader for Ahead {
    fn next_frame(&mut self) -> Option<Frame> {
        self.want.store(self.next, Relaxed);
        loop {
            let (at, f) = self.pictures.as_ref()?.recv().ok()?;
            if at >= self.next {
                self.next = at + 1;
                return Some(f);
            }
        }
    }

    fn skip(&mut self, n: usize) {
        self.next += n as u64;
        self.want.store(self.next, Relaxed);
    }
}

impl Drop for Ahead {
    /// The decoder is closed when this returns: phones have few of them.
    fn drop(&mut self) {
        self.pictures = None;
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// A decoded picture, and the source time it was asked for with (see
/// [`picture_slack`]): the picture is the last one that had started by then.
#[derive(Clone)]
struct Shown {
    picture: Arc<Frame>,
    at: f64,
}

struct Entry {
    path: PathBuf,
    step: f64,
    /// Source time of frame index 0 of this reader.
    base: f64,
    /// Index of the next frame the reader will return.
    next: i64,
    reader: Option<Box<dyn VideoReader>>,
    last: Option<Shown>,
    /// Set after a failure: when to try opening the decoder again.
    retry: Option<Instant>,
    /// Failures in a row, for the retry back-off.
    failures: u32,
    /// Whether the reader already works on a thread of its own.
    ahead: bool,
}

impl Entry {
    fn index(&self, src_time: f64) -> i64 {
        ((src_time - self.base) / self.step).round() as i64
    }

    /// Whether this reader can deliver the frame of `path` at `src_time` by
    /// reading forward (and is not due to be reopened).
    fn serves(&self, path: &Path, step: f64, src_time: f64, now: Instant) -> bool {
        let k = self.index(src_time);
        self.path == path
            && (self.step - step).abs() < 1e-9
            && k >= self.next - 1
            && k <= self.next + MAX_SKIP
            && self.retry.is_none_or(|at| now < at)
    }

    /// The picture `f` as the one with the index `k`.
    fn shown(&self, f: Frame, k: i64) -> Shown {
        Shown { picture: Arc::new(f), at: self.base + k as f64 * self.step + picture_slack(self.step) }
    }

    fn run_ahead(&mut self, queue: usize) {
        if !self.ahead {
            self.ahead = true;
            self.reader = self.reader.take().and_then(|r| Ahead::start(r, queue)).map(|a| Box::new(a) as Box<dyn VideoReader>);
        }
    }
}

enum Prefetched {
    Video { id: u64, entry: Option<Entry> },
    Image { path: PathBuf, frame: Option<Arc<Frame>> },
}

pub struct ClipFrames {
    backend: Arc<dyn MediaBackend>,
    max_w: u32,
    max_h: u32,
    fps: f64,
    readers: HashMap<u64, Entry>,
    images: HashMap<PathBuf, Option<Arc<Frame>>>,
    used: Vec<u64>,
    /// The newest picture of recently shown video files, newest first.
    recent: Vec<(PathBuf, Shown)>,
    /// Decoders opened ahead of time, waiting for their clip to start.
    ready: HashMap<u64, (Instant, Entry)>,
    /// Clips (by id) and images (by path) being opened in the background.
    opening: HashSet<u64>,
    loading: HashSet<PathBuf>,
    /// Where a file's video ended earlier than its reported length.
    short_ends: HashMap<PathBuf, f64>,
    tx: Sender<Prefetched>,
    rx: Receiver<Prefetched>,
    /// Lets decoders go on, by up to this many pictures and one more, while
    /// the last ones are drawn. For playing and exporting; not for jumping
    /// about, where the next picture is seldom the one that follows.
    pub read_ahead: Option<usize>,
    /// Takes longer for sharper pictures. For exporting.
    pub fine: bool,
    /// How long was waited for decoders since this was last taken.
    pub waited: Duration,
    /// First decode error, if any (missing file, unsupported codec, ...).
    pub error: Option<String>,
}

impl ClipFrames {
    /// Frames are decoded no larger than `max_w` x `max_h`.
    pub fn new(backend: Arc<dyn MediaBackend>, max_w: u32, max_h: u32, fps: u32) -> Self {
        let (tx, rx) = channel();
        ClipFrames {
            backend,
            max_w,
            max_h,
            fps: fps as f64,
            readers: HashMap::new(),
            images: HashMap::new(),
            used: Vec::new(),
            recent: Vec::new(),
            ready: HashMap::new(),
            opening: HashSet::new(),
            loading: HashSet::new(),
            short_ends: HashMap::new(),
            tx,
            rx,
            read_ahead: None,
            fine: false,
            waited: Duration::ZERO,
            error: None,
        }
    }

    /// Closes decoders of clips that were not used since the last call.
    pub fn end_frame(&mut self) {
        let used = std::mem::take(&mut self.used);
        self.readers.retain(|id, _| used.contains(id));
        self.ready.retain(|_, (at, _)| at.elapsed() < PREFETCH_KEEP);
    }

    /// Starts opening, in the background, whatever the clips starting within
    /// `horizon` seconds after timeline time `t` will need, so playback runs
    /// through cuts and transitions without a pause.
    pub fn prefetch_upcoming(&mut self, project: &Project, t: f64, horizon: f64) {
        let spans = project.layout();
        for (clip, span) in project.clips.iter().zip(&spans) {
            if span.start > t && span.start <= t + horizon {
                self.prefetch(clip, clip.start);
            }
        }
        for o in &project.overlays {
            if o.start > t && o.start <= t + horizon {
                self.prefetch(&o.clip, o.clip.start);
            }
        }
    }

    /// Opens a decoder for `clip` positioned at `src_time` (or loads its
    /// picture) on a background thread.
    pub fn prefetch(&mut self, clip: &Clip, src_time: f64) {
        self.collect();
        let (w, h, tx) = (self.max_w, self.max_h, self.tx.clone());
        if clip.kind == ClipKind::Image {
            if self.images.contains_key(&clip.path) || !self.loading.insert(clip.path.clone()) {
                return;
            }
            let path = clip.path.clone();
            std::thread::spawn(move || {
                let frame = load_image(&path, w, h).ok();
                let _ = tx.send(Prefetched::Image { path, frame });
            });
            return;
        }
        let step = clip.frame_step(self.fps);
        let now = Instant::now();
        let covered = self.readers.get(&clip.id).is_some_and(|e| e.serves(&clip.path, step, src_time, now))
            || self.ready.get(&clip.id).is_some_and(|(_, e)| e.serves(&clip.path, step, src_time, now));
        if covered || !self.opening.insert(clip.id) {
            return;
        }
        let (backend, path, id) = (self.backend.clone(), clip.path.clone(), clip.id);
        let (w, h) = decode_size(clip, w, h);
        let read_ahead = self.read_ahead;
        std::thread::spawn(move || {
            let entry = backend.open_video(&path, src_time, step, w, h).ok().map(|mut reader| {
                // Decoding the first picture is most of the wait.
                let first = reader.next_frame();
                let mut entry = Entry {
                    next: first.is_some() as i64,
                    last: None,
                    reader: Some(reader),
                    path,
                    step,
                    base: src_time,
                    retry: None,
                    failures: 0,
                    ahead: false,
                };
                entry.last = first.map(|f| entry.shown(f, 0));
                if let Some(queue) = read_ahead {
                    entry.run_ahead(queue);
                }
                entry
            });
            let _ = tx.send(Prefetched::Video { id, entry });
        });
    }

    /// Takes in whatever the background threads finished.
    fn collect(&mut self) {
        while let Ok(done) = self.rx.try_recv() {
            self.accept(done);
        }
    }

    fn accept(&mut self, done: Prefetched) {
        match done {
            Prefetched::Video { id, entry } => {
                self.opening.remove(&id);
                if let Some(e) = entry {
                    self.ready.insert(id, (Instant::now(), e));
                }
            }
            Prefetched::Image { path, frame } => {
                self.loading.remove(&path);
                // A failed load is retried in the foreground, which reports why.
                if frame.is_some() {
                    self.images.insert(path, frame);
                }
            }
        }
    }

    fn image(&mut self, path: &Path) -> Option<Arc<Frame>> {
        // Already being loaded in the background: wait for it rather than
        // decoding the same picture twice.
        while self.loading.contains(path) {
            match self.rx.recv_timeout(Duration::from_secs(20)) {
                Ok(done) => self.accept(done),
                Err(_) => {
                    self.loading.remove(path);
                }
            }
        }
        if let Some(f) = self.images.get(path) {
            return f.clone();
        }
        let frame = load_image(path, self.max_w, self.max_h).map_err(|e| self.error.get_or_insert(e).clone()).ok();
        self.images.insert(path.to_owned(), frame.clone());
        frame
    }

    /// A decoder that is already at the right spot: one opened ahead of time
    /// for this clip, or the idle decoder of another clip of the same file
    /// (the other half of a clip that was just split).
    fn take_ready(&mut self, clip: &Clip, step: f64, src_time: f64, now: Instant) -> Option<Entry> {
        if let Some((_, e)) = self.ready.remove(&clip.id) {
            if e.serves(&clip.path, step, src_time, now) {
                return Some(e);
            }
        }
        let used = &self.used;
        let other = self
            .readers
            .iter()
            .find(|(id, e)| **id != clip.id && !used.contains(id) && e.serves(&clip.path, step, src_time, now))
            .map(|(id, _)| *id)?;
        self.readers.remove(&other)
    }

    fn open(&mut self, clip: &Clip, step: f64, src_time: f64, now: Instant) -> Entry {
        // Close the old decoder first; keep its picture on screen meanwhile.
        let (last, failures) = self.readers.remove(&clip.id).map_or((None, 0), |e| (e.last, e.failures));
        let mut entry =
            Entry { path: clip.path.clone(), step, base: src_time, next: 0, reader: None, last, retry: None, failures: 0, ahead: false };
        let (w, h) = decode_size(clip, self.max_w, self.max_h);
        match self.backend.open_video(&clip.path, src_time, step, w, h) {
            Ok(reader) => entry.reader = Some(reader),
            Err(e) => {
                self.error.get_or_insert(e);
                entry.retry = Some(now + RETRY_AFTER * (1 << failures.min(4)));
                entry.failures = failures + 1;
            }
        }
        entry
    }

    /// Remembers `frame` as the latest picture of `path`.
    fn remember(&mut self, path: &Path, frame: &Shown) {
        match self.recent.iter().position(|(p, _)| p == path) {
            Some(0) => self.recent[0].1 = frame.clone(),
            Some(i) => {
                self.recent.remove(i);
                self.recent.insert(0, (path.to_owned(), frame.clone()));
            }
            None => {
                self.recent.insert(0, (path.to_owned(), frame.clone()));
                self.recent.truncate(RECENT);
            }
        }
    }
}

/// How big a clip's pictures are to be so that the part its crop keeps still
/// has about the output's detail.
fn kept_size(clip: &Clip, w: u32, h: u32) -> (u32, u32) {
    bigger((w, h), clip.crop.map_or(1.0, |c| 1.0 / c.tidy().w.max(c.tidy().h)).clamp(1.0, 3.0))
}

/// How big to decode them for that: holding them steady cuts off some more.
fn decode_size(clip: &Clip, w: u32, h: u32) -> (u32, u32) {
    bigger(kept_size(clip, w, h), clip.steady.as_ref().map_or(1.0, |s| s.zoom))
}

fn bigger((w, h): (u32, u32), k: f32) -> (u32, u32) {
    ((w as f32 * k) as u32, (h as f32 * k) as u32)
}

impl FrameProvider for ClipFrames {
    fn frame(&mut self, clip: &Clip, src_time: f64) -> Option<Arc<Frame>> {
        let began = Instant::now();
        let frame = self.decoded(clip, src_time);
        self.waited += began.elapsed();
        let Shown { picture, at } = frame?;
        Some(match &clip.steady {
            Some(s) if clip.kind == ClipKind::Video => Arc::new(s.hold(&picture, at, kept_size(clip, self.max_w, self.max_h), self.fine)),
            _ => picture,
        })
    }
}

impl ClipFrames {
    fn decoded(&mut self, clip: &Clip, src_time: f64) -> Option<Shown> {
        self.collect();
        if clip.kind == ClipKind::Image {
            return self.image(&clip.path).map(|picture| Shown { picture, at: 0.0 });
        }
        self.used.push(clip.id);
        let step = clip.frame_step(self.fps);
        let now = Instant::now();
        if !self.readers.get(&clip.id).is_some_and(|e| e.serves(&clip.path, step, src_time, now)) {
            let entry = match self.take_ready(clip, step, src_time, now) {
                Some(e) => e,
                None => self.open(clip, step, src_time, now),
            };
            self.readers.insert(clip.id, entry);
        }
        let e = self.readers.get_mut(&clip.id)?;
        if let Some(queue) = self.read_ahead {
            e.run_ahead(queue);
        }
        let k = e.index(src_time);
        // Nothing sees the pictures in between.
        if e.next < k {
            if let Some(r) = e.reader.as_mut() {
                r.skip((k - e.next) as usize);
            }
            e.next = k;
        }
        while e.next <= k {
            match e.reader.as_mut().and_then(|r| r.next_frame()) {
                Some(f) => {
                    e.last = Some(e.shown(f, e.next));
                    e.next += 1;
                }
                None => {
                    // The end of the video, or a decoder that gave up early.
                    // The latter is retried once from where it stopped.
                    let stopped = e.reader.take().is_some();
                    let near_known_end = self.short_ends.get(&clip.path).is_some_and(|t| (src_time - t).abs() < 1.0);
                    if stopped && src_time < clip.src_duration - 0.5 && !near_known_end {
                        self.short_ends.insert(clip.path.clone(), src_time);
                        e.retry = Some(now + RETRY_AFTER);
                    }
                    e.next = k + 1;
                }
            }
        }
        match e.last.clone() {
            Some(f) => {
                self.remember(&clip.path, &f);
                Some(f)
            }
            // Nothing decoded yet: show the file's latest picture, not black.
            None => self.recent.iter().find(|(p, _)| *p == clip.path).map(|(_, f)| f.clone()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::{AudioReader, EncodeParams, Result, VideoEncoder};
    use crate::model::{MediaInfo, Orientation, Resolution, Settings};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    /// Pretends every file is a 10 s video whose frames carry their time.
    #[derive(Default)]
    struct Fake {
        opens: AtomicUsize,
        busy: AtomicBool,
    }

    struct Reader {
        t: f64,
        step: f64,
    }

    impl VideoReader for Reader {
        fn next_frame(&mut self) -> Option<Frame> {
            if self.t > 10.0 {
                return None;
            }
            let mut f = Frame::new(4, 4);
            f.data[0] = (self.t * 10.0).round() as u8;
            self.t += self.step;
            Some(f)
        }
    }

    impl MediaBackend for Fake {
        fn probe(&self, _: &Path) -> Result<MediaInfo> {
            Ok(MediaInfo { duration: 10.0, width: 4, height: 4, has_video: true, has_audio: false })
        }
        fn open_video(&self, _: &Path, start: f64, step: f64, _: u32, _: u32) -> Result<Box<dyn VideoReader>> {
            if self.busy.load(Ordering::SeqCst) {
                return Err("decoder busy".into());
            }
            self.opens.fetch_add(1, Ordering::SeqCst);
            Ok(Box::new(Reader { t: start, step }))
        }
        fn open_audio(&self, _: &Path, _: f64) -> Result<Box<dyn AudioReader>> {
            Err("no audio".into())
        }
        fn create_encoder(&self, _: &EncodeParams) -> Result<Box<dyn VideoEncoder>> {
            Err("no encoder".into())
        }
    }

    fn setup() -> (Arc<Fake>, ClipFrames, Project) {
        let fake = Arc::new(Fake::default());
        let frames = ClipFrames::new(fake.clone(), 4, 4, 30);
        let mut p = Project::new("t", Settings::new(Resolution::K1, Orientation::Landscape));
        let info = fake.probe(Path::new("a.mp4")).unwrap();
        p.add_clip("a.mp4".into(), ClipKind::Video, &info, None);
        p.add_clip("b.mp4".into(), ClipKind::Video, &info, None);
        (fake, frames, p)
    }

    /// The picture the main track shows at timeline time `t`.
    fn show(frames: &mut ClipFrames, p: &Project, t: f64) -> Option<u8> {
        let i = p.clip_at(t)?;
        let clip = &p.clips[i];
        let src = clip.start + (t - p.layout()[i].start) * clip.speed;
        let f = frames.frame(clip, src);
        frames.end_frame();
        f.map(|f| f.data[0])
    }

    /// Working ahead changes when pictures are decoded, never which are
    /// shown: at every speed of drawing, over cuts, and when jumping.
    #[test]
    fn reading_ahead_shows_the_same() {
        for (jump, queue) in [(1, 0), (1, 2), (2, 2), (5, 1), (40, 2)] {
            let (_, mut plain, p) = setup();
            let (_, mut ahead, _) = setup();
            ahead.read_ahead = Some(queue);
            let times = (0..600).step_by(jump).chain([40, 41, 42, 300, 10]).map(|k| k as f64 / 30.0);
            for t in times {
                assert_eq!(show(&mut plain, &p, t), show(&mut ahead, &p, t), "at {t}, {jump} pictures at a time");
            }
        }
    }

    /// Phones allow few decoders at a time: one that is let go is closed
    /// before the next is opened, also when it works on its own thread.
    #[test]
    fn a_decoder_that_reads_ahead_is_closed_in_time() {
        struct Counted(Arc<AtomicUsize>);
        impl VideoReader for Counted {
            fn next_frame(&mut self) -> Option<Frame> {
                std::thread::sleep(Duration::from_millis(2));
                Some(Frame::new(2, 2))
            }
        }
        impl Drop for Counted {
            fn drop(&mut self) {
                self.0.fetch_sub(1, Ordering::SeqCst);
            }
        }
        let open = Arc::new(AtomicUsize::new(0));
        for _ in 0..5 {
            assert_eq!(open.fetch_add(1, Ordering::SeqCst), 0, "another one is still open");
            let mut a = Ahead::start(Box::new(Counted(open.clone())), 2).unwrap();
            assert!(a.next_frame().is_some());
        }
    }

    fn wait_for_prefetch(frames: &mut ClipFrames) {
        for _ in 0..400 {
            frames.collect();
            if frames.opening.is_empty() {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("prefetch did not finish");
    }

    #[test]
    fn split_clip_keeps_its_decoder() {
        let (fake, mut frames, mut p) = setup();
        for n in 0..=60 {
            assert!(show(&mut frames, &p, n as f64 / 30.0).is_some());
        }
        assert_eq!(fake.opens.load(Ordering::SeqCst), 1);
        // Cutting at the playhead must not reopen the file or go black.
        p.split_at(2.0).unwrap();
        assert_eq!(show(&mut frames, &p, 2.0), Some(20));
        assert_eq!(show(&mut frames, &p, 2.0 + 1.0 / 30.0), Some(20));
        assert_eq!(fake.opens.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn failed_decoder_keeps_the_picture_and_retries() {
        let (fake, mut frames, p) = setup();
        assert_eq!(show(&mut frames, &p, 1.0), Some(10));
        // A seek while the device has no decoder free: the old picture stays.
        fake.busy.store(true, Ordering::SeqCst);
        assert_eq!(show(&mut frames, &p, 5.0), Some(10));
        assert!(frames.error.take().is_some());
        fake.busy.store(false, Ordering::SeqCst);
        // Not retried at once ...
        assert_eq!(show(&mut frames, &p, 5.0 + 1.0 / 30.0), Some(10));
        // ... but shortly after, instead of staying black for the whole clip.
        std::thread::sleep(RETRY_AFTER + Duration::from_millis(50));
        assert_eq!(show(&mut frames, &p, 5.5), Some(55));
        assert_eq!(fake.opens.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn upcoming_clip_is_opened_ahead_of_time() {
        let (fake, mut frames, p) = setup();
        assert!(show(&mut frames, &p, 9.0).is_some());
        // Asked on every frame while playing towards the cut: opened once.
        frames.prefetch_upcoming(&p, 9.0, 1.5);
        frames.prefetch_upcoming(&p, 9.1, 1.5);
        wait_for_prefetch(&mut frames);
        frames.prefetch_upcoming(&p, 9.2, 1.5);
        wait_for_prefetch(&mut frames);
        assert_eq!(fake.opens.load(Ordering::SeqCst), 2);
        // The cut into the second clip uses the decoder that is ready.
        assert_eq!(show(&mut frames, &p, 10.0), Some(0));
        assert_eq!(show(&mut frames, &p, 10.0 + 2.0 / 30.0), Some(1));
        assert_eq!(fake.opens.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn new_clip_of_a_shown_file_starts_from_its_last_picture() {
        let (fake, mut frames, mut p) = setup();
        assert_eq!(show(&mut frames, &p, 3.0), Some(30));
        // A copy is a new clip; while its decoder fails, the file's latest
        // picture is shown rather than black.
        let id = p.clips[0].id;
        let copy = p.duplicate_clip(id).unwrap();
        fake.busy.store(true, Ordering::SeqCst);
        let clip = p.clip(copy).unwrap().clone();
        assert_eq!(frames.frame(&clip, 0.0).map(|f| f.data[0]), Some(30));
    }
}
