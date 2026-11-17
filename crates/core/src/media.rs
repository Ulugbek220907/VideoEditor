//! The interface between the engine and a platform's decoders / encoders.

use crate::model::MediaInfo;
use std::path::Path;
use std::sync::Arc;

pub const SAMPLE_RATE: u32 = 48_000;
pub const CHANNELS: usize = 2;

pub type Result<T> = std::result::Result<T, String>;

/// An RGBA8 image, rows top to bottom, no padding.
#[derive(Clone, PartialEq, Debug)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

impl Frame {
    pub fn new(width: u32, height: u32) -> Self {
        let mut data = vec![0; width as usize * height as usize * 4];
        data.chunks_exact_mut(4).for_each(|p| p[3] = 255);
        Frame { width, height, data }
    }

    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let i = (y as usize * self.width as usize + x as usize) * 4;
        [self.data[i], self.data[i + 1], self.data[i + 2], self.data[i + 3]]
    }
}

/// Sequential video decoder. Each call returns the next frame of the series
/// requested in [`MediaBackend::open_video`]; `None` at end of stream.
pub trait VideoReader: Send {
    fn next_frame(&mut self) -> Option<Frame>;
}

/// Sequential audio decoder producing interleaved stereo `f32` at
/// [`SAMPLE_RATE`]. Returns the number of samples written; 0 at end.
pub trait AudioReader: Send {
    fn read(&mut self, out: &mut [f32]) -> usize;
}

/// Receives finished frames, in order, at the project frame rate.
pub trait VideoEncoder: Send {
    fn write_frame(&mut self, frame: &Frame) -> Result<()>;
    /// Flushes and closes the output file.
    fn finish(self: Box<Self>) -> Result<()>;
}

pub struct EncodeParams<'a> {
    pub output: &'a Path,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    /// Raw little endian `f32` stereo PCM at [`SAMPLE_RATE`] to mux as the
    /// audio track.
    pub audio_pcm: Option<&'a Path>,
}

pub trait MediaBackend: Send + Sync {
    fn probe(&self, path: &Path) -> Result<MediaInfo>;

    /// Opens a video for decoding. The reader yields the frames shown at
    /// source times `start`, `start + step`, `start + 2 * step`, ... scaled
    /// down (never up) to fit inside `max_w` x `max_h`, upright.
    fn open_video(&self, path: &Path, start: f64, step: f64, max_w: u32, max_h: u32) -> Result<Box<dyn VideoReader>>;

    /// Opens the audio of a file for decoding, starting at `start` seconds.
    fn open_audio(&self, path: &Path, start: f64) -> Result<Box<dyn AudioReader>>;

    /// Starts writing an H.264 / AAC MP4.
    fn create_encoder(&self, params: &EncodeParams) -> Result<Box<dyn VideoEncoder>>;
}

/// Decodes a still image, applying EXIF orientation, scaled down to fit
/// inside `max_w` x `max_h`.
pub fn load_image(path: &Path, max_w: u32, max_h: u32) -> Result<Arc<Frame>> {
    use image::ImageDecoder;
    let reader = image::ImageReader::open(path)
        .and_then(|r| r.with_guessed_format())
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let mut decoder = reader.into_decoder().map_err(|e| format!("{}: {e}", path.display()))?;
    let orientation = decoder.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut img = image::DynamicImage::from_decoder(decoder).map_err(|e| format!("{}: {e}", path.display()))?;
    img.apply_orientation(orientation);
    if img.width() > max_w || img.height() > max_h {
        img = img.resize(max_w, max_h, image::imageops::FilterType::Triangle);
    }
    let rgba = img.into_rgba8();
    Ok(Arc::new(Frame { width: rgba.width(), height: rgba.height(), data: rgba.into_raw() }))
}

/// Size of an image file without decoding it, with EXIF orientation applied.
pub fn image_info(path: &Path) -> Result<MediaInfo> {
    use image::ImageDecoder;
    let err = |e: image::ImageError| format!("{}: {e}", path.display());
    let reader = image::ImageReader::open(path)
        .and_then(|r| r.with_guessed_format())
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let mut decoder = reader.into_decoder().map_err(err)?;
    let (mut w, mut h) = decoder.dimensions();
    use image::metadata::Orientation::*;
    if matches!(decoder.orientation().unwrap_or(NoTransforms), Rotate90 | Rotate270 | Rotate90FlipH | Rotate270FlipH) {
        std::mem::swap(&mut w, &mut h);
    }
    Ok(MediaInfo { duration: 0.0, width: w, height: h, has_video: true, has_audio: false })
}

const IMAGE_EXT: [&str; 4] = ["jpg", "jpeg", "png", "webp"];
const VIDEO_EXT: [&str; 7] = ["mp4", "mov", "m4v", "mkv", "webm", "avi", "3gp"];
const AUDIO_EXT: [&str; 7] = ["mp3", "m4a", "aac", "wav", "ogg", "flac", "opus"];

fn has_ext(path: &Path, list: &[&str]) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| list.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

pub fn is_image(path: &Path) -> bool {
    has_ext(path, &IMAGE_EXT)
}
pub fn is_video(path: &Path) -> bool {
    has_ext(path, &VIDEO_EXT)
}
pub fn is_audio(path: &Path) -> bool {
    has_ext(path, &AUDIO_EXT)
}
