//! Makes shaky videos calm. First it is measured how the whole picture moves
//! from one picture to the next, from many small points in it; what moves on
//! its own is left out. Then the calmest way for the camera is found that
//! stays close enough to the real one, and every picture is moved, turned and
//! sized to where it would be on that way. The picture is made a little
//! bigger, so that its edges never show.

use crate::follow::{find_point, Levels, Small};
use crate::frames::Ahead;
use crate::media::{picture_slack, Frame, MediaBackend, Result, VideoReader};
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
/// side, radians, and shares of its size.
const UNIT: f32 = 1e-5;
/// The same for times, in seconds.
const TICK: f64 = 1e-5;
/// Measured before and after the part that is seen, in seconds.
const AROUND: f64 = 1.0;

/// How far a picture is moved (in shares of its long side), turned, and
/// grown (the logarithm of how much).
type Move = [f32; 4];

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
    /// Source time at which the first picture starts, and the time up to
    /// which the camera is known.
    from: f64,
    until: f64,
    /// From each picture to the next: ticks, then right, down, turned, grown.
    /// Shared, as every step of the undo history has it.
    #[serde(serialize_with = "write")]
    steps: Arc<Vec<[i32; 5]>>,
    /// Some pictures were left out, as there are very many of them.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    sparse: bool,
    /// The clip plays a file that was made backwards from the one that was
    /// looked at: the length of that part, and seconds for each picture.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    turned: Option<(f64, f64)>,
    /// When each picture starts, and how it is moved. Follows from the rest.
    #[serde(skip)]
    held: Arc<Vec<(f64, Move)>>,
}

/// What of it is kept in projects.
#[derive(Deserialize)]
struct Kept {
    strength: f32,
    zoom: f32,
    aspect: f32,
    from: f64,
    #[serde(default)]
    until: f64,
    #[serde(default)]
    steps: Vec<[i32; 5]>,
    #[serde(default)]
    sparse: bool,
    #[serde(default)]
    turned: Option<(f64, f64)>,
    /// How it was before: one for each 60th of a second, whether there was a
    /// new picture or not, in units ten times as big.
    #[serde(default)]
    moves: Vec<[i16; 3]>,
}

impl From<Kept> for Steady {
    fn from(k: Kept) -> Steady {
        let (mut from, mut until, mut steps) = (k.from, k.until, k.steps);
        if !k.moves.is_empty() {
            until = from + k.moves.len() as f64 / RATE;
            from -= picture_slack(1.0 / RATE);
            let mut last = 0;
            for (i, m) in k.moves.iter().enumerate().filter(|(_, m)| **m != [0; 3]) {
                let at = ((i + 1) as f64 / RATE / TICK).round() as i32;
                steps.push([at - last, m[0] as i32 * 10, m[1] as i32 * 10, m[2] as i32 * 10, 0]);
                last = at;
            }
        }
        let mut s = Steady {
            strength: k.strength,
            zoom: k.zoom.clamp(1.0, 2.0),
            aspect: k.aspect.clamp(0.05, 20.0),
            from,
            until,
            steps: Arc::new(steps),
            sparse: k.sparse,
            turned: k.turned.filter(|t| t.1 > 0.0),
            held: Arc::default(),
        };
        s.held = Arc::new(s.hold_all());
        s
    }
}

impl PartialEq for Steady {
    fn eq(&self, o: &Steady) -> bool {
        (self.strength, self.zoom, self.aspect, self.from, self.until, self.turned) == (o.strength, o.zoom, o.aspect, o.from, o.until, o.turned)
            && (Arc::ptr_eq(&self.steps, &o.steps) || self.steps == o.steps)
    }
}

fn write<S: Serializer>(steps: &Arc<Vec<[i32; 5]>>, s: S) -> std::result::Result<S::Ok, S::Error> {
    steps.as_ref().serialize(s)
}

impl Steady {
    /// Whether it was measured from `start` to `end` (source seconds).
    pub fn covers(&self, start: f64, end: f64) -> bool {
        let (start, end) = self.turned.map_or((start, end), |(length, _)| (length - end, length - start));
        self.from <= start + 0.1 && self.until >= end - 0.1
    }

    /// Chooses how calm it is. The stronger, the more of the edges may go.
    pub fn set(&mut self, strength: f32) {
        self.strength = strength.clamp(0.0, 1.0);
        let (times, ways) = self.ways();
        // As calm as it would be if there were no edges.
        let calm = ways.each_ref().map(|w| calmest(w, &times, self.slowest(), None));
        let most = (0..times.len()).map(|i| self.needs([0, 1, 2, 3].map(|c| (calm[c][i] - ways[c][i]) as f32))).fold(1.0, f32::max);
        self.zoom = most.min(1.04 + 0.21 * self.strength);
        self.held = Arc::new(self.hold_all());
    }

