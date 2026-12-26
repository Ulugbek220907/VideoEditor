//! Android backend built on the NDK media APIs: `AMediaExtractor` to read
//! files, `AMediaCodec` to decode and encode (hardware accelerated on most
//! devices) and `AMediaMuxer` to write MP4.

use crate::yuv::{rgba_to_nv12, yuv_to_rgba, Matrix, YuvLayout};
use editor_core::media::{
    image_info, is_image, picture_slack, seen_between, AudioReader, EncodeParams, Frame, MediaBackend, Result, VideoEncoder, VideoReader, CHANNELS,
    SAMPLE_RATE,
};
use editor_core::MediaInfo;
use ndk_sys as ffi;
use std::collections::HashMap;
use std::ffi::{c_char, CStr, CString};
use std::fs::File;
use std::io::Read;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// How long one codec poll waits, in microseconds.
const POLL_US: i64 = 10_000;
/// Give up on a codec that produced nothing for this many polls (~10 s).
const MAX_STALLS: u32 = 1000;

const FLAG_CODEC_CONFIG: u32 = ffi::AMEDIACODEC_BUFFER_FLAG_CODEC_CONFIG as u32;
const FLAG_END_OF_STREAM: u32 = ffi::AMEDIACODEC_BUFFER_FLAG_END_OF_STREAM as u32;
const INFO_FORMAT_CHANGED: isize = ffi::AMEDIACODEC_INFO_OUTPUT_FORMAT_CHANGED as isize;
const INFO_TRY_AGAIN: isize = ffi::AMEDIACODEC_INFO_TRY_AGAIN_LATER as isize;

/// `MediaCodecInfo.CodecCapabilities` colour formats.
const COLOR_YUV420_PLANAR: i32 = 19;
const COLOR_YUV420_PACKED_PLANAR: i32 = 20;
const COLOR_YUV420_SEMI_PLANAR: i32 = 21;
const COLOR_YUV420_FLEXIBLE: i32 = 0x7F42_0888;

fn ok(status: ffi::media_status_t) -> bool {
    status.0 == ffi::media_status_t::AMEDIA_OK.0
}

/// Owned `AMediaFormat`.
struct Format(*mut ffi::AMediaFormat);

impl Format {
    fn new() -> Self {
        Format(unsafe { ffi::AMediaFormat_new() })
    }
    fn i32(&self, key: &CStr) -> Option<i32> {
        let mut v = 0;
        unsafe { ffi::AMediaFormat_getInt32(self.0, key.as_ptr(), &mut v) }.then_some(v)
    }
    fn i64(&self, key: &CStr) -> Option<i64> {
        let mut v = 0;
        unsafe { ffi::AMediaFormat_getInt64(self.0, key.as_ptr(), &mut v) }.then_some(v)
    }
    fn string(&self, key: &CStr) -> Option<CString> {
        let mut p: *const c_char = std::ptr::null();
        let found = unsafe { ffi::AMediaFormat_getString(self.0, key.as_ptr(), &mut p) };
        // The pointer is only valid until the next call, so copy it.
        (found && !p.is_null()).then(|| unsafe { CStr::from_ptr(p) }.to_owned())
    }
    fn bytes(&self, key: &CStr) -> Option<Vec<u8>> {
        let (mut data, mut size) = (std::ptr::null_mut(), 0usize);
        let found = unsafe { ffi::AMediaFormat_getBuffer(self.0, key.as_ptr(), &mut data, &mut size) };
        (found && !data.is_null()).then(|| unsafe { std::slice::from_raw_parts(data.cast::<u8>(), size) }.to_vec())
    }
    /// Left, top, right and bottom; the last two are inside.
    fn rect(&self, key: &CStr) -> Option<[i32; 4]> {
        let [mut l, mut t, mut r, mut b] = [0; 4];
        unsafe { ffi::AMediaFormat_getRect(self.0, key.as_ptr(), &mut l, &mut t, &mut r, &mut b) }.then_some([l, t, r, b])
    }
    fn set_i32(&self, key: &CStr, v: i32) {
        unsafe { ffi::AMediaFormat_setInt32(self.0, key.as_ptr(), v) }
    }
    fn set_str(&self, key: &CStr, v: &CStr) {
        unsafe { ffi::AMediaFormat_setString(self.0, key.as_ptr(), v.as_ptr()) }
    }
}

impl Drop for Format {
    fn drop(&mut self) {
        unsafe { ffi::AMediaFormat_delete(self.0) };
    }
}

/// Owned `AMediaExtractor` reading from a file.
struct Extractor {
    ptr: *mut ffi::AMediaExtractor,
    _file: File,
}

impl Extractor {
    fn open(path: &Path) -> Result<Self> {
        let unreadable = || format!("{} is not a readable media file", editor_core::media::display_name(path));
        let file = editor_core::media::open_file(path).map_err(|e| format!("{}: {e}", editor_core::media::display_name(path)))?;
        let len = file.metadata().map_err(|_| unreadable())?.len();
        let ptr = unsafe { ffi::AMediaExtractor_new() };
        let ex = Extractor { ptr, _file: file };
        let status = unsafe { ffi::AMediaExtractor_setDataSourceFd(ptr, ex._file.as_raw_fd(), 0, len as _) };
        if ok(status) {
            Ok(ex)
        } else {
            Err(unreadable())
        }
    }

