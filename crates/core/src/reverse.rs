//! Plays part of a video backwards. Decoders only run forwards, so the part
//! is written to a file of its own, last picture first; after that it plays
//! as smoothly as any other video.

use crate::export::{Quality, CANCELLED};
use crate::media::{EncodeParams, Frame, MediaBackend, Result, CHANNELS, SAMPLE_RATE};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

/// Pictures held in memory at once, in bytes. More of them means less going
/// back and forth in the file.
const HOLD: usize = 140 << 20;
const FRAME_BYTES: usize = CHANNELS * 4;

/// The part to turn around, and how to write it.
pub struct Part<'a> {
    pub path: &'a Path,
    /// Source seconds.
    pub from: f64,
    pub to: f64,
    pub fps: u32,
    /// The longest side of the pictures, in pixels.
    pub max_side: u32,
    pub audio: bool,
}

/// Writes `part` backwards to `output`, an MP4. Returns its length in
/// seconds. `progress` receives values from 0 to 1.
pub fn reverse(part: &Part, backend: &dyn MediaBackend, output: &Path, tmp_dir: &Path, progress: &dyn Fn(f32), cancel: &AtomicBool) -> Result<f64> {
    let (ahead, back) = (tmp_dir.join(format!("ahead-{}.pcm", std::process::id())), tmp_dir.join(format!("back-{}.pcm", std::process::id())));
    let result = (|| {
        let audio = part.audio && turn_sound(part, backend, &ahead, &back, cancel)?;
        write_pictures(part, backend, output, audio.then_some(back.as_path()), progress, cancel)
    })();
    let _ = std::fs::remove_file(&ahead);
    let _ = std::fs::remove_file(&back);
    if result.is_err() {
        let _ = std::fs::remove_file(output);
    }
    result
}

fn check(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Relaxed) {
        return Err(CANCELLED.into());
    }
    Ok(())
}

/// Writes the sound of the part backwards to `back`; false when it has none
/// that can be read.
fn turn_sound(part: &Part, backend: &dyn MediaBackend, ahead: &Path, back: &Path, cancel: &AtomicBool) -> Result<bool> {
    let io = |e: std::io::Error| format!("Could not write the sound: {e}");
    let Ok(mut reader) = backend.open_audio(part.path, part.from) else { return Ok(false) };
    let frames = ((part.to - part.from) * SAMPLE_RATE as f64).round() as usize;
    let mut file = std::io::BufWriter::new(std::fs::File::options().read(true).write(true).create(true).truncate(true).open(ahead).map_err(io)?);
    let mut block = vec![0f32; 9600 * CHANNELS];
    let mut left = frames;
    while left > 0 {
        check(cancel)?;
        let want = left.min(9600);
        let n = reader.read(&mut block[..want * CHANNELS]);
        // Silence where the sound ends before the picture.
        block[n..want * CHANNELS].fill(0.0);
        for s in &block[..want * CHANNELS] {
            file.write_all(&s.to_le_bytes()).map_err(io)?;
        }
        left -= want;
    }
    let mut file = file.into_inner().map_err(|e| io(e.into_error()))?;
    let mut out = std::io::BufWriter::new(std::fs::File::create(back).map_err(io)?);
    let mut bytes = vec![0u8; 9600 * FRAME_BYTES];
    let mut end = frames;
    while end > 0 {
        check(cancel)?;
        let n = end.min(9600);
        end -= n;
        file.seek(SeekFrom::Start((end * FRAME_BYTES) as u64)).map_err(io)?;
        file.read_exact(&mut bytes[..n * FRAME_BYTES]).map_err(io)?;
        for frame in bytes[..n * FRAME_BYTES].chunks_exact(FRAME_BYTES).rev() {
            out.write_all(frame).map_err(io)?;
        }
    }
    out.flush().map_err(io)?;
    Ok(true)
}

fn write_pictures(part: &Part, backend: &dyn MediaBackend, output: &Path, pcm: Option<&Path>, progress: &dyn Fn(f32), cancel: &AtomicBool) -> Result<f64> {
    let step = 1.0 / part.fps as f64;
    let total = ((part.to - part.from) * part.fps as f64).round().max(1.0) as usize;
    let mut encoder = None;
    let mut size = (0, 0);
    let mut hold = 8usize;
    let mut left = total;
    while left > 0 {
        check(cancel)?;
        let n = left.min(hold);
        // The middle of each picture's time, so rounding never picks the one
        // before or after it.
        let first = part.from + (left - n) as f64 * step + step / 2.0;
        let mut reader = backend.open_video(part.path, first, step, part.max_side, part.max_side)?;
        let mut held: Vec<Frame> = Vec::with_capacity(n);
        while held.len() < n {
            check(cancel)?;
            match reader.next_frame() {
                Some(f) => held.push(even(f)),
                // The video ends before its sound: its last picture stays.
                None => match held.last().cloned() {
                    Some(f) => held.push(f),
                    None => break,
                },
            }
        }
        drop(reader);
        if held.is_empty() {
            if left == total && left > n {
                // Nothing at the very end of the file: start a little earlier.
                left -= n;
                continue;
            }
            return Err(format!("{}: no picture", crate::media::display_name(part.path)));
        }
        if encoder.is_none() {
            size = (held[0].width, held[0].height);
            hold = (HOLD / (size.0 as usize * size.1 as usize * 4).max(1)).clamp(4, 60);
            let params = EncodeParams { output, width: size.0, height: size.1, fps: part.fps, audio_pcm: pcm, quality: Quality::Best };
            encoder = Some(backend.create_encoder(&params)?);
        }
        let writer = encoder.as_mut().unwrap();
        for f in held.iter().rev().filter(|f| (f.width, f.height) == size) {
            check(cancel)?;
            writer.write_frame(f)?;
        }
        left -= n;
        progress((total - left) as f32 / total as f32);
    }
    encoder.ok_or("Nothing to reverse")?.finish()?;
    Ok(total as f64 * step)
}

/// Encoders want even sizes: cuts off the last row or column when needed.
fn even(f: Frame) -> Frame {
    let (w, h) = (f.width / 2 * 2, f.height / 2 * 2);
    if (w, h) == (f.width, f.height) || w == 0 || h == 0 {
        return f;
    }
    let data = f.data.chunks_exact(f.width as usize * 4).take(h as usize).flat_map(|row| &row[..w as usize * 4]).copied().collect();
    Frame { width: w, height: h, data }
}
