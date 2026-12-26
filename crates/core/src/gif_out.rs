//! Writes a project as a moving picture (GIF), and one of its pictures as a
//! photo.

use crate::compose::Compositor;
use crate::export::CANCELLED;
use crate::frames::ClipFrames;
use crate::media::{Frame, MediaBackend, Result};
use crate::model::Project;
use color_quant::NeuQuant;
use rayon::prelude::*;
use std::borrow::Cow;
use std::io::{BufWriter, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Colours of one picture; one more place is kept for "as before".
const COLORS: usize = 255;
/// Differences up to this are noise and not worth drawing again, unless they
/// came all at once.
const SAME: i32 = 7;
const SUDDEN: i32 = 3;

/// About how big a GIF gets: a byte holds several
/// pixels, as much stays as it was.
pub fn estimated_bytes(width: u32, height: u32, fps: u32, seconds: f64) -> u64 {
    (width as f64 * height as f64 * fps as f64 * seconds * 0.25) as u64
}

/// The picture of `project` at `t`, saved as a JPEG.
pub fn export_picture(project: &Project, backend: &Arc<dyn MediaBackend>, output: &Path, t: f64, (width, height): (u32, u32)) -> Result<()> {
    if project.duration() <= 0.0 {
        return Err("The project is empty".into());
    }
    let mut frames = ClipFrames::new(backend.clone(), width.max(height), width.max(height), project.settings.fps);
    frames.fine = true;
    let mut out = Frame::new(width, height);
    Compositor::new().render(project, t, &mut frames, &mut out);
    if let Some(e) = frames.error.take() {
        return Err(e);
    }
    let rgb: Vec<u8> = out.data.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
    let save = || -> std::result::Result<(), Box<dyn std::error::Error>> {
        let mut file = BufWriter::new(std::fs::File::create(output)?);
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut file, 95).encode(&rgb, width, height, image::ExtendedColorType::Rgb8)?;
        file.flush()?;
        Ok(())
    };
    save().map_err(|e| {
        let _ = std::fs::remove_file(output);
        format!("Could not save the picture: {e}")
    })
}

/// Exports `project` as a GIF that starts over at its end.
pub fn export_gif(
    project: &Project,
    backend: &Arc<dyn MediaBackend>,
    output: &Path,
    (width, height): (u32, u32),
    fps: u32,
    progress: &dyn Fn(f32),
    cancel: &AtomicBool,
) -> Result<()> {
    if project.duration() <= 0.0 {
        return Err("The project is empty".into());
    }
    let result = write_gif(project, backend, output, (width, height), fps.clamp(1, 50), progress, cancel);
    if result.is_err() {
        let _ = std::fs::remove_file(output);
    }
    result
}

fn write_gif(project: &Project, backend: &Arc<dyn MediaBackend>, output: &Path, (width, height): (u32, u32), fps: u32, progress: &dyn Fn(f32), cancel: &AtomicBool) -> Result<()> {
    let io = |e: &dyn std::fmt::Display| format!("Could not write the file: {e}");
    let size = |v: u32| u16::try_from(v).map_err(|_| "This is too big for a GIF".to_owned());
    let file = BufWriter::new(std::fs::File::create(output).map_err(|e| io(&e))?);
    let mut encoder = gif::Encoder::new(file, size(width)?, size(height)?, &[]).map_err(|e| io(&e))?;
    encoder.set_repeat(gif::Repeat::Infinite).map_err(|e| io(&e))?;
    let mut frames = ClipFrames::new(backend.clone(), width.max(height), width.max(height), fps);
    let mut compositor = Compositor::new();
    let total = ((project.duration() * fps as f64).round() as u64).max(1);
    let hundredths = |n: u64| (n * 100 + fps as u64 / 2) / fps as u64;
    // What can be seen, by the pictures it comes from.
    let mut shown: Option<Shown> = None;
    let batch = (rayon::current_num_threads() as u64 * 2).clamp(2, 16);
    let mut n = 0;
    while n < total {
        let mut some = Vec::new();
        while n < total && some.len() < batch as usize {
            if cancel.load(Ordering::Relaxed) {
                return Err(CANCELLED.into());
            }
            let t = n as f64 / fps as f64;
            let mut out = Frame::new(width, height);
            compositor.render(project, t, &mut frames, &mut out);
            frames.end_frame();
            frames.prefetch_upcoming(project, t, 1.0);
            if let Some(e) = frames.error.take() {
                return Err(e);
            }
            some.push(out);
            n += 1;
        }
        let first = n - some.len() as u64;
        let few: Vec<(Vec<u8>, Vec<u8>)> = some.par_iter().map(with_few_colors).collect();
        for (i, (frame, (palette, mut pixels))) in some.into_iter().zip(few).enumerate() {
            let (left, top, w, h) = only_new(&frame, &mut shown, &mut pixels);
            let row = width as usize;
            let cut: Vec<u8> = if (w, h) == (width, height) {
                pixels
            } else {
                (top..top + h).flat_map(|y| pixels[y as usize * row + left as usize..][..w as usize].iter().copied()).collect()
            };
            let picture = gif::Frame {
                left: left as u16,
                top: top as u16,
                width: w as u16,
                height: h as u16,
                // Hundredths of a second, so that they add up in the long run.
                delay: (hundredths(first + i as u64 + 1) - hundredths(first + i as u64)) as u16,
                palette: Some(palette),
                transparent: Some(COLORS as u8),
                buffer: Cow::Owned(cut),
                dispose: gif::DisposalMethod::Keep,
                ..Default::default()
            };
            encoder.write_frame(&picture).map_err(|e| io(&e))?;
        }
        progress(n as f32 / total as f32);
    }
    encoder.into_inner().map_err(|e| io(&e))?.flush().map_err(|e| io(&e))
}

