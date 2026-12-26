//! Implementations of [`editor_core::MediaBackend`].
//!
//! * desktop: the `ffmpeg` / `ffprobe` command line tools
//! * Android: the platform's MediaCodec / MediaExtractor / MediaMuxer

use editor_core::animated::WithGifs;
use editor_core::MediaBackend;
use std::sync::Arc;

#[cfg(target_os = "android")]
pub mod android;
#[cfg(not(target_os = "android"))]
pub mod ffmpeg;
pub mod yuv;

/// The media backend for the platform the app is running on.
pub fn default_backend() -> Result<Arc<dyn MediaBackend>, String> {
    #[cfg(target_os = "android")]
    let backend = android::AndroidBackend::new();
    #[cfg(not(target_os = "android"))]
    let backend = ffmpeg::FfmpegBackend::new()?;
    Ok(Arc::new(WithGifs(Arc::new(backend))))
}
