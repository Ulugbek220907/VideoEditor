//! Makes shaky videos calm. First it is measured how the whole picture moves
//! from one frame to the next, from many small points in it; what moves on
//! its own is left out. Then the way of the camera is smoothed, and every
//! picture is moved and turned to where it would be on the smooth way. The
//! picture is made a little bigger, so that its edges never show.

use crate::follow::{find_point, Levels, Small};
use crate::media::{Frame, MediaBackend, Result};
use rayon::prelude::*;
use serde::{Deserialize, Serialize, Serializer};
use std::path::Path;
use std::sync::Arc;

/// Pictures looked at per second. More than most videos have: this way every
/// picture is met, whenever it starts.
const RATE: f64 = 60.0;
/// Long side of the pictures that are looked at.
const LOOK: u32 = 384;
/// Moves are kept as whole numbers of these: shares of the picture's long
/// side, and radians.
const UNIT: f32 = 1e-4;
/// Measured before and after the part that is seen, in seconds.
const AROUND: f64 = 1.0;

/// How far a picture is moved (in shares of its long side) and turned.
type Move = [f32; 3];

/// How the camera of a clip moved, and how calm it is made.
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(from = "Kept")]
pub struct Steady {
    /// 0 to 1.
    pub strength: f32,
    /// How much bigger the picture is made for it.
    pub zoom: f32,
    /// Width over height.
    aspect: f32,
    /// Source time of the first picture.
    from: f64,
    /// From each picture to the next: right, down, turned. Shared, as every
    /// step of the undo history has it.
    #[serde(serialize_with = "write")]
    moves: Arc<Vec<[i16; 3]>>,
    /// How each picture is moved. Follows from all the others.
    #[serde(skip)]
    held: Arc<Vec<Move>>,
}

/// What of it is kept in projects.
#[derive(Deserialize)]
struct Kept {
    strength: f32,
    zoom: f32,
    aspect: f32,
    from: f64,
    moves: Vec<[i16; 3]>,
}

impl From<Kept> for Steady {
    fn from(k: Kept) -> Steady {
        let mut s = Steady { strength: k.strength, zoom: k.zoom.clamp(1.0, 2.0), aspect: k.aspect.clamp(0.05, 20.0), from: k.from, moves: Arc::new(k.moves), held: Arc::default() };
        s.held = Arc::new(s.hold_all());
        s
    }
}

impl PartialEq for Steady {
    fn eq(&self, o: &Steady) -> bool {
        (self.strength, self.zoom, self.aspect, self.from) == (o.strength, o.zoom, o.aspect, o.from) && self.moves == o.moves
    }
}

fn write<S: Serializer>(moves: &Arc<Vec<[i16; 3]>>, s: S) -> std::result::Result<S::Ok, S::Error> {
    moves.as_ref().serialize(s)
}

impl Steady {
    /// Whether it was measured from `start` to `end` (source seconds).
    pub fn covers(&self, start: f64, end: f64) -> bool {
        self.from <= start + 0.1 && self.from + self.moves.len() as f64 / RATE >= end - 0.1
    }

    /// Chooses how calm it is. The stronger, the more of the edges may go.
    pub fn set(&mut self, strength: f32) {
        self.strength = strength.clamp(0.0, 1.0);
        let ways = self.ways();
        let calm = [0, 1, 2].map(|c| calmed(&ways[c], self.width()));
        let most = (0..ways[0].len()).map(|i| self.needs([0, 1, 2].map(|c| calm[c][i] - ways[c][i]))).fold(1.0, f32::max);
        self.zoom = most.min(1.04 + 0.21 * self.strength);
        self.held = Arc::new(self.hold_all());
    }

    /// The same for a video that shows the moment `length - t` at `t`.
    pub(crate) fn mirror(&mut self, length: f64) {
        self.from = length - (self.from + self.moves.len() as f64 / RATE);
        self.moves = Arc::new(self.moves.iter().rev().map(|m| m.map(|v| -v)).collect());
        self.held = Arc::new(self.held.iter().rev().copied().collect());
    }

