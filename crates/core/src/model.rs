//! Project data model and timeline editing operations.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Shortest allowed clip length on the timeline, in seconds.
pub const MIN_CLIP: f64 = 0.1;
/// Default length of a still image clip, in seconds.
pub const IMAGE_DURATION: f64 = 3.0;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Resolution {
    /// 1080p
    K1,
    /// 1440p
    K2,
    /// 2160p
    K4,
}

impl Resolution {
    pub const ALL: [Resolution; 3] = [Resolution::K1, Resolution::K2, Resolution::K4];

    pub fn short_side(self) -> u32 {
        match self {
            Resolution::K1 => 1080,
            Resolution::K2 => 1440,
            Resolution::K4 => 2160,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Resolution::K1 => "1K",
            Resolution::K2 => "2K",
            Resolution::K4 => "4K",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Orientation {
    /// 9:16
    Portrait,
    /// 16:9
    Landscape,
}

impl Orientation {
    pub const ALL: [Orientation; 2] = [Orientation::Portrait, Orientation::Landscape];

    pub fn label(self) -> &'static str {
        match self {
            Orientation::Portrait => "9:16",
            Orientation::Landscape => "16:9",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
pub struct Settings {
    pub resolution: Resolution,
    pub orientation: Orientation,
    pub fps: u32,
}

impl Settings {
    pub fn new(resolution: Resolution, orientation: Orientation) -> Self {
        Settings { resolution, orientation, fps: 30 }
    }

    /// Output size in pixels, `(width, height)`.
    pub fn size(&self) -> (u32, u32) {
        let short = self.resolution.short_side();
        let long = short * 16 / 9;
        match self.orientation {
            Orientation::Landscape => (long, short),
            Orientation::Portrait => (short, long),
        }
    }

    /// Width divided by height.
    pub fn aspect(&self) -> f32 {
        let (w, h) = self.size();
        w as f32 / h as f32
    }

    /// A size with the project's aspect ratio whose short side is at most
    /// `short` pixels (used for previews). Both sides are even.
    pub fn scaled_size(&self, short: u32) -> (u32, u32) {
        let (w, h) = self.size();
        let s = short.min(w.min(h)) as f64 / w.min(h) as f64;
        let even = |v: u32| (((v as f64 * s).round() as u32) / 2 * 2).max(2);
        (even(w), even(h))
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum ClipKind {
    Video,
    Image,
}

/// How a clip whose aspect ratio differs from the project is placed.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fit {
    /// Whole clip visible, black bars.
    Fit,
    /// Clip covers the frame, edges cropped.
    Fill,
    /// Whole clip visible over a blurred copy of itself.
    Blur,
}

impl Fit {
    pub const ALL: [Fit; 3] = [Fit::Fit, Fit::Fill, Fit::Blur];
    pub fn label(self) -> &'static str {
        match self {
            Fit::Fit => "Fit",
            Fit::Fill => "Fill",
            Fit::Blur => "Blur",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Filter {
    None,
    Mono,
    Sepia,
    Warm,
    Cool,
    Vivid,
    Faded,
}

impl Filter {
    pub const ALL: [Filter; 7] = [
        Filter::None,
        Filter::Mono,
        Filter::Sepia,
        Filter::Warm,
        Filter::Cool,
        Filter::Vivid,
        Filter::Faded,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Filter::None => "Original",
            Filter::Mono => "Mono",
            Filter::Sepia => "Sepia",
            Filter::Warm => "Warm",
            Filter::Cool => "Cool",
            Filter::Vivid => "Vivid",
            Filter::Faded => "Faded",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum TransitionKind {
    None,
    CrossFade,
    DipToBlack,
    Slide,
    Wipe,
}

impl TransitionKind {
    pub const ALL: [TransitionKind; 5] = [
        TransitionKind::None,
        TransitionKind::CrossFade,
        TransitionKind::DipToBlack,
        TransitionKind::Slide,
        TransitionKind::Wipe,
    ];
    pub fn label(self) -> &'static str {
        match self {
            TransitionKind::None => "None",
            TransitionKind::CrossFade => "Fade",
            TransitionKind::DipToBlack => "Dip",
            TransitionKind::Slide => "Slide",
            TransitionKind::Wipe => "Wipe",
        }
    }
}

/// Transition from the previous clip into the clip that owns it. The two
/// clips overlap on the timeline for its duration.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
pub struct Transition {
    pub kind: TransitionKind,
    pub duration: f64,
}

impl Default for Transition {
    fn default() -> Self {
        Transition { kind: TransitionKind::None, duration: 0.5 }
    }
}

/// Where the picture sits in the frame, on top of its [`Fit`] mode.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(default)]
pub struct Transform {
    /// Offset of the picture's centre from the frame centre, as a fraction
    /// of frame width / height.
    pub x: f32,
    pub y: f32,
    pub scale: f32,
    /// Clockwise, in degrees.
    pub rotation: f32,
    pub mirror: bool,
}

impl Default for Transform {
    fn default() -> Self {
        Transform { x: 0.0, y: 0.0, scale: 1.0, rotation: 0.0, mirror: false }
    }
}

impl Transform {
    pub fn is_identity(&self) -> bool {
        *self == Transform::default()
    }
}

/// Colour grading. Every value runs from -1 to 1, 0 leaves the picture
/// unchanged.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug, Default)]
#[serde(default)]
pub struct Adjust {
    pub brightness: f32,
    pub contrast: f32,
    pub saturation: f32,
    /// Negative is cooler (blue), positive warmer (orange).
    pub warmth: f32,
    /// Negative is greener, positive more magenta.
    pub tint: f32,
    pub highlights: f32,
    pub shadows: f32,
}

impl Adjust {
    pub fn is_identity(&self) -> bool {
        *self == Adjust::default()
    }
}

/// Makes one colour of the picture transparent (green screen, or a plain
/// background behind a logo).
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
pub struct ChromaKey {
    pub color: [u8; 3],
    /// How far from `color` a pixel may be and still vanish, 0..1.
    pub tolerance: f32,
}

fn one() -> f32 {
    1.0
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Clip {
    pub id: u64,
    pub path: PathBuf,
    pub kind: ClipKind,
    pub src_width: u32,
    pub src_height: u32,
    /// Length of the source media in seconds (unused for images).
    pub src_duration: f64,
    pub has_audio: bool,
    /// In point, in source seconds.
    pub start: f64,
    /// Out point, in source seconds.
    pub end: f64,
    pub speed: f64,
    pub fit: Fit,
    pub filter: Filter,
    pub volume: f32,
    pub transition: Transition,
    #[serde(default)]
    pub xform: Transform,
    #[serde(default)]
    pub adjust: Adjust,
    /// Used by overlays: 0 is invisible, 1 solid.
    #[serde(default = "one")]
    pub opacity: f32,
    /// Used by overlays: background removal.
    #[serde(default)]
    pub key: Option<ChromaKey>,
}

/// A picture or video layered on top of the main track.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Overlay {
    pub clip: Clip,
    /// Timeline position in seconds.
    pub start: f64,
}

impl Clip {
    /// Length on the timeline in seconds.
    pub fn duration(&self) -> f64 {
        (self.end - self.start) / self.speed
    }

    /// Longest allowed out point.
    pub fn max_end(&self) -> f64 {
        match self.kind {
            ClipKind::Video => self.src_duration,
            ClipKind::Image => 600.0,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct TextOverlay {
    pub id: u64,
    pub text: String,
    /// Timeline start in seconds.
    pub start: f64,
    pub duration: f64,
    /// Centre position, 0..1 of frame width / height.
    pub x: f32,
    pub y: f32,
    /// Line height as a fraction of frame height.
    pub size: f32,
    pub color: [u8; 3],
    /// Draw a translucent box behind the text.
    pub background: bool,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct AudioClip {
    pub id: u64,
    pub path: PathBuf,
    pub src_duration: f64,
    /// Timeline position in seconds.
    pub start: f64,
    /// In / out points in source seconds.
    pub src_in: f64,
    pub src_out: f64,
    pub volume: f32,
    pub fade_in: f64,
    pub fade_out: f64,
}

impl AudioClip {
    pub fn duration(&self) -> f64 {
        self.src_out - self.src_in
    }
}

/// What the media backend reports about a file.
#[derive(Clone, Debug, PartialEq)]
pub struct MediaInfo {
    pub duration: f64,
    /// Display size (rotation already applied). Zero when there is no video.
    pub width: u32,
    pub height: u32,
    pub has_video: bool,
    pub has_audio: bool,
}

/// Position of a clip on the timeline, in seconds.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Span {
    pub start: f64,
    pub end: f64,
    /// Length of the transition overlap with the previous clip.
    pub overlap: f64,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Project {
    pub name: String,
    pub settings: Settings,
    pub clips: Vec<Clip>,
    pub texts: Vec<TextOverlay>,
    pub audio: Vec<AudioClip>,
    /// Layers above the main track, bottom to top.
    #[serde(default)]
    pub overlays: Vec<Overlay>,
    next_id: u64,
}

impl Project {
    pub fn new(name: impl Into<String>, settings: Settings) -> Self {
        Project {
            name: name.into(),
            settings,
            clips: Vec::new(),
            texts: Vec::new(),
            audio: Vec::new(),
            overlays: Vec::new(),
            next_id: 1,
        }
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("project serializes")
    }

    pub fn from_json(s: &str) -> Result<Self, String> {
        serde_json::from_str(s).map_err(|e| e.to_string())
    }

    fn new_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    /// Timeline position of every clip, in order.
    pub fn layout(&self) -> Vec<Span> {
        let mut spans: Vec<Span> = Vec::with_capacity(self.clips.len());
        for (i, clip) in self.clips.iter().enumerate() {
            let dur = clip.duration();
            let (start, overlap) = match spans.last() {
                None => (0.0, 0.0),
                Some(prev) => {
                    let overlap = if clip.transition.kind == TransitionKind::None {
                        0.0
                    } else {
                        let prev_dur = self.clips[i - 1].duration();
                        clip.transition.duration.min(prev_dur / 2.0).min(dur / 2.0).max(0.0)
                    };
                    (prev.end - overlap, overlap)
                }
            };
            spans.push(Span { start, end: start + dur, overlap });
        }
        spans
    }

    /// End of the video track.
    pub fn video_duration(&self) -> f64 {
        self.layout().last().map_or(0.0, |s| s.end)
    }

    /// Total length of the exported video: the video track, or if there are
    /// no clips, the longest text / audio item.
    pub fn duration(&self) -> f64 {
        let video = self.video_duration();
        if video > 0.0 {
            return video;
        }
        let texts = self.texts.iter().map(|t| t.start + t.duration);
        let audio = self.audio.iter().map(|a| a.start + a.duration());
        let overlays = self.overlays.iter().map(|o| o.start + o.clip.duration());
        texts.chain(audio).chain(overlays).fold(0.0, f64::max)
    }

    pub fn total_frames(&self) -> u64 {
        (self.duration() * self.settings.fps as f64).round() as u64
    }

    pub fn clip_index(&self, id: u64) -> Option<usize> {
        self.clips.iter().position(|c| c.id == id)
    }

    pub fn clip(&self, id: u64) -> Option<&Clip> {
        self.clips.iter().find(|c| c.id == id)
    }

    pub fn clip_mut(&mut self, id: u64) -> Option<&mut Clip> {
        self.clips.iter_mut().find(|c| c.id == id)
    }

    /// Index of the clip under timeline time `t` (the incoming clip during a
    /// transition).
    pub fn clip_at(&self, t: f64) -> Option<usize> {
        let spans = self.layout();
        spans.iter().rposition(|s| t >= s.start && t < s.end)
    }

    /// Appends a clip (or inserts it at `index`) and returns its id.
    pub fn add_clip(&mut self, path: PathBuf, kind: ClipKind, info: &MediaInfo, index: Option<usize>) -> u64 {
        let id = self.new_id();
        let end = match kind {
            ClipKind::Video => info.duration,
            ClipKind::Image => IMAGE_DURATION,
        };
        let clip = Clip {
            id,
            path,
            kind,
            src_width: info.width,
            src_height: info.height,
            src_duration: info.duration,
            has_audio: info.has_audio && kind == ClipKind::Video,
            start: 0.0,
            end,
            speed: 1.0,
            fit: Fit::Fit,
            filter: Filter::None,
            volume: 1.0,
            transition: Transition::default(),
            xform: Transform::default(),
            adjust: Adjust::default(),
            opacity: 1.0,
            key: None,
        };
        let index = index.unwrap_or(self.clips.len()).min(self.clips.len());
        self.clips.insert(index, clip);
        id
    }

    /// Inserts a copy of a clip right after it and returns the copy's id.
    pub fn duplicate_clip(&mut self, id: u64) -> Option<u64> {
        let index = self.clip_index(id)?;
        let mut copy = self.clips[index].clone();
        copy.id = self.new_id();
        copy.transition = Transition::default();
        let new_id = copy.id;
        self.clips.insert(index + 1, copy);
        Some(new_id)
    }

    pub fn remove_clip(&mut self, id: u64) -> bool {
        let before = self.clips.len();
        self.clips.retain(|c| c.id != id);
        self.clips.len() != before
    }

    /// Moves a clip to a new position in the sequence.
    pub fn move_clip(&mut self, id: u64, new_index: usize) -> bool {
        let Some(from) = self.clip_index(id) else { return false };
        let to = new_index.min(self.clips.len() - 1);
        if from == to {
            return false;
        }
        let clip = self.clips.remove(from);
        self.clips.insert(to, clip);
        true
    }

    /// Splits the clip under timeline time `t` in two. Returns the id of the
    /// new second half, or `None` when `t` is too close to a clip edge.
    pub fn split_at(&mut self, t: f64) -> Option<u64> {
        let index = self.clip_at(t)?;
        let span = self.layout()[index];
        let clip = &self.clips[index];
        if t - span.start < MIN_CLIP || span.end - t < MIN_CLIP {
            return None;
        }
        let cut = clip.start + (t - span.start) * clip.speed;
        let mut second = clip.clone();
        second.start = cut;
        second.transition = Transition::default();
        second.id = self.new_id();
        let id = second.id;
        self.clips[index].end = cut;
        self.clips.insert(index + 1, second);
        Some(id)
    }

    /// Sets a clip's in / out points (source seconds), clamped to the media.
    pub fn trim_clip(&mut self, id: u64, start: f64, end: f64) {
        if let Some(c) = self.any_clip_mut(id) {
            let min_len = MIN_CLIP * c.speed;
            let max_end = c.max_end().max(min_len);
            let start = start.clamp(0.0, max_end - min_len);
            let end = end.clamp(start + min_len, max_end);
            c.start = start;
            c.end = end;
        }
    }

    /// A main track clip or an overlay's clip.
    pub fn any_clip(&self, id: u64) -> Option<&Clip> {
        self.clip(id).or_else(|| self.overlays.iter().map(|o| &o.clip).find(|c| c.id == id))
    }

    pub fn any_clip_mut(&mut self, id: u64) -> Option<&mut Clip> {
        self.clips.iter_mut().chain(self.overlays.iter_mut().map(|o| &mut o.clip)).find(|c| c.id == id)
    }

    /// Adds a layer on top of everything, starting at timeline time `start`.
    pub fn add_overlay(&mut self, path: PathBuf, kind: ClipKind, info: &MediaInfo, start: f64) -> u64 {
        // Build the clip the usual way, then lift it off the main track.
        let id = self.add_clip(path, kind, info, None);
        let mut clip = self.clips.pop().expect("clip was just added");
        clip.xform.scale = 0.5;
        self.overlays.push(Overlay { clip, start });
        id
    }

    pub fn overlay_mut(&mut self, id: u64) -> Option<&mut Overlay> {
        self.overlays.iter_mut().find(|o| o.clip.id == id)
    }

    pub fn remove_overlay(&mut self, id: u64) -> bool {
        let before = self.overlays.len();
        self.overlays.retain(|o| o.clip.id != id);
        self.overlays.len() != before
    }

    /// Moves an overlay one step towards the front (`true`) or the back.
    pub fn raise_overlay(&mut self, id: u64, front: bool) -> bool {
        let Some(i) = self.overlays.iter().position(|o| o.clip.id == id) else { return false };
        let j = if front { i + 1 } else { i.wrapping_sub(1) };
        if j >= self.overlays.len() {
            return false;
        }
        self.overlays.swap(i, j);
        true
    }

    pub fn set_speed(&mut self, id: u64, speed: f64) {
        if let Some(c) = self.any_clip_mut(id) {
            if c.kind == ClipKind::Video {
                c.speed = speed.clamp(0.25, 4.0);
                if c.duration() < MIN_CLIP {
                    c.speed = (c.end - c.start) / MIN_CLIP;
                }
            }
        }
    }

    pub fn add_text(&mut self, text: impl Into<String>, start: f64) -> u64 {
        let id = self.new_id();
        self.texts.push(TextOverlay {
            id,
            text: text.into(),
            start,
            duration: 3.0,
            x: 0.5,
            y: 0.5,
            size: 0.06,
            color: [255, 255, 255],
            background: false,
        });
        id
    }

    pub fn text_mut(&mut self, id: u64) -> Option<&mut TextOverlay> {
        self.texts.iter_mut().find(|t| t.id == id)
    }

    pub fn remove_text(&mut self, id: u64) -> bool {
        let before = self.texts.len();
        self.texts.retain(|t| t.id != id);
        self.texts.len() != before
    }

    pub fn add_audio(&mut self, path: PathBuf, src_duration: f64, start: f64) -> u64 {
        let id = self.new_id();
        self.audio.push(AudioClip {
            id,
            path,
            src_duration,
            start,
            src_in: 0.0,
            src_out: src_duration,
            volume: 1.0,
            fade_in: 0.0,
            fade_out: 0.0,
        });
        id
    }

    pub fn audio_mut(&mut self, id: u64) -> Option<&mut AudioClip> {
        self.audio.iter_mut().find(|a| a.id == id)
    }

    pub fn remove_audio(&mut self, id: u64) -> bool {
        let before = self.audio.len();
        self.audio.retain(|a| a.id != id);
        self.audio.len() != before
    }

    /// Splits the audio clip with this id at timeline time `t`.
    pub fn split_audio(&mut self, id: u64, t: f64) -> Option<u64> {
        let index = self.audio.iter().position(|a| a.id == id)?;
        let a = &self.audio[index];
        let local = t - a.start;
        if local < MIN_CLIP || a.duration() - local < MIN_CLIP {
            return None;
        }
        let mut second = a.clone();
        second.start = t;
        second.src_in = a.src_in + local;
        second.fade_in = 0.0;
        second.id = self.new_id();
        let new_id = second.id;
        let first = &mut self.audio[index];
        first.src_out = first.src_in + local;
        first.fade_out = 0.0;
        self.audio.insert(index + 1, second);
        Some(new_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(d: f64) -> MediaInfo {
        MediaInfo { duration: d, width: 1920, height: 1080, has_video: true, has_audio: true }
    }

    fn project() -> Project {
        let mut p = Project::new("t", Settings::new(Resolution::K1, Orientation::Portrait));
        p.add_clip("a.mp4".into(), ClipKind::Video, &info(10.0), None);
        p.add_clip("b.mp4".into(), ClipKind::Video, &info(4.0), None);
        p
    }

    #[test]
    fn sizes() {
        use Orientation::*;
        use Resolution::*;
        assert_eq!(Settings::new(K1, Landscape).size(), (1920, 1080));
        assert_eq!(Settings::new(K2, Landscape).size(), (2560, 1440));
        assert_eq!(Settings::new(K4, Landscape).size(), (3840, 2160));
        assert_eq!(Settings::new(K1, Portrait).size(), (1080, 1920));
        assert_eq!(Settings::new(K2, Portrait).size(), (1440, 2560));
        assert_eq!(Settings::new(K4, Portrait).size(), (2160, 3840));
        assert_eq!(Settings::new(K4, Portrait).scaled_size(360), (360, 640));
    }

    #[test]
    fn layout_and_transition_overlap() {
        let mut p = project();
        assert_eq!(p.duration(), 14.0);
        p.clips[1].transition = Transition { kind: TransitionKind::CrossFade, duration: 1.0 };
        let l = p.layout();
        assert_eq!(l[1].start, 9.0);
        assert_eq!(p.duration(), 13.0);
        // Overlap is limited to half of the shorter clip.
        p.clips[1].transition.duration = 10.0;
        assert_eq!(p.layout()[1].overlap, 2.0);
    }

    #[test]
    fn split_trim_speed_reorder() {
        let mut p = project();
        let new = p.split_at(4.0).unwrap();
        assert_eq!(p.clips.len(), 3);
        assert_eq!(p.clips[0].end, 4.0);
        assert_eq!(p.clips[1].id, new);
        assert_eq!(p.clips[1].start, 4.0);
        assert_eq!(p.duration(), 14.0);
        assert!(p.split_at(4.01).is_none());

        p.set_speed(new, 2.0);
        assert_eq!(p.clips[1].duration(), 3.0);
        // Split inside a sped-up clip maps to source time.
        let third = p.split_at(5.0).unwrap();
        assert_eq!(p.clip(third).unwrap().start, 6.0);

        let first = p.clips[0].id;
        p.trim_clip(first, 1.0, 99.0);
        assert_eq!((p.clips[0].start, p.clips[0].end), (1.0, 10.0));

        assert!(p.move_clip(first, 99));
        assert_eq!(p.clips.last().unwrap().id, first);
        assert!(p.remove_clip(first));
        assert!(!p.remove_clip(first));
    }

    #[test]
    fn json_round_trip() {
        let mut p = project();
        p.add_text("hello", 1.0);
        p.add_audio("m.mp3".into(), 30.0, 0.0);
        let q = Project::from_json(&p.to_json()).unwrap();
        assert_eq!(p, q);
    }

    #[test]
    fn old_project_files_still_load() {
        // A clip saved before transform / colour grading existed.
        let mut p = project();
        let id = p.clips[0].id;
        let dup = p.duplicate_clip(id).unwrap();
        assert_eq!(p.clips[1].id, dup);
        let mut json: serde_json::Value = serde_json::from_str(&p.to_json()).unwrap();
        for c in json["clips"].as_array_mut().unwrap() {
            c.as_object_mut().unwrap().remove("xform");
            c.as_object_mut().unwrap().remove("adjust");
        }
        let q = Project::from_json(&json.to_string()).unwrap();
        assert!(q.clips[0].xform.is_identity() && q.clips[0].adjust.is_identity());
    }

    #[test]
    fn overlays() {
        let mut p = project();
        let a = p.add_overlay("logo.png".into(), ClipKind::Image, &info(0.0), 1.0);
        let b = p.add_overlay("pip.mp4".into(), ClipKind::Video, &info(5.0), 2.0);
        assert_eq!((p.clips.len(), p.overlays.len()), (2, 2));
        assert_eq!(p.any_clip(a).unwrap().xform.scale, 0.5);
        p.set_speed(b, 2.0);
        assert_eq!(p.any_clip(b).unwrap().duration(), 2.5);
        assert!(p.raise_overlay(a, true) && !p.raise_overlay(a, true));
        assert_eq!(p.overlays[1].clip.id, a);
        assert!(p.remove_overlay(b) && p.overlay_mut(b).is_none());
        let q = Project::from_json(&p.to_json()).unwrap();
        assert_eq!(p, q);
    }

    #[test]
    fn audio_split() {
        let mut p = project();
        let a = p.add_audio("m.mp3".into(), 30.0, 2.0);
        let b = p.split_audio(a, 12.0).unwrap();
        assert_eq!(p.audio[0].src_out, 10.0);
        let second = p.audio.iter().find(|x| x.id == b).unwrap();
        assert_eq!((second.start, second.src_in, second.src_out), (12.0, 10.0, 30.0));
    }
}
