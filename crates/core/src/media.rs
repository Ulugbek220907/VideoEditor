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

    /// Passes over the next `n` frames, as cheaply as the decoder can.
    fn skip(&mut self, n: usize) {
        for _ in 0..n {
            if self.next_frame().is_none() {
                break;
            }
        }
    }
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
    pub quality: crate::export::Quality,
}

impl EncodeParams<'_> {
    /// Video bit rate for encoders that take one, bits per second.
    pub fn bitrate(&self) -> u32 {
        (self.width as f64 * self.height as f64 * self.fps as f64 * self.quality.bits_per_pixel()) as u32
    }
}

pub trait MediaBackend: Send + Sync {
    fn probe(&self, path: &Path) -> Result<MediaInfo>;

    /// Opens a video for decoding. The reader yields the frames shown at
    /// source times `start`, `start + step`, `start + 2 * step`, ... scaled
    /// down (never up) to fit inside `max_w` x `max_h`, upright.
    fn open_video(&self, path: &Path, start: f64, step: f64, max_w: u32, max_h: u32) -> Result<Box<dyn VideoReader>>;

    /// When the pictures that are seen from `from` to `to` start, in seconds
    /// as for [`MediaBackend::open_video`] and in order. `None` where that
    /// cannot be told.
    fn picture_times(&self, _path: &Path, _from: f64, _to: f64) -> Option<Vec<f64>> {
        None
    }

    /// Opens the audio of a file for decoding, starting at `start` seconds.
    fn open_audio(&self, path: &Path, start: f64) -> Result<Box<dyn AudioReader>>;

    /// Starts writing an H.264 / AAC MP4.
    fn create_encoder(&self, params: &EncodeParams) -> Result<Box<dyn VideoEncoder>>;

    /// Encodes raw PCM (as for [`EncodeParams::audio_pcm`]) to an AAC
    /// `.m4a` file.
    fn encode_audio(&self, _pcm: &Path, _output: &Path) -> Result<()> {
        Err("Saving sound as M4A is not available here; choose WAV".into())
    }

    /// A small picture of a video near source time `time`, for thumbnails.
    /// Backends may return the nearest key frame instead of the exact time,
    /// which is much quicker. Fits inside `max_w` x `max_h`, upright.
    fn thumbnail(&self, path: &Path, time: f64, max_w: u32, max_h: u32) -> Result<Frame> {
        self.open_video(path, time, 1.0, max_w, max_h)?
            .next_frame()
            .ok_or_else(|| format!("{}: no picture", display_name(path)))
    }
}

/// Times of pictures are rounded in files, so one that starts this little (in
/// seconds) after the wanted time counts as shown already. Without it, a
/// video at the project's own frame rate would now and then show a picture
/// twice and leave out the next.
pub fn picture_slack(step: f64) -> f64 {
    (step.abs() * 0.25).min(0.004)
}

/// The pictures that are seen between two times, of those that start at
/// `times` (in any order): the one that is on then, and all that follow.
pub fn seen_between(mut times: Vec<f64>, from: f64, to: f64) -> Vec<f64> {
    times.sort_by(f64::total_cmp);
    let first = times.partition_point(|t| *t <= from).saturating_sub(1);
    times.truncate(times.partition_point(|t| *t <= to));
    times.split_off(first.min(times.len()))
}

/// Opens files that are not reached by a path of the file system, like what
/// was picked on Android (`content://…`). `None`: an ordinary path.
pub type FileSource = Box<dyn Fn(&Path) -> Option<std::io::Result<std::fs::File>> + Send + Sync>;

/// Decodes a photo in a format this crate cannot read, like HEIC, upright
/// and scaled down to fit the given size. Returns the photo's full size too.
pub type ImageSource = Box<dyn Fn(&Path, u32, u32) -> Result<(Frame, (u32, u32))> + Send + Sync>;

static FILES: std::sync::OnceLock<FileSource> = std::sync::OnceLock::new();
static IMAGES: std::sync::OnceLock<ImageSource> = std::sync::OnceLock::new();

/// Lets the platform open files its own way. Only the first call counts.
pub fn set_file_source(source: FileSource) {
    let _ = FILES.set(source);
}

/// Lets the platform decode more kinds of photos. Only the first call counts.
pub fn set_image_source(source: ImageSource) {
    let _ = IMAGES.set(source);
}