/// Picks the picture's most fitting colours. Returns them and which of them
/// every pixel has.
fn with_few_colors(frame: &Frame) -> (Vec<u8>, Vec<u8>) {
    let sample = if frame.data.len() > 600_000 { 10 } else { 3 };
    let net = NeuQuant::new(sample, COLORS, &frame.data);
    let mut palette = net.color_map_rgb();
    palette.truncate(COLORS * 3);
    palette.resize((COLORS + 1) * 3, 0);
    // The nearest of them to a colour, coarsely, once it has been asked for.
    const UNKNOWN: u8 = COLORS as u8;
    let mut nearest = vec![UNKNOWN; 32 * 64 * 32];
    let mut find = |i: usize| {
        if nearest[i] == UNKNOWN {
            let (r, g, b) = ((i >> 11 << 3 | 4) as i32, ((i >> 5 & 63) << 2 | 2) as i32, ((i & 31) << 3 | 4) as i32);
            let far = |c: &[u8]| {
                let (x, y, z) = (c[0] as i32 - r, c[1] as i32 - g, c[2] as i32 - b);
                3 * x * x + 6 * y * y + z * z
            };
            nearest[i] = palette[..COLORS * 3].chunks_exact(3).enumerate().min_by_key(|(_, c)| far(c)).map_or(0, |(i, _)| i as u8);
        }
        nearest[i]
    };
    // An even pattern hides the steps between the colours; one that does not
    // move keeps still what is still.
    const GRID: [i32; 16] = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5];
    let row = frame.width as usize;
    let pixels = frame
        .data
        .chunks_exact(4)
        .enumerate()
        .map(|(i, p)| {
            let lift = GRID[(i / row % 4) * 4 + i % row % 4] - 8;
            let v = |c: u8| (c as i32 + lift).clamp(0, 255) as usize;
            find(v(p[0]) >> 3 << 11 | v(p[1]) >> 2 << 5 | v(p[2]) >> 3)
        })
        .collect();
    (palette, pixels)
}

/// What can be seen of the GIF so far.
struct Shown {
    /// Where every pixel comes from, which may be a while ago.
    pixels: Frame,
    /// The picture just before.
    last: Frame,
}

/// Leaves out what looks as before. Returns the part of the picture in which
/// something is new.
fn only_new(frame: &Frame, shown: &mut Option<Shown>, pixels: &mut [u8]) -> (u32, u32, u32, u32) {
    let whole = (0, 0, frame.width, frame.height);
    let Some(Shown { pixels: before, last }) = shown else {
        *shown = Some(Shown { pixels: frame.clone(), last: frame.clone() });
        return whole;
    };
    let within = |a: &[u8], b: &[u8], most: i32| (0..3).all(|c| (a[c] as i32 - b[c] as i32).abs() <= most);
    // After a cut everything is new, so that nothing of the scene before it
    // shines through.
    let new = frame.data.chunks_exact(4).zip(last.data.chunks_exact(4)).filter(|(a, b)| !within(a, b, SAME)).count();
    let (same, sudden) = if new * 8 > pixels.len() * 3 { (0, 0) } else { (SAME, SUDDEN) };
    let row = frame.width as usize;
    let (mut x0, mut y0, mut x1, mut y1) = (row, usize::MAX, 0, 0);
    let was = before.data.chunks_exact_mut(4).zip(last.data.chunks_exact(4));
    for (i, ((new, (old, last)), pixel)) in frame.data.chunks_exact(4).zip(was).zip(pixels.iter_mut()).enumerate() {
        if within(new, old, same) && within(new, last, sudden) {
            *pixel = COLORS as u8;
        } else {
            old.copy_from_slice(new);
            let (x, y) = (i % row, i / row);
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
        }
    }
    last.data.copy_from_slice(&frame.data);
    if x1 <= x0 {
        // A picture has to have something in it.
        return (0, 0, 1, 1);
    }
    (x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_moving_square_becomes_a_small_gif() {
        let frame = |at: u32| {
            let mut f = Frame::new(64, 48);
            for (i, p) in f.data.chunks_exact_mut(4).enumerate() {
                let (x, y) = (i as u32 % 64, i as u32 / 64);
                let inside = (at..at + 10).contains(&x) && (20..30).contains(&y);
                p.copy_from_slice(&if inside { [250, 40, 40, 255] } else { [(x * 3) as u8, 90, (y * 4) as u8, 255] });
            }
            f
        };
        let mut shown = None;
        let (palette, mut pixels) = with_few_colors(&frame(5));
        assert_eq!(palette.len(), 768);
        assert!(pixels.iter().all(|p| (*p as usize) < COLORS));
        // The colours are close to what they were.
        let off: i32 = frame(5).data.chunks_exact(4).zip(&pixels).map(|(p, i)| (0..3).map(|k| (palette[*i as usize * 3 + k] as i32 - p[k] as i32).abs()).sum::<i32>()).sum();
        let off = off as f32 / (64 * 48 * 3) as f32;
        assert!(off < 8.0, "{off}");
        assert_eq!(only_new(&frame(5), &mut shown, &mut pixels), (0, 0, 64, 48));
        let (_, mut pixels) = with_few_colors(&frame(8));
        assert_eq!(only_new(&frame(8), &mut shown, &mut pixels), (5, 20, 13, 10));
        assert_eq!(pixels.iter().filter(|p| **p as usize != COLORS).count(), 60);
        let (_, mut pixels) = with_few_colors(&frame(8));
        assert_eq!(only_new(&frame(8), &mut shown, &mut pixels), (0, 0, 1, 1));
    }
}
