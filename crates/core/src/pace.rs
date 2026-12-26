//! How fast a clip or a sound plays: always the same, or changing along the
//! way (a speed curve). Turns timeline seconds into source seconds and back.

use serde::{Deserialize, Serialize};

pub const MIN_SPEED: f64 = 0.1;
pub const MAX_SPEED: f64 = 10.0;

/// The speed at a moment of the source. Between two points it changes
/// steadily, before the first and after the last it stays.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
pub struct SpeedPoint {
    /// Source seconds.
    pub t: f64,
    pub speed: f64,
}

/// Ready-made speed curves.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Curve {
    Montage,
    Hero,
    Bullet,
    Jump,
    FlashIn,
    FlashOut,
}

impl Curve {
    pub const ALL: [Curve; 6] = [Curve::Montage, Curve::Hero, Curve::Bullet, Curve::Jump, Curve::FlashIn, Curve::FlashOut];

    pub fn label(self) -> &'static str {
        match self {
            Curve::Montage => "Montage",
            Curve::Hero => "Hero",
            Curve::Bullet => "Bullet",
            Curve::Jump => "Jump",
            Curve::FlashIn => "Flash in",
            Curve::FlashOut => "Flash out",
        }
    }

    /// Where along the clip (0..1), and how fast.
    pub fn shape(self) -> &'static [(f64, f64)] {
        match self {
            Curve::Montage => &[(0.0, 0.7), (0.2, 4.0), (0.4, 0.6), (0.5, 0.6), (0.7, 4.0), (0.9, 0.7), (1.0, 0.7)],
            Curve::Hero => &[(0.0, 1.0), (0.28, 5.0), (0.44, 0.5), (0.56, 0.5), (0.72, 5.0), (1.0, 1.0)],
            Curve::Bullet => &[(0.0, 5.0), (0.36, 5.0), (0.46, 0.4), (0.54, 0.4), (0.64, 5.0), (1.0, 5.0)],
            Curve::Jump => &[(0.0, 0.7), (0.35, 0.7), (0.45, 5.0), (0.55, 5.0), (0.65, 0.7), (1.0, 0.7)],
            Curve::FlashIn => &[(0.0, 5.0), (0.4, 5.0), (0.65, 1.0), (1.0, 1.0)],
            Curve::FlashOut => &[(0.0, 1.0), (0.35, 1.0), (0.6, 5.0), (1.0, 5.0)],
        }
    }

    /// The curve spread over the source from `start` to `end`.
    pub fn points(self, start: f64, end: f64) -> Vec<SpeedPoint> {
        self.shape().iter().map(|(u, speed)| SpeedPoint { t: start + u * (end - start), speed: *speed }).collect()
    }
}

/// The speed of something: the curve when there is one, or else `speed`.
#[derive(Clone, Copy)]
pub struct Pace<'a> {
    pub speed: f64,
    pub curve: &'a [SpeedPoint],
}

