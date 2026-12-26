//! Recording a voice through the microphone into a WAV file.
//!
//! One thread owns the input stream and writes what comes in to the file;
//! the counted samples also tell exactly how long the recording runs, which
//! keeps the picture in step with it.

use crate::lang::tf;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

#[derive(Default)]
struct Shared {
    /// Mono, not written yet.
    samples: Mutex<Vec<f32>>,
    /// Samples heard so far, and how many come in a second.
    heard: AtomicU64,
    rate: AtomicU64,
    /// How loud it is now, 0..1 (as f32 bits).
    level: AtomicU32,
    stop: AtomicBool,
    error: Mutex<Option<String>>,
    end: Mutex<End>,
    ended: Condvar,
}

/// How a recording ended.
#[derive(Default)]
enum End {
    #[default]
    Open,
    Done(Result<Take, String>),
    /// Nobody waits for it any more; its file goes.
    GivenUp,
}

impl Shared {
    fn take<T: cpal::Sample>(&self, input: &[T], channels: usize)
    where
        f32: cpal::FromSample<T>,
    {
        let channels = channels.max(1);
        let mut peak = 0f32;
        {
            let mut samples = self.samples.lock().unwrap_or_else(|e| e.into_inner());
            for frame in input.chunks_exact(channels) {
                let sum: f32 = frame.iter().map(|&s| <f32 as cpal::FromSample<T>>::from_sample_(s)).sum();
                let s = sum / channels as f32;
                peak = peak.max(s.abs());
                samples.push(s);
            }
        }
        // Up at once, down slowly, like the meters people know.
        let before = f32::from_bits(self.level.load(Ordering::Relaxed));
        self.level.store(peak.max(before * 0.85).min(1.0).to_bits(), Ordering::Relaxed);
        self.heard.fetch_add((input.len() / channels) as u64, Ordering::Relaxed);
    }
}

/// A recording that is running.
pub struct Recorder {
    shared: Arc<Shared>,
    file: PathBuf,
}

/// A finished recording.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Take {
    pub seconds: f64,
    /// The loudest moment, 0..1.
    pub peak: f32,
}

impl Recorder {
    /// Starts recording into `file`.
    pub fn start(file: PathBuf) -> Result<Self, String> {
        Self::start_with(file, open)
    }

    fn start_with<S: 'static>(file: PathBuf, open: impl FnOnce(&Arc<Shared>) -> Result<S, String> + Send + 'static) -> Result<Self, String> {
        if let Some(folder) = file.parent() {
            std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
        }
        let shared = Arc::new(Shared::default());
        let (own, path) = (shared.clone(), file.clone());
        std::thread::Builder::new().name("microphone".into()).spawn(move || run(&own, &path, open)).map_err(|e| e.to_string())?;
        Ok(Recorder { shared, file })
    }

    /// Seconds recorded so far; 0 until the microphone has started.
    pub fn seconds(&self) -> f64 {
        self.shared.heard.load(Ordering::Relaxed) as f64 / self.shared.rate.load(Ordering::Relaxed).max(1) as f64
    }

    pub fn level(&self) -> f32 {
        f32::from_bits(self.shared.level.load(Ordering::Relaxed))
    }

    /// Why the recording cannot go on, if so.
    pub fn error(&self) -> Option<String> {
        self.shared.error.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Ends the recording. A microphone that has not even started is not
    /// waited for: the system may take as long as it likes to open one, while
    /// it asks for permission say, and the app would stand still.
    pub fn finish(self) -> Result<(PathBuf, Take), String> {
        self.shared.stop.store(true, Ordering::Relaxed);
        let running = self.shared.heard.load(Ordering::Relaxed) > 0;
        let patience = Duration::from_secs(if running { 5 } else { 0 });
        let end = self.shared.end.lock().unwrap_or_else(|e| e.into_inner());
        let (mut end, _) = self.shared.ended.wait_timeout_while(end, patience, |e| matches!(e, End::Open)).unwrap_or_else(|e| e.into_inner());
        let take = match std::mem::replace(&mut *end, End::GivenUp) {
            End::Done(result) => result?,
            _ if running => return Err("The recording failed".into()),
            _ => Take { seconds: 0.0, peak: 0.0 },
        };
        Ok((self.file.clone(), take))
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        let mut end = self.shared.end.lock().unwrap_or_else(|e| e.into_inner());
        if matches!(*end, End::Open) {
            *end = End::GivenUp;
        }
    }
}