    pub(crate) fn shift(&mut self, by: f64) {
        self.from += by;
    }

    /// How much bigger the picture must be for a move not to show its edges.
    fn needs(&self, m: Move) -> f32 {
        let (wide, high) = self.turned(m[2]);
        let [x, y] = self.shares();
        (wide / (1.0 - 2.0 * x * m[0].abs()).max(0.1)).max(high / (1.0 - 2.0 * y * m[1].abs()).max(0.1)).max(1.0)
    }

    /// What a picture that is only turned needs, in width and in height.
    fn turned(&self, turn: f32) -> (f32, f32) {
        let (sin, cos) = (turn.sin().abs(), turn.cos());
        (cos + sin / self.aspect, cos + sin * self.aspect)
    }

    /// A share of the long side as one of the width and of the height.
    fn shares(&self) -> [f32; 2] {
        [self.aspect.max(1.0) / self.aspect, self.aspect.max(1.0)]
    }

    /// Where the picture went, up to each moment: right, down, turned.
    fn ways(&self) -> [Vec<f32>; 3] {
        [0, 1, 2].map(|c| {
            let mut sum = 0i64;
            let next = self.moves.iter().map(|m| {
                sum += m[c] as i64;
                sum as f32 * UNIT
            });
            std::iter::once(0.0).chain(next).collect()
        })
    }

    /// How many pictures the smoothing reaches over.
    fn width(&self) -> f32 {
        (0.25 + 1.25 * self.strength) * RATE as f32
    }

    /// The moves that hold every picture, within what the zoom allows.
    fn hold_all(&self) -> Vec<Move> {
        let ways = self.ways();
        let n = ways[0].len();
        // Turning may take up to half of the room.
        let turn = ((self.zoom - 1.0) * 0.5 / self.aspect.max(1.0 / self.aspect)).min(0.5).asin();
        let turned = within(&ways[2], self.width(), &vec![turn; n]);
        let turns: Vec<f32> = (0..n).map(|i| turned[i] - ways[2][i]).collect();
        let sides = self.shares();
        let [x, y] = [0, 1].map(|c| {
            let room = |t: &f32| {
                let (wide, high) = self.turned(*t);
                ((1.0 - [wide, high][c] / self.zoom) / 2.0 / sides[c]).max(0.0)
            };
            within(&ways[c], self.width(), &turns.iter().map(room).collect::<Vec<_>>())
        });
        (0..n).map(|i| [x[i] - ways[0][i], y[i] - ways[1][i], turns[i]]).collect()
    }

    /// How the picture at the source time `s` is moved.
    fn at(&self, s: f64) -> Move {
        let i = ((s - self.from) * RATE).round().clamp(0.0, self.moves.len() as f64) as usize;
        self.held.get(i).copied().unwrap_or_default()
    }

    /// The picture of the source time `s`, held still.
    pub fn hold(&self, f: &Frame, s: f64) -> Frame {
        moved(f, self.at(s), self.zoom)
    }
}

/// A smooth way close to `way`: about what a bell curve of the width `sigma`
/// makes of it. At both ends it goes on as it does there.
fn calmed(way: &[f32], sigma: f32) -> Vec<f32> {
    let n = way.len();
    // Three passes of the mean over a stretch are as good and much faster.
    let reach = (((sigma * sigma * 4.0 + 1.0).sqrt() - 1.0) / 2.0).round() as usize;
    if n < 2 || reach == 0 {
        return way.to_vec();
    }
    let pad = reach * 3;
    let last = n as i64 - 1;
    // Turned around at the ends, once; after that it stays.
    let at = |i: i64| match i {
        i if i < 0 => 2.0 * way[0] - way[(-i).min(last) as usize],
        i if i > last => 2.0 * way[last as usize] - way[(2 * last - i).max(0) as usize],
        i => way[i as usize],
    };
    let mut v: Vec<f64> = (-(pad as i64)..n as i64 + pad as i64).map(|i| at(i) as f64).collect();
    for _ in 0..3 {
        let mut sums = Vec::with_capacity(v.len() + 1);
        sums.push(0.0);
        v.iter().for_each(|x| sums.push(sums[sums.len() - 1] + x));
        let long = 2 * reach + 1;
        v = (0..v.len() + 1 - long).map(|i| (sums[i + long] - sums[i]) / long as f64).collect();
    }
    v.into_iter().map(|x| x as f32).collect()
}

