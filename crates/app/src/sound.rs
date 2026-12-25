//! Sound while previewing: the project's audio, mixed from the playhead on
//! and played through the default output device. The sound also keeps the
//! time while playing, so the picture stays with it.
//!
//! One thread owns the output stream (some systems need that) and mixes
//! ahead of what is heard into a short queue; the device's callback takes
//! from the queue and counts what it played.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use editor_core::audio::Mixer;
use editor_core::media::{CHANNELS, SAMPLE_RATE};
use editor_core::{MediaBackend, Project};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// How much sound is mixed ahead of what is heard. Opening the next clip's
/// decoder happens this far ahead, so cuts play without a gap.
const AHEAD: f64 = 0.5;
/// Frames mixed at a time.
const BLOCK: usize = 2048;

/// A device that takes no sound for this long while playing has died, and
/// the picture goes on without it.
const SILENCE: Duration = Duration::from_millis(1500);

const PENDING: u8 = 0;
const READY: u8 = 1;
const FAILED: u8 = 2;

enum Command {
    /// Play `project` from timeline time `t`.
    Play(Arc<Project>, f64),
    Stop,
    Quit,
}

#[derive(Default)]
struct Queue {
    /// Interleaved stereo at the device's rate.
    samples: VecDeque<f32>,
    /// Counts play / stop requests; mixed sound from an older one is dropped.
    session: u64,
    /// Playing (rather than stopped).
    active: bool,
    /// The mixer reached the end of the project.
    finished: bool,
}

struct Shared {
    queue: Mutex<Queue>,
    /// Wakes the mixing thread when the device has taken sound.
    room: Condvar,
    state: AtomicU8,
    /// Device rate, frames per second.
    rate: AtomicU64,
    /// Frames played in this session, and how many the last callback took.
    played: AtomicU64,
    last_took: AtomicU64,
    /// When the last callback ran, in nanoseconds since `epoch`.
    last_callback: AtomicU64,
    epoch: Instant,
    /// Timeline time the session started at (as f64 bits).
    start: AtomicU64,
    broken: AtomicBool,
    /// When this session began (like `last_callback`), and whether the device
    /// has died in it.
    began: AtomicU64,
    stalled: AtomicBool,
}

impl Shared {
    /// The device's callback: hands over queued sound, counting it.
    fn fill<T: cpal::SizedSample + cpal::FromSample<f32>>(&self, out: &mut [T], channels: usize) {
        let frames = out.len() / channels.max(1);
        let mut took = 0;
        {
            let mut q = self.queue.lock().unwrap_or_else(|e| e.into_inner());
            for f in 0..frames {
                let (l, r) = if q.active && q.samples.len() >= 2 {
                    took += 1;
                    (q.samples.pop_front().unwrap_or(0.0), q.samples.pop_front().unwrap_or(0.0))
                } else {
                    (0.0, 0.0)
                };
                let frame = &mut out[f * channels..(f + 1) * channels];
                if channels == 1 {
                    frame[0] = T::from_sample((l + r) * 0.5);
                } else {
                    frame[0] = T::from_sample(l);
                    frame[1] = T::from_sample(r);
                    for s in &mut frame[2..] {
                        *s = T::from_sample(0.0);
                    }
                }
            }
            // Past the end of the project the clock runs on with silence.
            if q.active && q.finished {
                took = frames;
            }
        }
        self.played.fetch_add(took as u64, Ordering::Relaxed);
        self.last_took.store(took as u64, Ordering::Relaxed);
        self.last_callback.store(self.epoch.elapsed().as_nanos() as u64, Ordering::Relaxed);
        self.room.notify_one();
    }
}

/// Plays the preview's sound. When there is no usable output device it
/// stays silent and [`Sound::position`] gives `None`.
pub struct Sound {
    shared: Arc<Shared>,
    tx: Sender<Command>,
}

impl Sound {
    pub fn new(backend: Arc<dyn MediaBackend>) -> Self {
        let shared = Arc::new(Shared {
            queue: Mutex::new(Queue::default()),
            room: Condvar::new(),
            state: AtomicU8::new(PENDING),
            rate: AtomicU64::new(SAMPLE_RATE as u64),
            played: AtomicU64::new(0),
            last_took: AtomicU64::new(0),
            last_callback: AtomicU64::new(0),
            epoch: Instant::now(),
            start: AtomicU64::new(0f64.to_bits()),
            broken: AtomicBool::new(false),
            began: AtomicU64::new(0),
            stalled: AtomicBool::new(false),
        });
        let (tx, rx) = channel();
        let thread_shared = shared.clone();
        let spawned = std::thread::Builder::new().name("sound".into()).spawn(move || run(thread_shared, rx, backend));
        if spawned.is_err() {
            shared.state.store(FAILED, Ordering::Relaxed);
        }
        Sound { shared, tx }
    }

