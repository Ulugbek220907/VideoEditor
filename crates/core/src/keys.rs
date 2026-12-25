//! Keyframes: moments at which somebody set where a thing is, how big, how
//! turned and how see-through. In between it glides from one to the next.

use crate::model::{Clip, ShapeItem, TextOverlay};
use crate::motion::Pose;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;

/// One keyframe. What the numbers mean is up to the thing they belong to:
/// `x` and `y` as it keeps its own place, `size` a clip's scale, a text's
/// size or a shape's width.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
pub struct Key {
    /// For clips in seconds of the source, so a keyframe stays with its
    /// picture however the clip is cut or sped up. For texts and shapes in
    /// seconds from their start.
    pub t: f64,
    pub x: f32,
    pub y: f32,
    pub size: f32,
    /// Clockwise, in degrees. May pass 180 to turn the long way round.
    pub turn: f32,
    pub opacity: f32,
}

/// How things get from one keyframe to the next.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Glide {
    /// Starts and stops gently, and passes through the ones in between
    /// without stopping.
    #[default]
    Smooth,
    /// At the same speed all the way.
    Even,
    /// Not at all: it jumps at each keyframe.
    Jump,
}

impl Glide {
    pub const ALL: [Glide; 3] = [Glide::Smooth, Glide::Even, Glide::Jump];

    pub fn label(self) -> &'static str {
        match self {
            Glide::Smooth => "Smooth",
            Glide::Even => "Even",
            Glide::Jump => "Jump",
        }
    }
}

/// The keyframes of one thing, in order of time.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(default)]
pub struct Keys {
    pub list: Vec<Key>,
    pub glide: Glide,
}

impl Keys {
    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// The values at `t`, or `None` without any keyframes.
    pub fn at(&self, t: f64) -> Option<Key> {
        let k = &self.list;
        let (first, last) = (*k.first()?, *k.last()?);
        if t <= first.t {
            return Some(Key { t, ..first });
        }
        if t >= last.t {
            return Some(Key { t, ..last });
        }
        let i = k.partition_point(|k| k.t <= t) - 1;
        let (a, b) = (k[i], k[i + 1]);
        let step = b.t - a.t;
        let p = ((t - a.t) / step.max(1e-9)) as f32;
        let mix = |f: fn(&Key) -> f32| match self.glide {
            Glide::Jump => f(&a),
            Glide::Even => f(&a) + (f(&b) - f(&a)) * p,
            Glide::Smooth => {
                let (m0, m1) = (self.slope(i, f), self.slope(i + 1, f));
                let (p2, p3) = (p * p, p * p * p);
                let h = step as f32;
                f(&a) * (2.0 * p3 - 3.0 * p2 + 1.0) + m0 * h * (p3 - 2.0 * p2 + p) + f(&b) * (3.0 * p2 - 2.0 * p3) + m1 * h * (p3 - p2)
            }
        };
        Some(Key { t, x: mix(|k| k.x), y: mix(|k| k.y), size: mix(|k| k.size), turn: mix(|k| k.turn), opacity: mix(|k| k.opacity) })
    }

    /// How fast a value changes at keyframe `i` on a smooth way: at rest at
    /// both ends and where it turns back, so it never overshoots
    /// (Fritsch and Carlson's monotone interpolation).
    fn slope(&self, i: usize, f: fn(&Key) -> f32) -> f32 {
        let k = &self.list;
        if i == 0 || i + 1 >= k.len() {
            return 0.0;
        }
        let (h0, h1) = ((k[i].t - k[i - 1].t).max(1e-9) as f32, (k[i + 1].t - k[i].t).max(1e-9) as f32);
        let (d0, d1) = ((f(&k[i]) - f(&k[i - 1])) / h0, (f(&k[i + 1]) - f(&k[i])) / h1);
        if d0 * d1 <= 0.0 {
            return 0.0;
        }
        let (w0, w1) = (2.0 * h1 + h0, h1 + 2.0 * h0);
        (w0 + w1) / (w0 / d0 + w1 / d1)
    }

    /// The keyframe closest to `t`, if it is within `reach` seconds.
    pub fn near(&self, t: f64, reach: f64) -> Option<usize> {
        let away = |i: &usize| (self.list[*i].t - t).abs();
        (0..self.list.len()).min_by(|a, b| away(a).total_cmp(&away(b))).filter(|i| away(i) <= reach)
    }

