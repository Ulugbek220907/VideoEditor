//! Renders preview frames on a background thread so the UI never waits for
//! a decoder.
//!
//! While playing, every picture of the video is drawn once, however often the
//! screen is. A phone that cannot keep up gets a slightly coarser picture
//! until playback stops, rather than a jerky one.

use editor_core::compose::Compositor;
use editor_core::frames::ClipFrames;
use editor_core::{Frame, MediaBackend, Project};
use std::cell::Cell;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::Instant;

/// Short side of the preview picture in pixels.
const PREVIEW_SHORT: u32 = 480;
/// And while playing, where that takes too long.
const COARSER: [u32; 3] = [PREVIEW_SHORT, 384, 288];
/// Pictures decoded ahead of the one on screen while playing (and one more).
const QUEUE: usize = 2;

struct Request {
    project: Arc<Project>,
    t: f64,
    playing: bool,
    asked: Instant,
}

pub struct Rendered {
    pub frame: Frame,
    pub error: Option<String>,
    /// The same as the interface takes it.
    pub image: egui::ColorImage,
    playing: bool,
    asked: Instant,
}

pub struct Player {
    tx: Sender<Request>,
    rx: Receiver<Rendered>,
    /// How long a picture takes from being asked for to being here, on
    /// average, in seconds.
    delay: Cell<f64>,
}

/// What playing took, told in the log when it stops.
#[derive(Default)]
struct Tally {
    pictures: u32,
    from: f64,
    last: f64,
    waiting: f64,
    drawing: f64,
}

impl Tally {
    fn add(&mut self, t: f64, waiting: f64, drawing: f64) {
        if self.pictures == 0 {
            self.from = t;
        }
        self.pictures += 1;
        self.last = t;
        self.waiting += waiting;
        self.drawing += drawing;
    }

    fn tell(&mut self, fps: u32, short: u32) {
        let done = std::mem::take(self);
        if done.pictures < 2 {
            return;
        }
        let of = ((done.last - done.from) * fps as f64).round() + 1.0;
        let each = |s: f64| s * 1000.0 / done.pictures as f64;
        log::info!("played {} of {of} pictures; waiting {:.1} ms, drawing {:.1} ms each, {short} lines", done.pictures, each(done.waiting), each(done.drawing));
    }
}

/// Chooses how fine pictures are while playing.
#[derive(Default)]
struct Pace {
    level: usize,
    /// What drawing one takes, on average, in seconds.
    takes: f64,
    /// Pictures since the last change.
    count: u32,
}

impl Pace {
    fn short(&self) -> u32 {
        COARSER[self.level]
    }

    /// After a picture that took `took` seconds to draw, of the `room` there
    /// is for each.
    fn drew(&mut self, took: f64, room: f64) {
        self.takes = if self.count == 0 { took } else { self.takes + (took - self.takes) * 0.15 };
        self.count += 1;
        // The first few after a change say little.
        if self.count < 8 {
            return;
        }
        let pixels = |level: usize| (COARSER[level] as f64).powi(2);
        if self.takes > room * 0.85 && self.level + 1 < COARSER.len() {
            self.change(self.level + 1);
        } else if self.level > 0 && self.count > 90 && self.takes * pixels(self.level - 1) / pixels(self.level) < room * 0.55 {
            self.change(self.level - 1);
        }
    }

    fn change(&mut self, level: usize) {
        *self = Pace { level, takes: 0.0, count: 0 };
    }
}

impl Player {
    pub fn new(backend: Arc<dyn MediaBackend>, ctx: egui::Context) -> Self {
        let (tx, requests) = channel::<Request>();
        let (results, rx) = channel();
        std::thread::spawn(move || {
            // Leave cores free for the interface, so scrolling the timeline
            // stays smooth while the preview keeps up with it.
            let cores = std::thread::available_parallelism().map_or(2, |n| n.get());
            let pool = rayon::ThreadPoolBuilder::new().num_threads((cores * 2 / 3).max(1)).thread_name(|i| format!("preview-{i}")).build();
            let mut compositor = Compositor::new();
            let mut frames: Option<((u32, u32), ClipFrames)> = None;
            let mut pace = Pace::default();
            let mut tally = Tally::default();
            while let Ok(mut request) = requests.recv() {
                // Only the newest request matters.
                while let Ok(newer) = requests.try_recv() {
                    request = newer;
                }
                let Request { project, t, playing, asked } = request;
                // Decoders keep their size, whatever is made of their pictures:
                // opening them again would take longer than it saves.
                let full = project.settings.scaled_size(PREVIEW_SHORT);
                if frames.as_ref().is_none_or(|(s, _)| *s != full) {
                    let long = full.0.max(full.1);
                    frames = Some((full, ClipFrames::new(backend.clone(), long, long, project.settings.fps)));
                }
                let size = if playing { project.settings.scaled_size(pace.short()) } else { full };
                let provider = &mut frames.as_mut().unwrap().1;
                provider.read_ahead = playing.then_some(QUEUE);
                provider.waited = Default::default();
                let began = Instant::now();
                let mut frame = Frame::new(size.0, size.1);
                match &pool {
                    Ok(pool) => pool.install(|| compositor.render(&project, t, provider, &mut frame)),
                    Err(_) => compositor.render(&project, t, provider, &mut frame),
                }
                if playing {
                    let drawing = began.elapsed().saturating_sub(provider.waited).as_secs_f64();
                    pace.drew(drawing, 1.0 / project.settings.fps.max(1) as f64);
                    tally.add(t, provider.waited.as_secs_f64(), drawing);
                } else {
                    tally.tell(project.settings.fps, pace.short());
                }
                provider.end_frame();
                let error = provider.error.take();
                // Nothing in it is see-through, so this is a mere copy.
                let image = egui::ColorImage::from_rgba_premultiplied([size.0 as usize, size.1 as usize], &frame.data);
                if results.send(Rendered { frame, error, image, playing, asked }).is_err() {
                    break;
                }
                ctx.request_repaint();
                // Open the next clips' decoders before playback reaches them,
                // so cuts and transitions play without a pause.
                if playing {
                    provider.prefetch_upcoming(&project, t, 1.5);
                }
            }
        });
        Player { tx, rx, delay: Cell::new(0.0) }
    }