    /// Starts playing `project` from timeline time `t` (dropping whatever
    /// was queued).
    pub fn play(&self, project: Arc<Project>, t: f64) {
        {
            let mut q = self.shared.queue.lock().unwrap_or_else(|e| e.into_inner());
            q.session += 1;
            q.samples.clear();
            q.active = true;
            q.finished = false;
            self.shared.played.store(0, Ordering::Relaxed);
            self.shared.last_took.store(0, Ordering::Relaxed);
            self.shared.start.store(t.to_bits(), Ordering::Relaxed);
            self.shared.began.store(self.shared.epoch.elapsed().as_nanos() as u64, Ordering::Relaxed);
            self.shared.stalled.store(false, Ordering::Relaxed);
        }
        let _ = self.tx.send(Command::Play(project, t));
    }

    pub fn stop(&self) {
        {
            let mut q = self.shared.queue.lock().unwrap_or_else(|e| e.into_inner());
            q.session += 1;
            q.samples.clear();
            q.active = false;
        }
        let _ = self.tx.send(Command::Stop);
    }

    /// Timeline time of what is being heard, while playing with a working
    /// device. It waits (stays put) while the first sound is being mixed.
    pub fn position(&self) -> Option<f64> {
        let s = &self.shared;
        let now = s.epoch.elapsed().as_nanos() as u64;
        let heard = s.last_callback.load(Ordering::Relaxed).max(s.began.load(Ordering::Relaxed));
        if s.state.load(Ordering::Relaxed) != FAILED && now.saturating_sub(heard) > SILENCE.as_nanos() as u64 && !s.stalled.swap(true, Ordering::Relaxed) {
            log::warn!("the sound device takes no sound");
            // Silent until playback starts again, which opens it anew.
            s.queue.lock().unwrap_or_else(|e| e.into_inner()).active = false;
            if s.state.load(Ordering::Relaxed) == READY {
                s.broken.store(true, Ordering::Relaxed);
            }
        }
        if s.stalled.load(Ordering::Relaxed) {
            return None;
        }
        let start = f64::from_bits(s.start.load(Ordering::Relaxed));
        match s.state.load(Ordering::Relaxed) {
            // Opening the device: wait for it rather than run ahead.
            PENDING => return Some(start),
            READY if !s.broken.load(Ordering::Relaxed) => {}
            _ => return None,
        }
        let rate = s.rate.load(Ordering::Relaxed).max(1) as f64;
        let played = s.played.load(Ordering::Relaxed) as f64;
        let took = s.last_took.load(Ordering::Relaxed) as f64;
        // What the last callback handed over plays out until the next one:
        // move through it smoothly instead of jumping a buffer at a time.
        let since = now.saturating_sub(s.last_callback.load(Ordering::Relaxed)) as f64 / 1e9;
        Some(start + (played - took) / rate + since.min(took / rate))
    }
}

impl Drop for Sound {
    fn drop(&mut self) {
        let _ = self.tx.send(Command::Quit);
        self.shared.room.notify_all();
    }
}

/// Opens the default output device, preferring the mixer's own rate.
fn open(shared: &Arc<Shared>) -> Result<cpal::Stream, String> {
    let host = cpal::default_host();
    let device = host.default_output_device().ok_or("no sound output device")?;
    let default = device.default_output_config().map_err(|e| e.to_string())?;
    let preferred = device.supported_output_configs().ok().and_then(|configs| {
        configs
            .filter(|c| c.min_sample_rate() <= SAMPLE_RATE && SAMPLE_RATE <= c.max_sample_rate() && c.channels() >= 1)
            .max_by_key(|c| (c.sample_format() == default.sample_format(), c.channels() == 2))
            .map(|c| c.with_sample_rate(SAMPLE_RATE))
    });
    // The device's own format when the preferred one is refused.
    match preferred.filter(|p| *p != default).map(|p| open_with(&device, p, shared)) {
        Some(Ok(stream)) => Ok(stream),
        _ => open_with(&device, default, shared),
    }
}