/// A smooth way that is nowhere further from `way` than `room`.
fn within(way: &[f32], sigma: f32, room: &[f32]) -> Vec<f32> {
    let mut v = calmed(way, sigma);
    let limit = |v: &mut Vec<f32>| {
        let mut over = false;
        for ((v, w), r) in v.iter_mut().zip(way).zip(room) {
            let kept = v.clamp(w - r, w + r);
            over |= kept != *v;
            *v = kept;
        }
        over
    };
    // Where it is pushed back it gets corners; smoothing those pushes it out
    // again, a little less each time.
    for k in 0..80 {
        if !limit(&mut v) {
            break;
        }
        v = calmed(&v, (sigma * 0.5 * (1.0 - k as f32 / 80.0)).max(2.0));
    }
    limit(&mut v);
    v
}

/// The picture made bigger around its middle by `zoom`, moved and turned.
fn moved(f: &Frame, m: Move, zoom: f32) -> Frame {
    let (w, h) = (f.width as usize, f.height as usize);
    let mut out = Frame { width: f.width, height: f.height, data: vec![0; f.data.len()] };
    if w < 2 || h < 2 {
        return f.clone();
    }
    let long = w.max(h) as f32;
    let (cx, cy) = ((w - 1) as f32 / 2.0, (h - 1) as f32 / 2.0);
    let (sin, cos) = m[2].sin_cos();
    // Steps in the source for one step to the right, in 1/65536.
    let fix = |v: f32| (v * 65536.0) as i64;
    let (ax, ay) = (fix(cos / zoom), fix(-sin / zoom));
    let (last_x, last_y) = (((w - 1) as i64) << 16, ((h - 1) as i64) << 16);
    let stride = w * 4;
    out.data.par_chunks_exact_mut(stride).enumerate().for_each(|(y, row)| {
        let (qx, qy) = (-cx / zoom - m[0] * long, (y as f32 - cy) / zoom - m[1] * long);
        let (mut sx, mut sy) = (fix(cx + qx * cos + qy * sin), fix(cy - qx * sin + qy * cos));
        for px in row.chunks_exact_mut(4) {
            let (x, y) = (sx.clamp(0, last_x), sy.clamp(0, last_y));
            let (x0, y0) = (((x >> 16) as usize).min(w - 2), ((y >> 16) as usize).min(h - 2));
            let (fx, fy) = (((x - ((x0 as i64) << 16)) >> 8) as u32, ((y - ((y0 as i64) << 16)) >> 8) as u32);
            let i = y0 * stride + x0 * 4;
            let (a, b) = (&f.data[i..i + 8], &f.data[i + stride..i + stride + 8]);
            for c in 0..4 {
                let top = a[c] as u32 * (256 - fx) + a[c + 4] as u32 * fx;
                let low = b[c] as u32 * (256 - fx) + b[c + 4] as u32 * fx;
                px[c] = ((top * (256 - fy) + low * fy + 32768) >> 16) as u8;
            }
            (sx, sy) = (sx + ax, sy + ay);
        }
    });
    out
}

