//! Animated GIFs as videos without sound. They start again when they are
//! over, for as long as their clip lasts, and what is see-through in them
//! stays see-through.

use crate::media::{display_name, open_file, AudioReader, EncodeParams, Frame, MediaBackend, Result, VideoEncoder, VideoReader};
use crate::model::MediaInfo;
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// How long a clip of one can become, in seconds.
const FOREVER: f64 = 3600.0;
/// New clips are at least this long, if it has to be shown twice for that.
const SHOWN: f64 = 3.0;

/// Whether a file is one, by its ending.
pub fn is_gif(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("gif"))
}

/// For a new clip of a video that is `duration` long: how much of it is
/// shown, and how much there is.
pub(crate) fn lengths(path: &Path, duration: f64) -> (f64, f64) {
    if !is_gif(path) || duration <= 0.0 {
        return (duration, duration);
    }
    (duration * (SHOWN / duration).ceil().max(1.0), FOREVER)
}

type Decoder = gif::Decoder<BufReader<File>>;

fn open(path: &Path) -> Result<Decoder> {
    let mut how = gif::DecodeOptions::new();
    how.set_color_output(gif::ColorOutput::RGBA);
    let bad = |e: String| format!("{}: {e}", display_name(path));
    let file = open_file(path).map_err(|e| bad(e.to_string()))?;
    how.read_info(BufReader::new(file)).map_err(|e| bad(e.to_string()))
}

/// Seconds a picture is shown. Browsers slow down those that ask for next to
/// nothing, so most files of that kind are made for it.
fn seconds(f: &gif::Frame) -> f64 {
    if f.delay <= 1 { 0.1 } else { f.delay as f64 / 100.0 }
}

fn probe(path: &Path) -> Result<MediaInfo> {
    let mut d = open(path)?;
    let mut duration = 0.0;
    while let Ok(Some(f)) = d.next_frame_info() {
        duration += seconds(f);
    }
    if duration <= 0.0 {
        return Err(format!("{}: no picture", display_name(path)));
    }
    Ok(MediaInfo { duration, width: d.width() as u32, height: d.height() as u32, has_video: true, has_audio: false })
}

struct Reader {
    path: PathBuf,
    d: Decoder,
    /// The picture so far; each one only changes a part of it.
    canvas: Frame,
    /// What to do before the next one is drawn.
    after: Option<Box<dyn FnOnce(&mut Frame) + Send>>,
    /// When the picture on the canvas goes, since the file's start.
    until: f64,
    /// Time of the next picture asked for, since the start of this turn.
    t: f64,
    step: f64,
    max: (u32, u32),
    /// The last picture given out, for as long as it is shown.
    small: Option<Frame>,
}

impl Reader {
    fn new(path: &Path, start: f64, step: f64, max: (u32, u32)) -> Result<Reader> {
        let d = open(path)?;
        let canvas = empty(&d);
        Ok(Reader { path: path.to_owned(), d, canvas, after: None, until: 0.0, t: start.max(0.0) + crate::media::picture_slack(step), step, max, small: None })
    }

    /// Draws the next picture; false at the end of the file.
    fn advance(&mut self) -> bool {
        let (w, h) = (self.canvas.width as usize, self.canvas.height as usize);
        let Ok(Some(f)) = self.d.read_next_frame() else { return false };
        if let Some(after) = self.after.take() {
            after(&mut self.canvas);
        }
        let (x0, y0, fw, fh) = (f.left as usize, f.top as usize, f.width as usize, f.height as usize);
        self.until += seconds(f);
        let part = (x0.min(w), y0.min(h), (x0 + fw).min(w), (y0 + fh).min(h));
        self.after = match f.dispose {
            gif::DisposalMethod::Background => Some(Box::new(move |c: &mut Frame| {
                for y in part.1..part.3 {
                    c.data[(y * w + part.0) * 4..(y * w + part.2) * 4].fill(0);
                }
            })),
            gif::DisposalMethod::Previous => {
                let before = self.canvas.clone();
                Some(Box::new(move |c: &mut Frame| *c = before))
            }
            _ => None,
        };
        for y in part.1..part.3 {
            let from = &f.buffer[(y - y0) * fw * 4..];
            let to = &mut self.canvas.data[(y * w + part.0) * 4..(y * w + part.2) * 4];
            for (to, from) in to.chunks_exact_mut(4).zip(from.chunks_exact(4)) {
                if from[3] > 0 {
                    to.copy_from_slice(from);
                }
            }
        }
        self.small = None;
        true
    }
}

fn empty(d: &Decoder) -> Frame {
    let (w, h) = (d.width() as u32, d.height() as u32);
    Frame { width: w, height: h, data: vec![0; w as usize * h as usize * 4] }
}

impl VideoReader for Reader {
    fn next_frame(&mut self) -> Option<Frame> {
        while self.until <= self.t {
            if self.advance() {
                continue;
            }
            if self.until <= 0.0 {
                return None;
            }
            // From the start again. Whole turns are passed over at once.
            self.t %= self.until;
            self.d = open(&self.path).ok()?;
            self.canvas = empty(&self.d);
            (self.after, self.until) = (None, 0.0);
        }
        self.t += self.step;
        let (canvas, (w, h)) = (&self.canvas, self.max);
        Some(self.small.get_or_insert_with(|| shrunk(canvas, w, h)).clone())
    }
}

