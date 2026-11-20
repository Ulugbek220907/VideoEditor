//! Renders a whole project to a video file.

use crate::audio::Mixer;
use crate::compose::Compositor;
use crate::frames::ClipFrames;
use crate::media::{EncodeParams, Frame, MediaBackend, Result, CHANNELS};
use crate::model::Project;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub const CANCELLED: &str = "Export cancelled";

/// Share of the progress bar given to the (fast) audio pass.
const AUDIO_SHARE: f32 = 0.05;

/// Exports `project` to `output` as MP4. `tmp_dir` must be writable; it
/// briefly holds the mixed audio. `progress` receives values from 0 to 1.
/// Setting `cancel` aborts the export and removes the partial file.
pub fn export(
    project: &Project,
    backend: &Arc<dyn MediaBackend>,
    output: &Path,
    tmp_dir: &Path,
    progress: &dyn Fn(f32),
    cancel: &AtomicBool,
) -> Result<()> {
    if project.total_frames() == 0 {
        return Err("The project is empty".into());
    }
    let pcm = tmp_dir.join(format!("export-audio-{}.pcm", std::process::id()));
    let result = run(project, backend, output, &pcm, progress, cancel);
    let _ = std::fs::remove_file(&pcm);
    if result.is_err() {
        let _ = std::fs::remove_file(output);
    }
    result
}

fn run(
    project: &Project,
    backend: &Arc<dyn MediaBackend>,
    output: &Path,
    pcm: &Path,
    progress: &dyn Fn(f32),
    cancel: &AtomicBool,
) -> Result<()> {
    let check = || if cancel.load(Ordering::Relaxed) { Err(CANCELLED.to_string()) } else { Ok(()) };
    let io = |e: std::io::Error| format!("Could not write temporary audio: {e}");

    // Pass 1: mix all audio to a raw PCM file.
    let mut mixer = Mixer::new(project, 0.0);
    let total_audio = mixer.total_frames().max(1);
    let mut file = std::io::BufWriter::new(std::fs::File::create(pcm).map_err(io)?);
    let mut block = vec![0f32; 4800 * CHANNELS];
    let mut done = 0u64;
    loop {
        check()?;
        let n = mixer.mix(backend.as_ref(), &mut block);
        if n == 0 {
            break;
        }
        for s in &block[..n] {
            file.write_all(&s.to_le_bytes()).map_err(io)?;
        }
        done += (n / CHANNELS) as u64;
        progress(AUDIO_SHARE * done as f32 / total_audio as f32);
    }
    file.flush().map_err(io)?;
    drop(file);
    if let Some(e) = mixer.error.take() {
        return Err(e);
    }

    // Pass 2: composite and encode every frame.
    let (width, height) = project.settings.size();
    let fps = project.settings.fps;
    let mut encoder = backend.create_encoder(&EncodeParams { output, width, height, fps, audio_pcm: Some(pcm) })?;
    let mut frames = ClipFrames::new(backend.clone(), width.max(height), width.max(height), fps);
    let mut compositor = Compositor::new();
    let mut out = Frame::new(width, height);
    let total = project.total_frames();
    for n in 0..total {
        check()?;
        let t = n as f64 / fps as f64;
        compositor.render(project, t, &mut frames, &mut out);
        frames.end_frame();
        frames.prefetch_upcoming(project, t, 1.0);
        if let Some(e) = frames.error.take() {
            return Err(e);
        }
        encoder.write_frame(&out)?;
        progress(AUDIO_SHARE + (1.0 - AUDIO_SHARE) * (n + 1) as f32 / total as f32);
    }
    encoder.finish()
}
