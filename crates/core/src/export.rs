//! Renders a whole project to a video file, or its sound to an audio file.

use crate::audio::Mixer;
use crate::compose::Compositor;
use crate::frames::ClipFrames;
use crate::media::{EncodeParams, Frame, MediaBackend, Result, CHANNELS, SAMPLE_RATE};
use crate::model::Project;
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub const CANCELLED: &str = "Export cancelled";

/// Share of the progress bar given to the (fast) audio pass of a video.
const AUDIO_SHARE: f32 = 0.05;

/// How much detail the video encoder keeps (and how big the file gets).
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Quality {
    Low,
    Standard,
    High,
    Best,
}

impl Quality {
    pub const ALL: [Quality; 4] = [Quality::Low, Quality::Standard, Quality::High, Quality::Best];

    pub fn label(self) -> &'static str {
        match self {
            Quality::Low => "Smaller file",
            Quality::Standard => "Standard",
            Quality::High => "High",
            Quality::Best => "Best",
        }
    }

    /// x264's constant rate factor (lower keeps more).
    pub fn crf(self) -> u8 {
        match self {
            Quality::Low => 28,
            Quality::Standard => 23,
            Quality::High => 20,
            Quality::Best => 17,
        }
    }

    /// Bits per pixel and frame: the bit rate hardware encoders are asked
    /// for, and the basis of size estimates.
    pub fn bits_per_pixel(self) -> f64 {
        match self {
            Quality::Low => 0.06,
            Quality::Standard => 0.10,
            Quality::High => 0.15,
            Quality::Best => 0.24,
        }
    }
}

/// What a video export makes.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct VideoSettings {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub quality: Quality,
    /// Include the sound.
    pub audio: bool,
}

/// Bit rate of exported AAC sound.
pub const AUDIO_BITRATE: u32 = 192_000;

impl VideoSettings {
    /// The project's own size and frame rate.
    pub fn of(project: &Project) -> Self {
        let (width, height) = project.settings.size();
        VideoSettings { width, height, fps: project.settings.fps, quality: Quality::High, audio: true }
    }

    /// The project's shape with a short side of `short` pixels.
    pub fn sized(project: &Project, short: u32) -> (u32, u32) {
        let (w, h) = project.settings.size();
        let scale = short as f64 / w.min(h) as f64;
        let even = |v: u32| ((v as f64 * scale).round() as u32 / 2 * 2).max(2);
        (even(w), even(h))
    }

    /// Video bit rate, bits per second.
    pub fn bitrate(&self) -> u32 {
        (self.width as f64 * self.height as f64 * self.fps as f64 * self.quality.bits_per_pixel()).min(u32::MAX as f64) as u32
    }

    /// Roughly how big a video `seconds` long will be.
    pub fn estimated_bytes(&self, seconds: f64) -> u64 {
        let audio = if self.audio { AUDIO_BITRATE as f64 } else { 0.0 };
        ((self.bitrate() as f64 + audio) * seconds / 8.0) as u64
    }
}

/// Sound only exports.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum AudioFormat {
    /// AAC in an MPEG-4 file: small, plays everywhere.
    M4a,
    /// Uncompressed 16 bit PCM.
    Wav,
}

impl AudioFormat {
    pub fn extension(self) -> &'static str {
        match self {
            AudioFormat::M4a => "m4a",
            AudioFormat::Wav => "wav",
        }
    }

    pub fn estimated_bytes(self, seconds: f64) -> u64 {
        match self {
            AudioFormat::M4a => (AUDIO_BITRATE as f64 * seconds / 8.0) as u64,
            AudioFormat::Wav => (seconds * SAMPLE_RATE as f64) as u64 * CHANNELS as u64 * 2 + 44,
        }
    }
}

/// Exports `project` to `output` as an MP4 at its own size and frame rate.
/// `tmp_dir` must be writable; it briefly holds the mixed audio. `progress`
/// receives values from 0 to 1. Setting `cancel` aborts the export and
/// removes the partial file.
pub fn export(
    project: &Project,
    backend: &Arc<dyn MediaBackend>,
    output: &Path,
    tmp_dir: &Path,
    progress: &dyn Fn(f32),
    cancel: &AtomicBool,
) -> Result<()> {
    export_video(project, backend, output, tmp_dir, &VideoSettings::of(project), progress, cancel)
}