/// Measures how the camera moves in the video `path` from `start` to `end`
/// (source seconds; a little more is looked at). `None`: stopped.
pub fn measure(backend: &dyn MediaBackend, path: &Path, start: f64, end: f64, length: f64, carry_on: &mut dyn FnMut(f32) -> bool) -> Result<Option<Steady>> {
    // Whole pictures before the start, so that later ones are met exactly.
    let before = (AROUND.min(start) * RATE).floor();
    let from = start - before / RATE;
    let count = (((end + AROUND).min(length) - from) * RATE).ceil().max(1.0) as usize;
    let mut reader = backend.open_video(path, from, 1.0 / RATE, LOOK, LOOK)?;
    let mut last: Option<(Small, Levels)> = None;
    let mut way = [0f32; 3];
    let mut moves = Vec::with_capacity(count);
    let mut aspect = 1.0;
    let whole = |v: Move| v.map(|v| (v / UNIT).round());
    for k in 0..count {
        let Some(f) = reader.next_frame() else { break };
        if !carry_on(k as f32 / count as f32) {
            return Ok(None);
        }
        let small = Small::of(&f);
        aspect = f.width as f32 / f.height.max(1) as f32;
        // The same picture for longer.
        if last.as_ref().is_some_and(|(s, _)| s.v == small.v) {
            moves.push([0; 3]);
            continue;
        }
        let levels = Levels::new(&small);
        if let Some((_, before)) = &last {
            let was = whole(way);
            if let Some(m) = camera(before, &levels) {
                (0..3).for_each(|c| way[c] += m[c]);
            }
            // Rounded where it is, not how far it went: that would add up.
            let now = whole(way);
            moves.push([0, 1, 2].map(|c| (now[c] - was[c]).clamp(-30000.0, 30000.0) as i16));
        }
        last = Some((small, levels));
    }
    if last.is_none() {
        return Err("There is no picture in this video".into());
    }
    Ok(Some(Steady { strength: 0.0, zoom: 1.0, aspect, from, held: Arc::new(vec![[0.0; 3]; moves.len() + 1]), moves: Arc::new(moves) }))
}

/// How the whole picture moved from `a` to `b`: what most points agree on.
fn camera(a: &Levels, b: &Levels) -> Option<Move> {
    let (w, h) = (a.0[0].w as f32, a.0[0].h as f32);
    let long = w.max(h);
    let gap = long / 18.0;
    let (nx, ny) = ((w * 0.9 / gap) as usize, (h * 0.9 / gap) as usize);
    let place = |i: usize, n: usize, all: f32| all * 0.05 + (i as f32 + 0.5) * all * 0.9 / n as f32;
    let points: Vec<[f32; 2]> = (0..nx * ny).map(|i| [place(i % nx, nx, w), place(i / nx, ny, h)]).collect();
    // Around the middle, which is what everything turns around.
    let (cx, cy) = ((w - 1.0) / 2.0, (h - 1.0) / 2.0);
    let pairs: Vec<[f32; 4]> = points.par_iter().filter_map(|p| find_point(a, b, *p, *p).map(|q| [p[0] - cx, p[1] - cy, q[0] - cx, q[1] - cy])).collect();
    if pairs.len() < 10 {
        return None;
    }
    let off = |s: &Similar, p: &[f32; 4]| {
        let (x, y) = s.of(p[0], p[1]);
        (x - p[2]).hypot(y - p[3])
    };
    // Two points say how it went; the best two are those most others follow.
    let mut dice = 0x2545_f491u32;
    let mut roll = |n: usize| {
        dice ^= dice << 13;
        dice ^= dice >> 17;
        dice ^= dice << 5;
        dice as usize % n
    };
    let mut best: Option<(usize, Similar)> = None;
    for _ in 0..90 {
        let (p, q) = (pairs[roll(pairs.len())], pairs[roll(pairs.len())]);
        if (p[0] - q[0]).hypot(p[1] - q[1]) < long / 6.0 {
            continue;
        }
        let Some(s) = Similar::fit(&[p, q]) else { continue };
        let agree = pairs.iter().filter(|p| off(&s, p) < 0.8).count();
        if best.as_ref().is_none_or(|(n, _)| agree > *n) {
            best = Some((agree, s));
        }
    }
    let (agree, mut s) = best?;
    // Another scene, most likely.
    if agree < 8 || agree * 4 < pairs.len() {
        return None;
    }
    for _ in 0..2 {
        let with: Vec<[f32; 4]> = pairs.iter().filter(|p| off(&s, p) < 0.8).copied().collect();
        s = Similar::fit(&with)?;
    }
    Some([s.x / long, s.y / long, s.b.atan2(s.a)])
}