    /// The same for a file that shows the part of the first `length` seconds
    /// backwards, with a picture every `step` seconds; and back again.
    pub(crate) fn mirror(&mut self, length: f64, step: f64) {
        self.turned = if self.turned.is_some() { None } else { Some((length, step)) };
    }

    pub(crate) fn shift(&mut self, by: f64) {
        self.from += by;
        self.until += by;
        self.held = Arc::new(self.held.iter().map(|(t, m)| (t + by, *m)).collect());
    }

    /// How much bigger the picture must be for a move not to show its edges.
    fn needs(&self, m: Move) -> f32 {
        let (wide, high) = self.turned_by(m[2]);
        let [x, y] = self.shares();
        let whole = (wide / (1.0 - 2.0 * x * m[0].abs()).max(0.1)).max(high / (1.0 - 2.0 * y * m[1].abs()).max(0.1));
        (whole / m[3].exp()).max(1.0)
    }

    /// What a picture that is only turned needs, in width and in height.
    fn turned_by(&self, turn: f32) -> (f32, f32) {
        let (sin, cos) = (turn.sin().abs(), turn.cos());
        (cos + sin / self.aspect, cos + sin * self.aspect)
    }

    /// A share of the long side as one of the width and of the height.
    fn shares(&self) -> [f32; 2] {
        [self.aspect.max(1.0) / self.aspect, self.aspect.max(1.0)]
    }

    /// When every picture starts, and where the picture went up to then:
    /// right, down, turned, grown.
    fn ways(&self) -> (Vec<f64>, [Vec<f64>; 4]) {
        let sums = |c: usize| {
            let mut sum = 0i64;
            std::iter::once(0).chain(self.steps.iter().map(move |s| {
                sum += s[c] as i64;
                sum
            }))
        };
        (sums(0).map(|t| self.from + t as f64 * TICK).collect(), [1, 2, 3, 4].map(|c| sums(c).map(|v| v as f64 * UNIT as f64).collect()))
    }

    /// The camera may swing this fast (radians of a wave in a second); what
    /// is faster is taken out.
    fn slowest(&self) -> f64 {
        1.5 / (0.25 + 1.25 * self.strength as f64)
    }

    /// The moves that hold every picture, within what the zoom allows.
    fn hold_all(&self) -> Vec<(f64, Move)> {
        let (times, ways) = self.ways();
        let n = times.len();
        // What is held of one channel where `room` says how far it may be.
        let hold = |c: usize, room: Vec<f64>| -> Vec<f32> {
            let calm = calmest(&ways[c], &times, self.slowest(), Some(&room));
            calm.iter().zip(&ways[c]).zip(&room).map(|((v, w), r)| (v - w).clamp(-r, *r) as f32).collect()
        };
        // Growing may take a third of the room, and turning up to half of
        // what is left then.
        let grown = hold(3, vec![(self.zoom.ln() as f64 / 3.0).min(0.04); n]);
        let zoom = |i: usize| self.zoom * grown[i].exp();
        let turns = hold(2, (0..n).map(|i| ((zoom(i) - 1.0) * 0.5 / self.aspect.max(1.0 / self.aspect)).clamp(0.0, 0.5).asin() as f64).collect());
        let sides = self.shares();
        let [x, y] = [0, 1].map(|c| {
            let room = |i: usize| {
                let (wide, high) = self.turned_by(turns[i]);
                ((1.0 - [wide, high][c] / zoom(i)) / 2.0 / sides[c]).max(0.0) as f64
            };
            hold(c, (0..n).map(room).collect())
        });
        (0..n).map(|i| (times[i], [x[i], y[i], turns[i], grown[i]])).collect()
    }

    /// How the picture that is seen at the source time `s` is moved.
    fn at(&self, s: f64) -> Move {
        // A picture of a backward file shows the middle of its time.
        let s = self.turned.map_or(s, |(length, step)| length - ((s / step).floor() + 0.5) * step);
        let next = self.held.partition_point(|(t, _)| *t <= s);
        let Some((from, a)) = self.held.get(next.saturating_sub(1)).copied() else { return [0.0; 4] };
        match self.held.get(next) {
            Some((to, b)) if self.sparse && s > from => {
                let k = ((s - from) / (to - from)) as f32;
                [0, 1, 2, 3].map(|c| a[c] + (b[c] - a[c]) * k)
            }
            _ => a,
        }
    }

