//! Giving what is set on one item to others: to one of them, or to all of
//! its kind.

use crate::model::*;
use crate::{Key, Keys, SpeedPoint};

/// A thing that can be the same on several items.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Part {
    Filter,
    Adjust,
    /// Font, colours, outline: what makes a text or a shape look like it
    /// does.
    Style,
    /// Place, size and turn.
    Place,
    Fit,
    Crop,
    Mask,
    Cutout,
    Opacity,
    Animation,
    Speed,
    Volume,
    Fade,
    SoundFx,
}

impl Part {
    pub fn label(self) -> &'static str {
        match self {
            Part::Filter => "Filter",
            Part::Adjust => "Colours",
            Part::Style => "Style",
            Part::Place => "Size & position",
            Part::Fit => "Fit",
            Part::Crop => "Crop",
            Part::Mask => "Mask",
            Part::Cutout => "Background",
            Part::Opacity => "Opacity",
            Part::Animation => "Animation",
            Part::Speed => "Speed",
            Part::Volume => "Volume",
            Part::Fade => "Fades",
            Part::SoundFx => "Sound FX",
        }
    }
}

/// An item whose settings are given to others.
#[derive(Clone, PartialEq, Debug)]
pub enum Sample {
    Clip(Box<Clip>),
    Text(Box<TextOverlay>),
    Shape(Box<ShapeItem>),
    Audio(Box<AudioClip>),
}

/// Places the points of a curve over another stretch of a source.
fn moved(points: &[SpeedPoint], from: (f64, f64), to: (f64, f64)) -> Vec<SpeedPoint> {
    let k = (to.1 - to.0) / (from.1 - from.0).max(1e-6);
    points.iter().map(|p| SpeedPoint { t: to.0 + (p.t - from.0) * k, ..*p }).collect()
}

/// Everything of the sound but the curve, which belongs to its moments.
fn sound_of(from: &SoundFx, own: &SoundFx) -> SoundFx {
    SoundFx { envelope: own.envelope.clone(), ..from.clone() }
}

/// Moments set by hand would win over what is given, so they get it too. If
/// they are all the same then, they go.
fn settle(keys: &mut Keys, give: impl Fn(&mut Key)) {
    keys.list.iter_mut().for_each(give);
    if keys.list.iter().all(|k| Key { t: 0.0, ..*k } == Key { t: 0.0, ..keys.list[0] }) {
        keys.list.clear();
    }
}

impl Clip {
    fn take(&mut self, from: &Clip, part: Part) {
        let hears = self.kind == ClipKind::Video && self.has_audio && !self.detached;
        match part {
            Part::Filter => (self.filter, self.filter_strength) = (from.filter, from.filter_strength),
            Part::Adjust => self.adjust = from.adjust,
            Part::Place => {
                self.xform = from.xform;
                settle(&mut self.keys, |k| (k.x, k.y, k.size, k.turn) = (from.xform.x, from.xform.y, from.xform.scale, from.xform.rotation));
            }
            Part::Fit => self.fit = from.fit,
            Part::Crop => self.crop = from.crop,
            Part::Mask => self.mask = from.mask,
            Part::Cutout => (self.key, self.person) = (from.key, from.person),
            Part::Opacity => {
                (self.opacity, self.mix) = (from.opacity, from.mix);
                settle(&mut self.keys, |k| k.opacity = from.opacity);
            }
            Part::Animation => (self.anim, self.motion) = (from.anim, from.motion),
            Part::Speed if self.kind == ClipKind::Video && from.kind == ClipKind::Video => {
                self.curve = moved(&from.curve, (from.start, from.end), (self.start, self.end));
                (self.speed, self.keep_pitch) = (from.speed, from.keep_pitch);
                if self.curve.is_empty() && self.duration() < MIN_CLIP {
                    self.speed = (self.end - self.start) / MIN_CLIP;
                }
            }
            Part::Volume if hears => self.volume = from.volume,
            Part::SoundFx if hears => self.sound = sound_of(&from.sound, &self.sound),
            _ => {}
        }
    }
}

