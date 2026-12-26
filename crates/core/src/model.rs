//! Project data model and timeline editing operations.

use crate::mix::Mix;
use crate::effects::{Effect, Moment};
use crate::steady::Steady;
use crate::keys::{keyed, Keys};
use crate::motion::{Anims, Motion};
use crate::pace::{Pace, SpeedPoint, MAX_SPEED, MIN_SPEED};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Shortest allowed clip length on the timeline, in seconds.
pub const MIN_CLIP: f64 = 0.1;
/// Default length of a still image clip, in seconds.
pub const IMAGE_DURATION: f64 = 3.0;
/// Longest side of a finished video, in pixels.
const MAX_SIDE: f64 = 3840.0;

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
            Resolution::K1 => "1080p",
            Resolution::K2 => "2K",
            Resolution::K4 => "4K",
        }
    }
}

/// The shape of the video.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Orientation {
    /// 9:16
    Portrait,
    /// 16:9
    Landscape,
    /// 1:1
    Square,
    /// 4:5
    Feed,
    /// 3:4
    Tall,
    /// 4:3
    Classic,
    /// 21:9
    Cinema,
}

impl Orientation {
    pub const ALL: [Orientation; 7] = [
        Orientation::Portrait,
        Orientation::Landscape,
        Orientation::Square,
        Orientation::Feed,
        Orientation::Tall,
        Orientation::Classic,
        Orientation::Cinema,
    ];

    /// Width and height in small whole numbers.
    pub fn ratio(self) -> (u32, u32) {
        match self {
            Orientation::Portrait => (9, 16),
            Orientation::Landscape => (16, 9),
            Orientation::Square => (1, 1),
            Orientation::Feed => (4, 5),
            Orientation::Tall => (3, 4),
            Orientation::Classic => (4, 3),
            Orientation::Cinema => (21, 9),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Orientation::Portrait => "9:16",
            Orientation::Landscape => "16:9",
            Orientation::Square => "1:1",
            Orientation::Feed => "4:5",
            Orientation::Tall => "3:4",
            Orientation::Classic => "4:3",
            Orientation::Cinema => "21:9",
        }
    }

    /// What the shape is mostly used for.
    pub fn caption(self) -> &'static str {
        match self {
            Orientation::Portrait => "Reels, Shorts",
            Orientation::Landscape => "YouTube, TV",
            Orientation::Square => "Square post",
            Orientation::Feed => "Feed post",
            Orientation::Tall => "Tall photo",
            Orientation::Classic => "Classic",
            Orientation::Cinema => "Cinema",
        }
    }

    /// The shape closest to a picture of the given size.
    pub fn nearest(width: u32, height: u32) -> Self {
        let want = (width.max(1) as f64 / height.max(1) as f64).ln();
        let off = |o: &Orientation| {
            let (w, h) = o.ratio();
            ((w as f64 / h as f64).ln() - want).abs()
        };
        Orientation::ALL.into_iter().min_by(|a, b| off(a).total_cmp(&off(b))).unwrap_or(Orientation::Portrait)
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
        let (rw, rh) = self.orientation.ratio();
        let short = self.resolution.short_side();
        let even = |v: f64| (v.round() as u32 / 2 * 2).max(2);
        let long = short as f64 * rw.max(rh) as f64 / rw.min(rh) as f64;
        // Phones' encoders stop at 4K: very wide shapes get lower instead.
        let k = (MAX_SIDE / long).min(1.0);
        let (short, long) = (even(short as f64 * k), even(long * k));
        if rw >= rh {
            (long, short)
        } else {
            (short, long)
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

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Filter {
    None,
    Mono,
    Sepia,
    Warm,
    Cool,
    Vivid,
    Faded,
    Film,
    Vintage,
    Retro,
    Matte,
    Bleach,
    Cinematic,
    Moody,
    Dramatic,
    Noir,
    Golden,
    Summer,
    Pastel,
    Arctic,
    Sunset,
    Neon,
}

/// The groups filters are shown in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FilterGroup {
    Basic,
    Film,
    Cinema,
    Mood,
}

impl FilterGroup {
    pub const ALL: [FilterGroup; 4] = [FilterGroup::Basic, FilterGroup::Film, FilterGroup::Cinema, FilterGroup::Mood];

    pub fn label(self) -> &'static str {
        match self {
            FilterGroup::Basic => "Basic",
            FilterGroup::Film => "Film",
            FilterGroup::Cinema => "Cinema",
            FilterGroup::Mood => "Mood",
        }
    }
}

impl Filter {
    pub const ALL: [Filter; 22] = [
        Filter::None,
        Filter::Mono,
        Filter::Sepia,
        Filter::Warm,
        Filter::Cool,
        Filter::Vivid,
        Filter::Faded,
        Filter::Film,
        Filter::Vintage,
        Filter::Retro,
        Filter::Matte,
        Filter::Bleach,
        Filter::Cinematic,
        Filter::Moody,
        Filter::Dramatic,
        Filter::Noir,
        Filter::Golden,
        Filter::Summer,
        Filter::Pastel,
        Filter::Arctic,
        Filter::Sunset,
        Filter::Neon,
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
            Filter::Film => "Film",
            Filter::Vintage => "Vintage",
            Filter::Retro => "Retro",
            Filter::Matte => "Matte",
            Filter::Bleach => "Bleach",
            Filter::Cinematic => "Cinematic",
            Filter::Moody => "Moody",
            Filter::Dramatic => "Dramatic",
            Filter::Noir => "Noir",
            Filter::Golden => "Golden hour",
            Filter::Summer => "Summer",
            Filter::Pastel => "Pastel",
            Filter::Arctic => "Arctic",
            Filter::Sunset => "Sunset",
            Filter::Neon => "Neon",
        }
    }

    pub fn group(self) -> FilterGroup {
        use Filter::*;
        match self {
            None | Mono | Sepia | Warm | Cool | Vivid | Faded => FilterGroup::Basic,
            Film | Vintage | Retro | Matte | Bleach => FilterGroup::Film,
            Cinematic | Moody | Dramatic | Noir => FilterGroup::Cinema,
            Golden | Summer | Pastel | Arctic | Sunset | Neon => FilterGroup::Mood,
        }
    }
}

/// The shapes a mask can cut out of a picture.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum MaskShape {
    Circle,
    Rectangle,
    Rounded,
    Heart,
    Star,
    /// Everything on one side of a line (split screens).
    Linear,
    /// A band across the picture.
    Band,
}

impl MaskShape {
    pub const ALL: [MaskShape; 7] =
        [MaskShape::Circle, MaskShape::Rectangle, MaskShape::Rounded, MaskShape::Heart, MaskShape::Star, MaskShape::Linear, MaskShape::Band];

    pub fn label(self) -> &'static str {
        match self {
            MaskShape::Circle => "Circle",
            MaskShape::Rectangle => "Rectangle",
            MaskShape::Rounded => "Rounded",
            MaskShape::Heart => "Heart",
            MaskShape::Star => "Star",
            MaskShape::Linear => "Split",
            MaskShape::Band => "Band",
        }
    }
}

/// Shows only part of a picture. Positions are relative to the picture:
/// `x`, `y` move the shape's centre by fractions of the picture's width and
/// height; `w`, `h` and `feather` are fractions of its shorter side.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(default)]
pub struct Mask {
    pub shape: MaskShape,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// Clockwise, in degrees.
    pub rotation: f32,
    /// Softness of the edge.
    pub feather: f32,
    /// Show the outside instead of the inside.
    pub invert: bool,
}

impl Default for Mask {
    fn default() -> Self {
        Mask { shape: MaskShape::Circle, x: 0.0, y: 0.0, w: 0.8, h: 0.8, rotation: 0.0, feather: 0.0, invert: false }
    }
}

impl Mask {
    pub fn new(shape: MaskShape) -> Self {
        let (w, h) = match shape {
            MaskShape::Rectangle | MaskShape::Rounded => (0.9, 0.6),
            MaskShape::Linear => (1.0, 1.0),
            MaskShape::Band => (1.0, 0.35),
            _ => (0.8, 0.8),
        };
        Mask { shape, w, h, ..Mask::default() }
    }

    /// How much of the picture's pixel at `(px, py)` (in a picture of
    /// `width` x `height` pixels) shows, 0..1.
    pub fn coverage(&self, px: f32, py: f32, width: f32, height: f32) -> f32 {
        let short = width.min(height);
        let (cx, cy) = (width * (0.5 + self.x), height * (0.5 + self.y));
        let (sin, cos) = self.rotation.to_radians().sin_cos();
        let p = crate::sdf::unrotate([px - cx, py - cy], sin, cos);
        let half = [(self.w * short / 2.0).max(0.5), (self.h * short / 2.0).max(0.5)];
        use crate::sdf;
        let d = match self.shape {
            MaskShape::Circle => sdf::ellipse(p, half),
            MaskShape::Rectangle => sdf::rect(p, half),
            MaskShape::Rounded => sdf::rounded(p, half, half[0].min(half[1]) * 0.35),
            MaskShape::Heart => sdf::heart(p, half),
            MaskShape::Star => sdf::star(p, half),
            MaskShape::Linear => p[1],
            MaskShape::Band => p[1].abs() - half[1],
        };
        let c = sdf::coverage(d, self.feather * short * 0.5 + 1.0);
        if self.invert {
            1.0 - c
        } else {
            c
        }
    }
}

/// A volume point on a sound's curve: `gain` (1 = as recorded) at source
/// time `t` seconds.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
pub struct VolumePoint {
    pub t: f64,
    pub gain: f32,
}

/// Voice and sound treatments.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Voice {
    #[default]
    None,
    Telephone,
    Radio,
    Megaphone,
    Underwater,
    Robot,
}

impl Voice {
    pub const ALL: [Voice; 6] = [Voice::None, Voice::Telephone, Voice::Radio, Voice::Megaphone, Voice::Underwater, Voice::Robot];

    pub fn label(self) -> &'static str {
        match self {
            Voice::None => "None",
            Voice::Telephone => "Telephone",
            Voice::Radio => "Radio",
            Voice::Megaphone => "Megaphone",
            Voice::Underwater => "Underwater",
            Voice::Robot => "Robot",
        }
    }
}

/// Centre frequencies (Hz) of the equaliser's bands: a low shelf, three
/// peaks and a high shelf.
pub const EQ_BANDS: [f32; 5] = [80.0, 250.0, 1000.0, 4000.0, 12000.0];
/// How far each band can lift or cut, in dB.
pub const EQ_RANGE: f32 = 12.0;

/// Everything done to a clip's or a sound's audio besides its volume and
/// fades.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(default)]
pub struct SoundFx {
    /// Volume over time, in source seconds, sorted. Empty: flat.
    pub envelope: Vec<VolumePoint>,
    /// Gain of each of [`EQ_BANDS`], in dB.
    pub eq: [f32; 5],
    pub voice: Voice,
    /// Echo amount, 0..1.
    pub echo: f32,
    /// Reverb amount, 0..1.
    pub reverb: f32,
    /// How much of the noise behind a voice is taken out, 0..1.
    pub clean: f32,
}