    /// The picture that is seen at the source time `s`, held still, made no
    /// bigger than `size`. `fine` takes longer and keeps it sharper.
    pub fn hold(&self, f: &Frame, s: f64, size: (u32, u32), fine: bool) -> Frame {
        moved(f, self.at(s), self.zoom, size, fine)
    }
}

/// The calmest way near `way`, whose values were met at `times`: it neither
/// moves nor changes its speed more than it must, and what swings slower than
/// `slowest` stays. With `room` it is nowhere further from `way` than that.
///
/// That is the least of a sum of squares, for which only equations with five
/// unknowns each are to be solved. The room is kept by solving them again and
/// again, each time pulled to the nearest place that is allowed (the
/// "alternating direction method of multipliers").
fn calmest(way: &[f64], times: &[f64], slowest: f64, room: Option<&[f64]>) -> Vec<f64> {
    let n = way.len();
    if n < 3 {
        return way.to_vec();
    }
    // Pauses count as short ones, so that both sides of them stay together.
    let gaps: Vec<f64> = times.windows(2).map(|t| (t[1] - t[0]).clamp(0.002, 0.2)).collect();
    let mean = gaps.iter().sum::<f64>() / gaps.len() as f64;
    let (speed, change) = (1.0 / slowest.powi(2) / mean, 1.0 / slowest.powi(4) / mean);
    // The rows of the equations: on the diagonal, next to it, and one on.
    let (mut d, mut e, mut f) = (vec![0.0; n], vec![0.0; n], vec![0.0; n]);
    let mut near = vec![0.0; n];
    for (i, g) in gaps.iter().enumerate() {
        for k in [i, i + 1] {
            near[k] += g / mean / 2.0;
            d[k] += speed / g;
        }
        e[i] -= speed / g;
    }
    for i in 1..n - 1 {
        let (a, b) = (gaps[i - 1], gaps[i]);
        let half = (a + b) / 2.0;
        let c = [1.0 / (a * half), -1.0 / (a * half) - 1.0 / (b * half), 1.0 / (b * half)];
        let k = change * half;
        for (j, c1) in c.iter().enumerate() {
            d[i - 1 + j] += k * c1 * c1;
        }
        e[i - 1] += k * c[0] * c[1];
        e[i] += k * c[1] * c[2];
        f[i - 1] += k * c[0] * c[2];
    }
    // How hard it is pulled into the room.
    let pull = if room.is_some() { 4.0 } else { 0.0 };
    for i in 0..n {
        d[i] += near[i] + pull;
    }
    for i in 0..n {
        if i > 0 {
            d[i] -= e[i - 1] * e[i - 1] * d[i - 1];
            e[i] -= e[i - 1] * f[i - 1] * d[i - 1];
        }
        if i > 1 {
            d[i] -= f[i - 2] * f[i - 2] * d[i - 2];
        }
        (e[i], f[i]) = (e[i] / d[i], f[i] / d[i]);
    }
    let solve = |v: &mut [f64]| {
        for i in 1..n {
            v[i] -= e[i - 1] * v[i - 1] + if i > 1 { f[i - 2] * v[i - 2] } else { 0.0 };
        }
        for i in (0..n).rev() {
            v[i] = v[i] / d[i] - if i + 1 < n { e[i] * v[i + 1] } else { 0.0 } - if i + 2 < n { f[i] * v[i + 2] } else { 0.0 };
        }
    };
    let Some(room) = room else {
        let mut v: Vec<f64> = way.iter().zip(&near).map(|(w, k)| w * k).collect();
        solve(&mut v);
        return v;
    };
    let mut allowed = way.to_vec();
    let mut owed = vec![0.0; n];
    let mut v = vec![0.0; n];
    for _ in 0..ROUNDS {
        for i in 0..n {
            v[i] = way[i] * near[i] + pull * (allowed[i] - owed[i]);
        }
        solve(&mut v);
        let mut off = 0f64;
        for i in 0..n {
            // A little further than it wants to go: that gets there sooner.
            let to = 1.6 * v[i] - 0.6 * allowed[i];
            allowed[i] = (to + owed[i]).clamp(way[i] - room[i], way[i] + room[i]);
            owed[i] += to - allowed[i];
            off = off.max((v[i] - allowed[i]).abs());
        }
        if off < 2e-5 {
            break;
        }
    }
    v
}

const ROUNDS: usize = 400;