impl TextOverlay {
    fn take(&mut self, from: &TextOverlay, part: Part) {
        match part {
            Part::Style => self.copy_look(from),
            Part::Place => {
                (self.x, self.y, self.size, self.rotation) = (from.x, from.y, from.size, from.rotation);
                settle(&mut self.keys, |k| (k.x, k.y, k.size, k.turn) = (from.x, from.y, from.size, from.rotation));
            }
            Part::Opacity => {
                self.opacity = from.opacity;
                settle(&mut self.keys, |k| k.opacity = from.opacity);
            }
            Part::Animation => self.anim = from.anim,
            _ => {}
        }
    }
}

impl ShapeItem {
    fn take(&mut self, from: &ShapeItem, part: Part) {
        match part {
            Part::Style => (self.filled, self.fill, self.stroke, self.stroke_color) = (from.filled, from.fill, from.stroke, from.stroke_color),
            Part::Place => {
                (self.x, self.y, self.w, self.h, self.rotation) = (from.x, from.y, from.w, from.h, from.rotation);
                settle(&mut self.keys, |k| (k.x, k.y, k.size, k.turn) = (from.x, from.y, from.w, from.rotation));
            }
            Part::Opacity => {
                self.opacity = from.opacity;
                settle(&mut self.keys, |k| k.opacity = from.opacity);
            }
            Part::Animation => self.anim = from.anim,
            _ => {}
        }
    }
}

impl AudioClip {
    fn take(&mut self, from: &AudioClip, part: Part) {
        match part {
            Part::Volume => (self.volume, self.duck) = (from.volume, from.duck),
            Part::Fade => (self.fade_in, self.fade_out) = (from.fade_in, from.fade_out),
            Part::Speed => {
                self.curve = moved(&from.curve, (from.src_in, from.src_out), (self.src_in, self.src_out));
                (self.speed, self.keep_pitch) = (from.speed, from.keep_pitch);
                if self.curve.is_empty() && self.duration() < MIN_CLIP {
                    self.speed = (self.src_out - self.src_in) / MIN_CLIP;
                }
            }
            Part::SoundFx => self.sound = sound_of(&from.sound, &self.sound),
            _ => {}
        }
    }
}

impl Sample {
    /// What can be given to another item of its kind.
    pub fn parts(&self) -> &'static [Part] {
        use Part::*;
        match self {
            Sample::Clip(c) if c.kind == ClipKind::Image => &[Filter, Adjust, Place, Fit, Crop, Mask, Cutout, Opacity, Animation],
            Sample::Clip(_) => &[Filter, Adjust, Place, Fit, Crop, Mask, Cutout, Opacity, Animation, Speed, Volume, SoundFx],
            Sample::Text(_) | Sample::Shape(_) => &[Style, Place, Opacity, Animation],
            Sample::Audio(_) => &[Volume, Fade, Speed, SoundFx],
        }
    }

    /// The parts that were set to something, and are worth giving.
    pub fn set_parts(&self) -> Vec<Part> {
        let mut plain = self.clone();
        match &mut plain {
            Sample::Clip(c) => {
                (c.filter, c.adjust, c.xform, c.fit, c.crop, c.mask, c.key, c.person) = (Filter::None, Default::default(), Default::default(), Fit::Fit, None, None, None, None);
                (c.opacity, c.anim, c.motion, c.speed, c.curve, c.volume, c.sound) = (1.0, Default::default(), Default::default(), 1.0, Vec::new(), 1.0, Default::default());
                c.keys = Keys::default();
            }
            Sample::Text(t) => (t.opacity, t.anim, t.keys) = (1.0, Default::default(), Keys::default()),
            Sample::Shape(s) => (s.opacity, s.anim, s.keys) = (1.0, Default::default(), Keys::default()),
            Sample::Audio(a) => {
                (a.volume, a.duck, a.fade_in, a.fade_out) = (1.0, 0.0, 0.0, 0.0);
                (a.speed, a.curve, a.sound) = (1.0, Vec::new(), Default::default());
            }
        }
        let shown = matches!(self, Sample::Text(_) | Sample::Shape(_));
        self.parts().iter().copied().filter(|p| (shown && *p == Part::Style) || self.differs(&plain, *p)).collect()
    }

    pub fn id(&self) -> u64 {
        match self {
            Sample::Clip(c) => c.id,
            Sample::Text(t) => t.id,
            Sample::Shape(s) => s.id,
            Sample::Audio(a) => a.id,
        }
    }

    /// Whether the two are the same kind of thing.
    pub fn is_like(&self, other: &Sample) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(other)
    }

    /// Whether giving a part changes an item like `other`.
    pub fn differs(&self, other: &Sample, part: Part) -> bool {
        let mut like = other.clone();
        match (&mut like, self) {
            (Sample::Clip(a), Sample::Clip(b)) => a.take(b, part),
            (Sample::Text(a), Sample::Text(b)) => a.take(b, part),
            (Sample::Shape(a), Sample::Shape(b)) => a.take(b, part),
            (Sample::Audio(a), Sample::Audio(b)) => a.take(b, part),
            _ => return false,
        }
        like != *other
    }
}