/// Opens a media file for reading.
pub fn open_file(path: &Path) -> std::io::Result<std::fs::File> {
    FILES.get().and_then(|source| source(path)).unwrap_or_else(|| std::fs::File::open(path))
}

/// The name people know a file by. Picked files carry it after a `#`:
/// `content://media/picker/0/7#Holiday.mp4`.
pub fn display_name(path: &Path) -> String {
    let text = path.to_string_lossy();
    match text.split_once('#') {
        Some((uri, name)) if uri.starts_with("content:") => name.to_owned(),
        _ => path.file_name().map_or_else(|| text.to_string(), |n| n.to_string_lossy().into_owned()),
    }
}

/// A small version of a photo for thumbnails, at most `max` pixels on its
/// long side: the preview a camera stores inside the JPEG when that is big
/// enough to look sharp, otherwise the photo scaled down.
pub fn load_thumbnail(path: &Path, max: u32) -> Result<Frame> {
    if let Some(frame) = exif_thumbnail(path, max) {
        return Ok(frame);
    }
    load_image(path, max, max).map(Arc::unwrap_or_clone)
}

fn exif_thumbnail(path: &Path, max: u32) -> Option<Frame> {
    use std::io::Read;
    // The EXIF block sits at the start of the file and is at most 64 KiB.
    let mut head = Vec::with_capacity(1 << 16);
    open_file(path).ok()?.take(1 << 17).read_to_end(&mut head).ok()?;
    let (jpeg, orientation) = find_exif_thumbnail(&head)?;
    let mut img = image::load_from_memory_with_format(jpeg, image::ImageFormat::Jpeg).ok()?;
    if img.width().max(img.height()) < max * 3 / 4 {
        return None;
    }
    img.apply_orientation(orientation);
    if img.width() > max || img.height() > max {
        img = img.resize(max, max, image::imageops::FilterType::Triangle);
    }
    let rgba = img.into_rgba8();
    Some(Frame { width: rgba.width(), height: rgba.height(), data: rgba.into_raw() })
}

/// The thumbnail JPEG inside the EXIF block of a JPEG file, and the photo's
/// orientation (which applies to the thumbnail too).
fn find_exif_thumbnail(data: &[u8]) -> Option<(&[u8], image::metadata::Orientation)> {
    if data.get(..2)? != [0xFF, 0xD8] {
        return None;
    }
    let mut i = 2;
    while i + 4 <= data.len() {
        if data[i] != 0xFF {
            return None;
        }
        let marker = data[i + 1];
        if marker == 0xFF {
            i += 1;
            continue;
        }
        // Image data starts: there was no EXIF block before it.
        if marker == 0xDA || marker == 0xD9 {
            return None;
        }
        let len = u16::from_be_bytes([data[i + 2], data[i + 3]]) as usize;
        let segment = data.get(i + 4..i + 2 + len.max(2))?;
        if marker == 0xE1 && segment.starts_with(b"Exif\0\0") {
            return tiff_thumbnail(&segment[6..]);
        }
        i += 2 + len;
    }
    None
}

fn tiff_thumbnail(tiff: &[u8]) -> Option<(&[u8], image::metadata::Orientation)> {
    use image::metadata::Orientation;
    let le = match tiff.get(..4)? {
        b"II*\0" => true,
        b"MM\0*" => false,
        _ => return None,
    };
    let u16_at = |o: usize| tiff.get(o..o + 2).map(|b| if le { u16::from_le_bytes([b[0], b[1]]) } else { u16::from_be_bytes([b[0], b[1]]) });
    let u32_at = |o: usize| {
        tiff.get(o..o + 4).map(|b| {
            let b = [b[0], b[1], b[2], b[3]];
            if le {
                u32::from_le_bytes(b)
            } else {
                u32::from_be_bytes(b)
            }
        })
    };
    // The single SHORT / LONG values of a directory, and where the next one is.
    let directory = |at: usize| -> Option<(Vec<(u16, usize)>, usize)> {
        let count = u16_at(at)? as usize;
        let mut tags = Vec::with_capacity(count);
        for k in 0..count {
            let entry = at + 2 + k * 12;
            let value = match u16_at(entry + 2)? {
                3 => u16_at(entry + 8)? as usize,
                4 => u32_at(entry + 8)? as usize,
                _ => continue,
            };
            tags.push((u16_at(entry)?, value));
        }
        Some((tags, u32_at(at + 2 + count * 12)? as usize))
    };
    let (ifd0, next) = directory(u32_at(4)? as usize)?;
    let orientation = ifd0
        .iter()
        .find(|(tag, _)| *tag == 0x0112)
        .and_then(|(_, v)| Orientation::from_exif(*v as u8))
        .unwrap_or(Orientation::NoTransforms);
    if next == 0 {
        return None;
    }
    let (ifd1, _) = directory(next)?;
    let get = |tag: u16| ifd1.iter().find(|(t, _)| *t == tag).map(|(_, v)| *v);
    let (offset, len) = (get(0x0201)?, get(0x0202)?);
    Some((tiff.get(offset..offset.checked_add(len)?)?, orientation))
}