    /// Sets the values at `key.t`: of the keyframe within `reach` seconds,
    /// or of a new one.
    pub fn set(&mut self, mut key: Key, reach: f64) {
        let at = self.near(key.t, reach);
        // Turns the short way from the keyframe before (or after) it.
        let by = match at {
            Some(i) => i.checked_sub(1).or((self.list.len() > 1).then_some(1)),
            None => self.list.partition_point(|k| k.t <= key.t).checked_sub(1).or((!self.list.is_empty()).then_some(0)),
        };
        if let Some(by) = by.map(|i| self.list[i].turn) {
            key.turn += ((by - key.turn) / 360.0).round() * 360.0;
        }
        match at {
            Some(i) => self.list[i] = Key { t: self.list[i].t, ..key },
            None => {
                let i = self.list.partition_point(|k| k.t <= key.t);
                self.list.insert(i, key);
            }
        }
    }

    /// Moves all of them in time.
    pub fn shift(&mut self, seconds: f64) {
        self.list.iter_mut().for_each(|k| k.t += seconds);
    }

    /// Moves the whole way, not changing its shape.
    pub fn offset(&mut self, dx: f32, dy: f32) {
        for k in &mut self.list {
            (k.x, k.y) = (k.x + dx, k.y + dy);
        }
    }

    fn biggest(&self) -> f32 {
        self.list.iter().map(|k| k.size).fold(0.0, f32::max)
    }
}

/// Something that can have keyframes.
pub trait Keyed {
    fn keys(&self) -> &Keys;
    fn keys_mut(&mut self) -> &mut Keys;
    /// The time of a keyframe set `local` seconds after this starts on the
    /// timeline, and back.
    fn key_time(&self, local: f64) -> f64 {
        local
    }
    fn local_time(&self, key_time: f64) -> f64 {
        key_time
    }
    /// The place, size and so on it has now, as a keyframe.
    fn key_now(&self, local: f64) -> Key;
    /// Takes the place, size and so on of a keyframe.
    fn take_key(&mut self, key: &Key);
    /// Everything keyframes change, and putting it back exactly.
    fn place(&self) -> [f32; 6];
    fn put(&mut self, place: [f32; 6]);
}

fn upright(turn: f32) -> f32 {
    (turn + 180.0).rem_euclid(360.0) - 180.0
}

impl Keyed for Clip {
    fn keys(&self) -> &Keys {
        &self.keys
    }

    fn keys_mut(&mut self) -> &mut Keys {
        &mut self.keys
    }

    fn key_time(&self, local: f64) -> f64 {
        self.start + local * self.speed
    }

    fn local_time(&self, key_time: f64) -> f64 {
        (key_time - self.start) / self.speed
    }

    fn key_now(&self, local: f64) -> Key {
        let x = &self.xform;
        Key { t: self.key_time(local), x: x.x, y: x.y, size: x.scale, turn: x.rotation, opacity: self.opacity }
    }

    fn take_key(&mut self, k: &Key) {
        (self.xform.x, self.xform.y, self.xform.scale, self.xform.rotation, self.opacity) = (k.x, k.y, k.size, upright(k.turn), k.opacity);
    }

    fn place(&self) -> [f32; 6] {
        let x = &self.xform;
        [x.x, x.y, x.scale, 0.0, x.rotation, self.opacity]
    }

    fn put(&mut self, p: [f32; 6]) {
        (self.xform.x, self.xform.y, self.xform.scale, self.xform.rotation, self.opacity) = (p[0], p[1], p[2], p[4], p[5]);
    }
}

impl Keyed for TextOverlay {
    fn keys(&self) -> &Keys {
        &self.keys
    }

    fn keys_mut(&mut self) -> &mut Keys {
        &mut self.keys
    }

    fn key_now(&self, local: f64) -> Key {
        Key { t: local, x: self.x, y: self.y, size: self.size, turn: self.rotation, opacity: self.opacity }
    }

    fn take_key(&mut self, k: &Key) {
        (self.x, self.y, self.size, self.rotation, self.opacity) = (k.x, k.y, k.size, upright(k.turn), k.opacity);
    }

    fn place(&self) -> [f32; 6] {
        [self.x, self.y, self.size, 0.0, self.rotation, self.opacity]
    }

    fn put(&mut self, p: [f32; 6]) {
        (self.x, self.y, self.size, self.rotation, self.opacity) = (p[0], p[1], p[2], p[4], p[5]);
    }
}

impl Keyed for ShapeItem {
    fn keys(&self) -> &Keys {
        &self.keys
    }

    fn keys_mut(&mut self) -> &mut Keys {
        &mut self.keys
    }

    fn key_now(&self, local: f64) -> Key {
        Key { t: local, x: self.x, y: self.y, size: self.w, turn: self.rotation, opacity: self.opacity }
    }