impl Project {
    /// An item as an example for others.
    pub fn sample(&self, id: u64) -> Option<Sample> {
        if let Some(c) = self.any_clip(id) {
            return Some(Sample::Clip(Box::new(c.clone())));
        }
        if let Some(t) = self.texts.iter().find(|t| t.id == id) {
            return Some(Sample::Text(Box::new(t.clone())));
        }
        if let Some(s) = self.shape(id) {
            return Some(Sample::Shape(Box::new(s.clone())));
        }
        self.audio.iter().find(|a| a.id == id).map(|a| Sample::Audio(Box::new(a.clone())))
    }

    /// Puts an item back to how it was.
    pub fn put_back(&mut self, was: &Sample) {
        match was {
            Sample::Clip(c) => {
                if let Some(own) = self.any_clip_mut(c.id) {
                    *own = (**c).clone();
                }
            }
            Sample::Text(t) => {
                if let Some(own) = self.text_mut(t.id) {
                    *own = (**t).clone();
                }
            }
            Sample::Shape(s) => {
                if let Some(own) = self.shape_mut(s.id) {
                    *own = (**s).clone();
                }
            }
            Sample::Audio(a) => {
                if let Some(own) = self.audio_mut(a.id) {
                    *own = (**a).clone();
                }
            }
        }
    }

    /// Gives one part of an example to an item.
    pub fn take_part(&mut self, id: u64, from: &Sample, part: Part) {
        match from {
            Sample::Clip(c) => {
                if let Some(own) = self.any_clip_mut(id) {
                    own.take(c, part);
                }
            }
            Sample::Text(t) => {
                if let Some(own) = self.text_mut(id) {
                    own.take(t, part);
                }
            }
            Sample::Shape(s) => {
                if let Some(own) = self.shape_mut(id) {
                    own.take(s, part);
                }
            }
            Sample::Audio(a) => {
                if let Some(own) = self.audio_mut(id) {
                    own.take(a, part);
                }
            }
        }
    }

    /// The other items on the same footing: main track clips, layers, texts,
    /// captions, shapes or sounds.
    pub fn others_like(&self, id: u64) -> Vec<u64> {
        let but = |ids: Vec<u64>| ids.into_iter().filter(|i| *i != id).collect();
        if self.clip(id).is_some() {
            return but(self.clips.iter().map(|c| c.id).collect());
        }
        if self.overlay(id).is_some() {
            return but(self.overlays.iter().map(|o| o.clip.id).collect());
        }
        if let Some(t) = self.texts.iter().find(|t| t.id == id) {
            return but(self.texts.iter().filter(|o| o.caption == t.caption).map(|o| o.id).collect());
        }
        if self.shape(id).is_some() {
            return but(self.shapes.iter().map(|s| s.id).collect());
        }
        but(self.audio.iter().map(|a| a.id).collect())
    }

    /// Those of the items that giving them a part of another one changes.
    pub fn without(&self, id: u64, part: Part, items: &[u64]) -> Vec<u64> {
        let Some(from) = self.sample(id) else { return Vec::new() };
        items.iter().copied().filter(|o| self.sample(*o).is_some_and(|o| from.differs(&o, part))).collect()
    }