    /// First track whose MIME type starts with `prefix` ("video/", "audio/").
    fn track(&self, prefix: &str) -> Option<(usize, Format, CString)> {
        let count = unsafe { ffi::AMediaExtractor_getTrackCount(self.ptr) };
        (0..count).find_map(|i| {
            let format = Format(unsafe { ffi::AMediaExtractor_getTrackFormat(self.ptr, i) });
            let mime = format.string(c"mime")?;
            mime.to_bytes().starts_with(prefix.as_bytes()).then_some((i, format, mime))
        })
    }
}

impl Drop for Extractor {
    fn drop(&mut self) {
        unsafe { ffi::AMediaExtractor_delete(self.ptr) };
    }
}

/// Owned, started `AMediaCodec`.
struct Codec(*mut ffi::AMediaCodec);

impl Codec {
    fn start(codec: *mut ffi::AMediaCodec, format: &Format, encoder: bool, what: &str) -> Result<Self> {
        if codec.is_null() {
            return Err(format!("This device has no {what}"));
        }
        let codec = Codec(codec);
        let flags = if encoder { ffi::AMEDIACODEC_CONFIGURE_FLAG_ENCODE as u32 } else { 0 };
        let configured =
            unsafe { ffi::AMediaCodec_configure(codec.0, format.0, std::ptr::null_mut(), std::ptr::null_mut(), flags) };
        if !ok(configured) || !ok(unsafe { ffi::AMediaCodec_start(codec.0) }) {
            return Err(format!("This device could not start its {what}"));
        }
        Ok(codec)
    }

    /// A free input buffer, if there is one within `wait` microseconds.
    fn input(&self, wait: i64) -> Option<(usize, &mut [u8])> {
        let index = unsafe { ffi::AMediaCodec_dequeueInputBuffer(self.0, wait) };
        if index < 0 {
            return None;
        }
        let mut cap = 0;
        let ptr = unsafe { ffi::AMediaCodec_getInputBuffer(self.0, index as usize, &mut cap) };
        if ptr.is_null() {
            return None;
        }
        Some((index as usize, unsafe { std::slice::from_raw_parts_mut(ptr, cap) }))
    }

    fn queue(&self, index: usize, size: usize, pts_us: i64, flags: u32) {
        unsafe { ffi::AMediaCodec_queueInputBuffer(self.0, index, 0, size, pts_us.max(0) as u64, flags) };
    }
}

impl Drop for Codec {
    fn drop(&mut self) {
        unsafe {
            ffi::AMediaCodec_stop(self.0);
            ffi::AMediaCodec_delete(self.0);
        }
    }
}

/// What a decoder made, lent by it until this is dropped.
struct Output<'a> {
    codec: &'a Codec,
    index: usize,
    data: &'a [u8],
}

impl Drop for Output<'_> {
    fn drop(&mut self) {
        unsafe { ffi::AMediaCodec_releaseOutputBuffer(self.codec.0, self.index, false) };
    }
}

enum Step<'a> {
    /// Something was decoded. The first picture after a change of format
    /// brings its own description.
    Data { pts_us: i64, format: Option<Format>, out: Output<'a> },
    /// The output format changed (layout, sample rate, ...).
    Format(Format),
    End,
}

/// Pulls one track of a file through a decoder.
struct Decoder {
    ex: Extractor,
    codec: Codec,
    input_done: bool,
    output_done: bool,
    /// Whether these are pictures, and whether the layout of the next one is
    /// still to be found out.
    pictures: bool,
    describe: bool,
    /// Whether it is read one after the other, not just once.
    going: bool,
    /// Times of what went in and did not come out yet.
    inside: Vec<i64>,
    /// The latest time that went in.
    newest: i64,
    /// Time of the first sample after the seek (the key frame it landed on).
    first_us: i64,
}

// The NDK media objects may be used from any one thread at a time.
unsafe impl Send for Decoder {}

impl Decoder {
    /// Opens the first `prefix` track of `path`, positioned at a key frame
    /// near `start_us` (`seek` says which one). Returns the decoder and the
    /// track's format.
    fn open(path: &Path, prefix: &str, start_us: i64, seek: ffi::SeekMode, tweak: impl FnOnce(&Format)) -> Result<(Self, Format)> {
        let ex = Extractor::open(path)?;
        let (index, format, mime) =
            ex.track(prefix).ok_or_else(|| format!("{} has no {} track", editor_core::media::display_name(path), prefix.trim_end_matches('/')))?;
        let first_us = unsafe {
            ffi::AMediaExtractor_selectTrack(ex.ptr, index);
            ffi::AMediaExtractor_seekTo(ex.ptr, start_us.max(0), seek);
            ffi::AMediaExtractor_getSampleTime(ex.ptr)
        };
        tweak(&format);
        let raw = unsafe { ffi::AMediaCodec_createDecoderByType(mime.as_ptr()) };
        let what = format!("decoder for {}", mime.to_string_lossy());
        let codec = Codec::start(raw, &format, false, &what)?;
        let pictures = prefix == "video/";
        Ok((Decoder { ex, codec, input_done: false, output_done: false, pictures, describe: pictures, going: false, inside: Vec::new(), newest: i64::MIN, first_us }, format))
    }