impl Pace<'_> {
    fn point(&self, i: usize) -> (f64, f64) {
        (self.curve[i].t, self.curve[i].speed.clamp(MIN_SPEED, MAX_SPEED))
    }

    /// How fast source time `t` plays.
    pub fn at(&self, t: f64) -> f64 {
        let n = self.curve.len();
        if n == 0 {
            return self.speed.max(0.01);
        }
        let i = self.curve.partition_point(|p| p.t <= t);
        if i == 0 {
            return self.point(0).1;
        }
        if i == n {
            return self.point(n - 1).1;
        }
        let ((t0, v0), (t1, v1)) = (self.point(i - 1), self.point(i));
        v0 + (v1 - v0) * (t - t0) / (t1 - t0)
    }

    /// Timeline seconds from the first point to source time `t`.
    fn clock(&self, t: f64) -> f64 {
        let (first, v) = self.point(0);
        if t <= first {
            return (t - first) / v;
        }
        let mut sum = 0.0;
        for i in 1..self.curve.len() {
            let ((t0, v0), (t1, _)) = (self.point(i - 1), self.point(i));
            let end = t.min(t1);
            let k = self.slope(i);
            sum += if k.abs() < 1e-9 { (end - t0) / v0 } else { ((v0 + k * (end - t0)) / v0).ln() / k };
            if t <= t1 {
                return sum;
            }
        }
        let (last, v) = self.point(self.curve.len() - 1);
        sum + (t - last) / v
    }

    /// Change of speed per source second before point `i`.
    fn slope(&self, i: usize) -> f64 {
        let ((t0, v0), (t1, v1)) = (self.point(i - 1), self.point(i));
        (v1 - v0) / (t1 - t0).max(1e-9)
    }

    /// Timeline seconds it takes from source time `a` to `b`; less than zero
    /// when `b` comes first.
    pub fn lapse(&self, a: f64, b: f64) -> f64 {
        if self.curve.is_empty() {
            return (b - a) / self.speed.max(0.01);
        }
        self.clock(b) - self.clock(a)
    }

    /// The source time `seconds` on the timeline after source time `from`
    /// (before it when less than zero).
    pub fn travel(&self, from: f64, seconds: f64) -> f64 {
        if self.curve.is_empty() {
            return from + seconds * self.speed.max(0.01);
        }
        let mut left = self.clock(from) + seconds;
        let (first, v) = self.point(0);
        if left <= 0.0 {
            return first + left * v;
        }
        for i in 1..self.curve.len() {
            let ((t0, v0), (t1, v1)) = (self.point(i - 1), self.point(i));
            let k = self.slope(i);
            let length = if k.abs() < 1e-9 { (t1 - t0) / v0 } else { (v1 / v0).ln() / k };
            if left <= length {
                return if k.abs() < 1e-9 { t0 + left * v0 } else { t0 + v0 * ((k * left).exp() - 1.0) / k };
            }
            left -= length;
        }
        let (last, v) = self.point(self.curve.len() - 1);
        last + left * v
    }
}

/// Puts the points in order, inside the allowed speeds, and never two at
/// (nearly) the same moment.
pub fn tidy(points: &mut Vec<SpeedPoint>) {
    points.sort_by(|a, b| a.t.total_cmp(&b.t));
    points.dedup_by(|b, a| b.t - a.t < 1e-3);
    points.iter_mut().for_each(|p| p.speed = p.speed.clamp(MIN_SPEED, MAX_SPEED));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_and_back() {
        for curve in Curve::ALL {
            let points = curve.points(2.0, 9.0);
            let pace = Pace { speed: 1.0, curve: &points };
            // Added up in small steps.
            let steps = 70_000;
            let ds = 7.0 / steps as f64;
            let slow: f64 = (0..steps).map(|i| ds / pace.at(2.0 + (i as f64 + 0.5) * ds)).sum();
            let length = pace.lapse(2.0, 9.0);
            assert!((slow - length).abs() < 1e-4, "{curve:?}: {slow} {length}");
            for i in -20..140 {
                let local = i as f64 / 100.0 * length;
                let t = pace.travel(2.0, local);
                assert!((pace.lapse(2.0, t) - local).abs() < 1e-9, "{curve:?} {local}");
            }
            // It never goes back.
            assert!((1..100).all(|i| pace.travel(2.0, i as f64 * 0.1) > pace.travel(2.0, (i - 1) as f64 * 0.1)));
        }
        let plain = Pace { speed: 2.0, curve: &[] };
        assert_eq!((plain.lapse(1.0, 5.0), plain.travel(1.0, 2.0), plain.at(3.0)), (2.0, 5.0, 2.0));
    }

    #[test]
    fn points_are_kept_apart() {
        let mut points = vec![SpeedPoint { t: 2.0, speed: 99.0 }, SpeedPoint { t: 1.0, speed: 0.0 }, SpeedPoint { t: 2.0, speed: 1.0 }];
        tidy(&mut points);
        assert_eq!(points, vec![SpeedPoint { t: 1.0, speed: MIN_SPEED }, SpeedPoint { t: 2.0, speed: MAX_SPEED }]);
        let one = Pace { speed: 1.0, curve: &points[..1] };
        assert_eq!(one.lapse(0.0, 1.0), 10.0);
    }
}
