//! Movement: how pictures, texts and shapes arrive and leave, and the slow
//! camera moves a clip can have for its whole length.

use crate::model::{Clip, Transform};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;

/// One way of arriving; leaving plays it backwards.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Anim {
    #[default]
    None,
    Fade,
    Pop,
    Zoom,
    Rise,
    Drop,
    FromLeft,
    FromRight,
    Spin,
    /// Letter by letter (texts; other things fade).
    Type,
}

impl Anim {
    pub const ALL: [Anim; 10] =
        [Anim::None, Anim::Fade, Anim::Pop, Anim::Zoom, Anim::Rise, Anim::Drop, Anim::FromLeft, Anim::FromRight, Anim::Spin, Anim::Type];

    pub fn label(self) -> &'static str {
        match self {
            Anim::None => "None",
            Anim::Fade => "Fade",
            Anim::Pop => "Pop",
            Anim::Zoom => "Zoom",
            Anim::Rise => "Rise",
            Anim::Drop => "Drop",
            Anim::FromLeft => "Left",
            Anim::FromRight => "Right",
            Anim::Spin => "Spin",
            Anim::Type => "Typing",
        }
    }

    /// How far along something is: `p` 0 is not there yet, 1 has arrived.
    pub fn at(self, p: f32) -> Pose {
        let p = p.clamp(0.0, 1.0);
        let out = 1.0 - (1.0 - p).powi(3);
        let quick = (p * 2.5).min(1.0);
        let rest = Pose::default();
        match self {
            Anim::None => rest,
            Anim::Fade => Pose { alpha: p, ..rest },
            Anim::Pop => {
                // Overshoots a little and settles.
                let q = p - 1.0;
                Pose { alpha: quick, scale: 1.0 + 2.7 * q * q * q + 1.7 * q * q, ..rest }
            }
            Anim::Zoom => Pose { alpha: quick, scale: 1.0 + (1.0 - out) * 0.8, ..rest },
            Anim::Rise => Pose { alpha: quick, dy: (1.0 - out) * 0.12, ..rest },
            Anim::Drop => Pose { alpha: quick, dy: (out - 1.0) * 0.12, ..rest },
            Anim::FromLeft => Pose { alpha: quick, dx: (out - 1.0) * 0.35, ..rest },
            Anim::FromRight => Pose { alpha: quick, dx: (1.0 - out) * 0.35, ..rest },
            Anim::Spin => Pose { alpha: quick, scale: 0.3 + 0.7 * out, turn: (out - 1.0) * 180.0, ..rest },
            Anim::Type => Pose { alpha: 1.0, reveal: p, ..rest },
        }
    }
}

/// Where an animation has something at one moment, relative to where it
/// rests.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Pose {
    pub alpha: f32,
    /// Offsets as fractions of the frame's width and height.
    pub dx: f32,
    pub dy: f32,
    pub scale: f32,
    /// Clockwise, in degrees.
    pub turn: f32,
    /// How much of a text is written, 0..1.
    pub reveal: f32,
}

impl Default for Pose {
    fn default() -> Self {
        Pose { alpha: 1.0, dx: 0.0, dy: 0.0, scale: 1.0, turn: 0.0, reveal: 1.0 }
    }
}

/// The animations of one thing on the timeline.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(default)]
pub struct Anims {
    pub enter: Anim,
    pub exit: Anim,
    /// How long each takes, in seconds.
    pub seconds: f64,
}

impl Default for Anims {
    fn default() -> Self {
        Anims { enter: Anim::None, exit: Anim::None, seconds: 0.5 }
    }
}

impl Anims {
    /// For something that is cut in two: it still comes in at its start and
    /// goes at its end, but does neither at the cut. Returns the second half's.
    pub fn cut(&mut self) -> Anims {
        let second = Anims { enter: Anim::None, ..*self };
        self.exit = Anim::None;
        second
    }

    pub fn is_still(&self) -> bool {
        self.enter == Anim::None && self.exit == Anim::None
    }

    /// The pose `t` seconds into something `length` seconds long.
    pub fn pose(&self, t: f64, length: f64) -> Pose {
        // Both have to fit.
        let both = self.enter != Anim::None && self.exit != Anim::None;
        let time = self.seconds.min(if both { length / 2.0 } else { length }).max(1e-3);
        if self.enter != Anim::None && t < time {
            self.enter.at((t / time) as f32)
        } else if self.exit != Anim::None && t > length - time {
            self.exit.at(((length - t) / time) as f32)
        } else {
            Pose::default()
        }
    }
}

/// A movement that lasts as long as the clip.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Motion {
    #[default]
    None,
    ZoomIn,
    ZoomOut,
    PanLeft,
    PanRight,
    PanUp,
    PanDown,
    Pulse,
    Sway,
    Shake,
}