/// The picture no bigger than `max_w` x `max_h`.
fn shrunk(f: &Frame, max_w: u32, max_h: u32) -> Frame {
    let k = (max_w as f64 / f.width as f64).min(max_h as f64 / f.height as f64);
    if k >= 1.0 {
        return f.clone();
    }
    let (w, h) = (((f.width as f64 * k).round() as u32).max(1), ((f.height as f64 * k).round() as u32).max(1));
    let mut out = Frame { width: w, height: h, data: Vec::with_capacity(w as usize * h as usize * 4) };
    for y in 0..h {
        let (y0, y1) = (y * f.height / h, ((y + 1) * f.height).div_ceil(h).min(f.height));
        for x in 0..w {
            let (x0, x1) = (x * f.width / w, ((x + 1) * f.width).div_ceil(w).min(f.width));
            // See-through ones have no colour to add.
            let (mut sum, mut solid, mut n) = ([0u32; 3], 0u32, 0u32);
            for sy in y0..y1 {
                for sx in x0..x1 {
                    let p = f.pixel(sx, sy);
                    (0..3).for_each(|c| sum[c] += p[c] as u32 * p[3] as u32);
                    (solid, n) = (solid + p[3] as u32, n + 1);
                }
            }
            out.data.extend(sum.map(|s| (s / solid.max(1)) as u8));
            out.data.push((solid / n.max(1)) as u8);
        }
    }
    out
}

/// A backend that also opens animated GIFs, whatever `0` can do.
pub struct WithGifs(pub Arc<dyn MediaBackend>);

impl MediaBackend for WithGifs {
    fn probe(&self, path: &Path) -> Result<MediaInfo> {
        if is_gif(path) { probe(path) } else { self.0.probe(path) }
    }

    fn open_video(&self, path: &Path, start: f64, step: f64, max_w: u32, max_h: u32) -> Result<Box<dyn VideoReader>> {
        if is_gif(path) {
            return Ok(Box::new(Reader::new(path, start, step, (max_w, max_h))?));
        }
        self.0.open_video(path, start, step, max_w, max_h)
    }

    fn picture_times(&self, path: &Path, from: f64, to: f64) -> Option<Vec<f64>> {
        if is_gif(path) { None } else { self.0.picture_times(path, from, to) }
    }

    fn open_audio(&self, path: &Path, start: f64) -> Result<Box<dyn AudioReader>> {
        self.0.open_audio(path, start)
    }

    fn create_encoder(&self, params: &EncodeParams) -> Result<Box<dyn VideoEncoder>> {
        self.0.create_encoder(params)
    }

    fn encode_audio(&self, pcm: &Path, output: &Path) -> Result<()> {
        self.0.encode_audio(pcm, output)
    }

    fn thumbnail(&self, path: &Path, time: f64, max_w: u32, max_h: u32) -> Result<Frame> {
        if is_gif(path) {
            let first = Reader::new(path, time, 1.0, (max_w, max_h))?.next_frame();
            return first.ok_or_else(|| format!("{}: no picture", display_name(path)));
        }
        self.0.thumbnail(path, time, max_w, max_h)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Red for 0.2 s, then a blue square on it for 0.3 s that goes again,
    /// then a green one for 0.1 s (no time given). Around all is nothing.
    fn write(path: &Path) {
        let mut e = gif::Encoder::new(File::create(path).unwrap(), 20, 10, &[255, 0, 0, 0, 0, 255, 0, 255, 0, 0, 0, 0]).unwrap();
        let mut frame = |at: (u16, u16), size: (u16, u16), color: u8, delay: u16, dispose| {
            let f = gif::Frame { left: at.0, top: at.1, width: size.0, height: size.1, delay, dispose, transparent: Some(3), buffer: vec![color; size.0 as usize * size.1 as usize].into(), ..Default::default() };
            e.write_frame(&f).unwrap();
        };
        frame((2, 2), (16, 6), 0, 20, gif::DisposalMethod::Keep);
        frame((4, 4), (2, 2), 1, 30, gif::DisposalMethod::Previous);
        frame((10, 4), (2, 2), 2, 0, gif::DisposalMethod::Keep);
    }

    #[test]
    fn it_plays_and_starts_again() {
        let path = std::env::temp_dir().join(format!("animated-{}.gif", std::process::id()));
        write(&path);
        let info = probe(&path).unwrap();
        assert!((info.duration - 0.6).abs() < 1e-9 && (info.width, info.height) == (20, 10) && !info.has_audio);
        assert_eq!(lengths(&path, 0.6), (3.0, FOREVER));
        assert_eq!(lengths(Path::new("a.mp4"), 0.6), (0.6, 0.6));
        let mut r = Reader::new(&path, 0.0, 0.1, (100, 100)).unwrap();
        for turn in 0..3 {
            for k in 0..6 {
                let f = r.next_frame().unwrap();
                let here = (f.pixel(4, 4), f.pixel(10, 4), f.pixel(3, 3), f.pixel(0, 0)[3]);
                let (red, blue, green) = ([255, 0, 0, 255], [0, 0, 255, 255], [0, 255, 0, 255]);
                let wanted = match k {
                    0 | 1 => (red, red, red, 0),
                    2..=4 => (blue, red, red, 0),
                    _ => (red, green, red, 0),
                };
                assert_eq!(here, wanted, "turn {turn}, picture {k}");
            }
        }
        // From the middle of a later turn, and smaller.
        let f = Reader::new(&path, 600.3, 0.1, (10, 10)).unwrap().next_frame().unwrap();
        assert_eq!((f.width, f.height), (10, 5));
        assert_eq!((f.pixel(2, 2), f.pixel(0, 0)[3]), ([0, 0, 255, 255], 0));
        std::fs::remove_file(path).unwrap();
        assert!(probe(Path::new("/nowhere.gif")).is_err());
    }
}