    /// Gives the decoder the next piece of the file, if it takes one.
    fn feed(&mut self, wait: i64) -> bool {
        let Some((index, buf)) = self.codec.input(wait) else { return false };
        let n = unsafe { ffi::AMediaExtractor_readSampleData(self.ex.ptr, buf.as_mut_ptr(), buf.len()) };
        if n < 0 {
            self.codec.queue(index, 0, 0, FLAG_END_OF_STREAM);
            self.input_done = true;
        } else {
            let pts = unsafe { ffi::AMediaExtractor_getSampleTime(self.ex.ptr) }.max(0);
            self.codec.queue(index, n as usize, pts, 0);
            self.inside.push(pts);
            self.newest = self.newest.max(pts);
            unsafe { ffi::AMediaExtractor_advance(self.ex.ptr) };
        }
        true
    }

    /// Advances the decoder until it has something to report. Pictures that
    /// are followed by another one until `wanted` are passed over: nobody
    /// would see them, and looking at them takes long when they are large.
    fn next(&mut self, wanted: i64) -> Step<'_> {
        let mut stalls = 0;
        while !self.output_done {
            // Decoders work on several pictures at once and are only fast
            // with enough to do. Who wants a single picture gives them no more
            // than it takes to get there.
            while !self.input_done && (self.going || self.newest < wanted) && self.feed(0) {}
            if !self.input_done && !self.going && self.newest >= wanted {
                self.feed(POLL_US);
            }
            let mut info = ffi::AMediaCodecBufferInfo { offset: 0, size: 0, presentationTimeUs: 0, flags: 0 };
            let index = unsafe { ffi::AMediaCodec_dequeueOutputBuffer(self.codec.0, &mut info, POLL_US) };
            if index >= 0 {
                if info.flags & FLAG_END_OF_STREAM != 0 {
                    self.output_done = true;
                }
                let pts_us = info.presentationTimeUs;
                self.inside.retain(|t| *t > pts_us);
                let mut cap = 0;
                let ptr = unsafe { ffi::AMediaCodec_getOutputBuffer(self.codec.0, index as usize, &mut cap) };
                let (offset, size) = (info.offset.max(0) as usize, info.size.max(0) as usize);
                let has_data = !ptr.is_null() && size > 0 && offset + size <= cap;
                let passed = self.inside.iter().any(|t| *t <= wanted);
                if !has_data || passed {
                    unsafe { ffi::AMediaCodec_releaseOutputBuffer(self.codec.0, index as usize, false) };
                    stalls = 0;
                    continue;
                }
                let mut format = None;
                if std::mem::take(&mut self.describe) {
                    let own = unsafe { ffi::AMediaCodec_getBufferFormat(self.codec.0, index as usize) };
                    format = (!own.is_null()).then(|| Format(own)).filter(|f| f.i32(c"width").is_some());
                }
                let data = unsafe { std::slice::from_raw_parts(ptr.add(offset), size) };
                return Step::Data { pts_us, format, out: Output { codec: &self.codec, index: index as usize, data } };
            } else if index == INFO_FORMAT_CHANGED {
                self.describe = self.pictures;
                return Step::Format(Format(unsafe { ffi::AMediaCodec_getOutputFormat(self.codec.0) }));
            } else if index == INFO_TRY_AGAIN {
                stalls += 1;
                if stalls > MAX_STALLS {
                    log::error!("decoder stalled");
                    self.output_done = true;
                }
            }
        }
        Step::End
    }
}

struct AndroidVideo {
    dec: Decoder,
    layout: YuvLayout,
    rotation: u32,
    out_w: u32,
    out_h: u32,
    start_us: f64,
    step_us: f64,
    /// Number of frames handed out so far.
    index: u64,
    /// Newest decoded picture at or before the wanted time.
    held: Option<(i64, Frame)>,
    /// A decoded picture that is still in the future.
    ahead: Option<(i64, Frame)>,
    ended: bool,
}

/// How the pictures of a decoder lie in its buffers.
fn layout_from(format: &Format, fallback: YuvLayout) -> YuvLayout {
    let get = |key: &CStr| format.i32(key).filter(|v| *v > 0).map(|v| v as usize);
    let width = get(c"width").unwrap_or(fallback.width);
    let height = get(c"height").unwrap_or(fallback.height);
    let stride = get(c"stride").unwrap_or(width).max(width);
    let slice_height = get(c"slice-height").unwrap_or(height).max(height);
    // Everything that is not plain planar is taken for NV12, which is what
    // vendor specific formats are in practice.
    let color = format.i32(c"color-format").unwrap_or(COLOR_YUV420_SEMI_PLANAR);
    let semi_planar = !matches!(color, COLOR_YUV420_PLANAR | COLOR_YUV420_PACKED_PLANAR);
    let mut layout = YuvLayout::plain(width, height, stride, slice_height, semi_planar);
    // The decoder's own description of its buffers beats all of that.
    if let Some(planes) = format.bytes(c"image-data").and_then(|d| YuvLayout::planes_from_description(&d)) {
        layout.planes = planes;
    }
    // The visible part of the picture; the rest is padding.
    if let Some([left, top, right, bottom]) = format.rect(c"crop").filter(|[l, t, r, b]| *l >= 0 && *t >= 0 && r > l && b > t) {
        layout.crop_left = left as usize;
        layout.crop_top = top as usize;
        layout.width = (right - left + 1) as usize;
        layout.height = (bottom - top + 1) as usize;
    }
    layout.matrix = match format.i32(c"color-standard") {
        Some(1) => Matrix::Bt709,
        Some(2 | 4) => Matrix::Bt601,
        Some(6) => Matrix::Bt2020,
        _ => YuvLayout::usual_matrix(layout.width, layout.height),
    };
    layout.full_range = format.i32(c"color-range") == Some(1);
    layout
}