impl SoundFx {
    pub fn is_plain(&self) -> bool {
        *self == SoundFx::default()
    }

    /// The curve's gain at source time `t`: straight lines between points,
    /// level before the first and after the last.
    pub fn gain_at(&self, t: f64) -> f32 {
        let e = &self.envelope;
        match e.len() {
            0 => 1.0,
            _ if t <= e[0].t => e[0].gain,
            _ if t >= e[e.len() - 1].t => e[e.len() - 1].gain,
            _ => {
                let i = e.partition_point(|p| p.t <= t);
                let (a, b) = (e[i - 1], e[i]);
                let k = if b.t > a.t { ((t - a.t) / (b.t - a.t)) as f32 } else { 1.0 };
                a.gain + (b.gain - a.gain) * k
            }
        }
    }

    /// Adds a point (or moves the one at that time) and keeps them sorted.
    pub fn set_point(&mut self, t: f64, gain: f32) -> usize {
        let gain = gain.clamp(0.0, 2.0);
        if let Some(i) = self.envelope.iter().position(|p| (p.t - t).abs() < 1e-3) {
            self.envelope[i].gain = gain;
            return i;
        }
        let i = self.envelope.partition_point(|p| p.t < t);
        self.envelope.insert(i, VolumePoint { t, gain });
        i
    }
}

/// The shape of a shape layer.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum ShapeKind {
    Rectangle,
    Rounded,
    Ellipse,
    Triangle,
    Star,
    Heart,
    Arrow,
    Line,
}

impl ShapeKind {
    pub const ALL: [ShapeKind; 8] = [
        ShapeKind::Rectangle,
        ShapeKind::Rounded,
        ShapeKind::Ellipse,
        ShapeKind::Triangle,
        ShapeKind::Star,
        ShapeKind::Heart,
        ShapeKind::Arrow,
        ShapeKind::Line,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ShapeKind::Rectangle => "Rectangle",
            ShapeKind::Rounded => "Rounded",
            ShapeKind::Ellipse => "Circle",
            ShapeKind::Triangle => "Triangle",
            ShapeKind::Star => "Star",
            ShapeKind::Heart => "Heart",
            ShapeKind::Arrow => "Arrow",
            ShapeKind::Line => "Line",
        }
    }

    /// Signed distance in pixels from `p` (relative to the centre, in the
    /// shape's own axes) for a shape with half sizes `half`; `stroke` is
    /// the line thickness, used by lines.
    pub fn distance(self, p: [f32; 2], half: [f32; 2], stroke: f32) -> f32 {
        use crate::sdf;
        match self {
            ShapeKind::Rectangle => sdf::rect(p, half),
            ShapeKind::Rounded => sdf::rounded(p, half, half[0].min(half[1]) * 0.4),
            ShapeKind::Ellipse => sdf::ellipse(p, half),
            ShapeKind::Triangle => sdf::triangle(p, half),
            ShapeKind::Star => sdf::star(p, half),
            ShapeKind::Heart => sdf::heart(p, half),
            ShapeKind::Arrow => sdf::arrow(p, half),
            ShapeKind::Line => sdf::line(p, half, stroke.max(2.0)),
        }
    }
}

/// A shape drawn over the video: boxes, circles, arrows to point things
/// out, banners behind text.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct ShapeItem {
    pub id: u64,
    pub kind: ShapeKind,
    /// Timeline start in seconds.
    pub start: f64,
    pub duration: f64,
    /// Centre, 0..1 of frame width / height.
    pub x: f32,
    pub y: f32,
    /// Width and height as fractions of the frame's height (so a shape as
    /// wide as it is high is round or square whatever the frame's shape).
    pub w: f32,
    pub h: f32,
    /// Clockwise, in degrees.
    pub rotation: f32,
    pub filled: bool,
    pub fill: [u8; 3],
    /// Outline thickness as a fraction of the frame's height; 0 for none.
    pub stroke: f32,
    pub stroke_color: [u8; 3],
    /// The people in the main track's picture are in front of it.
    pub behind: bool,
    pub opacity: f32,
    pub anim: Anims,
    /// Moments at which the place, size, turn or opacity were set by hand.
    pub keys: Keys,
}

impl Default for ShapeItem {
    fn default() -> Self {
        ShapeItem {
            id: 0,
            kind: ShapeKind::Rectangle,
            start: 0.0,
            duration: 3.0,
            x: 0.5,
            y: 0.5,
            w: 0.3,
            h: 0.3,
            rotation: 0.0,
            filled: true,
            fill: [250, 204, 21],
            stroke: 0.0,
            stroke_color: [255, 255, 255],
            behind: false,
            opacity: 1.0,
            anim: Anims::default(),
            keys: Keys::default(),
        }
    }
}