impl Motion {
    pub const ALL: [Motion; 10] = [
        Motion::None,
        Motion::ZoomIn,
        Motion::ZoomOut,
        Motion::PanLeft,
        Motion::PanRight,
        Motion::PanUp,
        Motion::PanDown,
        Motion::Pulse,
        Motion::Sway,
        Motion::Shake,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Motion::None => "None",
            Motion::ZoomIn => "Zoom in",
            Motion::ZoomOut => "Zoom out",
            Motion::PanLeft => "Pan left",
            Motion::PanRight => "Pan right",
            Motion::PanUp => "Pan up",
            Motion::PanDown => "Pan down",
            Motion::Pulse => "Pulse",
            Motion::Sway => "Sway",
            Motion::Shake => "Shake",
        }
    }

    /// The pose `t` seconds into a clip `length` seconds long.
    pub fn pose(self, t: f64, length: f64) -> Pose {
        let p = (t / length.max(1e-3)).clamp(0.0, 1.0) as f32;
        let t = t as f32;
        let rest = Pose::default();
        // Panning needs some picture beyond the frame's edges.
        let (big, reach) = (1.24, 0.11 * (1.0 - 2.0 * p));
        match self {
            Motion::None => rest,
            Motion::ZoomIn => Pose { scale: 1.0 + 0.25 * p, ..rest },
            Motion::ZoomOut => Pose { scale: 1.25 - 0.25 * p, ..rest },
            Motion::PanLeft => Pose { scale: big, dx: reach, ..rest },
            Motion::PanRight => Pose { scale: big, dx: -reach, ..rest },
            Motion::PanUp => Pose { scale: big, dy: reach, ..rest },
            Motion::PanDown => Pose { scale: big, dy: -reach, ..rest },
            Motion::Pulse => Pose { scale: 1.04 - 0.04 * (t * std::f32::consts::TAU * 1.0).cos(), ..rest },
            Motion::Sway => Pose { scale: 1.1, turn: 2.5 * (t * std::f32::consts::TAU * 0.5).sin(), ..rest },
            Motion::Shake => {
                let wave = |a: f32, b: f32| ((t * a).sin() + (t * b).sin()) * 0.5;
                Pose { scale: 1.06, dx: 0.012 * wave(61.0, 37.0), dy: 0.012 * wave(53.0, 71.0), turn: 0.5 * wave(47.0, 29.0), ..rest }
            }
        }
    }
}

/// The clip as it looks `t` seconds after it starts on the timeline.
pub fn posed(clip: &Clip, t: f64) -> Cow<'_, Clip> {
    let clip = crate::keys::keyed(clip, t);
    if clip.motion == Motion::None && clip.anim.is_still() {
        return clip;
    }
    let length = clip.duration();
    let (m, a) = (clip.motion.pose(t, length), clip.anim.pose(t, length));
    let mut c = clip.into_owned();
    let x = c.xform;
    c.xform = Transform {
        x: x.x + m.dx + a.dx,
        y: x.y + m.dy + a.dy,
        scale: x.scale * m.scale * a.scale,
        rotation: x.rotation + m.turn + a.turn,
        mirror: x.mirror,
    };
    // A picture being written makes no sense: it fades instead.
    c.opacity *= a.alpha * a.reveal;
    Cow::Owned(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_animation_starts_away_and_arrives() {
        for a in Anim::ALL {
            let done = a.at(1.0);
            assert!((done.scale - 1.0).abs() < 1e-3 && done.dx.abs() < 1e-3 && done.dy.abs() < 1e-3, "{a:?} {done:?}");
            assert!(done.alpha > 0.999 && done.reveal > 0.999 && done.turn.abs() < 1e-3, "{a:?} {done:?}");
            if a != Anim::None {
                assert_ne!(a.at(0.0), Pose::default(), "{a:?}");
            }
        }
    }

    #[test]
    fn in_and_out_share_a_short_clip() {
        let a = Anims { enter: Anim::Fade, exit: Anim::Fade, seconds: 2.0 };
        // One second long: half a second each, fully there in the middle.
        assert!((a.pose(0.25, 1.0).alpha - 0.5).abs() < 1e-6);
        assert!((a.pose(0.5, 1.0).alpha - 1.0).abs() < 1e-6);
        assert!((a.pose(0.75, 1.0).alpha - 0.5).abs() < 1e-6);
        // Only one of them: it may take the whole length.
        let a = Anims { exit: Anim::None, ..a };
        assert!((a.pose(0.5, 1.0).alpha - 0.5).abs() < 1e-6);
        assert_eq!(Anims::default().pose(0.0, 1.0), Pose::default());
    }

    #[test]
    fn pans_never_show_the_edge() {
        for m in Motion::ALL {
            for i in 0..=20 {
                let p = m.pose(i as f64 * 0.15, 3.0);
                // The picture grew at least as much as it moved.
                let room = (p.scale - 1.0) / 2.0;
                assert!(p.dx.abs() <= room + 1e-4 && p.dy.abs() <= room + 1e-4, "{m:?} {p:?}");
            }
        }
    }
}