impl AndroidVideo {
    /// The time in the file at which the picture `index` is shown.
    fn wanted(&self, index: u64) -> i64 {
        (self.start_us + index as f64 * self.step_us + picture_slack(self.step_us / 1e6) * 1e6) as i64
    }
}

impl VideoReader for AndroidVideo {
    fn next_frame(&mut self) -> Option<Frame> {
        let wanted = self.wanted(self.index);
        // The second one: they are read one after the other.
        self.dec.going |= self.index > 0;
        if self.ahead.as_ref().is_some_and(|(pts, _)| *pts <= wanted) {
            self.held = self.ahead.take();
        }
        // Decode until a picture from after the wanted time shows up; the one
        // before it is the picture on screen at that time.
        while self.ahead.is_none() && !self.ended {
            match self.dec.next(wanted) {
                Step::Data { pts_us, format, out } => {
                    if let Some(format) = format {
                        self.layout = layout_from(&format, self.layout);
                    }
                    // Straight from the decoder's memory: a large picture has
                    // twenty times the bytes of what is made of it.
                    let picture = Some((pts_us, yuv_to_rgba(out.data, &self.layout, self.rotation, self.out_w, self.out_h)));
                    if pts_us > wanted {
                        self.ahead = picture;
                    } else {
                        self.held = picture;
                    }
                }
                Step::Format(format) => self.layout = layout_from(&format, self.layout),
                Step::End => self.ended = true,
            }
        }
        let shown = self.held.as_ref().or(self.ahead.as_ref())?.0;
        if self.ended && self.ahead.is_none() && self.index > 0 && wanted as f64 > shown as f64 + self.step_us {
            return None;
        }
        self.index += 1;
        // Handed over when the next one is another picture anyway.
        let next = self.wanted(self.index);
        if self.held.is_some() && self.ahead.as_ref().is_some_and(|(pts, _)| *pts <= next) {
            return self.held.take().map(|(_, f)| f);
        }
        self.held.as_ref().or(self.ahead.as_ref()).map(|(_, f)| f.clone())
    }

    /// They are still decoded, but not turned into pictures.
    fn skip(&mut self, n: usize) {
        self.index += n as u64;
    }
}

/// Decodes to 48 kHz stereo `f32`.
struct AndroidAudio {
    dec: Decoder,
    rate: f64,
    channels: usize,
    float: bool,
    /// Source frames (stereo) not yet consumed by the resampler.
    src: Vec<f32>,
    pos: f64,
    /// Source frames to drop so playback starts exactly at the seek point.
    skip: Option<u64>,
    start_us: i64,
    ended: bool,
}

impl AndroidAudio {
    fn decode_more(&mut self) {
        self.dec.going = true;
        match self.dec.next(i64::MIN) {
            Step::End => self.ended = true,
            Step::Format(f) => {
                self.rate = f.i32(c"sample-rate").filter(|r| *r > 0).map_or(self.rate, |r| r as f64);
                self.channels = f.i32(c"channel-count").filter(|c| *c > 0).map_or(self.channels, |c| c as usize);
                // AudioFormat.ENCODING_PCM_FLOAT
                self.float = f.i32(c"pcm-encoding") == Some(4);
            }
            Step::Data { pts_us, out, .. } => {
                let ch = self.channels.max(1);
                let samples: Vec<f32> = if self.float {
                    out.data.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect()
                } else {
                    out.data.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0).collect()
                };
                // The first buffer after a seek usually starts a little early.
                let skip = self.skip.get_or_insert_with(|| {
                    (((self.start_us - pts_us).max(0) as f64) * self.rate / 1e6).round() as u64
                });
                for frame in samples.chunks_exact(ch) {
                    if *skip > 0 {
                        *skip -= 1;
                        continue;
                    }
                    self.src.push(frame[0]);
                    self.src.push(if ch > 1 { frame[1] } else { frame[0] });
                }
            }
        }
    }
}

impl AudioReader for AndroidAudio {
    fn read(&mut self, out: &mut [f32]) -> usize {
        let ratio = self.rate / SAMPLE_RATE as f64;
        let mut written = 0;
        while written + CHANNELS <= out.len() {
            let i = self.pos.floor() as usize;
            if (i + 1) * CHANNELS + 1 >= self.src.len() {
                if self.ended {
                    break;
                }
                // Forget consumed frames, then fetch more.
                let drop = i.min(self.src.len() / CHANNELS);
                self.src.drain(..drop * CHANNELS);
                self.pos -= drop as f64;
                self.decode_more();
                continue;
            }
            let frac = (self.pos - i as f64) as f32;
            for c in 0..CHANNELS {
                let (a, b) = (self.src[i * CHANNELS + c], self.src[(i + 1) * CHANNELS + c]);
                out[written + c] = a + (b - a) * frac;
            }
            written += CHANNELS;
            self.pos += ratio;
        }
        written
    }
}