fn open(shared: &Arc<Shared>) -> Result<cpal::Stream, String> {
    let device = cpal::default_host().default_input_device().ok_or("No microphone found")?;
    let config = device.default_input_config().map_err(|e| tf!("The microphone can't be used: {e}", e = e))?;
    let channels = config.channels() as usize;
    shared.rate.store(config.sample_rate() as u64, Ordering::Relaxed);
    fn build<T: cpal::SizedSample>(device: &cpal::Device, config: cpal::StreamConfig, shared: &Arc<Shared>, channels: usize) -> Result<cpal::Stream, String>
    where
        f32: cpal::FromSample<T>,
    {
        let (take, broken) = (shared.clone(), shared.clone());
        device
            .build_input_stream::<T, _, _>(
                config,
                move |input: &[T], _: &cpal::InputCallbackInfo| take.take(input, channels),
                move |e: cpal::Error| {
                    log::warn!("microphone: {e}");
                    use cpal::ErrorKind::{DeviceChanged, RealtimeDenied, Xrun};
                    if !matches!(e.kind(), DeviceChanged | RealtimeDenied | Xrun) {
                        *broken.error.lock().unwrap_or_else(|e| e.into_inner()) = Some(tf!("The microphone stopped: {e}", e = e));
                    }
                },
                None,
            )
            .map_err(|e| tf!("The microphone can't be used: {e}", e = e))
    }
    let format = config.sample_format();
    let config = config.config();
    let stream = match format {
        cpal::SampleFormat::F32 => build::<f32>(&device, config, shared, channels),
        cpal::SampleFormat::I16 => build::<i16>(&device, config, shared, channels),
        cpal::SampleFormat::U16 => build::<u16>(&device, config, shared, channels),
        cpal::SampleFormat::I32 => build::<i32>(&device, config, shared, channels),
        other => Err(format!("The microphone's format {other:?} is not supported")),
    }?;
    stream.play().map_err(|e| tf!("The microphone can't be used: {e}", e = e))?;
    Ok(stream)
}

/// The microphone's thread: owns the stream and writes the file.
fn run<S>(shared: &Arc<Shared>, path: &Path, open: impl FnOnce(&Arc<Shared>) -> Result<S, String>) {
    let stream = open(shared);
    let result = match &stream {
        Ok(_) => write(shared, path),
        Err(e) => Err(e.clone()),
    };
    if let Err(e) = &result {
        *shared.error.lock().unwrap_or_else(|e| e.into_inner()) = Some(e.clone());
    }
    let mut end = shared.end.lock().unwrap_or_else(|e| e.into_inner());
    if matches!(*end, End::GivenUp) {
        let _ = std::fs::remove_file(path);
    } else {
        *end = End::Done(result);
    }
    drop(end);
    shared.ended.notify_all();
    // The stream is closed last: that may take its time, too.
}