fn open_with(device: &cpal::Device, config: cpal::SupportedStreamConfig, shared: &Arc<Shared>) -> Result<cpal::Stream, String> {
    let channels = config.channels() as usize;
    shared.rate.store(config.sample_rate() as u64, Ordering::Relaxed);
    let stream_config = config.config();
    let format = config.sample_format();
    fn build<T: cpal::SizedSample + cpal::FromSample<f32>>(
        device: &cpal::Device,
        config: cpal::StreamConfig,
        shared: &Arc<Shared>,
        channels: usize,
    ) -> Result<cpal::Stream, String> {
        let (fill, broken) = (shared.clone(), shared.clone());
        device
            .build_output_stream::<T, _, _>(
                config,
                move |out: &mut [T], _: &cpal::OutputCallbackInfo| fill.fill(out, channels),
                move |e: cpal::Error| {
                    log::warn!("sound output: {e}");
                    // Rerouting to another device and the odd glitch are fine.
                    use cpal::ErrorKind::{DeviceChanged, RealtimeDenied, Xrun};
                    if !matches!(e.kind(), DeviceChanged | RealtimeDenied | Xrun) {
                        broken.broken.store(true, Ordering::Relaxed);
                    }
                },
                None,
            )
            .map_err(|e| e.to_string())
    }
    let stream = match format {
        cpal::SampleFormat::F32 => build::<f32>(device, stream_config, shared, channels),
        cpal::SampleFormat::I16 => build::<i16>(device, stream_config, shared, channels),
        cpal::SampleFormat::U16 => build::<u16>(device, stream_config, shared, channels),
        cpal::SampleFormat::I32 => build::<i32>(device, stream_config, shared, channels),
        cpal::SampleFormat::F64 => build::<f64>(device, stream_config, shared, channels),
        other => Err(format!("unsupported sample format {other:?}")),
    }?;
    // Paused until something plays, so an idle editor does not keep the
    // sound device busy.
    let _ = stream.pause();
    Ok(stream)
}

/// Linear resampling from the mixer's rate to the device's.
struct Resample {
    /// Source frames per output frame.
    step: f64,
    pos: f64,
    prev: Option<[f32; 2]>,
}

impl Resample {
    fn new(rate: u64) -> Self {
        Resample { step: SAMPLE_RATE as f64 / rate.max(1) as f64, pos: 0.0, prev: None }
    }

    fn run(&mut self, input: &[f32], out: &mut Vec<f32>) {
        if (self.step - 1.0).abs() < 1e-9 {
            out.extend_from_slice(input);
            return;
        }
        let mut frames: Vec<[f32; 2]> = Vec::with_capacity(input.len() / CHANNELS + 1);
        frames.extend(self.prev);
        frames.extend(input.chunks_exact(CHANNELS).map(|c| [c[0], c[1]]));
        if frames.len() < 2 {
            self.prev = frames.last().copied();
            return;
        }
        while self.pos + 1.0 < frames.len() as f64 {
            let i = self.pos.floor() as usize;
            let f = (self.pos - i as f64) as f32;
            let (a, b) = (frames[i], frames[i + 1]);
            out.push(a[0] + (b[0] - a[0]) * f);
            out.push(a[1] + (b[1] - a[1]) * f);
            self.pos += self.step;
        }
        self.pos -= (frames.len() - 1) as f64;
        self.prev = frames.last().copied();
    }
}