/// Decodes a still image, applying EXIF orientation, scaled down to fit
/// inside `max_w` x `max_h`.
pub fn load_image(path: &Path, max_w: u32, max_h: u32) -> Result<Arc<Frame>> {
    use image::ImageDecoder;
    let mut decoder = match image_decoder(path) {
        Ok(d) => d,
        Err(e) => return IMAGES.get().map_or(Err(e), |source| source(path, max_w, max_h).map(|(frame, _)| Arc::new(frame))),
    };
    let orientation = decoder.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut img = image::DynamicImage::from_decoder(decoder).map_err(|e| format!("{}: {e}", display_name(path)))?;
    img.apply_orientation(orientation);
    if img.width() > max_w || img.height() > max_h {
        img = img.resize(max_w, max_h, image::imageops::FilterType::Triangle);
    }
    let rgba = img.into_rgba8();
    Ok(Arc::new(Frame { width: rgba.width(), height: rgba.height(), data: rgba.into_raw() }))
}

fn image_decoder(path: &Path) -> Result<impl image::ImageDecoder> {
    let err = |e: String| format!("{}: {e}", display_name(path));
    let file = open_file(path).map_err(|e| err(e.to_string()))?;
    let reader = image::ImageReader::new(std::io::BufReader::new(file)).with_guessed_format().map_err(|e| err(e.to_string()))?;
    reader.into_decoder().map_err(|e| err(e.to_string()))
}

/// Size of an image file without decoding it, with EXIF orientation applied.
pub fn image_info(path: &Path) -> Result<MediaInfo> {
    use image::ImageDecoder;
    let mut decoder = match image_decoder(path) {
        Ok(d) => d,
        Err(e) => {
            let (_, (width, height)) = IMAGES.get().map_or(Err(e), |source| source(path, 16, 16))?;
            return Ok(MediaInfo { duration: 0.0, width, height, has_video: true, has_audio: false });
        }
    };
    let (mut w, mut h) = decoder.dimensions();
    use image::metadata::Orientation::*;
    if matches!(decoder.orientation().unwrap_or(NoTransforms), Rotate90 | Rotate270 | Rotate90FlipH | Rotate270FlipH) {
        std::mem::swap(&mut w, &mut h);
    }
    Ok(MediaInfo { duration: 0.0, width: w, height: h, has_video: true, has_audio: false })
}

/// Kinds of files the editor takes, by their endings.
pub const IMAGE_EXT: [&str; 4] = ["jpg", "jpeg", "png", "webp"];
/// What Android decodes besides.
const ANDROID_IMAGE_EXT: [&str; 5] = ["heic", "heif", "avif", "bmp", "dng"];
/// GIFs are read by [`crate::animated`].
pub const VIDEO_EXT: [&str; 14] = ["gif", "mp4", "mov", "m4v", "mkv", "webm", "avi", "3gp", "3g2", "ts", "mts", "m2ts", "mpg", "mpeg"];
pub const AUDIO_EXT: [&str; 12] = ["mp3", "m4a", "aac", "wav", "ogg", "flac", "opus", "oga", "m4b", "mka", "amr", "aiff"];

fn has_ext(path: &Path, list: &[&str]) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| list.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