/// The picture made bigger around its middle by `zoom`, moved, turned and
/// grown, in a size of at most `size`.
fn moved(f: &Frame, m: Move, zoom: f32, size: (u32, u32), fine: bool) -> Frame {
    let (fw, fh) = (f.width as usize, f.height as usize);
    if fw < 4 || fh < 4 {
        return f.clone();
    }
    let k = (size.0 as f32 / fw as f32).min(size.1 as f32 / fh as f32).clamp(0.05, 1.0);
    let (w, h) = (((fw as f32 * k).round() as usize).max(2), ((fh as f32 * k).round() as usize).max(2));
    let mut out = Frame::new(w as u32, h as u32);
    let zoom = zoom * m[3].exp();
    // Steps in the source for one step in the result.
    let (stepx, stepy) = (fw as f32 / w as f32 / zoom, fh as f32 / h as f32 / zoom);
    let long = fw.max(fh) as f32;
    let (cx, cy) = ((fw - 1) as f32 / 2.0, (fh - 1) as f32 / 2.0);
    let (ox, oy) = ((w - 1) as f32 / 2.0, (h - 1) as f32 / 2.0);
    let (sin, cos) = m[2].sin_cos();
    // In 1/65536.
    let fix = |v: f32| (v as f64 * 65536.0).round() as i64;
    let (ax, ay) = (fix(cos * stepx), fix(-sin * stepx));
    let (last_x, last_y) = (((fw - 1) as i64) << 16, ((fh - 1) as i64) << 16);
    let stride = fw * 4;
    let curves = if fine { curves() } else { Vec::new() };
    out.data.par_chunks_exact_mut(w * 4).enumerate().for_each(|(y, row)| {
        let (qx, qy) = (-ox * stepx - m[0] * long, (y as f32 - oy) * stepy - m[1] * long);
        let (mut sx, mut sy) = (fix(cx + qx * cos + qy * sin), fix(cy - qx * sin + qy * cos));
        for px in row.chunks_exact_mut(4) {
            let (x, y) = (sx.clamp(0, last_x), sy.clamp(0, last_y));
            (sx, sy) = (sx + ax, sy + ay);
            let (x0, y0) = ((x >> 16) as usize, (y >> 16) as usize);
            if fine && x0 >= 1 && y0 >= 1 && x0 + 2 < fw && y0 + 2 < fh {
                let (wx, wy) = (&curves[(x >> 8) as usize & 255], &curves[(y >> 8) as usize & 255]);
                let mut sum = [0i32; 3];
                for (r, wy) in wy.iter().enumerate() {
                    let i = (y0 - 1 + r) * stride + (x0 - 1) * 4;
                    let p = &f.data[i..i + 16];
                    for c in 0..3 {
                        sum[c] += wy * (p[c] as i32 * wx[0] + p[c + 4] as i32 * wx[1] + p[c + 8] as i32 * wx[2] + p[c + 12] as i32 * wx[3]);
                    }
                }
                for c in 0..3 {
                    px[c] = ((sum[c] + (1 << 21)) >> 22).clamp(0, 255) as u8;
                }
                continue;
            }
            let (x0, y0) = (x0.min(fw - 2), y0.min(fh - 2));
            let (fx, fy) = (((x - ((x0 as i64) << 16)) >> 8) as u32, ((y - ((y0 as i64) << 16)) >> 8) as u32);
            let i = y0 * stride + x0 * 4;
            let (a, b) = (&f.data[i..i + 8], &f.data[i + stride..i + stride + 8]);
            for c in 0..3 {
                let top = a[c] as u32 * (256 - fx) + a[c + 4] as u32 * fx;
                let low = b[c] as u32 * (256 - fx) + b[c + 4] as u32 * fx;
                px[c] = ((top * (256 - fy) + low * fy + 32768) >> 16) as u8;
            }
        }
    });
    out
}

/// How much each of four neighbours counts (in 1/2048) for a place between
/// the middle two, in 256 steps: a curve through them (Catmull and Rom's)
/// instead of a straight line, which would soften every picture differently.
fn curves() -> Vec<[i32; 4]> {
    (0..256)
        .map(|i| {
            let t = i as f32 / 256.0;
            let (t2, t3) = (t * t, t * t * t);
            let one = |v: f32| (v * 1024.0).round() as i32;
            let (a, b, d) = (one(2.0 * t2 - t - t3), one(3.0 * t3 - 5.0 * t2 + 2.0), one(t3 - t2));
            [a, b, 2048 - a - b - d, d]
        })
        .collect()
}