/// The sound thread: owns the output stream and mixes ahead.
fn run(shared: Arc<Shared>, rx: Receiver<Command>, backend: Arc<dyn MediaBackend>) {
    let mut stream = match open(&shared) {
        Ok(stream) => {
            shared.state.store(READY, Ordering::Relaxed);
            stream
        }
        Err(e) => {
            log::warn!("no preview sound: {e}");
            shared.state.store(FAILED, Ordering::Relaxed);
            // Keep answering until the editor closes.
            while let Ok(cmd) = rx.recv() {
                if matches!(cmd, Command::Quit) {
                    break;
                }
            }
            return;
        }
    };
    let mut ahead = (AHEAD * shared.rate.load(Ordering::Relaxed) as f64) as usize * CHANNELS;
    let mut block = vec![0f32; BLOCK * CHANNELS];
    let mut out = Vec::with_capacity(BLOCK * CHANNELS * 2);
    // The mixer of the current session, the session's number and its resampler.
    let mut job: Option<(Mixer, u64, Resample)> = None;
    loop {
        let cmd = if job.is_none() {
            match rx.recv() {
                Ok(c) => Some(c),
                Err(_) => return,
            }
        } else {
            match rx.recv_timeout(Duration::ZERO) {
                Ok(c) => Some(c),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        };
        match cmd {
            Some(Command::Quit) => return,
            Some(Command::Stop) => {
                job = None;
                let _ = stream.pause();
            }
            Some(Command::Play(project, t)) => {
                // The device went away (unplugged headphones): try the
                // current default device again.
                if shared.broken.load(Ordering::Relaxed) {
                    if let Ok(fresh) = open(&shared) {
                        stream = fresh;
                        shared.broken.store(false, Ordering::Relaxed);
                    }
                }
                let rate = shared.rate.load(Ordering::Relaxed);
                ahead = (AHEAD * rate as f64) as usize * CHANNELS;
                let session = shared.queue.lock().unwrap_or_else(|e| e.into_inner()).session;
                job = Some((Mixer::new(&project, t), session, Resample::new(rate)));
                if let Err(e) = stream.play() {
                    log::warn!("sound output: {e}");
                    shared.broken.store(true, Ordering::Relaxed);
                }
            }
            None => {}
        }
        let Some((mixer, session, resample)) = job.as_mut() else { continue };
        {
            let q = shared.queue.lock().unwrap_or_else(|e| e.into_inner());
            if q.session != *session {
                // A newer request is on its way.
                continue;
            }
            if q.samples.len() >= ahead {
                let _ = shared.room.wait_timeout(q, Duration::from_millis(20));
                continue;
            }
        }
        let n = mixer.mix(backend.as_ref(), &mut block);
        out.clear();
        resample.run(&block[..n], &mut out);
        let mut q = shared.queue.lock().unwrap_or_else(|e| e.into_inner());
        if q.session == *session {
            q.samples.extend(out.iter().copied());
            if n < block.len() {
                q.finished = true;
            }
        }
        drop(q);
        if n < block.len() {
            job = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use editor_core::{Orientation, Resolution, Settings};

    #[test]
    fn goes_on_without_a_dead_device() {
        // Five seconds in, with a device that is open.
        let shared = Arc::new(Shared {
            queue: Mutex::new(Queue::default()),
            room: Condvar::new(),
            state: AtomicU8::new(READY),
            rate: AtomicU64::new(48_000),
            played: AtomicU64::new(0),
            last_took: AtomicU64::new(0),
            last_callback: AtomicU64::new(0),
            epoch: Instant::now().checked_sub(Duration::from_secs(5)).unwrap(),
            start: AtomicU64::new(0),
            broken: AtomicBool::new(false),
            began: AtomicU64::new(0),
            stalled: AtomicBool::new(false),
        });
        let (tx, _rx) = channel();
        let sound = Sound { shared: shared.clone(), tx };
        let project = Arc::new(Project::new("t", Settings::new(Resolution::K1, Orientation::Portrait)));
        // It waits for the device at first.
        sound.play(project.clone(), 2.0);
        assert_eq!(sound.position(), Some(2.0));
        // Then nothing was taken for a long time.
        shared.began.store(0, Ordering::Relaxed);
        assert_eq!(sound.position(), None);
        assert!(shared.broken.load(Ordering::Relaxed));
        // A late sign of life does not pull the picture back.
        shared.fill(&mut [0f32; 64], 2);
        assert_eq!(sound.position(), None);
        // Starting again tries the device again.
        sound.play(project, 3.0);
        shared.broken.store(false, Ordering::Relaxed);
        assert_eq!(sound.position(), Some(3.0));
    }

    #[test]
    fn resampling_keeps_length_and_shape() {
        // One second of a slow ramp at 48 kHz, in odd-sized blocks.
        let input: Vec<f32> = (0..48_000).flat_map(|i| [i as f32 / 48_000.0, -(i as f32) / 48_000.0]).collect();
        let mut r = Resample::new(44_100);
        let mut out = Vec::new();
        for chunk in input.chunks(2 * 999) {
            r.run(chunk, &mut out);
        }
        let frames = out.len() / 2;
        assert!((frames as i64 - 44_100).abs() <= 2, "{frames}");
        // Still a ramp: the middle frame is about halfway.
        let mid = out[(frames / 2) * 2];
        assert!((mid - 0.5).abs() < 0.01, "{mid}");
        assert!(out.windows(2).step_by(2).all(|w| w[1] <= 0.0));
        // Same rate: passed through untouched.
        let mut same = Resample::new(48_000);
        let mut out = Vec::new();
        same.run(&input[..10], &mut out);
        assert_eq!(out, input[..10]);
    }
}