/// One encoded packet waiting for the muxer to start.
struct Packet {
    video: bool,
    data: Vec<u8>,
    info: ffi::AMediaCodecBufferInfo,
}

struct AudioTrack {
    codec: Codec,
    pcm: std::io::BufReader<File>,
    /// Audio frames given to the encoder so far.
    fed: u64,
    input_done: bool,
    track: Option<usize>,
    eos: bool,
}

struct AndroidEncoder {
    muxer: *mut ffi::AMediaMuxer,
    _file: File,
    /// None when only sound is written.
    video: Option<Codec>,
    audio: Option<AudioTrack>,
    video_track: Option<usize>,
    video_eos: bool,
    started: bool,
    pending: Vec<Packet>,
    stride: usize,
    slice_height: usize,
    fps: u32,
    frame: u64,
    failed: Option<String>,
}

unsafe impl Send for AndroidEncoder {}

impl AndroidEncoder {
    fn write(&mut self, video: bool, data: &[u8], info: &ffi::AMediaCodecBufferInfo) {
        let track = if video { self.video_track } else { self.audio.as_ref().and_then(|a| a.track) };
        let Some(track) = track else { return };
        let status = unsafe { ffi::AMediaMuxer_writeSampleData(self.muxer, track, data.as_ptr(), info) };
        if !ok(status) {
            self.failed.get_or_insert_with(|| "Could not write the video file (is the storage full?)".into());
        }
    }

    /// Starts the muxer once every track is known, then flushes the backlog.
    fn try_start(&mut self) {
        let audio_ready = self.audio.as_ref().is_none_or(|a| a.track.is_some());
        let video_ready = self.video.is_none() || self.video_track.is_some();
        if self.started || !video_ready || !audio_ready {
            return;
        }
        if !ok(unsafe { ffi::AMediaMuxer_start(self.muxer) }) {
            self.failed.get_or_insert_with(|| "Could not start writing the video file".into());
            return;
        }
        self.started = true;
        for p in std::mem::take(&mut self.pending) {
            self.write(p.video, &p.data, &p.info);
        }
    }

    /// Moves finished packets from one encoder to the muxer. Returns whether
    /// anything happened.
    fn drain(&mut self, video: bool, wait: bool) -> bool {
        let codec = if video {
            match &self.video {
                Some(v) => v.0,
                None => return false,
            }
        } else {
            match &self.audio {
                Some(a) => a.codec.0,
                None => return false,
            }
        };
        let mut progressed = false;
        loop {
            let mut info = ffi::AMediaCodecBufferInfo { offset: 0, size: 0, presentationTimeUs: 0, flags: 0 };
            let timeout = if wait && !progressed { POLL_US } else { 0 };
            let index = unsafe { ffi::AMediaCodec_dequeueOutputBuffer(codec, &mut info, timeout) };
            if index >= 0 {
                progressed = true;
                let mut cap = 0;
                let ptr = unsafe { ffi::AMediaCodec_getOutputBuffer(codec, index as usize, &mut cap) };
                let (offset, size) = (info.offset.max(0) as usize, info.size.max(0) as usize);
                // Codec config travels in the track format, not as a sample.
                if !ptr.is_null() && size > 0 && offset + size <= cap && info.flags & FLAG_CODEC_CONFIG == 0 {
                    let data = unsafe { std::slice::from_raw_parts(ptr.add(offset), size) };
                    let info = ffi::AMediaCodecBufferInfo { offset: 0, ..info };
                    if self.started {
                        self.write(video, data, &info);
                    } else {
                        self.pending.push(Packet { video, data: data.to_vec(), info });
                    }
                }
                unsafe { ffi::AMediaCodec_releaseOutputBuffer(codec, index as usize, false) };
                if info.flags & FLAG_END_OF_STREAM != 0 {
                    if video {
                        self.video_eos = true;
                    } else if let Some(a) = &mut self.audio {
                        a.eos = true;
                    }
                    break;
                }
            } else if index == INFO_FORMAT_CHANGED {
                progressed = true;
                let format = Format(unsafe { ffi::AMediaCodec_getOutputFormat(codec) });
                let track = unsafe { ffi::AMediaMuxer_addTrack(self.muxer, format.0) };
                if track < 0 {
                    self.failed.get_or_insert_with(|| "Could not add a track to the video file".into());
                } else if video {
                    self.video_track = Some(track as usize);
                } else if let Some(a) = &mut self.audio {
                    a.track = Some(track as usize);
                }
                self.try_start();
            } else if index == INFO_TRY_AGAIN {
                break;
            }
        }
        progressed
    }