impl ShapeItem {
    pub fn new(kind: ShapeKind, start: f64) -> Self {
        let mut s = ShapeItem { kind, start, ..ShapeItem::default() };
        match kind {
            ShapeKind::Rectangle | ShapeKind::Rounded => (s.w, s.h) = (0.45, 0.22),
            ShapeKind::Arrow => (s.w, s.h) = (0.4, 0.16),
            ShapeKind::Line => {
                (s.w, s.h) = (0.5, 0.04);
                s.filled = false;
                s.stroke = 0.012;
            }
            ShapeKind::Heart => s.fill = [244, 63, 94],
            ShapeKind::Ellipse => {
                // An outline circle, for pointing at things.
                s.filled = false;
                s.stroke = 0.012;
                s.stroke_color = [248, 113, 113];
            }
            _ => {}
        }
        if kind == ShapeKind::Line {
            s.stroke_color = [255, 255, 255];
        }
        s
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum TransitionKind {
    None,
    CrossFade,
    DipToBlack,
    DipToWhite,
    Slide,
    SlideRight,
    SlideUp,
    SlideDown,
    Wipe,
    WipeUp,
    Circle,
    Zoom,
    Spin,
    Blinds,
    Pixels,
}

impl TransitionKind {
    pub const ALL: [TransitionKind; 15] = [
        TransitionKind::None,
        TransitionKind::CrossFade,
        TransitionKind::DipToBlack,
        TransitionKind::DipToWhite,
        TransitionKind::Slide,
        TransitionKind::SlideRight,
        TransitionKind::SlideUp,
        TransitionKind::SlideDown,
        TransitionKind::Wipe,
        TransitionKind::WipeUp,
        TransitionKind::Circle,
        TransitionKind::Zoom,
        TransitionKind::Spin,
        TransitionKind::Blinds,
        TransitionKind::Pixels,
    ];
    pub fn label(self) -> &'static str {
        match self {
            TransitionKind::None => "None",
            TransitionKind::CrossFade => "Fade",
            TransitionKind::DipToBlack => "Black",
            TransitionKind::DipToWhite => "Flash",
            TransitionKind::Slide => "Left",
            TransitionKind::SlideRight => "Right",
            TransitionKind::SlideUp => "Up",
            TransitionKind::SlideDown => "Down",
            TransitionKind::Wipe => "Wipe",
            TransitionKind::WipeUp => "Wipe up",
            TransitionKind::Circle => "Circle",
            TransitionKind::Zoom => "Zoom",
            TransitionKind::Spin => "Spin",
            TransitionKind::Blinds => "Blinds",
            TransitionKind::Pixels => "Pixels",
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
    /// These four go from 0 to 1.
    pub sharpness: f32,
    /// Black becomes grey, as on old prints.
    pub fade: f32,
    /// Darker corners.
    pub vignette: f32,
    pub grain: f32,
    /// Single colours, in the order of [`Adjust::COLORS`].
    #[serde(skip_serializing_if = "no_shifts")]
    pub colors: [Shift; 8],
}

/// What is done to one colour of a picture, each -1..1.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug, Default)]
#[serde(default)]
pub struct Shift {
    /// Towards the colours next to it: red to pink or to orange.
    pub hue: f32,
    pub saturation: f32,
    pub light: f32,
}

fn no_shifts(all: &[Shift; 8]) -> bool {
    *all == [Shift::default(); 8]
}

impl Adjust {
    /// The colours that can be changed on their own, with their place on the
    /// colour wheel in degrees. Orange is where skin is.
    pub const COLORS: [(&'static str, f32); 8] = [("Red", 0.0), ("Orange", 30.0), ("Yellow", 58.0), ("Green", 120.0), ("Aqua", 180.0), ("Blue", 220.0), ("Purple", 270.0), ("Pink", 318.0)];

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

/// What is done to everything behind the people in a picture.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Behind {
    /// It becomes see-through.
    #[default]
    Nothing,
    Blur,
    /// It loses its colours.
    Grey,
    /// It becomes one colour.
    Color,
    /// It stays; only the line around the people is new.
    Same,
}

/// People told from their background, without a green screen.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(default)]
pub struct Person {
    pub behind: Behind,
    /// How strong the blur is, 0..1.
    pub blur: f32,
    pub color: [u8; 3],
    /// How thick the line around them is, 0..1; 0 for none.
    pub line: f32,
    pub line_color: [u8; 3],
}

impl Default for Person {
    fn default() -> Self {
        Person { behind: Behind::Nothing, blur: 0.4, color: [255, 255, 255], line: 0.0, line_color: [255, 255, 255] }
    }
}

impl Person {
    /// Whether the picture looks any different with it.
    pub fn changes(&self) -> bool {
        self.behind != Behind::Same || self.line > 0.0
    }
}

fn one() -> f32 {
    1.0
}

fn one_f64() -> f64 {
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
    /// Used by overlays: how its colours and those under it become one.
    #[serde(default)]
    pub mix: Mix,
    /// Used by overlays: background removal.
    #[serde(default)]
    pub key: Option<ChromaKey>,
    #[serde(default)]
    pub person: Option<Person>,
    /// How strongly the filter is applied, 0..1.
    #[serde(default = "one")]
    pub filter_strength: f32,
    /// Shows only part of the picture.
    #[serde(default)]
    pub mask: Option<Mask>,
    /// Equaliser, effects and volume curve of the clip's own sound.
    #[serde(default)]
    pub sound: SoundFx,
    /// The clip's sound was moved to the audio track (and is silent here).
    #[serde(default)]
    pub detached: bool,
    /// A slow movement of the picture for as long as the clip lasts.
    #[serde(default)]
    pub motion: Motion,
    /// How the picture arrives and leaves.
    #[serde(default)]
    pub anim: Anims,
    /// Keeps only part of the picture.
    #[serde(default)]
    pub crop: Option<Crop>,
    /// Moments at which the place, size, turn or opacity were set by hand.
    #[serde(default)]
    pub keys: Keys,
    /// How the speed changes along the clip. Empty: `speed` all the way.
    #[serde(default)]
    pub curve: Vec<SpeedPoint>,
    /// Faster and slower sound keeps its pitch.
    #[serde(default)]
    pub keep_pitch: bool,
    /// Set when `path` is a part of another video played backwards.
    #[serde(default)]
    pub forward: Option<Forward>,
    /// The trembling of the camera is taken out.
    #[serde(default)]
    pub steady: Option<Steady>,
}

/// The video a reversed clip was made from, and the part it covers.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Forward {
    pub path: PathBuf,
    pub src_duration: f64,
    pub from: f64,
    pub to: f64,
}

/// The part of a picture that is kept: its top left corner and its size, as
/// fractions of the picture.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
pub struct Crop {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Crop {
    /// The smallest part that can be kept.
    pub const MIN: f32 = 0.05;
    pub const FULL: Crop = Crop { x: 0.0, y: 0.0, w: 1.0, h: 1.0 };

    /// Inside the picture, and not smaller than allowed.
    pub fn tidy(self) -> Crop {
        let (w, h) = (self.w.clamp(Crop::MIN, 1.0), self.h.clamp(Crop::MIN, 1.0));
        Crop { x: self.x.clamp(0.0, 1.0 - w), y: self.y.clamp(0.0, 1.0 - h), w, h }
    }

    /// Whether it keeps everything.
    pub fn is_full(&self) -> bool {
        self.w > 0.9995 && self.h > 0.9995
    }

    /// The biggest part of a `width` x `height` picture with the shape
    /// `aspect` (width over height), around the same middle.
    pub fn shaped(self, width: u32, height: u32, aspect: f32) -> Crop {
        // The wanted shape in fractions of the picture.
        let k = aspect * height.max(1) as f32 / width.max(1) as f32;
        let (w, h) = if k >= 1.0 { (1.0, 1.0 / k) } else { (k, 1.0) };
        Crop { x: self.x + (self.w - w) / 2.0, y: self.y + (self.h - h) / 2.0, w, h }.tidy()
    }
}

/// A picture or video on a layer above the main track.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Overlay {
    pub clip: Clip,
    /// Timeline position in seconds.
    pub start: f64,
    /// The layer it is on: 0 is just above the main track, and every layer
    /// covers the ones below it. Items on one layer never overlap in time.
    #[serde(default)]
    pub layer: u32,
}

impl Overlay {
    pub fn end(&self) -> f64 {
        self.start + self.clip.duration()
    }
}

/// Whether two `(start, end)` time ranges overlap (touching is fine).
fn overlap(a: (f64, f64), b: (f64, f64)) -> bool {
    a.0 < b.1 - 1e-6 && b.0 < a.1 - 1e-6
}

impl Clip {
    /// The same without its sound.
    pub fn silent(&self) -> Clip {
        Clip { volume: 0.0, ..self.clone() }
    }

    /// Whether it was made from this file (also when it plays backwards).
    pub fn comes_from(&self, path: &Path) -> bool {
        self.path == path || self.forward.as_ref().is_some_and(|f| f.path == path)
    }

    /// Length on the timeline in seconds.
    pub fn duration(&self) -> f64 {
        self.pace().lapse(self.start, self.end)
    }

    pub fn pace(&self) -> Pace<'_> {
        Pace { speed: self.speed, curve: &self.curve }
    }

    /// The name of the file it came from.
    pub fn name(&self) -> String {
        crate::media::display_name(self.forward.as_ref().map_or(&self.path, |f| &f.path))
    }

    /// Source time shown `local` seconds after the clip starts.
    pub fn source_at(&self, local: f64) -> f64 {
        self.pace().travel(self.start, local)
    }

    /// The same, never outside of what the clip shows.
    pub fn picture_at(&self, local: f64) -> f64 {
        if self.kind == ClipKind::Image {
            return 0.0;
        }
        self.source_at(local).min(self.end - 0.05).max(self.start)
    }

    /// Seconds after the clip starts at which source time `t` is shown.
    pub fn local_at(&self, t: f64) -> f64 {
        self.pace().lapse(self.start, t)
    }

    /// Source seconds between two pictures when `fps` are shown a second.
    /// With a speed curve, small enough for all of its speeds.
    pub fn frame_step(&self, fps: f64) -> f64 {
        if self.curve.is_empty() {
            self.speed / fps
        } else {
            1.0 / 60.0
        }
    }

    /// Moves everything that is set at moments of the source.
    fn shift_source(&mut self, by: f64) {
        self.start += by;
        self.end += by;
        self.keys.shift(by);
        self.curve.iter_mut().for_each(|p| p.t += by);
        self.sound.envelope.iter_mut().for_each(|p| p.t += by);
        self.steady.iter_mut().for_each(|s| s.shift(by));
    }

    /// Turns everything that is set at moments of the source around, for a
    /// source that shows moment `end - t` at `t`, with a picture every `step`
    /// seconds.
    fn mirror(&mut self, end: f64, step: f64) {
        (self.start, self.end) = ((end - self.end).max(0.0), end - self.start);
        self.keys.list.iter_mut().for_each(|k| k.t = end - k.t);
        self.keys.list.reverse();
        self.curve.iter_mut().for_each(|p| p.t = end - p.t);
        self.curve.reverse();
        self.sound.envelope.iter_mut().for_each(|p| p.t = end - p.t);
        self.sound.envelope.reverse();
        self.steady.iter_mut().for_each(|s| s.mirror(end, step));
    }

    /// Width and height of the part of the picture that is kept, in source
    /// pixels.
    pub fn shown_size(&self) -> (f32, f32) {
        let k = self.crop.map_or(Crop::FULL, Crop::tidy);
        ((self.src_width.max(1) as f32 * k.w).max(1.0), (self.src_height.max(1) as f32 * k.h).max(1.0))
    }

    /// Longest allowed out point.
    pub fn max_end(&self) -> f64 {
        match self.kind {
            ClipKind::Video => self.src_duration,
            ClipKind::Image => 600.0,
        }
    }
}

/// The lettering of a text.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum TextFont {
    /// The only one there was at first; older projects use it.
    #[default]
    Classic,
    Clean,
    Bold,
    Tall,
    Elegant,
    Hand,
    Script,
    Wide,
    Heavy,
    Pixel,
}

impl TextFont {
    /// In the order they are offered.
    pub const ALL: [TextFont; 10] = [
        TextFont::Clean,
        TextFont::Bold,
        TextFont::Tall,
        TextFont::Elegant,
        TextFont::Hand,
        TextFont::Script,
        TextFont::Wide,
        TextFont::Heavy,
        TextFont::Pixel,
        TextFont::Classic,
    ];
    pub fn label(self) -> &'static str {
        match self {
            TextFont::Classic => "Classic",
            TextFont::Clean => "Clean",
            TextFont::Bold => "Bold",
            TextFont::Tall => "Tall",
            TextFont::Elegant => "Elegant",
            TextFont::Hand => "Hand",
            TextFont::Script => "Script",
            TextFont::Wide => "Wide",
            TextFont::Heavy => "Heavy",
            TextFont::Pixel => "Pixel",
        }
    }
}

/// How a text follows what is being said, word by word.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Spoken {
    #[default]
    Off,
    /// The word being said has another colour.
    Colour,
    /// All words said so far have another colour.
    Karaoke,
    /// A box stands behind the word being said.
    Box,
    /// The word being said is bigger and has another colour.
    Pop,
    /// Words come in as they are said.
    Appear,
    /// Only the word being said is there.
    Single,
}

impl Spoken {
    pub const ALL: [Spoken; 7] = [Spoken::Off, Spoken::Colour, Spoken::Karaoke, Spoken::Box, Spoken::Pop, Spoken::Appear, Spoken::Single];

    pub fn label(self) -> &'static str {
        match self {
            Spoken::Off => "Off",
            Spoken::Colour => "Colour",
            Spoken::Karaoke => "Karaoke",
            Spoken::Box => "Box",
            Spoken::Pop => "Pop",
            Spoken::Appear => "Appear",
            Spoken::Single => "One word",
        }
    }
}

/// Which side the lines of a text line up on.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum TextAlign {
    Left,
    #[default]
    Center,
    Right,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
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
    /// Draw a box behind the text.
    pub background: bool,
    pub box_color: [u8; 3],
    pub box_opacity: f32,
    pub font: TextFont,
    /// A font people brought (its file's name) instead of `font`.
    pub own_font: Option<String>,
    pub align: TextAlign,
    /// Extra room between letters, as a share of the size.
    pub spacing: f32,
    /// How far lines are apart; 1 is what the font wants.
    pub lines: f32,
    /// How much it is bent into a circle, -1..1 (1 is a full one, the
    /// letters outside).
    pub bend: f32,
    /// The colour the letters have at their feet, if it is not the same.
    pub gradient: Option<[u8; 3]>,
    /// Light around the letters, 0..1.
    pub glow: f32,
    pub glow_color: [u8; 3],
    /// How far the letters stick out, 0..1, and the colour of their sides.
    pub depth: f32,
    pub depth_color: [u8; 3],
    /// How it follows the voice, and the colour for that.
    pub spoken: Spoken,
    pub spoken_color: [u8; 3],
    /// When each word is said, in seconds from the text's start. Without
    /// them the words are spread over the text's time.
    pub words: Vec<f32>,
    /// It is one line of the captions, which share their look.
    pub caption: bool,
    /// Outline thickness, 0..1 (1 is very thick), and its colour.
    pub outline: f32,
    pub outline_color: [u8; 3],
    pub shadow: bool,
    /// Clockwise, in degrees.
    pub rotation: f32,
    /// The people in the main track's picture are in front of it.
    pub behind: bool,
    pub opacity: f32,
    pub anim: Anims,
    /// Moments at which the place, size, turn or opacity were set by hand.
    pub keys: Keys,
}

impl Default for TextOverlay {
    fn default() -> Self {
        TextOverlay {
            id: 0,
            text: String::new(),
            start: 0.0,
            duration: 3.0,
            x: 0.5,
            y: 0.5,
            size: 0.06,
            color: [255, 255, 255],
            background: false,
            box_color: [0, 0, 0],
            box_opacity: 0.55,
            font: TextFont::Classic,
            own_font: None,
            align: TextAlign::Center,
            spacing: 0.0,
            lines: 1.0,
            bend: 0.0,
            gradient: None,
            glow: 0.0,
            glow_color: [56, 189, 248],
            depth: 0.0,
            depth_color: [0, 0, 0],
            spoken: Spoken::Off,
            spoken_color: [250, 204, 21],
            words: Vec::new(),
            caption: false,
            outline: 0.0,
            outline_color: [0, 0, 0],
            shadow: true,
            rotation: 0.0,
            behind: false,
            opacity: 1.0,
            anim: Anims::default(),
            keys: Keys::default(),
        }
    }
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
    /// Playback speed.
    #[serde(default = "one_f64")]
    pub speed: f64,
    /// How the speed changes along the way. Empty: `speed` all the way.
    #[serde(default)]
    pub curve: Vec<SpeedPoint>,
    /// Without it the pitch follows the speed, like on a tape.
    #[serde(default)]
    pub keep_pitch: bool,
    /// The beat of the music, in source seconds.
    #[serde(default)]
    pub beats: Vec<f64>,
    #[serde(default)]
    pub sound: SoundFx,
    /// How much quieter it gets while something else is heard, 0..1.
    #[serde(default)]
    pub duck: f32,
    /// The sound row it sits on (0 is the top one). Sounds on one row never
    /// overlap.
    #[serde(default)]
    pub lane: u32,
}