    pub fn request(&self, project: Arc<Project>, t: f64, playing: bool) {
        let _ = self.tx.send(Request { project, t, playing, asked: Instant::now() });
    }

    /// Which moment to ask for so that its picture is here when the sound is
    /// at `time`: a little later, and always one the video has a picture of.
    pub fn moment(&self, time: f64, fps: u32) -> f64 {
        let fps = fps.max(1) as f64;
        ((time + self.delay.get().min(0.12)) * fps + 0.01).floor() / fps
    }

    /// The most recent finished frame, if a new one arrived.
    pub fn poll(&self) -> Option<Rendered> {
        let newest = self.rx.try_iter().last()?;
        if newest.playing {
            let took = newest.asked.elapsed().as_secs_f64().min(0.3);
            self.delay.set(self.delay.get() + (took - self.delay.get()) * 0.1);
        }
        Some(newest)
    }
}

/// Makes a clock that comes in steps run evenly. Sound devices take what they
/// play in pieces, several at once on some phones; a picture that follows
/// them step by step trembles.
#[derive(Default)]
pub struct Even {
    last: Option<Told>,
}

struct Told {
    /// The real time, what the clock said and what was shown then.
    now: f64,
    clock: f64,
    shown: f64,
    /// When the clock last went on; it stands still while the sound starts.
    went: Option<f64>,
}

impl Even {
    /// The time to show at the real time `now`, when the clock says `clock`.
    pub fn follow(&mut self, now: f64, clock: f64) -> f64 {
        let told = match &self.last {
            Some(l) if now >= l.now && (clock - l.shown - (now - l.now)).abs() < 0.25 => {
                let went = if clock != l.clock { Some(now) } else { l.went };
                let dt = now - l.now;
                let shown = if went.is_some_and(|w| now - w < 0.15) {
                    let on = l.shown + dt;
                    // Never back, and never so fast that one sees it.
                    (on + (clock - on) * (dt * 4.0).min(0.2)).max(l.shown)
                } else {
                    l.shown
                };
                Told { now, clock, shown, went }
            }
            _ => Told { now, clock, shown: clock, went: None },
        };
        let shown = told.shown;
        self.last = Some(told);
        shown
    }

    /// Starts afresh.
    pub fn stop(&mut self) {
        self.last = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clock_in_steps_runs_evenly() {
        let mut even = Even::default();
        let mut last = 0.0;
        for k in 1..600 {
            // The screen at 60 pictures a second; sound taken 80 ms at once.
            let now = k as f64 / 60.0;
            let clock = (now / 0.08).floor() * 0.08;
            let shown = even.follow(now, clock);
            if k > 60 {
                let step = (shown - last) * 60.0;
                assert!((0.7..1.3).contains(&step), "a step of {step} pictures at {now}");
                assert!((shown - (now - 0.04)).abs() < 0.03, "{shown} at {now}");
            }
            last = shown;
        }
        // Elsewhere at once.
        assert_eq!(even.follow(10.02, 55.0), 55.0);
        // It waits for the clock to start, and stands still with it.
        for k in 1..30 {
            assert_eq!(even.follow(10.02 + k as f64 / 60.0, 55.0), 55.0);
        }
        let mut shown = 0.0;
        for k in 0..60 {
            shown = even.follow(10.55 + k as f64 / 60.0, 55.0 + k.min(20) as f64 / 60.0);
        }
        assert!((shown - 55.0 - 20.0 / 60.0).abs() < 0.16, "stopped at {shown}");
    }

    #[test]
    fn pictures_get_coarser_only_where_needed() {
        let run = |pace: &mut Pace, cost: f64, n: usize| {
            for _ in 0..n {
                pace.drew(cost * (pace.short() as f64 / PREVIEW_SHORT as f64).powi(2), 1.0 / 30.0);
            }
            pace.short()
        };
        assert_eq!(run(&mut Pace::default(), 0.015, 400), PREVIEW_SHORT);
        let mut pace = Pace::default();
        assert_eq!(run(&mut pace, 0.036, 40), 384);
        // It stays there rather than going back and forth.
        assert!((0..400).all(|_| run(&mut pace, 0.036, 1) == 384));
        assert_eq!(run(&mut pace, 0.2, 60), 288);
        assert_eq!(run(&mut pace, 0.01, 400), PREVIEW_SHORT);
    }
}