    /// Feeds PCM to the audio encoder until its timeline reaches `until_us`,
    /// keeping audio and video interleaved in the file.
    fn pump_audio(&mut self, until_us: i64) -> Result<()> {
        let mut stalls = 0;
        loop {
            let Some(a) = &mut self.audio else { return Ok(()) };
            let fed_us = (a.fed as f64 * 1e6 / SAMPLE_RATE as f64) as i64;
            if a.input_done || fed_us >= until_us {
                return Ok(());
            }
            match a.codec.input(POLL_US) {
                None => {
                    stalls += 1;
                    if stalls > MAX_STALLS {
                        return Err("The audio encoder stopped responding".into());
                    }
                }
                Some((index, buf)) => {
                    stalls = 0;
                    // 16 bit stereo in, `f32` stereo on disk.
                    let frames = (buf.len() / (2 * CHANNELS)).min(2048);
                    let mut bytes = vec![0u8; frames * CHANNELS * 4];
                    let mut got = 0;
                    while got < bytes.len() {
                        match a.pcm.read(&mut bytes[got..]) {
                            Ok(0) | Err(_) => break,
                            Ok(n) => got += n,
                        }
                    }
                    let samples = got / 4;
                    for (o, b) in buf.chunks_exact_mut(2).zip(bytes[..samples * 4].chunks_exact(4)) {
                        let v = f32::from_le_bytes([b[0], b[1], b[2], b[3]]).clamp(-1.0, 1.0);
                        o.copy_from_slice(&((v * 32767.0) as i16).to_le_bytes());
                    }
                    let flags = if samples == 0 { FLAG_END_OF_STREAM } else { 0 };
                    a.codec.queue(index, samples * 2, fed_us, flags);
                    a.fed += (samples / CHANNELS) as u64;
                    a.input_done = samples == 0;
                }
            }
            self.drain(false, false);
        }
    }

    fn check(&self) -> Result<()> {
        self.failed.clone().map_or(Ok(()), Err)
    }
}

impl VideoEncoder for AndroidEncoder {
    fn write_frame(&mut self, frame: &Frame) -> Result<()> {
        let pts = (self.frame as f64 * 1e6 / self.fps as f64) as i64;
        let mut stalls = 0;
        loop {
            let Some(video) = self.video.as_ref() else { return Err("This encoder writes sound only".into()) };
            if let Some((index, buf)) = video.input(POLL_US) {
                let (stride, slice) = (self.stride, self.slice_height);
                let Some(size) = rgba_to_nv12(frame, stride, slice, buf) else {
                    video.queue(index, 0, pts, 0);
                    return Err("The video encoder's buffer is too small for this resolution".into());
                };
                video.queue(index, size, pts, 0);
                break;
            }
            // No free input buffer: make room by taking finished output.
            self.drain(true, true);
            stalls += 1;
            if stalls > MAX_STALLS {
                return Err("The video encoder stopped responding".into());
            }
        }
        self.frame += 1;
        self.drain(true, false);
        self.pump_audio(pts + 500_000)?;
        self.check()
    }

    fn finish(mut self: Box<Self>) -> Result<()> {
        // End of video: an empty buffer carrying the end-of-stream flag.
        let pts = (self.frame as f64 * 1e6 / self.fps as f64) as i64;
        let mut stalls = 0;
        let mut signalled = false;
        while self.video.is_some() && !self.video_eos {
            if !signalled {
                if let Some(video) = self.video.as_ref() {
                    if let Some((index, _)) = video.input(POLL_US) {
                        video.queue(index, 0, pts, FLAG_END_OF_STREAM);
                        signalled = true;
                    }
                }
            }
            stalls = if self.drain(true, true) { 0 } else { stalls + 1 };
            if stalls > MAX_STALLS {
                return Err("The video encoder did not finish".into());
            }
        }
        self.pump_audio(i64::MAX)?;
        stalls = 0;
        while self.audio.as_ref().is_some_and(|a| !a.eos) {
            stalls = if self.drain(false, true) { 0 } else { stalls + 1 };
            if stalls > MAX_STALLS {
                return Err("The audio encoder did not finish".into());
            }
        }
        self.check()?;
        if !self.started {
            return Err(if self.video.is_some() { "The encoder produced no video" } else { "The encoder produced no sound" }.into());
        }
        self.started = false;
        if !ok(unsafe { ffi::AMediaMuxer_stop(self.muxer) }) {
            return Err("Could not finish the video file (is the storage full?)".into());
        }
        Ok(())
    }
}

impl Drop for AndroidEncoder {
    fn drop(&mut self) {
        unsafe {
            if self.started {
                ffi::AMediaMuxer_stop(self.muxer);
            }
            ffi::AMediaMuxer_delete(self.muxer);
        }
    }
}

/// An AAC encoder fed from a raw PCM file.
fn audio_track(pcm: &Path) -> Result<AudioTrack> {
    let pcm = File::open(pcm).map_err(|e| format!("Can't read the mixed audio: {e}"))?;
    let format = Format::new();
    format.set_str(c"mime", c"audio/mp4a-latm");
    format.set_i32(c"sample-rate", SAMPLE_RATE as i32);
    format.set_i32(c"channel-count", CHANNELS as i32);
    format.set_i32(c"bitrate", editor_core::export::AUDIO_BITRATE as i32);
    format.set_i32(c"aac-profile", 2); // AAC LC
    format.set_i32(c"max-input-size", 16_384);
    let raw = unsafe { ffi::AMediaCodec_createEncoderByType(c"audio/mp4a-latm".as_ptr()) };
    let codec = Codec::start(raw, &format, true, "AAC encoder")?;
    Ok(AudioTrack { codec, pcm: std::io::BufReader::new(pcm), fed: 0, input_done: false, track: None, eos: false })
}