/// Measures how the camera moves in the video `path` from `start` to `end`
/// (source seconds; a little more is looked at). `None`: stopped.
pub fn measure(backend: &dyn MediaBackend, path: &Path, start: f64, end: f64, length: f64, carry_on: &mut dyn FnMut(f32) -> bool) -> Result<Option<Steady>> {
    // Whole pictures before the start, so that later ones are met exactly.
    let from = start - (AROUND.min(start) * RATE).floor() / RATE;
    let until = (end + AROUND).min(length).max(from);
    let count = ((until - from) * RATE).ceil().max(1.0) as usize;
    // Each picture is held by its own move: the one before or after it would
    // make it shake even more. So it must be known when they start.
    let times = backend.picture_times(path, from, until + 0.1).filter(|t| !t.is_empty());
    let slack = picture_slack(1.0 / RATE);
    let reader = backend.open_video(path, from, 1.0 / RATE, LOOK, LOOK)?;
    let mut reader = Ahead::start(reader, 2).ok_or("Could not start another thread")?;
    let mut last: Option<(Small, Levels)> = None;
    let mut aspect = 1.0;
    // Each picture that was met: which of the video's it is, when it starts,
    // and how it moved since the one before, if that could be told.
    let mut met: Vec<(usize, f64, Option<Move>)> = Vec::new();
    let mut firm = Vec::new();
    for k in 0..count {
        let Some(f) = reader.next_frame() else { break };
        if !carry_on(k as f32 / count as f32) {
            return Ok(None);
        }
        let now = from + k as f64 / RATE + slack;
        let which = times.as_ref().map(|t| t.partition_point(|t| *t <= now).saturating_sub(1));
        if which.is_some_and(|w| met.last().is_some_and(|m| m.0 == w)) {
            continue;
        }
        let small = Small::of(&f);
        aspect = f.width as f32 / f.height.max(1) as f32;
        let same = last.as_ref().is_some_and(|(s, _)| s.v == small.v);
        let starts = match (&times, which) {
            (Some(t), Some(w)) => t[w],
            // Unknown: any time since the last look.
            _ if same => continue,
            _ => now - slack * 2.0,
        };
        if same {
            met.push((which.unwrap_or(k), starts, Some([0.0; 4])));
            continue;
        }
        let levels = Levels::new(&small);
        let went = last.as_ref().and_then(|(_, before)| camera(before, &levels, &mut firm));
        met.push((which.unwrap_or(k), starts, went));
        last = Some((small, levels));
    }
    let Some(first) = met.first() else { return Err("There is no picture in this video".into()) };
    let (from, sparse) = (first.1, times.is_some() && met.windows(2).any(|m| m[1].0 > m[0].0 + 1));
    let steps = steps(&met);
    let mut s = Steady { strength: 0.0, zoom: 1.0, aspect, from, until, steps: Arc::new(steps), sparse, turned: None, held: Arc::default() };
    s.held = Arc::new(s.hold_all());
    Ok(Some(s))
}

/// What is kept of the pictures that were met.
fn steps(met: &[(usize, f64, Option<Move>)]) -> Vec<[i32; 5]> {
    let mut went: Vec<Option<Move>> = met.iter().skip(1).map(|m| m.2).collect();
    // A picture or two that are too blurred to tell: the camera went on as
    // before and after them.
    let mut i = 0;
    while i < went.len() {
        let long = went[i..].iter().take_while(|w| w.is_none()).count();
        if (1..=3).contains(&long) && i > 0 && i + long < went.len() {
            if let (Some(a), Some(b)) = (went[i - 1], went[i + long]) {
                went[i..i + long].fill(Some([0, 1, 2, 3].map(|c| (a[c] + b[c]) / 2.0)));
            }
        }
        i += long.max(1);
    }
    let start = met[0].1;
    let (mut way, mut before) = ([0f64; 4], [0i64; 5]);
    let next = met.iter().skip(1).zip(went).map(|((_, t, _), w)| {
        let w = w.unwrap_or_default();
        (0..4).for_each(|c| way[c] += w[c] as f64);
        // Rounded where it is, not how far it went: that would add up.
        let whole = |v: f64| (v / UNIT as f64).round() as i64;
        let now = [((t - start) / TICK).round() as i64, whole(way[0]), whole(way[1]), whole(way[2]), whole(way[3])];
        let step = [0, 1, 2, 3, 4].map(|c| (now[c] - before[c]) as i32);
        before = now;
        step
    });
    next.collect()
}

