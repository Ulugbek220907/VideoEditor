//! Choices remembered between sessions.

use editor_core::export::{AudioFormat, Quality};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Where exported videos go on a phone.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum SaveTo {
    /// The camera roll (DCIM/Camera), which every gallery app shows first.
    CameraRoll,
    /// An album of the app's own (Movies/<app name>).
    Album,
}

/// What an export makes.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum ExportKind {
    Video,
    Sound(AudioFormat),
    /// A silent moving picture that starts over and over.
    Gif,
    /// The one picture at the playhead.
    Picture,
}

impl ExportKind {
    pub fn is_sound(self) -> bool {
        matches!(self, ExportKind::Sound(_))
    }

    pub fn extension(self) -> &'static str {
        match self {
            ExportKind::Video => "mp4",
            ExportKind::Sound(f) => f.extension(),
            ExportKind::Gif => "gif",
            ExportKind::Picture => "jpg",
        }
    }

    pub fn mime(self) -> &'static str {
        match self {
            ExportKind::Video => "video/mp4",
            ExportKind::Sound(AudioFormat::M4a) => "audio/mp4",
            ExportKind::Sound(AudioFormat::Wav) => "audio/wav",
            ExportKind::Gif => "image/gif",
            ExportKind::Picture => "image/jpeg",
        }
    }
}

/// The export settings used last time.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct ExportPrefs {
    pub kind: ExportKind,
    /// Short side of the video in pixels; `None`: the project's own.
    pub short: Option<u32>,
    pub fps: u32,
    pub quality: Quality,
    pub audio: bool,
    /// Short side and pictures per second of GIFs.
    pub gif: (u32, u32),
    /// Where videos are saved on a computer; `None`: the Videos folder.
    pub folder: Option<PathBuf>,
}

impl Default for ExportPrefs {
    fn default() -> Self {
        ExportPrefs { kind: ExportKind::Video, short: None, fps: 30, quality: Quality::High, audio: true, gif: (360, 15), folder: None }
    }
}

/// How captions are made from speech.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct CaptionPrefs {
    /// The language's short name; `None`: found out by listening.
    pub language: Option<String>,
    /// The languages chosen last.
    pub recent: Vec<String>,
    /// The most letters in a line.
    pub letters: usize,
    pub english: bool,
}

impl Default for CaptionPrefs {
    fn default() -> Self {
        CaptionPrefs { language: None, recent: Vec::new(), letters: 22, english: false }
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Prefs {
    /// The language of the app; `None`: the device's.
    pub language: Option<String>,
    /// Snap moved and trimmed timeline items to nearby edges.
    pub snap: bool,
    pub save_to: SaveTo,
    /// The hint about dragging clips has been shown.
    pub tip_shown: bool,
    /// How often was told that things are held before they are moved.
    pub hold_tips: u8,
    /// Whether to say once that two fingers zoom the timeline.
    pub zoom_tip: bool,
    /// The share of the room under the picture chosen for the timeline on
    /// phones; `None`: what it needs.
    pub timeline: Option<f32>,
    pub export: ExportPrefs,
    /// Play the video's sound while a voice is recorded.
    pub hear_recording: bool,
    /// The media library on the left of the desktop layout.
    pub show_library: bool,
    /// Show on upright videos what the buttons of other apps will cover.
    pub safe_zones: bool,
    pub captions: CaptionPrefs,
    /// The voice that reads texts aloud, and how fast.
    pub voice: Option<String>,
    pub reading_speed: f32,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs { language: None, snap: true, save_to: SaveTo::CameraRoll, tip_shown: false, hold_tips: 0, zoom_tip: true, timeline: None, export: ExportPrefs::default(), hear_recording: false, show_library: true, safe_zones: false, captions: CaptionPrefs::default(), voice: None, reading_speed: 1.0 }
    }
}

impl Prefs {
    pub fn load(path: &Path) -> Prefs {
        std::fs::read_to_string(path).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) {
        let json = serde_json::to_string_pretty(self).expect("prefs serialize");
        if let Err(e) = std::fs::write(path, json) {
            log::error!("saving {}: {e}", path.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_defaults() {
        let path = std::env::temp_dir().join(format!("prefs-{}.json", std::process::id()));
        assert_eq!(Prefs::load(&path), Prefs::default());
        let mut p = Prefs { snap: false, save_to: SaveTo::Album, tip_shown: true, ..Prefs::default() };
        p.export.kind = ExportKind::Sound(AudioFormat::Wav);
        p.export.folder = Some(PathBuf::from("/tmp/out"));
        p.save(&path);
        assert_eq!(Prefs::load(&path), p);
        // Older files without newer fields still load.
        std::fs::write(&path, r#"{"snap": false}"#).unwrap();
        assert_eq!(Prefs::load(&path), Prefs { snap: false, ..Prefs::default() });
        std::fs::remove_file(path).unwrap();
    }
}