impl AudioClip {
    /// Length on the timeline in seconds.
    pub fn duration(&self) -> f64 {
        self.pace().lapse(self.src_in, self.src_out)
    }

    pub fn pace(&self) -> Pace<'_> {
        Pace { speed: self.speed, curve: &self.curve }
    }

    /// Timeline times of the beats that are heard.
    pub fn beat_times(&self) -> impl Iterator<Item = f64> + '_ {
        let inside = |b: &&f64| **b >= self.src_in && **b <= self.src_out;
        self.beats.iter().filter(inside).map(|b| self.start + self.pace().lapse(self.src_in, *b))
    }

    /// Source time playing at timeline time `t`.
    pub fn source_time(&self, t: f64) -> f64 {
        self.pace().travel(self.src_in, t - self.start)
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

/// How long a filter put on the timeline lasts at first, in seconds.
pub const FILTER_DURATION: f64 = 3.0;

/// A filter with a place of its own on the timeline: for its stretch of
/// time it colours everything under it (the main track and the layers), the
/// way an adjustment layer does. Shapes and texts keep their colours. An
/// [`Effect`] sits on the timeline in the same way.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct FilterItem {
    pub id: u64,
    pub filter: Filter,
    /// How strongly the filter shows, 0..1.
    #[serde(default = "one")]
    pub strength: f32,
    /// Colour adjustments on top of the filter.
    #[serde(default)]
    pub adjust: Adjust,
    /// What it does to the picture when it is an effect; `strength` is then
    /// how much of it there is.
    #[serde(default)]
    pub effect: Option<Effect>,
    /// How fast a moving effect moves.
    #[serde(default = "one")]
    pub speed: f32,
    /// Whether the effect follows the beats marked on the music.
    #[serde(default)]
    pub on_beat: bool,
    pub start: f64,
    pub duration: f64,
}

impl FilterItem {
    pub fn new(filter: Filter, start: f64) -> Self {
        FilterItem { id: 0, filter, strength: 1.0, adjust: Adjust::default(), effect: None, speed: 1.0, on_beat: false, start, duration: FILTER_DURATION }
    }

    pub fn effect(effect: Effect, start: f64) -> Self {
        FilterItem { strength: 0.7, effect: Some(effect), ..FilterItem::new(Filter::None, start) }
    }

    /// Whether it changes the picture at all.
    pub fn is_neutral(&self) -> bool {
        let plain = (self.filter == Filter::None || self.strength <= 0.0) && self.adjust.is_identity();
        plain && self.effect.is_none_or(|e| e.has_amount() && self.strength <= 0.0)
    }