pub fn is_image(path: &Path) -> bool {
    has_ext(path, &IMAGE_EXT) || cfg!(target_os = "android") && has_ext(path, &ANDROID_IMAGE_EXT)
}
pub fn is_video(path: &Path) -> bool {
    has_ext(path, &VIDEO_EXT)
}
pub fn is_audio(path: &Path) -> bool {
    has_ext(path, &AUDIO_EXT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn jpeg(w: u32, h: u32, color: [u8; 3]) -> Vec<u8> {
        let img = image::RgbImage::from_pixel(w, h, image::Rgb(color));
        let mut out = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90).encode_image(&img).unwrap();
        out
    }

    #[test]
    fn picked_files_have_names_and_kinds() {
        let picked = Path::new("content://media/picker/0/com.android.providers.media.photopicker/media/1000#Our trip.MP4");
        assert_eq!(display_name(picked), "Our trip.MP4");
        assert!(is_video(picked) && !is_image(picked));
        // Saved in a project as they are.
        assert_eq!(picked.to_str().map(PathBuf::from).as_deref(), Some(picked));
        assert_eq!(display_name(Path::new("/tmp/take #2.mp4")), "take #2.mp4");
    }

    /// A red photo whose EXIF block holds a blue thumbnail and says the
    /// camera was turned a quarter (orientation 6).
    fn photo_with_thumbnail(thumb_w: u32, thumb_h: u32) -> Vec<u8> {
        let thumb = jpeg(thumb_w, thumb_h, [0, 0, 255]);
        let entry = |tiff: &mut Vec<u8>, tag: u16, kind: u16, value: u32| {
            tiff.extend(tag.to_le_bytes());
            tiff.extend(kind.to_le_bytes());
            tiff.extend(1u32.to_le_bytes());
            tiff.extend(value.to_le_bytes());
        };
        let ifd1_at = 8 + 2 + 12 + 4;
        let thumb_at = ifd1_at + 2 + 2 * 12 + 4;
        let mut tiff = b"II*\0".to_vec();
        tiff.extend(8u32.to_le_bytes());
        tiff.extend(1u16.to_le_bytes());
        entry(&mut tiff, 0x0112, 3, 6);
        tiff.extend((ifd1_at as u32).to_le_bytes());
        tiff.extend(2u16.to_le_bytes());
        entry(&mut tiff, 0x0201, 4, thumb_at as u32);
        entry(&mut tiff, 0x0202, 4, thumb.len() as u32);
        tiff.extend(0u32.to_le_bytes());
        tiff.extend(&thumb);
        let mut app1 = b"Exif\0\0".to_vec();
        app1.extend(tiff);
        let mut file = vec![0xFF, 0xD8, 0xFF, 0xE1];
        file.extend(((app1.len() + 2) as u16).to_be_bytes());
        file.extend(app1);
        file.extend(&jpeg(800, 600, [255, 0, 0])[2..]);
        file
    }

    fn write(name: &str, data: &[u8]) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!("thumb-{name}-{}.jpg", std::process::id()));
        std::fs::write(&path, data).unwrap();
        path
    }

    #[test]
    fn camera_thumbnail_is_used_and_turned_upright() {
        let path = write("exif", &photo_with_thumbnail(240, 180));
        let t = load_thumbnail(&path, 256).unwrap();
        // The blue thumbnail, turned upright like the photo.
        assert_eq!((t.width, t.height), (180, 240));
        let px = t.pixel(90, 120);
        assert!(px[2] > 200 && px[0] < 60, "{px:?}");
        // The full photo still loads, upright and red.
        let full = load_image(&path, 4000, 4000).unwrap();
        assert_eq!((full.width, full.height), (600, 800));
        assert!(full.pixel(300, 400)[0] > 200);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn tiny_camera_thumbnail_falls_back_to_the_photo() {
        let path = write("tiny", &photo_with_thumbnail(64, 48));
        let t = load_thumbnail(&path, 256).unwrap();
        assert_eq!((t.width, t.height), (192, 256));
        assert!(t.pixel(96, 128)[0] > 200, "red photo expected");
        // Plain JPEGs and garbage are handled too.
        assert!(find_exif_thumbnail(&jpeg(16, 16, [0, 0, 0])).is_none());
        assert!(find_exif_thumbnail(b"not a jpeg").is_none());
        assert!(find_exif_thumbnail(&[0xFF, 0xD8, 0xFF, 0xE1, 0x00]).is_none());
        std::fs::remove_file(path).unwrap();
    }
}