/// How the whole picture moved from `a` to `b`: what most points agree on.
/// Those near the edges count more, as people stand in the middle, and so do
/// those that went with the picture the last time (`firm`): one picture is
/// not to be held by the wall and the next one by the face.
fn camera(a: &Levels, b: &Levels, firm: &mut Vec<bool>) -> Option<Move> {
    let (w, h) = (a.0[0].w as f32, a.0[0].h as f32);
    let long = w.max(h);
    let gap = long / 18.0;
    let (nx, ny) = ((w * 0.9 / gap) as usize, (h * 0.9 / gap) as usize);
    let place = |i: usize, n: usize, all: f32| all * 0.05 + (i as f32 + 0.5) * all * 0.9 / n as f32;
    let points: Vec<[f32; 2]> = (0..nx * ny).map(|i| [place(i % nx, nx, w), place(i / nx, ny, h)]).collect();
    firm.resize(points.len(), false);
    // Around the middle, which is what everything turns around.
    let (cx, cy) = ((w - 1.0) / 2.0, (h - 1.0) / 2.0);
    let found = |(i, p): (usize, &[f32; 2])| find_point(a, b, *p, *p).map(|q| (i, [p[0] - cx, p[1] - cy, q[0] - cx, q[1] - cy]));
    let pairs: Vec<(usize, [f32; 4])> = points.par_iter().enumerate().filter_map(found).collect();
    if pairs.len() < 10 {
        return None;
    }
    let off = |s: &Similar, p: &[f32; 4]| {
        let (x, y) = s.of(p[0], p[1]);
        (x - p[2]).hypot(y - p[3])
    };
    let counts: Vec<f32> = pairs.iter().map(|(i, p)| (0.5 + (p[0] / cx).abs().max((p[1] / cy).abs())) * if firm[*i] { 1.6 } else { 1.0 }).collect();
    // Two points say how it went; the best two are those most others follow.
    let mut dice = 0x2545_f491u32;
    let mut roll = |n: usize| {
        dice ^= dice << 13;
        dice ^= dice >> 17;
        dice ^= dice << 5;
        dice as usize % n
    };
    let mut best: Option<(f32, Similar)> = None;
    for _ in 0..120 {
        let (p, q) = (pairs[roll(pairs.len())].1, pairs[roll(pairs.len())].1);
        if (p[0] - q[0]).hypot(p[1] - q[1]) < long / 6.0 {
            continue;
        }
        let Some(s) = Similar::fit(&[p, q]) else { continue };
        let agree = pairs.iter().zip(&counts).filter(|((_, p), _)| off(&s, p) < 0.8).map(|(_, c)| c).sum::<f32>();
        if best.as_ref().is_none_or(|(n, _)| agree > *n) {
            best = Some((agree, s));
        }
    }
    let (_, mut s) = best?;
    let with = |s: &Similar| pairs.iter().filter(|(_, p)| off(s, p) < 0.8).copied().collect::<Vec<_>>();
    // Another scene, most likely.
    let agree = with(&s).len();
    if agree < 8 || agree * 5 < pairs.len() {
        firm.fill(false);
        return None;
    }
    for _ in 0..2 {
        s = Similar::fit(&with(&s).iter().map(|p| p.1).collect::<Vec<_>>())?;
    }
    firm.fill(false);
    with(&s).iter().for_each(|(i, _)| firm[*i] = true);
    Some([s.x / long, s.y / long, s.b.atan2(s.a), s.a.hypot(s.b).max(0.5).ln()])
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
    use crate::media::{seen_between, AudioReader, EncodeParams, VideoEncoder};
    use crate::model::MediaInfo;

    /// What the camera sees when it points at `(x, y)`, turned by `turn` and
    /// as near as `near`. In front of it something goes its own way.
    fn view([x, y, turn, near]: [f32; 4], other: f32) -> Frame {
        let (w, h) = (320usize, 180usize);
        let land = |x: f32, y: f32| (x * 0.11).sin() * (y * 0.13).cos() * 60.0 + (x * 0.031 + y * 0.05).sin() * 40.0 + (x * 0.23 - y * 0.19).cos() * 20.0 + 128.0;
        let (sin, cos) = turn.sin_cos();
        let mut f = Frame::new(w as u32, h as u32);
        for (i, px) in f.data.chunks_exact_mut(4).enumerate() {
            let (dx, dy) = ((i % w) as f32 - 159.5, (i / w) as f32 - 89.5);
            let v = if (dx - other).abs() < 30.0 && dy.abs() < 40.0 {
                128.0 + ((dx - other) * 0.4).sin() * (dy * 0.35).cos() * 90.0
            } else {
                let (dx, dy) = (dx / near, dy / near);
                land(x + dx * cos - dy * sin, y + dx * sin + dy * cos)
            };
            px[..3].copy_from_slice(&[v.clamp(0.0, 255.0) as u8; 3]);
        }
        f
    }

    /// The number of the picture that is on at time `t`, in a video of 30 a
    /// second that starts at `phase`.
    fn number(t: f64, phase: f64) -> f64 {
        ((t - phase) * 30.0).floor().max(0.0)
    }

    /// Where the shaking camera points in picture `n`: it pans, and trembles,
    /// and breathes.
    fn hand(n: f64) -> [f32; 4] {
        let t = (n / 30.0) as f32;
        [t * 20.0 + (t * 23.0).sin() * 5.0, (t * 31.0).cos() * 4.0, (t * 27.0).sin() * 0.015, 1.0 + (t * 25.0).sin() * 0.012]
    }

    /// A video of the shaking camera, and whether it says when its pictures
    /// start.
    struct Shaky {
        phase: f64,
        tells: bool,
    }

    struct Reader(f64, f64, f64);

    impl VideoReader for Reader {
        fn next_frame(&mut self) -> Option<Frame> {
            let (t, step) = (self.0, self.1);
            self.0 += step;
            let n = number(t + picture_slack(step), self.2);
            (t < 4.0).then(|| view(hand(n), n as f32 / 1.2 - 50.0))
        }
    }

    impl MediaBackend for Shaky {
        fn probe(&self, _: &Path) -> Result<MediaInfo> {
            Err("no".into())
        }
        fn open_video(&self, _: &Path, start: f64, step: f64, _: u32, _: u32) -> Result<Box<dyn VideoReader>> {
            Ok(Box::new(Reader(start, step, self.phase)))
        }
        fn picture_times(&self, _: &Path, from: f64, to: f64) -> Option<Vec<f64>> {
            self.tells.then(|| seen_between((0..120).rev().map(|n| n as f64 / 30.0 + self.phase).collect(), from, to))
        }
        fn open_audio(&self, _: &Path, _: f64) -> Result<Box<dyn AudioReader>> {
            Err("no".into())
        }
        fn create_encoder(&self, _: &EncodeParams) -> Result<Box<dyn VideoEncoder>> {
            Err("no".into())
        }
    }

    fn measured(phase: f64, tells: bool, start: f64, end: f64) -> Steady {
        measure(&Shaky { phase, tells }, Path::new("v.mp4"), start, end, 4.0, &mut |_| true).unwrap().unwrap()
    }

    /// How much the way trembles: the middle change of its speed.
    fn tremble(way: &[f32]) -> f32 {
        let mut v: Vec<f32> = way.windows(3).map(|w| (w[2] - 2.0 * w[1] + w[0]).abs()).collect();
        v.sort_by(f32::total_cmp);
        v[v.len() / 2]
    }

    /// Where the middle of the land is in the pictures at `times`, as it was
    /// taken, and as it is held.
    fn before_and_after(s: &Steady, times: &[f64], phase: f64) -> [[Vec<f32>; 2]; 3] {
        let mut out: [[Vec<f32>; 2]; 3] = Default::default();
        for t in times {
            let t = t + picture_slack(1.0 / 30.0);
            let ([x, y, turn, near], m) = (hand(number(t, phase)), s.at(t));
            for (way, (was, by)) in out.iter_mut().zip([(-x + y, (m[0] - m[1]) * 320.0), (turn, -m[2]), (near.ln(), m[3])]) {
                way[0].push(was);
                way[1].push(was + by);
            }
        }
        out
    }

    #[test]
    fn a_shaking_camera_becomes_calm() {
        let mut s = measured(0.0, true, 1.0, 3.0);
        assert!(s.covers(1.0, 3.0) && s.covers(0.05, 3.9) && !s.covers(0.0, 5.0));
        s.set(0.5);
        assert!(s.zoom > 1.02 && s.zoom < 1.16, "{}", s.zoom);
        let times: Vec<f64> = (0..60).map(|k| 1.0 + k as f64 / 30.0).collect();
        let ways = before_and_after(&s, &times, 0.0);
        for ([before, after], left) in ways.iter().zip([0.08, 0.12, 0.35]) {
            assert!(tremble(after) < tremble(before) * left, "{} {}", tremble(after), tremble(before));
        }
        // The pan stays.
        let after = &ways[0][1];
        assert!(((after[59] - after[0]) + 39.3).abs() < 6.0, "{}", after[59] - after[0]);
        // The pictures themselves: neighbours are nearly the same.
        let far = |a: &Frame, b: &Frame| {
            let at = |f: &Frame, x: u32, y: u32| f.pixel(x, y)[0] as f32;
            let off = (0..40u32).flat_map(|y| (0..90u32).map(move |x| (x + 20, y + 5))).map(|(x, y)| (at(a, x, y) - at(b, x, y)).abs());
            off.sum::<f32>() / 3600.0
        };
        let (a, b) = (view(hand(60.0), 0.0), view(hand(61.0), 0.0));
        for fine in [false, true] {
            let held = |f: &Frame, n: f64| s.hold(f, n / 30.0 + 0.004, (320, 180), fine);
            assert!(far(&held(&a, 60.0), &held(&b, 61.0)) < far(&a, &b) * 0.35);
        }

        // It is kept in projects.
        let again: Steady = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(again, s);
        assert_eq!(again.at(2.0), s.at(2.0));
        // Backwards every picture is held as it was, and then again.
        let whole = s.clone();
        s.mirror(4.0, 1.0 / 30.0);
        for n in 32..88 {
            // The last picture is the first of the new file.
            assert_eq!(s.at((119 - n) as f64 / 30.0 + 0.004), whole.at(n as f64 / 30.0 + 0.004));
        }
        assert!(s.covers(1.0, 3.0));
        s.mirror(4.0, 1.0 / 30.0);
        assert_eq!(s, whole);
    }

    /// Wherever a clip is cut and however fast it plays, each picture gets
    /// its own move and not its neighbour's, which would add to the shaking.
    #[test]
    fn it_stays_calm_when_the_clip_is_cut_or_faster() {
        for (phase, tells) in [(0.0, true), (0.013, true), (0.0, false)] {
            let mut s = measured(phase, tells, 0.5, 3.5);
            s.set(0.5);
            let cuts = if tells { vec![0.0, 0.003, 0.0093, 0.0142, 0.02, 0.031] } else { vec![0.0] };
            for (cut, speed) in cuts.into_iter().flat_map(|c| [(c, 1.0), (c, 1.3)]) {
                let times: Vec<f64> = (0..60).map(|k| 0.7 + cut + k as f64 / 30.0 * speed).collect();
                for ([before, after], left) in before_and_after(&s, &times, phase).iter().zip([0.12, 0.2]) {
                    // At another speed pictures are left out, which is seen.
                    let left = if speed > 1.0 { left * 3.0 } else { left };
                    assert!(tremble(after) < tremble(before) * left, "starts at {phase}, cut at {cut}, {speed} times: {} {}", tremble(after), tremble(before));
                }
            }
        }
    }

    #[test]
    fn a_still_camera_stays_as_it_is() {
        let f = view([3.0, 4.0, 0.0, 1.0], 0.0);
        let mut s = measured(0.0, true, 1.0, 2.0);
        s.steps = Arc::new(vec![[3333, 0, 0, 0, 0]; 60]);
        s.set(1.0);
        assert_eq!(s.zoom, 1.0);
        for fine in [false, true] {
            assert!(s.hold(&f, 0.5, (320, 180), fine) == f);
        }
        // No edge is ever seen, however far it would have to go.
        s.steps = Arc::new((0..200).map(|i| if i % 40 < 20 { [3333, 900, -600, 80, 60] } else { [3333, -900, 600, -80, -60] }).collect());
        for strength in [0.0, 0.3, 1.0] {
            s.set(strength);
            assert!(s.zoom <= 1.251, "{}", s.zoom);
            for (_, m) in s.held.iter() {
                assert!(s.needs(*m) <= s.zoom + 1e-4, "{} {}", s.needs(*m), s.zoom);
            }
        }
    }

    /// The way stays in its room, stands still where it can, and goes on
    /// evenly where it cannot.
    #[test]
    fn the_calmest_way_is_calm() {
        let times: Vec<f64> = (0..600).map(|i| i as f64 / 30.0).collect();
        // It trembles, and turns to another side after ten seconds.
        let way: Vec<f64> = times.iter().map(|t| (t * 19.0).sin() * 0.01 + (t * 7.3).sin() * 0.012 + ((t - 10.0) * 0.1).clamp(0.0, 0.3)).collect();
        let v = calmest(&way, &times, 1.0, Some(&vec![0.05; 600]));
        let far = v.iter().zip(&way).map(|(v, w)| (v - w).abs()).fold(0.0, f64::max);
        assert!(far < 0.0505, "{far}");
        let jolt = |v: &[f64]| v.windows(3).map(|w| (w[2] - 2.0 * w[1] + w[0]).abs()).fold(0.0, f64::max);
        assert!(jolt(&v) < jolt(&way) * 0.03, "{} {}", jolt(&v), jolt(&way));
        let still = v[60..200].iter().fold((1.0f64, -1.0f64), |(a, b), v| (a.min(*v), b.max(*v)));
        assert!(still.1 - still.0 < 0.003, "{still:?}");
    }

    /// Projects from before keep what was measured for them.
    #[test]
    fn older_projects_stay_steady() {
        let s: Steady = serde_json::from_str(r#"{"strength":0.5,"zoom":1.1,"aspect":1.5,"from":1.0,"moves":[[0,0,0],[10,0,0],[0,0,0],[-10,20,3]]}"#).unwrap();
        assert_eq!(*s.steps, vec![[3333, 100, 0, 0, 0], [3334, -100, 200, 30, 0]]);
        assert!(s.covers(1.0, 1.06) && s.held.len() == 3);
    }
}