/// Writes what is heard to the file until the recording is stopped.
fn write(shared: &Shared, path: &Path) -> Result<Take, String> {
    if shared.stop.load(Ordering::Relaxed) {
        return Ok(Take { seconds: 0.0, peak: 0.0 });
    }
    let disk = |e: std::io::Error| format!("The recording can't be saved: {e}");
    let mut wav = Wav::create(path, shared.rate.load(Ordering::Relaxed) as u32).map_err(disk)?;
    loop {
        let last = shared.stop.load(Ordering::Relaxed);
        let samples = std::mem::take(&mut *shared.samples.lock().unwrap_or_else(|e| e.into_inner()));
        wav.write(&samples).map_err(disk)?;
        if last {
            break;
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    wav.finish().map_err(disk)
}

/// Writes 16 bit mono WAV.
struct Wav {
    out: std::io::BufWriter<std::fs::File>,
    rate: u32,
    samples: u32,
    peak: f32,
}

impl Wav {
    fn create(path: &Path, rate: u32) -> std::io::Result<Self> {
        let mut out = std::io::BufWriter::new(std::fs::File::create(path)?);
        out.write_all(&Self::header(rate, 0))?;
        Ok(Wav { out, rate, samples: 0, peak: 0.0 })
    }

    fn header(rate: u32, samples: u32) -> [u8; 44] {
        let bytes = samples.saturating_mul(2);
        let mut h = [0; 44];
        h[..4].copy_from_slice(b"RIFF");
        h[4..8].copy_from_slice(&bytes.saturating_add(36).to_le_bytes());
        h[8..16].copy_from_slice(b"WAVEfmt ");
        h[16..20].copy_from_slice(&16u32.to_le_bytes());
        h[20..22].copy_from_slice(&1u16.to_le_bytes());
        h[22..24].copy_from_slice(&1u16.to_le_bytes());
        h[24..28].copy_from_slice(&rate.to_le_bytes());
        h[28..32].copy_from_slice(&(rate * 2).to_le_bytes());
        h[32..34].copy_from_slice(&2u16.to_le_bytes());
        h[34..36].copy_from_slice(&16u16.to_le_bytes());
        h[36..40].copy_from_slice(b"data");
        h[40..].copy_from_slice(&bytes.to_le_bytes());
        h
    }

    fn write(&mut self, samples: &[f32]) -> std::io::Result<()> {
        for s in samples {
            self.peak = self.peak.max(s.abs());
            self.out.write_all(&((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes())?;
        }
        self.samples += samples.len() as u32;
        Ok(())
    }

    fn finish(mut self) -> std::io::Result<Take> {
        self.out.seek(SeekFrom::Start(0))?;
        self.out.write_all(&Self::header(self.rate, self.samples))?;
        self.out.flush()?;
        Ok(Take { seconds: self.samples as f64 / self.rate.max(1) as f64, peak: self.peak.min(1.0) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wav_files_say_how_long_they_are() {
        let path = std::env::temp_dir().join(format!("record-test-{}.wav", std::process::id()));
        let mut wav = Wav::create(&path, 8000).unwrap();
        wav.write(&[0.0; 4000]).unwrap();
        wav.write(&[-0.5; 4000]).unwrap();
        assert_eq!(wav.finish().unwrap(), Take { seconds: 1.0, peak: 0.5 });
        let data = std::fs::read(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(data.len(), 44 + 16000);
        assert_eq!(&data[40..44], 16000u32.to_le_bytes());
        assert_eq!(&data[44 + 15998..], (-16383i16).to_le_bytes());
    }

    /// A system may never answer when a microphone is opened. The app goes on
    /// at once, and nothing is left behind when it does answer.
    #[test]
    fn a_microphone_that_does_not_answer_is_not_waited_for() {
        let file = std::env::temp_dir().join(format!("record-silent-{}.wav", std::process::id()));
        let (answer, wait) = std::sync::mpsc::channel::<()>();
        let (closed, over) = std::sync::mpsc::channel::<()>();
        let recorder = Recorder::start_with(file.clone(), move |_| {
            let _ = wait.recv();
            Ok(closed)
        })
        .unwrap();
        let began = std::time::Instant::now();
        let (_, take) = recorder.finish().unwrap();
        assert!(began.elapsed() < Duration::from_millis(500), "{:?}", began.elapsed());
        assert_eq!(take.seconds, 0.0);
        answer.send(()).unwrap();
        // The stream goes last.
        assert!(over.recv_timeout(Duration::from_secs(20)) == Err(std::sync::mpsc::RecvTimeoutError::Disconnected));
        assert!(!file.exists());
    }

    #[test]
    fn what_was_said_is_kept() {
        let file = std::env::temp_dir().join(format!("record-said-{}.wav", std::process::id()));
        let recorder = Recorder::start_with(file.clone(), |shared| {
            shared.rate.store(8000, Ordering::Relaxed);
            shared.take(&[0.25f32; 4000], 1);
            Ok(())
        })
        .unwrap();
        while recorder.seconds() == 0.0 {
            std::thread::sleep(Duration::from_millis(1));
        }
        let (path, take) = recorder.finish().unwrap();
        assert_eq!((path, take), (file.clone(), Take { seconds: 0.5, peak: 0.25 }));
        assert_eq!(std::fs::read(&file).unwrap().len(), 44 + 8000);
        std::fs::remove_file(&file).unwrap();
        let broken = Recorder::start_with(file.clone(), |_| Err::<(), _>("no microphone".into())).unwrap();
        while broken.error().is_none() {
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn several_channels_become_one() {
        let shared = Shared::default();
        shared.take(&[0.5f32, 0.1, -0.2, -0.4], 2);
        let samples = shared.samples.lock().unwrap().clone();
        assert!((samples[0] - 0.3).abs() < 1e-6 && (samples[1] + 0.3).abs() < 1e-6);
        assert_eq!(shared.heard.load(Ordering::Relaxed), 2);
    }
}