    /// Gives a part of an item to others.
    pub fn give(&mut self, id: u64, part: Part, items: &[u64]) {
        let Some(from) = self.sample(id) else { return };
        for o in items {
            self.take_part(*o, &from, part);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MediaInfo;

    fn project() -> Project {
        let mut p = Project::new("p", Settings::new(Resolution::K1, Orientation::Portrait));
        let info = MediaInfo { duration: 8.0, width: 100, height: 100, has_video: true, has_audio: true };
        p.add_clip("a.mp4".into(), ClipKind::Video, &info, None);
        p.add_clip("b.mp4".into(), ClipKind::Video, &info, None);
        p.add_clip("c.jpg".into(), ClipKind::Image, &info, None);
        p
    }

    impl Project {
        fn give_to_all(&mut self, id: u64, part: Part) -> usize {
            let others = self.without(id, part, &self.others_like(id));
            self.give(id, part, &others);
            others.len()
        }
    }

    #[test]
    fn what_was_set_is_offered() {
        let mut p = project();
        let (a, b) = (p.clips[0].id, p.clips[1].id);
        assert_eq!(p.sample(a).unwrap().set_parts(), []);
        p.any_clip_mut(a).unwrap().filter = Filter::ALL[1];
        p.set_speed(a, 2.0);
        let (from, was) = (p.sample(a).unwrap(), p.sample(b).unwrap());
        assert_eq!(from.set_parts(), [Part::Filter, Part::Speed]);
        from.set_parts().iter().for_each(|part| p.take_part(b, &from, *part));
        assert_eq!((p.clip(b).unwrap().speed, p.clip(b).unwrap().id), (2.0, b));
        p.put_back(&was);
        assert_eq!(p.sample(b).unwrap(), was);
    }

    #[test]
    fn a_part_goes_to_all_clips_and_nothing_else_does() {
        let mut p = project();
        let (a, b, c) = (p.clips[0].id, p.clips[1].id, p.clips[2].id);
        let first = p.any_clip_mut(a).unwrap();
        (first.adjust.brightness, first.opacity, first.volume, first.end) = (0.4, 0.5, 0.3, 4.0);
        first.curve = vec![SpeedPoint { t: 0.0, speed: 1.0 }, SpeedPoint { t: 4.0, speed: 2.0 }];
        assert_eq!(p.give_to_all(a, Part::Adjust), 2);
        assert_eq!(p.give_to_all(a, Part::Adjust), 0, "they have it already");
        assert_eq!((p.clip(b).unwrap().adjust.brightness, p.clip(b).unwrap().opacity), (0.4, 1.0));
        assert_eq!(p.give_to_all(a, Part::Volume), 1, "a photo has no sound");
        assert_eq!(p.give_to_all(a, Part::Speed), 1);
        assert_eq!(p.clip(b).unwrap().curve.last().unwrap().t, 8.0, "the curve covers the whole clip");
        assert!(p.clip(c).unwrap().curve.is_empty());
    }

    #[test]
    fn keyframes_do_not_hide_what_is_given() {
        let mut p = project();
        let (a, b) = (p.clips[0].id, p.clips[1].id);
        p.any_clip_mut(a).unwrap().xform.scale = 2.0;
        let key = |t: f64, size: f32, opacity: f32| Key { t, x: 0.0, y: 0.0, size, turn: 0.0, opacity };
        p.any_clip_mut(b).unwrap().keys.list = vec![key(0.0, 1.0, 1.0), key(2.0, 3.0, 1.0)];
        p.give_to_all(a, Part::Place);
        let c = p.clip(b).unwrap();
        assert_eq!((c.xform.scale, c.keys.list.len()), (2.0, 0));
        // Fading over time goes on.
        p.any_clip_mut(b).unwrap().keys.list = vec![key(0.0, 1.0, 1.0), key(2.0, 3.0, 0.0)];
        p.give_to_all(a, Part::Place);
        assert_eq!(p.clip(b).unwrap().keys.list, vec![key(0.0, 2.0, 1.0), key(2.0, 2.0, 0.0)]);
    }

    #[test]
    fn texts_take_the_style_but_keep_their_words() {
        let mut p = project();
        let (a, b) = (p.add_text("one", 0.0), p.add_text("two", 3.0));
        p.text_mut(b).unwrap().caption = true;
        let c = p.add_text("three", 6.0);
        p.text_mut(a).unwrap().color = [9, 9, 9];
        assert_eq!(p.give_to_all(a, Part::Style), 1);
        assert_eq!((p.text_mut(c).unwrap().color, p.text_mut(c).unwrap().text.as_str()), ([9, 9, 9], "three"));
        assert_ne!(p.text_mut(b).unwrap().color, [9, 9, 9], "captions have a look of their own");
        let from = p.sample(a).unwrap();
        assert!(from.differs(&p.sample(b).unwrap(), Part::Style));
        assert!(!from.differs(&p.sample(p.clips[0].id).unwrap(), Part::Style));
    }
}