/// Exports `project` as an MP4 made the way `settings` say.
pub fn export_video(
    project: &Project,
    backend: &Arc<dyn MediaBackend>,
    output: &Path,
    tmp_dir: &Path,
    settings: &VideoSettings,
    progress: &dyn Fn(f32),
    cancel: &AtomicBool,
) -> Result<()> {
    if project.duration() <= 0.0 {
        return Err("The project is empty".into());
    }
    let pcm = tmp_dir.join(format!("export-audio-{}.pcm", std::process::id()));
    let result = run_video(project, backend, output, &pcm, settings, progress, cancel);
    let _ = std::fs::remove_file(&pcm);
    if result.is_err() {
        let _ = std::fs::remove_file(output);
    }
    result
}

/// Exports only the sound of `project`.
pub fn export_audio(
    project: &Project,
    backend: &Arc<dyn MediaBackend>,
    output: &Path,
    tmp_dir: &Path,
    format: AudioFormat,
    progress: &dyn Fn(f32),
    cancel: &AtomicBool,
) -> Result<()> {
    if project.duration() <= 0.0 {
        return Err("The project is empty".into());
    }
    let pcm = tmp_dir.join(format!("export-sound-{}.pcm", std::process::id()));
    let result = (|| {
        let share = if format == AudioFormat::Wav { 1.0 } else { 0.9 };
        mix_to_file(project, backend, &pcm, &|p| progress(p * share), cancel)?;
        match format {
            AudioFormat::Wav => write_wav(&pcm, output),
            AudioFormat::M4a => backend.encode_audio(&pcm, output),
        }?;
        progress(1.0);
        Ok(())
    })();
    let _ = std::fs::remove_file(&pcm);
    if result.is_err() {
        let _ = std::fs::remove_file(output);
    }
    result
}

fn check(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Relaxed) {
        Err(CANCELLED.to_string())
    } else {
        Ok(())
    }
}