/// Turns, grows and moves.
struct Similar {
    a: f32,
    b: f32,
    x: f32,
    y: f32,
}

impl Similar {
    fn of(&self, x: f32, y: f32) -> (f32, f32) {
        (self.a * x - self.b * y + self.x, self.b * x + self.a * y + self.y)
    }

    /// The best one from the first to the second place of each pair.
    fn fit(pairs: &[[f32; 4]]) -> Option<Similar> {
        let n = pairs.len() as f32;
        let mean = |k: usize| pairs.iter().map(|p| p[k]).sum::<f32>() / n;
        let m = [mean(0), mean(1), mean(2), mean(3)];
        let (mut a, mut b, mut size) = (0.0, 0.0, 0.0);
        for p in pairs {
            let (px, py, qx, qy) = (p[0] - m[0], p[1] - m[1], p[2] - m[2], p[3] - m[3]);
            (a, b, size) = (a + px * qx + py * qy, b + px * qy - py * qx, size + px * px + py * py);
        }
        (size > 1e-3).then(|| {
            let (a, b) = (a / size, b / size);
            Similar { a, b, x: m[2] - (a * m[0] - b * m[1]), y: m[3] - (b * m[0] + a * m[1]) }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::{AudioReader, EncodeParams, VideoEncoder, VideoReader};
    use crate::model::MediaInfo;

    /// What the camera sees when it points at `(x, y)`, turned by `turn`. In
    /// front of it something goes its own way.
    fn view(x: f32, y: f32, turn: f32, other: f32) -> Frame {
        let (w, h) = (320usize, 180usize);
        let land = |x: f32, y: f32| (x * 0.11).sin() * (y * 0.13).cos() * 60.0 + (x * 0.031 + y * 0.05).sin() * 40.0 + (x * 0.23 - y * 0.19).cos() * 20.0 + 128.0;
        let (sin, cos) = turn.sin_cos();
        let mut f = Frame::new(w as u32, h as u32);
        for (i, px) in f.data.chunks_exact_mut(4).enumerate() {
            let (dx, dy) = ((i % w) as f32 - 159.5, (i / w) as f32 - 89.5);
            let v = if (dx - other).abs() < 30.0 && dy.abs() < 40.0 {
                128.0 + ((dx - other) * 0.4).sin() * (dy * 0.35).cos() * 90.0
            } else {
                land(x + dx * cos - dy * sin, y + dx * sin + dy * cos)
            };
            px[..3].copy_from_slice(&[v.clamp(0.0, 255.0) as u8; 3]);
        }
        f
    }

    /// Where the shaking camera points at time `t`: it pans, and trembles.
    fn hand(t: f64) -> (f32, f32, f32) {
        // A video of 30 pictures a second.
        let t = ((t * 30.0 + 0.01).floor() / 30.0) as f32;
        (t * 20.0 + (t * 23.0).sin() * 5.0, (t * 31.0).cos() * 4.0, (t * 27.0).sin() * 0.015)
    }

    struct Shaky;
    struct Reader(f64, f64);

    impl VideoReader for Reader {
        fn next_frame(&mut self) -> Option<Frame> {
            let (t, step) = (self.0, self.1);
            self.0 += step;
            let (x, y, turn) = hand(t);
            (t < 4.0).then(|| view(x, y, turn, t as f32 * 25.0 - 50.0))
        }
    }

    impl MediaBackend for Shaky {
        fn probe(&self, _: &Path) -> Result<MediaInfo> {
            Err("no".into())
        }
        fn open_video(&self, _: &Path, start: f64, step: f64, _: u32, _: u32) -> Result<Box<dyn VideoReader>> {
            Ok(Box::new(Reader(start, step)))
        }
        fn open_audio(&self, _: &Path, _: f64) -> Result<Box<dyn AudioReader>> {
            Err("no".into())
        }
        fn create_encoder(&self, _: &EncodeParams) -> Result<Box<dyn VideoEncoder>> {
            Err("no".into())
        }
    }

    /// How much the way trembles: the middle change of its speed.
    fn tremble(way: &[f32]) -> f32 {
        let mut v: Vec<f32> = way.windows(3).map(|w| (w[2] - 2.0 * w[1] + w[0]).abs()).collect();
        v.sort_by(f32::total_cmp);
        v[v.len() / 2]
    }

    #[test]
    fn a_shaking_camera_becomes_calm() {
        let mut s = measure(&Shaky, Path::new("v.mp4"), 1.0, 3.0, 4.0, &mut |_| true).unwrap().unwrap();
        assert!(s.covers(1.0, 3.0) && s.covers(0.05, 3.9) && !s.covers(0.0, 5.0));
        s.set(0.5);
        assert!(s.zoom > 1.02 && s.zoom < 1.16, "{}", s.zoom);
        // Where the middle of the land is, without and with it.
        let times: Vec<f64> = (0..60).map(|k| 1.0 + k as f64 / 30.0).collect();
        let (mut before, mut after, mut turned, mut held) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for t in &times {
            let ((x, y, turn), m) = (hand(*t), s.at(*t));
            before.push(-x + y);
            after.push(-x + y + (m[0] - m[1]) * 320.0);
            turned.push(turn);
            held.push(turn - m[2]);
        }
        assert!(tremble(&after) < tremble(&before) * 0.12, "{} {}", tremble(&after), tremble(&before));
        assert!(tremble(&held) < tremble(&turned) * 0.2, "{} {}", tremble(&held), tremble(&turned));
        // The pan stays.
        assert!(((after[59] - after[0]) + 39.3).abs() < 6.0, "{}", after[59] - after[0]);
        // The pictures themselves: neighbours are nearly the same.
        let far = |a: &Frame, b: &Frame| {
            let at = |f: &Frame, x: u32, y: u32| f.pixel(x, y)[0] as f32;
            let off = (0..40u32).flat_map(|y| (0..90u32).map(move |x| (x + 20, y + 5))).map(|(x, y)| (at(a, x, y) - at(b, x, y)).abs());
            off.sum::<f32>() / 3600.0
        };
        let shot = |t: f64| {
            let (x, y, turn) = hand(t);
            view(x, y, turn, 0.0)
        };
        let (a, b) = (shot(2.0), shot(2.0 + 1.0 / 30.0));
        assert!(far(&s.hold(&a, 2.0), &s.hold(&b, 2.0 + 1.0 / 30.0)) < far(&a, &b) * 0.5);

        // Backwards it is the same.
        let at = s.at(2.0);
        s.mirror(4.0);
        let back = s.at(2.0);
        assert!((0..3).all(|c| (at[c] - back[c]).abs() < 2e-3), "{at:?} {back:?}");
        // It is kept in projects.
        let again: Steady = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(again, s);
    }

    #[test]
    fn a_still_camera_stays_as_it_is() {
        let f = view(3.0, 4.0, 0.0, 0.0);
        let mut s = Steady { strength: 0.0, zoom: 1.0, aspect: 16.0 / 9.0, from: 0.0, moves: Arc::new(vec![[0; 3]; 100]), held: Arc::default() };
        s.set(1.0);
        assert_eq!(s.zoom, 1.0);
        assert_eq!(s.hold(&f, 0.5).data, f.data);
        // No edge is ever seen, however far it would have to go.
        s.moves = Arc::new((0..200).map(|i| if i % 40 < 20 { [90, -60, 8] } else { [-90, 60, -8] }).collect());
        s.set(0.3);
        for i in 0..100 {
            assert!(s.needs(s.at(i as f64 / 30.0)) <= s.zoom + 1e-4);
        }
    }
}