    fn take_key(&mut self, k: &Key) {
        // The shape keeps its proportions.
        let grow = k.size / self.w.max(1e-4);
        (self.x, self.y, self.w, self.h, self.rotation, self.opacity) = (k.x, k.y, k.size, self.h * grow, upright(k.turn), k.opacity);
    }

    fn place(&self) -> [f32; 6] {
        [self.x, self.y, self.w, self.h, self.rotation, self.opacity]
    }

    fn put(&mut self, p: [f32; 6]) {
        [self.x, self.y, self.w, self.h, self.rotation, self.opacity] = p;
    }
}

/// Something as its keyframes have it `local` seconds after it starts.
pub fn keyed<T: Keyed + Clone>(item: &T, local: f64) -> Cow<'_, T> {
    match item.keys().at(item.key_time(local)) {
        None => Cow::Borrowed(item),
        Some(k) => {
            let mut item = item.clone();
            item.take_key(&k);
            Cow::Owned(item)
        }
    }
}

/// The size a text with keyframes is laid out at, so its lines do not break
/// anew while it grows, and how big it is of that.
pub fn text_layout(text: &TextOverlay) -> (f32, f32) {
    let biggest = text.keys.biggest();
    if biggest > 0.0 { (biggest, text.size / biggest) } else { (text.size, 1.0) }
}

/// A text as its keyframes have it, laid out at one size for all of them.
pub(crate) fn keyed_text(text: &TextOverlay, local: f64, pose: Pose) -> (Cow<'_, TextOverlay>, Pose) {
    let mut now = keyed(text, local);
    let (size, scale) = text_layout(&now);
    if scale != 1.0 {
        now.to_mut().size = size;
    }
    (now, Pose { scale: pose.scale * scale, ..pose })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(t: f64, x: f32) -> Key {
        Key { t, x, y: 0.0, size: 1.0, turn: 0.0, opacity: 1.0 }
    }

    #[test]
    fn it_glides_between_keyframes_and_rests_outside() {
        for glide in Glide::ALL {
            let keys = Keys { list: vec![key(1.0, 0.0), key(3.0, 0.4), key(4.0, 1.0)], glide };
            assert_eq!(keys.at(0.0).unwrap().x, 0.0, "{glide:?}");
            assert_eq!(keys.at(9.0).unwrap().x, 1.0, "{glide:?}");
            for k in &keys.list {
                assert!((keys.at(k.t).unwrap().x - k.x).abs() < 1e-5, "{glide:?}");
            }
            // Always forward, never past the ends.
            let mut before = 0.0;
            for i in 0..=400 {
                let x = keys.at(i as f64 * 0.0125).unwrap().x;
                assert!(x >= before - 1e-5 && x <= 1.0 + 1e-5, "{glide:?} {i} {x} {before}");
                before = x;
            }
        }
        let two = |glide| Keys { list: vec![key(0.0, 0.0), key(2.0, 1.0)], glide };
        assert!((two(Glide::Smooth).at(1.0).unwrap().x - 0.5).abs() < 1e-5);
        assert!(two(Glide::Smooth).at(0.2).unwrap().x < 0.05, "starts gently");
        assert!((two(Glide::Even).at(0.2).unwrap().x - 0.1).abs() < 1e-5);
        assert_eq!(two(Glide::Jump).at(1.9).unwrap().x, 0.0);
        assert_eq!(Keys::default().at(1.0), None);
    }

    #[test]
    fn setting_near_a_keyframe_changes_it() {
        let mut k = Keys::default();
        k.set(key(2.0, 0.1), 0.05);
        k.set(key(1.0, 0.2), 0.05);
        k.set(key(2.04, 0.3), 0.05);
        assert_eq!(k.list, vec![key(1.0, 0.2), key(2.0, 0.3)]);
        assert_eq!((k.near(1.03, 0.05), k.near(1.5, 0.05)), (Some(0), None));
    }

    #[test]
    fn it_turns_the_short_way() {
        let mut k = Keys::default();
        k.set(Key { turn: 170.0, ..key(0.0, 0.0) }, 0.05);
        k.set(Key { turn: -170.0, ..key(1.0, 0.0) }, 0.05);
        assert_eq!(k.list[1].turn, 190.0);
        // On and on: a whole turn in three steps.
        k.set(Key { turn: -60.0, ..key(2.0, 0.0) }, 0.05);
        assert_eq!(k.list[2].turn, 300.0);
        // Changing the first one follows the second.
        k.set(Key { turn: -175.0, ..key(0.0, 0.0) }, 0.05);
        assert_eq!(k.list[0].turn, 185.0);
    }
}