    pub fn label(&self) -> &'static str {
        self.effect.map_or(self.filter.label(), Effect::label)
    }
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
    /// Shapes, drawn over the layers and under the texts.
    #[serde(default)]
    pub shapes: Vec<ShapeItem>,
    /// Filters with a place of their own on the timeline, applied to the
    /// main track and the layers under them.
    #[serde(default)]
    pub filters: Vec<FilterItem>,
    /// Media brought into the project, whether or not it is on the timeline
    /// (the desktop's media library).
    #[serde(default)]
    pub library: Vec<PathBuf>,
    /// The main track's clips are silent, whatever their own volume.
    #[serde(default)]
    pub clips_muted: bool,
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
            shapes: Vec::new(),
            filters: Vec::new(),
            library: Vec::new(),
            clips_muted: false,
            next_id: 1,
        }
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("project serializes")
    }

    pub fn from_json(s: &str) -> Result<Self, String> {
        let mut p: Project = serde_json::from_str(s).map_err(|e| e.to_string())?;
        p.migrate_layers();
        p.migrate_audio_lanes();
        if p.library.is_empty() {
            p.library = p.media_paths();
        }
        Ok(p)
    }

    /// Every media file the timeline uses, in order of first use.
    pub fn media_paths(&self) -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = Vec::new();
        let all = self
            .clips
            .iter()
            .map(|c| &c.path)
            .chain(self.overlays.iter().map(|o| &o.clip.path))
            .chain(self.audio.iter().map(|a| &a.path));
        for p in all {
            if !out.contains(p) {
                out.push(p.clone());
            }
        }
        out
    }

    /// Adds a file to the media library (once).
    pub fn library_add(&mut self, path: PathBuf) {
        if !self.library.contains(&path) {
            self.library.push(path);
        }
    }

    /// How many clips and sounds on the timeline come from a file.
    pub fn uses_of(&self, path: &Path) -> usize {
        self.clips.iter().chain(self.overlays.iter().map(|o| &o.clip)).filter(|c| c.comes_from(path)).count() + self.audio.iter().filter(|a| a.path == path).count()
    }

    /// Takes a file out of the project: out of the library, and everything
    /// made from it off the timeline. The file itself stays. Returns how
    /// many clips and sounds went.
    pub fn remove_media(&mut self, path: &Path) -> usize {
        let uses = self.uses_of(path);
        self.library.retain(|p| p != path);
        self.clips.retain(|c| !c.comes_from(path));
        self.overlays.retain(|o| !o.clip.comes_from(path));
        self.audio.retain(|a| a.path != path);
        self.tidy_layers();
        uses
    }

    /// Files from before layers existed keep every overlay on layer 0,
    /// stacked in list order: give each one a layer above everything it
    /// covers.
    fn migrate_layers(&mut self) {
        if self.overlays.iter().any(|o| o.layer != 0) {
            return;
        }
        for j in 0..self.overlays.len() {
            let me = (self.overlays[j].start, self.overlays[j].end());
            let below = (0..j).filter(|&i| overlap((self.overlays[i].start, self.overlays[i].end()), me));
            self.overlays[j].layer = below.map(|i| self.overlays[i].layer + 1).max().unwrap_or(0);
        }
    }

    pub(crate) fn new_id(&mut self) -> u64 {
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
        let shapes = self.shapes.iter().map(|s| s.start + s.duration);
        let filters = self.filters.iter().map(|f| f.start + f.duration);
        texts.chain(audio).chain(overlays).chain(shapes).chain(filters).fold(0.0, f64::max)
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
        let (end, src_duration) = match kind {
            ClipKind::Video => crate::animated::lengths(&path, info.duration),
            ClipKind::Image => (IMAGE_DURATION, info.duration),
        };
        let clip = Clip {
            id,
            path,
            kind,
            src_width: info.width,
            src_height: info.height,
            src_duration,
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
            mix: Mix::Normal,
            key: None,
            person: None,
            filter_strength: 1.0,
            mask: None,
            sound: SoundFx::default(),
            detached: false,
            motion: Motion::default(),
            anim: Anims::default(),
            crop: None,
            keys: Keys::default(),
            curve: Vec::new(),
            keep_pitch: true,
            forward: None,
            steady: None,
        };
        let index = index.unwrap_or(self.clips.len()).min(self.clips.len());
        self.library_add(clip.path.clone());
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

    /// Moves several clips, in the order they have, to before the one that is
    /// `before` now (or to the end). Returns whether that changed anything.
    pub fn move_clips(&mut self, ids: &[u64], before: usize) -> bool {
        let was: Vec<u64> = self.clips.iter().map(|c| c.id).collect();
        let at = self.clips.iter().take(before).filter(|c| !ids.contains(&c.id)).count();
        let (moved, mut rest): (Vec<Clip>, Vec<Clip>) = std::mem::take(&mut self.clips).into_iter().partition(|c| ids.contains(&c.id));
        rest.splice(at..at, moved);
        self.clips = rest;
        !self.clips.iter().map(|c| c.id).eq(was)
    }

    /// Copies several clips, all together to after the last of them. Returns
    /// the copies.
    pub fn duplicate_clips(&mut self, ids: &[u64]) -> Vec<u64> {
        let Some(last) = self.clips.iter().rposition(|c| ids.contains(&c.id)) else { return Vec::new() };
        let mut copies: Vec<Clip> = self.clips.iter().filter(|c| ids.contains(&c.id)).cloned().collect();
        for c in &mut copies {
            c.id = self.new_id();
        }
        let new = copies.iter().map(|c| c.id).collect();
        self.clips.splice(last + 1..last + 1, copies);
        new
    }

    /// Puts all clips in another order. There is always a change with more
    /// than one of them.
    pub fn shuffle_clips(&mut self, seed: u64) {
        let was: Vec<u64> = self.clips.iter().map(|c| c.id).collect();
        let mut n = seed | 1;
        for i in (1..self.clips.len()).rev() {
            // xorshift
            n ^= n << 13;
            n ^= n >> 7;
            n ^= n << 17;
            self.clips.swap(i, (n % (i as u64 + 1)) as usize);
        }
        if self.clips.len() > 1 && self.clips.iter().map(|c| c.id).eq(was) {
            self.clips.rotate_left(1);
        }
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
        let cut = clip.source_at(t - span.start);
        let mut second = clip.clone();
        second.start = cut;
        second.transition = Transition::default();
        second.id = self.new_id();
        let id = second.id;
        self.clips[index].end = cut;
        second.anim = self.clips[index].anim.cut();
        self.clips.insert(index + 1, second);
        Some(id)
    }

    /// Cuts away what the clip under `t` shows before (`left`) or after `t`.
    /// Returns the clip's id, or `None` when `t` is too close to its edge.
    pub fn trim_to(&mut self, t: f64, left: bool) -> Option<u64> {
        let index = self.clip_at(t)?;
        let span = self.layout()[index];
        if t - span.start < MIN_CLIP || span.end - t < MIN_CLIP {
            return None;
        }
        let clip = &mut self.clips[index];
        let cut = clip.source_at(t - span.start);
        if left {
            clip.start = cut;
        } else {
            clip.end = cut;
        }
        Some(clip.id)
    }

    /// Holds the picture at `t` for `seconds`: puts the still `path`, of the
    /// clip under `t`, into the timeline there. The still keeps the clip's
    /// placement and colours. Returns the still's id.
    pub fn freeze_at(&mut self, t: f64, path: PathBuf, width: u32, height: u32, seconds: f64) -> Option<u64> {
        let index = self.clip_at(t).or_else(|| self.clips.len().checked_sub(1))?;
        let span = self.layout()[index];
        // As it looks at that moment.
        let source = keyed(&self.clips[index], (t - span.start).clamp(0.0, span.end - span.start)).into_owned();
        let at = match self.split_at(t) {
            Some(_) => index + 1,
            // At a cut already: before the clip or after it.
            None if t - span.start < span.end - t => index,
            None => index + 1,
        };
        let id = self.new_id();
        self.clips.insert(
            at,
            Clip {
                id,
                path,
                kind: ClipKind::Image,
                src_width: width,
                src_height: height,
                src_duration: 0.0,
                has_audio: false,
                start: 0.0,
                end: seconds.max(MIN_CLIP),
                speed: 1.0,
                transition: Transition::default(),
                sound: SoundFx::default(),
                detached: false,
                motion: Motion::None,
                anim: Anims::default(),
                keys: Keys::default(),
                curve: Vec::new(),
                forward: None,
                steady: None,
                ..source
            },
        );
        Some(id)
    }

    /// Swaps the media of a clip (or layer) and keeps its length and its
    /// look where the new file allows.
    pub fn replace_media(&mut self, id: u64, path: PathBuf, kind: ClipKind, info: &MediaInfo) -> bool {
        let Some(c) = self.any_clip_mut(id) else { return false };
        let length = c.duration();
        if kind == ClipKind::Image {
            c.speed = 1.0;
        }
        (c.src_width, c.src_height, c.src_duration) = (info.width, info.height, crate::animated::lengths(&path, info.duration).1);
        (c.path, c.kind) = (path.clone(), kind);
        c.has_audio = info.has_audio && kind == ClipKind::Video;
        c.detached = false;
        c.crop = None;
        c.sound.envelope.clear();
        (c.forward, c.steady) = (None, None);
        if !c.curve.is_empty() {
            // As fast as before on the whole.
            c.speed = ((c.end - c.start) / length.max(0.01)).clamp(MIN_SPEED, MAX_SPEED);
            c.curve.clear();
        }
        c.keys.shift(-c.start);
        c.start = 0.0;
        c.end = (length * c.speed).min(c.max_end()).max(MIN_CLIP * c.speed);
        self.library_add(path);
        true
    }

    /// Sets a clip's in / out points (source seconds), clamped to the media.
    pub fn trim_clip(&mut self, id: u64, start: f64, end: f64) {
        if let Some(c) = self.any_clip_mut(id) {
            let pace = c.pace();
            let max_end = c.max_end().max(pace.travel(0.0, MIN_CLIP));
            let start = start.min(pace.travel(max_end, -MIN_CLIP)).max(0.0);
            // Not `clamp`: rounding can put these two the wrong way round.
            let end = end.min(max_end).max(pace.travel(start, MIN_CLIP));
            c.start = start;
            c.end = end;
        }
    }

    /// Ends every clip of the main track on the nearest of `beats` (timeline
    /// seconds, in order) that its video is long enough for. Returns how many
    /// cuts moved.
    pub fn cut_to_beats(&mut self, beats: &[f64]) -> usize {
        /// The least that is seen of a clip, and how far a cut may move.
        const SEEN: f64 = 0.3;
        const FAR: f64 = 4.0;
        let mut moved = 0;
        for i in 0..self.clips.len() {
            let spans = self.layout();
            let (span, c) = (spans[i], &self.clips[i]);
            // A transition has its middle on the beat.
            let after = spans.get(i + 1).map_or(0.0, |s| s.overlap / 2.0);
            let cut = span.end - after;
            let first = span.start + span.overlap / 2.0 + SEEN;
            let last = (span.start + c.local_at(c.max_end()) - after).min(cut + FAR);
            let near = beats.iter().copied().filter(|b| *b >= first.max(cut - FAR) && *b <= last + 1e-6).min_by(|a, b| (a - cut).abs().total_cmp(&(b - cut).abs()));
            let Some(beat) = near.filter(|b| (b - cut).abs() > 1e-3) else { continue };
            let (id, start, end) = (c.id, c.start, c.source_at(beat + after - span.start));
            self.trim_clip(id, start, end);
            moved += 1;
        }
        moved
    }

    /// Lets a text or shape start at `start`, still ending when it did. Its
    /// keyframes stay where they are on the timeline.
    pub fn trim_start(&mut self, id: u64, start: f64) {
        let mut none = Vec::new();
        let (at, duration, keys, words) = if let Some(t) = self.texts.iter_mut().find(|t| t.id == id) {
            (&mut t.start, &mut t.duration, &mut t.keys, &mut t.words)
        } else if let Some(s) = self.shapes.iter_mut().find(|s| s.id == id) {
            (&mut s.start, &mut s.duration, &mut s.keys, &mut none)
        } else {
            return;
        };
        let end = *at + *duration;
        let start = start.min(end - MIN_CLIP).max(0.0);
        keys.shift(*at - start);
        let by = (*at - start) as f32;
        words.iter_mut().for_each(|w| *w += by);
        (*at, *duration) = (start, end - start);
    }

    /// A main track clip or an overlay's clip.
    pub fn any_clip(&self, id: u64) -> Option<&Clip> {
        self.clip(id).or_else(|| self.overlays.iter().map(|o| &o.clip).find(|c| c.id == id))
    }

    pub fn any_clip_mut(&mut self, id: u64) -> Option<&mut Clip> {
        self.clips.iter_mut().chain(self.overlays.iter_mut().map(|o| &mut o.clip)).find(|c| c.id == id)
    }

    /// Number of layers above the main track.
    pub fn layer_count(&self) -> u32 {
        self.overlays.iter().map(|o| o.layer + 1).max().unwrap_or(0)
    }

    /// Indexes of the overlays from the bottom layer to the top one.
    pub fn overlay_order(&self) -> Vec<usize> {
        let mut order: Vec<usize> = (0..self.overlays.len()).collect();
        order.sort_by_key(|&i| self.overlays[i].layer);
        order
    }

    /// Whether `layer` has room for `start..end` (ignoring item `except`).
    pub fn layer_free(&self, layer: u32, start: f64, end: f64, except: Option<u64>) -> bool {
        !self.overlays.iter().any(|o| o.layer == layer && Some(o.clip.id) != except && overlap((o.start, o.end()), (start, end)))
    }

    /// Makes room for a new, empty layer at height `at`: that layer and
    /// every one above it move up one.
    pub fn insert_layer(&mut self, at: u32) {
        for o in &mut self.overlays {
            if o.layer >= at {
                o.layer += 1;
            }
        }
    }

    /// Lowest layer from `from` up with room for `start..end`; a new layer
    /// on top when none has.
    fn free_layer(&self, from: u32, start: f64, end: f64, except: Option<u64>) -> u32 {
        (from..self.layer_count()).find(|l| self.layer_free(*l, start, end, except)).unwrap_or(self.layer_count().max(from))
    }

    /// Keeps the layers in order after an edit: an item that ended up
    /// overlapping another on its layer moves to a new layer just above it,
    /// and empty layers close up.
    pub fn tidy_layers(&mut self) {
        'again: loop {
            for j in 0..self.overlays.len() {
                for i in 0..self.overlays.len() {
                    let (a, b) = (&self.overlays[i], &self.overlays[j]);
                    // `b` starts later (or, starting together, comes later).
                    let later = (b.start, j) > (a.start, i);
                    if i != j && a.layer == b.layer && later && overlap((a.start, a.end()), (b.start, b.end())) {
                        let layer = a.layer;
                        self.insert_layer(layer + 1);
                        self.overlays[j].layer = layer + 1;
                        continue 'again;
                    }
                }
            }
            break;
        }
        let mut used: Vec<u32> = self.overlays.iter().map(|o| o.layer).collect();
        used.sort_unstable();
        used.dedup();
        for o in &mut self.overlays {
            o.layer = used.binary_search(&o.layer).unwrap_or(0) as u32;
        }
    }

    /// Adds a picture or video on a layer, starting at timeline time
    /// `start`: on the lowest layer with room for it, or a new one on top.
    pub fn add_overlay(&mut self, path: PathBuf, kind: ClipKind, info: &MediaInfo, start: f64) -> u64 {
        // Build the clip the usual way, then lift it off the main track.
        let id = self.add_clip(path, kind, info, None);
        let mut clip = self.clips.pop().expect("clip was just added");
        clip.xform.scale = 0.5;
        let layer = self.free_layer(0, start, start + clip.duration(), None);
        self.overlays.push(Overlay { clip, start, layer });
        id
    }

    pub fn overlay(&self, id: u64) -> Option<&Overlay> {
        self.overlays.iter().find(|o| o.clip.id == id)
    }

    pub fn overlay_mut(&mut self, id: u64) -> Option<&mut Overlay> {
        self.overlays.iter_mut().find(|o| o.clip.id == id)
    }

    pub fn remove_overlay(&mut self, id: u64) -> bool {
        let before = self.overlays.len();
        self.overlays.retain(|o| o.clip.id != id);
        self.tidy_layers();
        self.overlays.len() != before
    }

    /// Moves an overlay one layer up (`front`) or down, past whatever it
    /// overlaps there. False when it is already on the top / bottom layer.
    pub fn raise_overlay(&mut self, id: u64, front: bool) -> bool {
        let Some(i) = self.overlays.iter().position(|o| o.clip.id == id) else { return false };
        let (layer, start, end) = (self.overlays[i].layer, self.overlays[i].start, self.overlays[i].end());
        if front {
            if layer + 1 >= self.layer_count() {
                return false;
            }
            if self.layer_free(layer + 1, start, end, Some(id)) {
                self.overlays[i].layer = layer + 1;
            } else {
                self.insert_layer(layer + 2);
                self.overlays[i].layer = layer + 2;
            }
        } else {
            if layer == 0 {
                return false;
            }
            if !self.layer_free(layer - 1, start, end, Some(id)) {
                self.insert_layer(layer - 1);
            }
            self.overlays[i].layer = layer - 1;
        }
        self.tidy_layers();
        true
    }

    /// Takes a main track clip off the track and puts it on `layer` at
    /// timeline time `start`; with `new_layer`, on a new layer made at that
    /// height. The clips after it close the gap.
    pub fn clip_to_layer(&mut self, id: u64, start: f64, layer: u32, new_layer: bool) -> bool {
        let Some(i) = self.clip_index(id) else { return false };
        let mut clip = self.clips.remove(i);
        clip.transition = Transition::default();
        if new_layer {
            self.insert_layer(layer);
        }
        self.overlays.push(Overlay { clip, start: start.max(0.0), layer });
        self.tidy_layers();
        true
    }

    /// Moves a layer's picture into the main track, before clip `index`.
    pub fn layer_to_main(&mut self, id: u64, index: usize) -> bool {
        let Some(i) = self.overlays.iter().position(|o| o.clip.id == id) else { return false };
        let clip = self.overlays.remove(i).clip;
        let index = index.min(self.clips.len());
        self.clips.insert(index, clip);
        self.tidy_layers();
        true
    }

    /// Splits the overlay with this id at timeline time `t`. Returns the id
    /// of the second part.
    pub fn split_overlay(&mut self, id: u64, t: f64) -> Option<u64> {
        let index = self.overlays.iter().position(|o| o.clip.id == id)?;
        let o = &self.overlays[index];
        if t - o.start < MIN_CLIP || o.end() - t < MIN_CLIP {
            return None;
        }
        let cut = o.clip.source_at(t - o.start);
        let mut second = o.clone();
        second.start = t;
        second.clip.start = cut;
        second.clip.id = self.new_id();
        let new_id = second.clip.id;
        self.overlays[index].clip.end = cut;
        second.clip.anim = self.overlays[index].clip.anim.cut();
        self.overlays.insert(index + 1, second);
        Some(new_id)
    }

    /// Splits the text with this id at timeline time `t`.
    pub fn split_text(&mut self, id: u64, t: f64) -> Option<u64> {
        let index = self.texts.iter().position(|x| x.id == id)?;
        let text = &self.texts[index];
        let local = t - text.start;
        if local < MIN_CLIP || text.duration - local < MIN_CLIP {
            return None;
        }
        let mut second = text.clone();
        second.start = t;
        second.duration = text.duration - local;
        second.keys.shift(-local);
        second.id = self.new_id();
        let new_id = second.id;
        let first = &mut self.texts[index];
        // What is said is cut where the voice is; a title stays whole.
        let times = crate::text::word_times(first);
        let said = times.iter().filter(|w| (**w as f64) < local - 0.05).count();
        if first.caption && said > 0 && said < times.len() {
            let cut = crate::shape::spoken_words(&first.text)[said].start;
            second.text = first.text[cut..].to_owned();
            first.text = first.text[..cut].trim_end().to_owned();
            if !first.words.is_empty() {
                second.words = times[said..].to_vec();
                first.words = times[..said].to_vec();
            }
        }
        first.duration = local;
        second.anim = first.anim.cut();
        second.words.iter_mut().for_each(|w| *w -= local as f32);
        self.texts.insert(index + 1, second);
        Some(new_id)
    }

    /// Puts a copy of a clip (from the clipboard) into the main track before
    /// clip `index`. Returns the copy's id.
    pub fn insert_clip(&mut self, mut clip: Clip, index: usize) -> u64 {
        clip.id = self.new_id();
        let index = index.min(self.clips.len());
        if index == 0 {
            clip.transition = Transition::default();
        }
        let id = clip.id;
        self.clips.insert(index, clip);
        id
    }

    /// Puts a copy of a picture on a layer at `start`: on `layer` when it
    /// has room there, else on the lowest layer above it that has.
    pub fn insert_overlay(&mut self, mut clip: Clip, start: f64, layer: u32) -> u64 {
        clip.id = self.new_id();
        clip.transition = Transition::default();
        let start = start.max(0.0);
        let layer = self.free_layer(layer.min(self.layer_count()), start, start + clip.duration(), None);
        let id = clip.id;
        self.overlays.push(Overlay { clip, start, layer });
        id
    }

    pub fn insert_text(&mut self, mut text: TextOverlay) -> u64 {
        text.id = self.new_id();
        text.start = text.start.max(0.0);
        let id = text.id;
        self.texts.push(text);
        id
    }

    /// Adds a sound (a copy, or one taken from a clip) on its own row if
    /// that stretch is free there, else on the first row where it is.
    pub fn insert_audio(&mut self, mut audio: AudioClip) -> u64 {
        audio.id = self.new_id();
        audio.start = audio.start.max(0.0);
        let end = audio.start + audio.duration();
        if !self.audio_lane_free(audio.lane, audio.start, end, None) {
            audio.lane = self.free_audio_lane(audio.start, end);
        }
        let id = audio.id;
        self.audio.push(audio);
        id
    }

    /// Number of sound rows in use.
    pub fn audio_lanes(&self) -> u32 {
        self.audio.iter().map(|a| a.lane + 1).max().unwrap_or(0)
    }

    /// Whether sound row `lane` is free between `start` and `end`,
    /// leaving out the sound `except`.
    pub fn audio_lane_free(&self, lane: u32, start: f64, end: f64, except: Option<u64>) -> bool {
        self.audio.iter().filter(|a| a.lane == lane && Some(a.id) != except).all(|a| !overlap((a.start, a.start + a.duration()), (start, end)))
    }

    /// The first sound row that is free between `start` and `end`.
    pub fn free_audio_lane(&self, start: f64, end: f64) -> u32 {
        (0..).find(|&l| self.audio_lane_free(l, start, end, None)).unwrap_or(0)
    }

    /// Moves a sound to timeline time `start` on row `lane`. Where that
    /// stretch of the row is taken it gets a new row of its own just below.
    pub fn move_audio(&mut self, id: u64, start: f64, lane: u32) {
        let Some(length) = self.audio.iter().find(|a| a.id == id).map(|a| a.duration()) else { return };
        let start = start.max(0.0);
        let lane = if self.audio_lane_free(lane, start, start + length, Some(id)) {
            lane
        } else {
            for a in self.audio.iter_mut().filter(|a| a.id != id && a.lane > lane) {
                a.lane += 1;
            }
            lane + 1
        };
        if let Some(a) = self.audio_mut(id) {
            a.start = start;
            a.lane = lane;
        }
        self.tidy_audio();
    }

    /// Sounds saved before they had rows of their own all say row 0: put
    /// each on the first row where it fits, the way they used to be shown.
    fn migrate_audio_lanes(&mut self) {
        if self.audio.iter().any(|a| a.lane != 0) {
            self.tidy_audio();
            return;
        }
        let mut order: Vec<usize> = (0..self.audio.len()).collect();
        order.sort_by(|&a, &b| self.audio[a].start.total_cmp(&self.audio[b].start).then(a.cmp(&b)));
        let mut ends: Vec<f64> = Vec::new();
        for i in order {
            let (start, end) = (self.audio[i].start, self.audio[i].start + self.audio[i].duration());
            let lane = ends.iter().position(|e| *e <= start + 1e-6).unwrap_or(ends.len());
            if lane == ends.len() {
                ends.push(end);
            } else {
                ends[lane] = end;
            }
            self.audio[i].lane = lane as u32;
        }
    }

    /// After edits that change where sounds end: a sound overlapping
    /// another on its row moves to a new row just below it, and empty rows
    /// close up.
    pub fn tidy_audio(&mut self) {
        'again: loop {
            for j in 0..self.audio.len() {
                for i in 0..self.audio.len() {
                    let (a, b) = (&self.audio[i], &self.audio[j]);
                    let later = (b.start, j) > (a.start, i);
                    if i != j && a.lane == b.lane && later && overlap((a.start, a.start + a.duration()), (b.start, b.start + b.duration())) {
                        // A new row just below for the later one.
                        let lane = a.lane;
                        for c in self.audio.iter_mut().filter(|c| c.lane > lane) {
                            c.lane += 1;
                        }
                        self.audio[j].lane = lane + 1;
                        continue 'again;
                    }
                }
            }
            break;
        }
        let mut used: Vec<u32> = self.audio.iter().map(|a| a.lane).collect();
        used.sort_unstable();
        used.dedup();
        for a in &mut self.audio {
            a.lane = used.binary_search(&a.lane).unwrap_or(0) as u32;
        }
    }

    pub fn set_speed(&mut self, id: u64, speed: f64) {
        if let Some(c) = self.any_clip_mut(id) {
            if c.kind == ClipKind::Video {
                c.curve.clear();
                c.speed = speed.clamp(MIN_SPEED, MAX_SPEED);
                if c.duration() < MIN_CLIP {
                    c.speed = (c.end - c.start) / MIN_CLIP;
                }
            }
        }
    }

    /// Lets the speed of a video follow a curve; without points it plays at
    /// its own speed again.
    pub fn set_curve(&mut self, id: u64, mut points: Vec<SpeedPoint>) {
        if let Some(c) = self.any_clip_mut(id).filter(|c| c.kind == ClipKind::Video) {
            crate::pace::tidy(&mut points);
            c.curve = points;
        }
    }

    /// Pictures a second in videos that are written to play backwards.
    pub fn turned_fps(&self) -> u32 {
        self.settings.fps.clamp(30, 60)
    }

    /// Shows a clip backwards, or forwards again. `file` holds the source
    /// from `from` to `to` played backwards; it is not needed to go back.
    /// The timeline and everything set on the clip stay as they are, turned
    /// around with it.
    pub fn turn_around(&mut self, id: u64, file: Option<(PathBuf, f64, f64)>) -> bool {
        let step = 1.0 / self.turned_fps() as f64;
        let Some(c) = self.any_clip_mut(id) else { return false };
        if let Some(f) = c.forward.take() {
            c.mirror(f.to - f.from, step);
            // Moments of the part it was made from are now moments of the
            // whole video.
            c.shift_source(f.from);
            (c.path, c.src_duration) = (f.path, f.src_duration);
            return true;
        }
        let Some((path, from, to)) = file else { return false };
        c.shift_source(-from);
        c.mirror(to - from, step);
        c.forward = Some(Forward { path: std::mem::replace(&mut c.path, path), src_duration: c.src_duration, from, to });
        c.src_duration = to - from;
        c.end = c.end.min(c.src_duration);
        true
    }

    pub fn add_text(&mut self, text: impl Into<String>, start: f64) -> u64 {
        let id = self.new_id();
        self.texts.push(TextOverlay { id, text: text.into(), start, font: TextFont::Clean, ..TextOverlay::default() });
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
        self.library_add(path.clone());
        let lane = self.free_audio_lane(start, start + src_duration);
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
            speed: 1.0,
            curve: Vec::new(),
            keep_pitch: true,
            beats: Vec::new(),
            duck: 0.0,
            sound: SoundFx::default(),
            lane,
        });
        id
    }

    /// Moves a video clip's sound (main track or layer) onto the audio
    /// track, lined up with the picture, and silences the clip. Returns the
    /// new sound's id.
    pub fn extract_audio(&mut self, clip_id: u64) -> Option<u64> {
        let start = match self.clip_index(clip_id) {
            Some(i) => self.layout()[i].start,
            None => self.overlay(clip_id)?.start,
        };
        let c = self.any_clip(clip_id)?;
        if c.kind != ClipKind::Video || !c.has_audio || c.detached {
            return None;
        }
        let audio = AudioClip {
            id: 0,
            path: c.path.clone(),
            src_duration: c.src_duration,
            start,
            src_in: c.start,
            src_out: c.end,
            volume: c.volume.max(0.01),
            fade_in: 0.0,
            fade_out: 0.0,
            speed: c.speed,
            curve: c.curve.clone(),
            keep_pitch: c.keep_pitch,
            beats: Vec::new(),
            duck: 0.0,
            sound: c.sound.clone(),
            lane: 0,
        };
        let id = self.insert_audio(audio);
        if let Some(c) = self.any_clip_mut(clip_id) {
            c.detached = true;
            c.volume = 0.0;
        }
        Some(id)
    }

    /// Adds a shape at timeline time `start` and returns its id.
    pub fn add_shape(&mut self, kind: ShapeKind, start: f64) -> u64 {
        let id = self.new_id();
        self.shapes.push(ShapeItem { id, ..ShapeItem::new(kind, start.max(0.0)) });
        id
    }

    pub fn insert_shape(&mut self, mut shape: ShapeItem) -> u64 {
        shape.id = self.new_id();
        shape.start = shape.start.max(0.0);
        let id = shape.id;
        self.shapes.push(shape);
        id
    }

    pub fn shape(&self, id: u64) -> Option<&ShapeItem> {
        self.shapes.iter().find(|s| s.id == id)
    }

    pub fn shape_mut(&mut self, id: u64) -> Option<&mut ShapeItem> {
        self.shapes.iter_mut().find(|s| s.id == id)
    }

    pub fn remove_shape(&mut self, id: u64) -> bool {
        let before = self.shapes.len();
        self.shapes.retain(|s| s.id != id);
        self.shapes.len() != before
    }

    /// Splits the shape with this id at timeline time `t`.
    pub fn split_shape(&mut self, id: u64, t: f64) -> Option<u64> {
        let index = self.shapes.iter().position(|s| s.id == id)?;
        let s = &self.shapes[index];
        let local = t - s.start;
        if local < MIN_CLIP || s.duration - local < MIN_CLIP {
            return None;
        }
        let mut second = s.clone();
        second.start = t;
        second.duration = s.duration - local;
        second.keys.shift(-local);
        second.id = self.new_id();
        let new_id = second.id;
        self.shapes[index].duration = local;
        second.anim = self.shapes[index].anim.cut();
        self.shapes.insert(index + 1, second);
        Some(new_id)
    }

    /// Puts a filter on the timeline at `start` for [`FILTER_DURATION`]
    /// seconds and returns its id.
    pub fn add_filter(&mut self, filter: Filter, start: f64) -> u64 {
        self.insert_filter(FilterItem::new(filter, start))
    }

    /// Adds a filter item (a copy, or a new one) and returns its new id.
    pub fn insert_filter(&mut self, mut item: FilterItem) -> u64 {
        item.id = self.new_id();
        item.start = item.start.max(0.0);
        item.duration = item.duration.max(MIN_CLIP);
        let id = item.id;
        self.filters.push(item);
        id
    }

    /// Where in its movement an effect is at timeline time `t`.
    pub fn moment(&self, item: &FilterItem, t: f64) -> Moment {
        let Some(effect) = item.effect else { return Moment { t: 0.0, beat: None } };
        let beat = (item.on_beat && effect.has_beat()).then(|| self.last_beat(t, effect.rest())).flatten();
        Moment { t: (t - item.start) * effect.pace(item.speed), beat }
    }

    /// Whether any sound has beats marked on it.
    pub fn has_beats(&self) -> bool {
        self.audio.iter().any(|a| a.beat_times().next().is_some())
    }

    /// Seconds since the last beat at timeline time `t` and how many there
    /// were before it, leaving out those that come sooner than `rest`
    /// seconds after another one. `None` without any beats.
    fn last_beat(&self, t: f64, rest: f64) -> Option<(f64, u32)> {
        let mut beats: Vec<f64> = self.audio.iter().flat_map(|a| a.beat_times()).collect();
        if beats.is_empty() {
            return None;
        }
        beats.sort_by(f64::total_cmp);
        let (mut last, mut n) = (f64::NEG_INFINITY, 0);
        for b in beats.into_iter().take_while(|b| *b <= t + 1e-6) {
            if b - last >= rest {
                (last, n) = (b, n + 1);
            }
        }
        // Before the first one, nothing has hit yet.
        Some(((t - last).min(1e6), n))
    }

    pub fn filter_item(&self, id: u64) -> Option<&FilterItem> {
        self.filters.iter().find(|f| f.id == id)
    }

    pub fn filter_item_mut(&mut self, id: u64) -> Option<&mut FilterItem> {
        self.filters.iter_mut().find(|f| f.id == id)
    }

    pub fn remove_filter(&mut self, id: u64) -> bool {
        let before = self.filters.len();
        self.filters.retain(|f| f.id != id);
        self.filters.len() != before
    }

    /// Splits the filter item with this id at timeline time `t`.
    pub fn split_filter(&mut self, id: u64, t: f64) -> Option<u64> {
        let index = self.filters.iter().position(|f| f.id == id)?;
        let f = &self.filters[index];
        let local = t - f.start;
        if local < MIN_CLIP || f.duration - local < MIN_CLIP {
            return None;
        }
        let mut second = f.clone();
        second.start = t;
        second.duration = f.duration - local;
        second.id = self.new_id();
        let new_id = second.id;
        self.filters[index].duration = local;
        self.filters.insert(index + 1, second);
        Some(new_id)
    }

    pub fn audio_mut(&mut self, id: u64) -> Option<&mut AudioClip> {
        self.audio.iter_mut().find(|a| a.id == id)
    }

    pub fn remove_audio(&mut self, id: u64) -> bool {
        let before = self.audio.len();
        self.audio.retain(|a| a.id != id);
        self.tidy_audio();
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
        let cut = a.source_time(t);
        let mut second = a.clone();
        second.start = t;
        second.src_in = cut;
        second.fade_in = 0.0;
        second.id = self.new_id();
        let new_id = second.id;
        let first = &mut self.audio[index];
        first.src_out = cut;
        first.fade_out = 0.0;
        self.audio.insert(index + 1, second);
        Some(new_id)
    }

    /// Sets a sound's playback speed, keeping it at least [`MIN_CLIP`] long.
    pub fn set_audio_speed(&mut self, id: u64, speed: f64) {
        if let Some(a) = self.audio_mut(id) {
            a.curve.clear();
            a.speed = speed.clamp(MIN_SPEED, MAX_SPEED);
            if a.duration() < MIN_CLIP {
                a.speed = (a.src_out - a.src_in) / MIN_CLIP;
            }
        }
        self.tidy_audio();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapes_of_video() {
        for o in Orientation::ALL {
            for r in Resolution::ALL {
                let s = Settings::new(r, o);
                let (w, h) = s.size();
                let (rw, rh) = o.ratio();
                assert!(w % 2 == 0 && h % 2 == 0 && w.max(h) <= 3840, "{o:?} {r:?} {w}x{h}");
                assert!((w as f64 / h as f64 / (rw as f64 / rh as f64) - 1.0).abs() < 0.01, "{o:?} {r:?} {w}x{h}");
            }
            let (w, h) = Settings::new(Resolution::K1, o).size();
            assert_eq!(Orientation::nearest(w, h), o);
        }
        assert_eq!(Settings::new(Resolution::K1, Orientation::Feed).size(), (1080, 1350));
        assert_eq!(Orientation::nearest(1080, 2400), Orientation::Portrait);
        assert_eq!(Orientation::nearest(4032, 3024), Orientation::Classic);
    }

    #[test]
    fn cuts_land_on_the_beat() {
        let video = MediaInfo { duration: 5.0, width: 160, height: 90, has_video: true, has_audio: true };
        let mut p = Project::new("t", Settings::new(Resolution::K1, Orientation::Portrait));
        for (name, length) in [("a", 1.9), ("b", 2.3), ("c", 5.0)] {
            let id = p.add_clip(name.into(), ClipKind::Video, &video, None);
            p.trim_clip(id, 0.0, length);
        }
        let b = p.clips[1].id;
        p.set_curve(b, crate::pace::Curve::Hero.points(0.0, 2.3));
        p.clips[2].transition = Transition { kind: TransitionKind::CrossFade, duration: 0.4 };
        let beats: Vec<f64> = (0..40).map(|i| 0.25 + i as f64 * 0.5).collect();
        assert_eq!(p.cut_to_beats(&beats), 3);
        let spans = p.layout();
        let cuts = [spans[1].start, spans[1].end - spans[2].overlap / 2.0, spans[2].end];
        for cut in cuts {
            let near = beats.iter().map(|b| (b - cut).abs()).fold(f64::MAX, f64::min);
            assert!(near < 1e-6, "{cuts:?}");
        }
        assert!(p.clips.iter().all(|c| c.end <= 5.0 + 1e-9));
        assert_eq!(p.cut_to_beats(&beats), 0, "a second time changes nothing");
        assert_eq!(p.cut_to_beats(&[]), 0);
    }

    #[test]
    fn beats_belong_to_the_music() {
        let mut p = Project::new("t", Settings::new(Resolution::K1, Orientation::Portrait));
        let id = p.add_audio("a".into(), 10.0, 2.0);
        let a = p.audio_mut(id).unwrap();
        a.beats = vec![1.0, 2.0, 3.0, 4.0];
        (a.src_in, a.src_out) = (1.5, 3.5);
        p.set_audio_speed(id, 2.0);
        assert_eq!(p.audio[0].beat_times().collect::<Vec<_>>(), vec![2.25, 2.75]);
        // The parts of a cut sound keep them in place.
        p.split_audio(id, 2.5).unwrap();
        assert_eq!(p.audio.iter().flat_map(|a| a.beat_times()).collect::<Vec<_>>(), vec![2.25, 2.75]);
    }

    /// The left edge can be dragged all the way to the right, whatever the
    /// length: rounding must not turn the limits around.
    #[test]
    fn trimming_to_the_very_end() {
        for tenths in 1..400 {
            let info = MediaInfo { duration: tenths as f64 * 0.137, width: 160, height: 90, has_video: true, has_audio: true };
            let mut p = Project::new("t", Settings::new(Resolution::K1, Orientation::Portrait));
            let id = p.add_clip("a".into(), ClipKind::Video, &info, None);
            p.any_clip_mut(id).unwrap().speed = 0.25 + tenths as f64 * 0.007;
            p.trim_clip(id, 99.0, 99.0);
            let c = p.any_clip(id).unwrap();
            assert!((c.duration() - MIN_CLIP).abs() < 1e-6, "{} s", c.duration());
        }
    }

    #[test]
    fn trimming_freezing_and_replacing() {
        let info = MediaInfo { duration: 4.0, width: 160, height: 90, has_video: true, has_audio: true };
        let mut p = Project::new("t", Settings::new(Resolution::K1, Orientation::Portrait));
        let a = p.add_clip("a".into(), ClipKind::Video, &info, None);
        let b = p.add_clip("b".into(), ClipKind::Video, &info, None);
        // Away with the first second, then with the last.
        assert_eq!(p.trim_to(1.0, true), Some(a));
        assert_eq!((p.clips[0].start, p.clips[0].end), (1.0, 4.0));
        assert_eq!(p.trim_to(2.0, false), Some(a));
        assert_eq!((p.clips[0].start, p.clips[0].end), (1.0, 3.0));
        assert_eq!(p.trim_to(0.01, true), None);
        // A still in the middle of the second clip, coloured like it.
        p.clip_mut(b).unwrap().filter = Filter::Mono;
        let still = p.freeze_at(3.0, "still.png".into(), 160, 90, 2.0).unwrap();
        assert_eq!(p.clips.len(), 4);
        assert_eq!(p.clips[2].id, still);
        assert_eq!((p.clips[2].kind, p.clips[2].filter, p.clips[2].duration()), (ClipKind::Image, Filter::Mono, 2.0));
        assert!((p.duration() - 8.0).abs() < 1e-9);
        // At a cut nothing is split.
        p.freeze_at(2.0, "still.png".into(), 160, 90, 1.0).unwrap();
        assert_eq!(p.clips.len(), 5);
        assert_eq!(p.clips[1].kind, ClipKind::Image);
        // New media keeps the look and, if long enough, the length.
        let short = MediaInfo { duration: 1.5, ..info };
        assert!(p.replace_media(a, "c".into(), ClipKind::Video, &short));
        assert_eq!((p.clips[0].start, p.clips[0].duration()), (0.0, 1.5));
        assert!(!p.replace_media(999, "c".into(), ClipKind::Video, &short));
    }

    #[test]
    fn texts_from_older_projects_look_the_same() {
        let old = r#"{"id":3,"text":"Hi","start":1.0,"duration":2.0,"x":0.5,"y":0.8,"size":0.06,"color":[255,255,255],"background":true}"#;
        let t: TextOverlay = serde_json::from_str(old).unwrap();
        assert_eq!((t.font, t.align, t.outline, t.opacity, t.shadow), (TextFont::Classic, TextAlign::Center, 0.0, 1.0, true));
        assert_eq!((t.box_color, t.box_opacity), ([0, 0, 0], 0.55));
        assert!(t.anim.is_still());
    }

    #[test]
    fn sounds_keep_their_rows() {
        let mut p = Project::new("t", Settings::new(Resolution::K1, Orientation::Landscape));
        let row = |p: &Project, id: u64| p.audio.iter().find(|a| a.id == id).unwrap().lane;
        let a = p.add_audio("a.mp3".into(), 10.0, 0.0);
        let b = p.add_audio("b.mp3".into(), 5.0, 2.0);
        // Overlapping sounds get rows of their own.
        assert_eq!((row(&p, a), row(&p, b)), (0, 1));
        // Dragged onto the first row where it fits: it stays there, and the
        // empty row closes up.
        p.move_audio(b, 12.0, 0);
        assert_eq!((row(&p, b), p.audio_lanes()), (0, 1));
        assert_eq!(p.audio.iter().find(|x| x.id == b).unwrap().start, 12.0);
        // Dropped where the row is taken: a new row just below.
        p.move_audio(b, 3.0, 0);
        assert_eq!(row(&p, b), 1);
        let c = p.add_audio("c.mp3".into(), 4.0, 0.0);
        assert_eq!(row(&p, c), 2);
        // Onto the taken first row again: rows below make room.
        p.move_audio(c, 0.0, 0);
        assert_eq!((row(&p, a), row(&p, c), row(&p, b)), (0, 1, 2));
        // Dropped below the last row: a new row of its own at the bottom,
        // and the row it left closes up.
        p.move_audio(c, 20.0, p.audio_lanes());
        assert_eq!((row(&p, a), row(&p, b), row(&p, c), p.audio_lanes()), (0, 1, 2, 3));
        // Removing a sound closes its row.
        p.move_audio(c, 0.0, 2);
        p.remove_audio(b);
        assert_eq!((row(&p, a), row(&p, c), p.audio_lanes()), (0, 1, 2));
        // Slowing a sound down can make it run into the next one: it moves
        // to a new row instead of overlapping.
        let d = p.add_audio("d.mp3".into(), 4.0, 11.0);
        assert_eq!(row(&p, d), 0);
        p.set_audio_speed(a, 0.5);
        assert_eq!((row(&p, a), row(&p, d)), (0, 1));
        // Projects saved before sounds had rows: spread out like before.
        let mut old = Project::new("old", Settings::new(Resolution::K1, Orientation::Landscape));
        old.add_audio("x.mp3".into(), 10.0, 0.0);
        old.add_audio("y.mp3".into(), 10.0, 5.0);
        old.add_audio("z.mp3".into(), 3.0, 11.0);
        let json = old.to_json().replace("\"lane\":1", "\"lane\":0");
        let loaded = Project::from_json(&json).unwrap();
        assert_eq!(loaded.audio.iter().map(|a| a.lane).collect::<Vec<_>>(), vec![0, 1, 0]);
    }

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

    fn layer(p: &Project, id: u64) -> u32 {
        p.overlay(id).unwrap().layer
    }

    #[test]
    fn overlays() {
        let mut p = project();
        let a = p.add_overlay("logo.png".into(), ClipKind::Image, &info(0.0), 1.0);
        let b = p.add_overlay("pip.mp4".into(), ClipKind::Video, &info(5.0), 2.0);
        assert_eq!((p.clips.len(), p.overlays.len()), (2, 2));
        assert_eq!(p.any_clip(a).unwrap().xform.scale, 0.5);
        // They overlap, so the second one gets a layer of its own on top.
        assert_eq!((layer(&p, a), layer(&p, b)), (0, 1));
        p.set_speed(b, 2.0);
        assert_eq!(p.any_clip(b).unwrap().duration(), 2.5);
        assert!(p.raise_overlay(a, true) && !p.raise_overlay(a, true));
        assert_eq!((layer(&p, a), layer(&p, b)), (1, 0));
        assert_eq!(p.overlay_order().iter().map(|&i| p.overlays[i].clip.id).collect::<Vec<_>>(), vec![b, a]);
        assert!(p.remove_overlay(b) && p.overlay_mut(b).is_none());
        // The emptied layer closes up.
        assert_eq!((layer(&p, a), p.layer_count()), (0, 1));
        let q = Project::from_json(&p.to_json()).unwrap();
        assert_eq!(p, q);
    }

    #[test]
    fn layers() {
        let mut p = project();
        let img = |p: &mut Project, start| p.add_overlay("x.png".into(), ClipKind::Image, &info(0.0), start);
        let a = img(&mut p, 0.0); // 0..3
        let b = img(&mut p, 3.0); // 3..6, fits next to `a`
        let c = img(&mut p, 1.0); // 1..4, covers both
        assert_eq!((layer(&p, a), layer(&p, b), layer(&p, c)), (0, 0, 1));
        // Down past `a` and `b`: a new layer is made under them.
        assert!(p.raise_overlay(c, false));
        assert_eq!((layer(&p, c), layer(&p, a), layer(&p, b)), (0, 1, 1));
        assert!(!p.raise_overlay(c, false));
        // Moved onto `b`'s time on the same layer: tidying lifts it above.
        p.overlay_mut(a).unwrap().start = 4.0;
        p.tidy_layers();
        assert_eq!((layer(&p, c), layer(&p, b), layer(&p, a)), (0, 1, 2));

        // Between the main track and layers.
        let first = p.clips[0].id;
        assert!(p.clip_to_layer(first, 2.0, 0, true));
        assert_eq!((p.clips.len(), layer(&p, first), layer(&p, c)), (1, 0, 1));
        assert_eq!(p.overlay(first).unwrap().start, 2.0);
        assert!(p.layer_to_main(first, 0));
        assert_eq!((p.clips[0].id, p.layer_count()), (first, 3));
        assert_eq!(layer(&p, c), 0);

        // Splitting a layer's picture.
        let second = p.split_overlay(b, 4.0).unwrap();
        assert_eq!(p.overlay(b).unwrap().end(), 4.0);
        assert_eq!((p.overlay(second).unwrap().start, p.overlay(second).unwrap().layer), (4.0, layer(&p, b)));
        assert!(p.split_overlay(b, 3.95).is_none());
    }

    #[test]
    fn old_overlays_get_layers_in_their_stacking_order() {
        let mut p = project();
        for start in [0.0, 2.0, 4.0] {
            p.add_overlay("x.png".into(), ClipKind::Image, &info(0.0), start); // 3 s each
        }
        // As saved before layers: no layer field, stacked in list order.
        let mut json: serde_json::Value = serde_json::from_str(&p.to_json()).unwrap();
        for o in json["overlays"].as_array_mut().unwrap() {
            o.as_object_mut().unwrap().remove("layer");
        }
        let q = Project::from_json(&json.to_string()).unwrap();
        // The second covers the first; the third only the second.
        assert_eq!(q.overlays.iter().map(|o| o.layer).collect::<Vec<_>>(), vec![0, 1, 2]);
    }

    #[test]
    fn pasting() {
        let mut p = project();
        let clip = p.clips[1].clone();
        let id = p.insert_clip(clip.clone(), 0);
        assert_eq!((p.clips[0].id, p.clips.len()), (id, 3));
        assert_ne!(id, clip.id);
        let on_layer = p.insert_overlay(clip.clone(), 1.0, 0);
        let again = p.insert_overlay(clip, 2.0, 0);
        assert_eq!((layer(&p, on_layer), layer(&p, again)), (0, 1));
        let t = p.add_text("hi", 0.0);
        let text = p.texts[0].clone();
        let t2 = p.insert_text(text);
        assert_ne!(t, t2);
        assert_eq!(p.split_text(t2, 1.0).map(|_| p.texts.len()), Some(3));
    }

    #[test]
    fn removing_a_file_takes_its_clips_along() {
        let mut p = Project::new("t", Settings::new(Resolution::K1, Orientation::Portrait));
        let info = MediaInfo { duration: 4.0, width: 100, height: 100, has_video: true, has_audio: true };
        let (a, b) = (PathBuf::from("a.mp4"), PathBuf::from("b.mp4"));
        p.add_clip(a.clone(), ClipKind::Video, &info, None);
        p.add_clip(b.clone(), ClipKind::Video, &info, None);
        p.add_overlay(a.clone(), ClipKind::Video, &info, 1.0);
        p.add_audio(a.clone(), 4.0, 0.0);
        // Played backwards it is another file, but still the same video.
        p.clips[0].forward = Some(Forward { path: a.clone(), src_duration: 4.0, from: 0.0, to: 4.0 });
        p.clips[0].path = "reversed.mp4".into();
        assert_eq!((p.uses_of(&a), p.uses_of(&b)), (3, 1));
        assert_eq!(p.remove_media(&a), 3);
        assert_eq!((p.clips.len(), p.overlays.len(), p.audio.len()), (1, 0, 0));
        assert_eq!(p.library, [b]);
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

    #[test]
    fn several_clips_at_once() {
        let info = MediaInfo { duration: 4.0, width: 100, height: 100, has_video: true, has_audio: false };
        let mut p = Project::new("p", Settings::new(Resolution::K1, Orientation::Portrait));
        let ids: Vec<u64> = (0..6).map(|i| p.add_clip(format!("{i}.mp4").into(), ClipKind::Video, &info, None)).collect();
        let order = |p: &Project| p.clips.iter().map(|c| c.name().chars().next().unwrap()).collect::<String>();
        // Clicked in any order, they keep theirs.
        assert!(p.move_clips(&[ids[4], ids[1]], 3));
        assert_eq!(order(&p), "021435");
        assert!(p.move_clips(&[ids[0]], 6));
        assert_eq!(order(&p), "214350");
        // To where they are already.
        assert!(!p.move_clips(&[ids[1], ids[4]], 2) && !p.move_clips(&[ids[1], ids[4]], 1));
        assert!(p.move_clips(&[ids[0], ids[5]], 0));
        assert_eq!(order(&p), "502143");
        let copies = p.duplicate_clips(&[ids[2], ids[5]]);
        assert_eq!((order(&p).as_str(), copies.len()), ("50252143", 2));
        assert!(copies.iter().all(|c| !ids.contains(c)));
        let before = order(&p);
        for seed in 0..20 {
            let was = order(&p);
            p.shuffle_clips(seed);
            assert_ne!(order(&p), was);
        }
        let sorted = |s: &str| {
            let mut c: Vec<char> = s.chars().collect();
            c.sort_unstable();
            c
        };
        assert_eq!(sorted(&order(&p)), sorted(&before));
    }
}