/// Mixes all of the project's sound into a raw PCM file.
fn mix_to_file(project: &Project, backend: &Arc<dyn MediaBackend>, pcm: &Path, progress: &dyn Fn(f32), cancel: &AtomicBool) -> Result<()> {
    let io = |e: std::io::Error| format!("Could not write temporary audio: {e}");
    let mut mixer = Mixer::new(project, 0.0);
    let total = mixer.total_frames().max(1);
    let mut file = std::io::BufWriter::new(std::fs::File::create(pcm).map_err(io)?);
    let mut block = vec![0f32; 4800 * CHANNELS];
    let mut done = 0u64;
    loop {
        check(cancel)?;
        let n = mixer.mix(backend.as_ref(), &mut block);
        if n == 0 {
            break;
        }
        for s in &block[..n] {
            file.write_all(&s.to_le_bytes()).map_err(io)?;
        }
        done += (n / CHANNELS) as u64;
        progress(done as f32 / total as f32);
    }
    file.flush().map_err(io)?;
    match mixer.error.take() {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

/// Turns a raw `f32` PCM file into a 16 bit WAV file.
pub fn write_wav(pcm: &Path, output: &Path) -> Result<()> {
    let io = |e: std::io::Error| format!("Could not write {}: {e}", output.display());
    let samples = std::fs::metadata(pcm).map_err(io)?.len() / 4;
    let data_len = (samples * 2).min(u32::MAX as u64 - 44) as u32;
    let mut out = std::io::BufWriter::new(std::fs::File::create(output).map_err(io)?);
    let rate = SAMPLE_RATE;
    let block = CHANNELS as u16 * 2;
    let mut header = Vec::with_capacity(44);
    header.extend(b"RIFF");
    header.extend((36 + data_len).to_le_bytes());
    header.extend(b"WAVEfmt ");
    header.extend(16u32.to_le_bytes());
    header.extend(1u16.to_le_bytes());
    header.extend((CHANNELS as u16).to_le_bytes());
    header.extend(rate.to_le_bytes());
    header.extend((rate * block as u32).to_le_bytes());
    header.extend(block.to_le_bytes());
    header.extend(16u16.to_le_bytes());
    header.extend(b"data");
    header.extend(data_len.to_le_bytes());
    out.write_all(&header).map_err(io)?;
    let mut input = std::io::BufReader::new(std::fs::File::open(pcm).map_err(io)?);
    let mut buf = [0u8; 4];
    while input.read_exact(&mut buf).is_ok() {
        let v = (f32::from_le_bytes(buf).clamp(-1.0, 1.0) * 32767.0).round() as i16;
        out.write_all(&v.to_le_bytes()).map_err(io)?;
    }
    out.flush().map_err(io)
}

#[allow(clippy::too_many_arguments)]
fn run_video(
    project: &Project,
    backend: &Arc<dyn MediaBackend>,
    output: &Path,
    pcm: &Path,
    settings: &VideoSettings,
    progress: &dyn Fn(f32),
    cancel: &AtomicBool,
) -> Result<()> {
    // Pass 1: mix all audio to a raw PCM file.
    let share = if settings.audio { AUDIO_SHARE } else { 0.0 };
    if settings.audio {
        mix_to_file(project, backend, pcm, &|p| progress(share * p), cancel)?;
    }

    // Pass 2: composite and encode every frame.
    let (width, height, fps) = (settings.width.max(2) / 2 * 2, settings.height.max(2) / 2 * 2, settings.fps.max(1));
    let params = EncodeParams { output, width, height, fps, audio_pcm: settings.audio.then_some(pcm), quality: settings.quality };
    let mut encoder = backend.create_encoder(&params)?;
    let mut frames = ClipFrames::new(backend.clone(), width.max(height), width.max(height), fps);
    // The next picture is decoded while this one is drawn and written.
    frames.read_ahead = Some(0);
    frames.fine = true;
    let mut compositor = Compositor::new();
    let mut out = Frame::new(width, height);
    let total = ((project.duration() * fps as f64).round() as u64).max(1);
    for n in 0..total {
        check(cancel)?;
        let t = n as f64 / fps as f64;
        compositor.render(project, t, &mut frames, &mut out);
        frames.end_frame();
        frames.prefetch_upcoming(project, t, 1.0);
        if let Some(e) = frames.error.take() {
            return Err(e);
        }
        encoder.write_frame(&out)?;
        progress(share + (1.0 - share) * (n + 1) as f32 / total as f32);
    }
    encoder.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Orientation, Resolution, Settings};

    #[test]
    fn settings_sizes_and_estimates() {
        let p = Project::new("t", Settings::new(Resolution::K2, Orientation::Portrait));
        let s = VideoSettings::of(&p);
        assert_eq!((s.width, s.height, s.fps), (1440, 2560, 30));
        assert_eq!(VideoSettings::sized(&p, 720), (720, 1280));
        assert_eq!(VideoSettings::sized(&p, 2160), (2160, 3840));
        // 1080p30 at "High": about 9 Mbit/s, so a minute is ~70 MB.
        let hd = VideoSettings { width: 1920, height: 1080, fps: 30, quality: Quality::High, audio: true };
        let mb = hd.estimated_bytes(60.0) as f64 / 1e6;
        assert!((60.0..80.0).contains(&mb), "{mb}");
        assert!(VideoSettings { quality: Quality::Low, ..hd }.estimated_bytes(60.0) < hd.estimated_bytes(60.0));
        assert!(Quality::Best.crf() < Quality::Low.crf());
        assert_eq!(AudioFormat::Wav.estimated_bytes(1.0), 192_044);
    }

    #[test]
    fn wav_files_are_valid() {
        let dir = std::env::temp_dir();
        let pcm = dir.join(format!("wav-test-{}.pcm", std::process::id()));
        let wav = dir.join(format!("wav-test-{}.wav", std::process::id()));
        let samples: Vec<u8> = [0.5f32, -0.5, 1.5, -1.0].iter().flat_map(|v| v.to_le_bytes()).collect();
        std::fs::write(&pcm, samples).unwrap();
        write_wav(&pcm, &wav).unwrap();
        let data = std::fs::read(&wav).unwrap();
        assert_eq!(&data[..4], b"RIFF");
        assert_eq!(&data[8..16], b"WAVEfmt ");
        assert_eq!(u32::from_le_bytes(data[40..44].try_into().unwrap()), 8);
        assert_eq!(data.len(), 52);
        let first = i16::from_le_bytes([data[44], data[45]]);
        let clipped = i16::from_le_bytes([data[48], data[49]]);
        assert_eq!((first, clipped), (16384, 32767));
        std::fs::remove_file(pcm).unwrap();
        std::fs::remove_file(wav).unwrap();
    }
}