#[derive(Default)]
pub struct AndroidBackend {
    probes: Mutex<HashMap<PathBuf, MediaInfo>>,
}

impl AndroidBackend {
    pub fn new() -> Self {
        Self::default()
    }

    fn probe_file(path: &Path) -> Result<MediaInfo> {
        let ex = Extractor::open(path)?;
        let mut info = MediaInfo { duration: 0.0, width: 0, height: 0, has_video: false, has_audio: false };
        let duration = |f: &Format| f.i64(c"durationUs").unwrap_or(0) as f64 / 1e6;
        if let Some((_, f, _)) = ex.track("video/") {
            let (w, h) = (f.i32(c"width").unwrap_or(0).max(0) as u32, f.i32(c"height").unwrap_or(0).max(0) as u32);
            if w > 0 && h > 0 {
                let sideways = f.i32(c"rotation-degrees").unwrap_or(0).rem_euclid(180) == 90;
                (info.width, info.height) = if sideways { (h, w) } else { (w, h) };
                info.has_video = true;
                info.duration = duration(&f);
            }
        }
        if let Some((_, f, _)) = ex.track("audio/") {
            info.has_audio = true;
            info.duration = info.duration.max(duration(&f));
        }
        if !info.has_video && !info.has_audio {
            return Err(format!("{} is not a readable media file", editor_core::media::display_name(path)));
        }
        Ok(info)
    }

    /// A video reader starting at `start_us`, or with `from_key_frame` at
    /// whichever key frame the seek landed on.
    #[allow(clippy::too_many_arguments)]
    fn video_reader(
        &self,
        path: &Path,
        start_us: i64,
        seek: ffi::SeekMode,
        step_us: f64,
        max_w: u32,
        max_h: u32,
        from_key_frame: bool,
    ) -> Result<AndroidVideo> {
        let info = self.probe(path)?;
        if !info.has_video {
            return Err(format!("{} has no video", editor_core::media::display_name(path)));
        }
        // Ask for a standard YUV layout rather than a vendor specific one.
        // And, if it can, for one that is a little faster than the video, so
        // that it gets to a place soon. Large ones are not asked: phones have
        // little to spare for those, and there may be a second video.
        let quick = info.width as u64 * info.height as u64 <= 1920 * 1088;
        let open = |quick: bool| {
            Decoder::open(path, "video/", start_us, seek, |f| {
                f.set_i32(c"color-format", COLOR_YUV420_FLEXIBLE);
                if quick {
                    f.set_i32(c"operating-rate", 60);
                }
            })
        };
        let (dec, format) = if quick { open(true).or_else(|_| open(false))? } else { open(false)? };
        let start_us = if from_key_frame && dec.first_us >= 0 { dec.first_us } else { start_us };
        let width = format.i32(c"width").unwrap_or(0).max(1) as usize;
        let height = format.i32(c"height").unwrap_or(0).max(1) as usize;
        let rotation = format.i32(c"rotation-degrees").unwrap_or(0).rem_euclid(360) as u32;
        let scale = (max_w as f64 / info.width as f64).min(max_h as f64 / info.height as f64).min(1.0);
        Ok(AndroidVideo {
            dec,
            layout: YuvLayout::plain(width, height, width, height, true),
            rotation,
            out_w: ((info.width as f64 * scale).round() as u32).max(2),
            out_h: ((info.height as f64 * scale).round() as u32).max(2),
            start_us: start_us as f64,
            step_us,
            index: 0,
            held: None,
            ahead: None,
            ended: false,
        })
    }
}

impl MediaBackend for AndroidBackend {
    fn probe(&self, path: &Path) -> Result<MediaInfo> {
        if let Some(info) = self.probes.lock().unwrap().get(path) {
            return Ok(info.clone());
        }
        let info = if is_image(path) { image_info(path)? } else { Self::probe_file(path)? };
        self.probes.lock().unwrap().insert(path.to_owned(), info.clone());
        Ok(info)
    }

    fn open_video(&self, path: &Path, start: f64, step: f64, max_w: u32, max_h: u32) -> Result<Box<dyn VideoReader>> {
        let start_us = (start.max(0.0) * 1e6) as i64;
        let seek = ffi::SeekMode::AMEDIAEXTRACTOR_SEEK_PREVIOUS_SYNC;
        Ok(Box::new(self.video_reader(path, start_us, seek, step * 1e6, max_w, max_h, false)?))
    }

    fn thumbnail(&self, path: &Path, time: f64, max_w: u32, max_h: u32) -> Result<Frame> {
        // The key frame closest to `time`: one frame to decode, not dozens.
        let seek = ffi::SeekMode::AMEDIAEXTRACTOR_SEEK_CLOSEST_SYNC;
        let mut reader = self.video_reader(path, (time.max(0.0) * 1e6) as i64, seek, 1e6, max_w, max_h, true)?;
        reader.next_frame().ok_or_else(|| format!("{}: no picture", editor_core::media::display_name(path)))
    }

    fn picture_times(&self, path: &Path, from: f64, to: f64) -> Option<Vec<f64>> {
        let ex = Extractor::open(path).ok()?;
        let (index, ..) = ex.track("video/")?;
        unsafe {
            ffi::AMediaExtractor_selectTrack(ex.ptr, index);
            ffi::AMediaExtractor_seekTo(ex.ptr, (from.max(0.0) * 1e6) as i64, ffi::SeekMode::AMEDIAEXTRACTOR_SEEK_PREVIOUS_SYNC);
        }
        let mut times = Vec::new();
        loop {
            let t = unsafe { ffi::AMediaExtractor_getSampleTime(ex.ptr) };
            // They come in the order of decoding, which is a little off.
            if t < 0 || t as f64 / 1e6 > to + 1.0 {
                break;
            }
            times.push(t as f64 / 1e6);
            if !unsafe { ffi::AMediaExtractor_advance(ex.ptr) } {
                break;
            }
        }
        Some(seen_between(times, from, to))
    }

    fn open_audio(&self, path: &Path, start: f64) -> Result<Box<dyn AudioReader>> {
        let start_us = (start.max(0.0) * 1e6) as i64;
        let (dec, format) = Decoder::open(path, "audio/", start_us, ffi::SeekMode::AMEDIAEXTRACTOR_SEEK_PREVIOUS_SYNC, |_| {})?;
        Ok(Box::new(AndroidAudio {
            dec,
            rate: format.i32(c"sample-rate").filter(|r| *r > 0).unwrap_or(44_100) as f64,
            channels: format.i32(c"channel-count").filter(|c| *c > 0).unwrap_or(2) as usize,
            float: false,
            src: Vec::new(),
            pos: 0.0,
            skip: None,
            start_us,
            ended: false,
        }))
    }

    fn create_encoder(&self, p: &EncodeParams) -> Result<Box<dyn VideoEncoder>> {
        let (w, h) = (p.width as i32, p.height as i32);
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(p.output)
            .map_err(|e| format!("Can't create {}: {e}", p.output.display()))?;
        let muxer = unsafe { ffi::AMediaMuxer_new(file.as_raw_fd(), ffi::OutputFormat::AMEDIAMUXER_OUTPUT_FORMAT_MPEG_4) };
        if muxer.is_null() {
            return Err("Could not create the MP4 writer".into());
        }

        let format = Format::new();
        format.set_str(c"mime", c"video/avc");
        format.set_i32(c"width", w);
        format.set_i32(c"height", h);
        format.set_i32(c"color-format", COLOR_YUV420_SEMI_PLANAR);
        // About 9 Mbit/s at 1080p30 for "High", up to 15 for "Best".
        format.set_i32(c"bitrate", p.bitrate().min(i32::MAX as u32) as i32);
        format.set_i32(c"frame-rate", p.fps as i32);
        format.set_i32(c"i-frame-interval", 1);
        // BT.709, limited range, SDR.
        format.set_i32(c"color-standard", 1);
        format.set_i32(c"color-range", 2);
        format.set_i32(c"color-transfer", 3);
        let raw = unsafe { ffi::AMediaCodec_createEncoderByType(c"video/avc".as_ptr()) };
        let video = match Codec::start(raw, &format, true, &format!("H.264 encoder at {w} × {h}")) {
            Ok(v) => v,
            Err(e) => {
                unsafe { ffi::AMediaMuxer_delete(muxer) };
                return Err(format!("{e}. Try a lower resolution."));
            }
        };
        // Some encoders want padded input rows; they say so here.
        let input = Format(unsafe { ffi::AMediaCodec_getInputFormat(video.0) });
        let padded = |key: &CStr, min: i32| input.i32(key).filter(|v| *v >= min).unwrap_or(min) as usize;
        let (stride, slice_height) = (padded(c"stride", w), padded(c"slice-height", h));

        let mut encoder = AndroidEncoder {
            muxer,
            _file: file,
            video: Some(video),
            audio: None,
            video_track: None,
            video_eos: false,
            started: false,
            pending: Vec::new(),
            stride,
            slice_height,
            fps: p.fps,
            frame: 0,
            failed: None,
        };
        if let Some(pcm) = p.audio_pcm {
            encoder.audio = Some(audio_track(pcm)?);
        }
        Ok(Box::new(encoder))
    }

    fn encode_audio(&self, pcm: &Path, output: &Path) -> Result<()> {
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(output)
            .map_err(|e| format!("Can't create {}: {e}", output.display()))?;
        let muxer = unsafe { ffi::AMediaMuxer_new(file.as_raw_fd(), ffi::OutputFormat::AMEDIAMUXER_OUTPUT_FORMAT_MPEG_4) };
        if muxer.is_null() {
            return Err("Could not create the M4A writer".into());
        }
        let encoder = AndroidEncoder {
            muxer,
            _file: file,
            video: None,
            audio: None,
            video_track: None,
            video_eos: true,
            started: false,
            pending: Vec::new(),
            stride: 0,
            slice_height: 0,
            fps: 30,
            frame: 0,
            failed: None,
        };
        let mut encoder = Box::new(encoder);
        encoder.audio = Some(audio_track(pcm)?);
        encoder.finish()
    }
}
