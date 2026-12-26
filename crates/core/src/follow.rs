//! Follows a thing through a video: something that was marked in one picture,
//! or a person, wherever they go.
//!
//! What was marked is followed from picture to picture by many small points
//! in it (Lucas and Kanade's method). Points that do not find their way back
//! are left out, and the middle of the rest says where the thing went ("median
//! flow", Kalal, Mikolajczyk and Matas 2010). Comparing it with how it looked
//! when it was marked keeps small mistakes from adding up, and finds it again
//! after it was hidden for a moment.

use crate::compose::Compositor;
use crate::frames::ClipFrames;
use crate::media::{Frame, MediaBackend, Result};
use crate::model::Project;
use crate::person::Matte;
use rayon::prelude::*;
use std::sync::Arc;

/// Pictures looked at per second.
pub const RATE: f64 = 15.0;
/// Long side of the pictures that are looked at.
const LOOK: u32 = 384;

/// Where a thing is: its middle and its size, as shares of the picture.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Spot {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// Where the thing is at a moment of the timeline.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Sight {
    pub t: f64,
    pub spot: Spot,
}

/// What is looked at: a project as a picture of the shape `aspect` (width
/// over height), between two moments of its timeline.
#[derive(Clone)]
pub struct Scene {
    pub project: Project,
    pub aspect: f32,
    pub from: f64,
    pub to: f64,
}

/// The scene's pictures, small, one after the other.
fn look(
    scene: &Scene,
    backend: &Arc<dyn MediaBackend>,
    rate: f64,
    see: &mut dyn FnMut(f64, Frame),
    carry_on: &mut dyn FnMut(f32) -> bool,
) -> Result<bool> {
    let Scene { project, aspect, from, to } = scene;
    let long = LOOK as f32;
    let (w, h) = if *aspect >= 1.0 { (long, long / aspect) } else { (long * aspect, long) };
    let size = |v: f32| (v.round() as u32).max(16);
    let mut frames = ClipFrames::new(backend.clone(), LOOK, LOOK, rate.round() as u32);
    let mut compositor = Compositor::new();
    let total = ((to - from) * rate - 1e-6).ceil().max(1.0) as usize;
    for i in 0..=total {
        if !carry_on(i as f32 / total as f32) {
            return Ok(false);
        }
        let t = (from + i as f64 / rate).min(*to);
        let mut out = Frame::new(size(w), size(h));
        compositor.render(project, t, &mut frames, &mut out);
        frames.end_frame();
        if let Some(e) = frames.error.take() {
            return Err(e);
        }
        see(t, out);
    }
    Ok(true)
}

/// Follows what is at `spot` at the time `at` through the whole scene.
/// Moments in which it cannot be seen are left out. `None`: stopped.
pub fn follow(scene: &Scene, backend: &Arc<dyn MediaBackend>, at: f64, spot: Spot, carry_on: &mut dyn FnMut(f32) -> bool) -> Result<Option<Vec<Sight>>> {
    let (mut times, mut pictures) = (Vec::new(), Vec::new());
    let mut see = |t: f64, f: Frame| {
        times.push(t);
        pictures.push(Small::of(&f));
    };
    if !look(scene, backend, RATE, &mut see, &mut |p| carry_on(p * 0.75))? {
        return Ok(None);
    }
    let first = (0..times.len()).min_by(|a, b| (times[*a] - at).abs().total_cmp(&(times[*b] - at).abs())).unwrap_or(0);
    let Some(spots) = track(&pictures, first, spot, &mut |p| carry_on(0.75 + p * 0.25)) else { return Ok(None) };
    Ok(Some(times.into_iter().zip(spots).filter_map(|(t, s)| Some(Sight { t, spot: s? })).collect()))
}

/// Finds the people in the whole scene, without knowing them.
pub fn find_person(scene: &Scene, backend: &Arc<dyn MediaBackend>, carry_on: &mut dyn FnMut(f32) -> bool) -> Result<Option<Vec<Sight>>> {
    let mut sights = Vec::new();
    let mut before: Option<Matte> = None;
    let mut see = |t: f64, f: Frame| {
        let matte = Matte::new(&f, before.as_ref());
        if let Some(spot) = upper_body(&matte, &f) {
            sights.push(Sight { t, spot });
        }
        before = Some(matte);
    };
    Ok(look(scene, backend, 5.0, &mut see, carry_on)?.then_some(sights))
}

/// Head and shoulders: where one looks.
fn upper_body(matte: &Matte, f: &Frame) -> Option<Spot> {
    const N: usize = 64;
    if matte.is_empty() {
        return None;
    }
    let at = |i: usize| (i as f32 + 0.5) / N as f32;
    let mut shows = vec![0f32; N * N];
    for (i, v) in shows.iter_mut().enumerate() {
        let (x, y) = (at(i % N), at(i / N));
        let p = f.pixel(((x * f.width as f32) as u32).min(f.width - 1), ((y * f.height as f32) as u32).min(f.height - 1));
        *v = matte.at(x, y, [p[0] as u32, p[1] as u32, p[2] as u32]);
    }
    let rows: Vec<f32> = shows.chunks(N).map(|r| r.iter().sum()).collect();
    let all: f32 = rows.iter().sum();
    // Less than this is a hand or a mistake.
    if all < (N * N) as f32 * 0.008 {
        return None;
    }
    // From the top of the head on as far down as a third of the person goes.
    let top = rows.iter().position(|r| *r >= 1.0)?;
    let mut sum = 0.0;
    let bottom = (top..N).find(|i| {
        sum += rows[*i];
        sum >= all * 0.4
    })?;
    let part = &shows[top * N..(bottom + 1) * N];
    let total: f32 = part.iter().sum();
    let x = part.iter().enumerate().map(|(i, v)| v * at(i % N)).sum::<f32>() / total;
    let y = part.iter().enumerate().map(|(i, v)| v * at(top + i / N)).sum::<f32>() / total;
    let spread = (part.iter().enumerate().map(|(i, v)| v * (at(i % N) - x).powi(2)).sum::<f32>() / total).sqrt();
    Some(Spot { x, y, w: (spread * 3.5).clamp(0.05, 1.0), h: (bottom + 1 - top) as f32 / N as f32 })
}

/// A grey picture as it is kept: there may be a thousand of them.
pub(crate) struct Small {
    w: usize,
    h: usize,
    pub v: Vec<u8>,
}

impl Small {
    pub fn of(f: &Frame) -> Small {
        let v = f.data.chunks_exact(4).map(|p| ((p[0] as u32 * 77 + p[1] as u32 * 150 + p[2] as u32 * 29) >> 8) as u8).collect();
        Small { w: f.width as usize, h: f.height as usize, v }
    }
}

/// A grey picture to work with.
pub(crate) struct Grey {
    pub w: usize,
    pub h: usize,
    v: Vec<f32>,
}

impl Grey {
    /// Half the size, softened.
    fn half(&self) -> Grey {
        let (w, h) = ((self.w / 2).max(1), (self.h / 2).max(1));
        let at = |x: usize, y: usize| self.v[y.min(self.h - 1) * self.w + x.min(self.w - 1)];
        let v = (0..w * h).map(|i| (i % w * 2, i / w * 2)).map(|(x, y)| (at(x, y) + at(x + 1, y) + at(x, y + 1) + at(x + 1, y + 1)) / 4.0).collect();
        Grey { w, h, v }
    }

    /// The value between the points around it.
    #[inline]
    fn at(&self, x: f32, y: f32) -> f32 {
        let (x, y) = (x.clamp(0.0, (self.w - 1) as f32), y.clamp(0.0, (self.h - 1) as f32));
        let (x0, y0) = (x as usize, y as usize);
        let (x1, y1) = ((x0 + 1).min(self.w - 1), (y0 + 1).min(self.h - 1));
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let row = |y: usize| self.v[y * self.w + x0] * (1.0 - fx) + self.v[y * self.w + x1] * fx;
        row(y0) * (1.0 - fy) + row(y1) * fy
    }
}

/// A picture in several sizes, the biggest first.
pub(crate) struct Levels(pub Vec<Grey>);

impl Levels {
    pub fn new(s: &Small) -> Levels {
        let mut all = vec![Grey { w: s.w, h: s.h, v: s.v.iter().map(|v| *v as f32).collect() }];
        while all.len() < 5 && all[all.len() - 1].w.min(all[all.len() - 1].h) > 40 {
            all.push(all[all.len() - 1].half());
        }
        Levels(all)
    }
}

/// Where the point `p` of picture `a` is in `b`, starting to look at `guess`.
pub(crate) fn find_point(a: &Levels, b: &Levels, p: [f32; 2], guess: [f32; 2]) -> Option<[f32; 2]> {
    const R: i32 = 4;
    let mut d = [guess[0] - p[0], guess[1] - p[1]];
    let top = a.0.len() - 1;
    d.iter_mut().for_each(|v| *v /= (1 << top) as f32);
    for level in (0..=top).rev() {
        let (ia, ib) = (&a.0[level], &b.0[level]);
        // Pixel centres stay where they are at every size.
        let k = 1.0 / (1 << level) as f32;
        let (px, py) = ((p[0] + 0.5) * k - 0.5, (p[1] + 0.5) * k - 0.5);
        let mut patch = [[0f32; 3]; ((2 * R + 1) * (2 * R + 1)) as usize];
        let (mut xx, mut xy, mut yy) = (0.0, 0.0, 0.0);
        let around = || (-R..=R).flat_map(|dy| (-R..=R).map(move |dx| (dx as f32, dy as f32)));
        for (cell, (dx, dy)) in patch.iter_mut().zip(around()) {
            let (x, y) = (px + dx, py + dy);
            let gx = (ia.at(x + 1.0, y) - ia.at(x - 1.0, y)) / 2.0;
            let gy = (ia.at(x, y + 1.0) - ia.at(x, y - 1.0)) / 2.0;
            *cell = [ia.at(x, y), gx, gy];
            (xx, xy, yy) = (xx + gx * gx, xy + gx * gy, yy + gy * gy);
        }
        let det = xx * yy - xy * xy;
        // Nothing to hold on to: no edges, or only in one direction.
        let weakest = (xx + yy - ((xx - yy).powi(2) + 4.0 * xy * xy).sqrt()) / 2.0;
        if weakest < 60.0 || det <= 0.0 {
            if level == 0 {
                return None;
            }
            d.iter_mut().for_each(|v| *v *= 2.0);
            continue;
        }
        for _ in 0..12 {
            let (mut bx, mut by) = (0.0, 0.0);
            for (cell, (dx, dy)) in patch.iter().zip(around()) {
                let off = cell[0] - ib.at(px + d[0] + dx, py + d[1] + dy);
                (bx, by) = (bx + off * cell[1], by + off * cell[2]);
            }
            let (mx, my) = ((yy * bx - xy * by) / det, (xx * by - xy * bx) / det);
            (d[0], d[1]) = (d[0] + mx, d[1] + my);
            if mx * mx + my * my < 0.0004 {
                break;
            }
        }
        if level > 0 {
            d.iter_mut().for_each(|v| *v *= 2.0);
        }
    }
    let q = [p[0] + d[0], p[1] + d[1]];
    let (w, h) = (a.0[0].w as f32, a.0[0].h as f32);
    (q[0].is_finite() && q[1].is_finite() && q[0] > -8.0 && q[1] > -8.0 && q[0] < w + 8.0 && q[1] < h + 8.0).then_some(q)
}

fn median(v: &mut [f32]) -> f32 {
    v.sort_by(f32::total_cmp);
    match v.len() {
        0 => 0.0,
        n if n % 2 == 1 => v[n / 2],
        n => (v[n / 2 - 1] + v[n / 2]) / 2.0,
    }
}

/// A place in points of the biggest size.
#[derive(Clone, Copy, Debug)]
struct Place {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

/// How something looks: small, with the light taken out of it.
struct Patch(Vec<f32>);

impl Patch {
    const N: usize = 24;

    fn of(g: &Grey, p: Place) -> Patch {
        let at = |i: usize| (i as f32 + 0.5) / Self::N as f32 - 0.5;
        let mut v: Vec<f32> = (0..Self::N * Self::N).map(|i| g.at(p.x + at(i % Self::N) * p.w, p.y + at(i / Self::N) * p.h)).collect();
        let mean = v.iter().sum::<f32>() / v.len() as f32;
        v.iter_mut().for_each(|x| *x -= mean);
        let size = v.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-3);
        v.iter_mut().for_each(|x| *x /= size);
        Patch(v)
    }

    /// 1 is the same, 0 has nothing to do with it.
    fn like(&self, other: &Patch) -> f32 {
        self.0.iter().zip(&other.0).map(|(a, b)| a * b).sum()
    }
}

/// Where the place `from` of picture `a` is in `b`.
fn step(a: &Levels, b: &Levels, from: Place) -> Option<Place> {
    const N: usize = 14;
    let at = |i: usize| (i as f32 + 0.5) / N as f32 - 0.5;
    let points: Vec<[f32; 2]> = (0..N * N).map(|i| [from.x + at(i % N) * from.w, from.y + at(i / N) * from.h]).collect();
    let mut pairs: Vec<([f32; 2], [f32; 2], f32)> = points
        .par_iter()
        .filter_map(|p| {
            let q = find_point(a, b, *p, *p)?;
            let back = find_point(b, a, q, [q[0], q[1]])?;
            Some((*p, q, (back[0] - p[0]).hypot(back[1] - p[1])))
        })
        .collect();
    if pairs.len() < 6 {
        return None;
    }
    // The better half of them.
    pairs.sort_by(|a, b| a.2.total_cmp(&b.2));
    let half = (pairs.len() / 2).max(6);
    pairs.truncate(half);
    if pairs[pairs.len() / 2].2 > 2.5 {
        return None;
    }
    let dx = median(&mut pairs.iter().map(|(p, q, _)| q[0] - p[0]).collect::<Vec<_>>());
    let dy = median(&mut pairs.iter().map(|(p, q, _)| q[1] - p[1]).collect::<Vec<_>>());
    // Bigger if the points went apart.
    let mut grown = Vec::new();
    for i in 0..pairs.len() {
        for j in i + 1..pairs.len() {
            let far = |k: fn(&([f32; 2], [f32; 2], f32)) -> [f32; 2]| (k(&pairs[i])[0] - k(&pairs[j])[0]).hypot(k(&pairs[i])[1] - k(&pairs[j])[1]);
            let was = far(|p| p.0);
            if was > 3.0 {
                grown.push(far(|p| p.1) / was);
            }
        }
    }
    let s = if grown.is_empty() { 1.0 } else { median(&mut grown).clamp(0.8, 1.25) };
    // The points are not spread evenly around the middle.
    let mx = median(&mut pairs.iter().map(|(p, ..)| p[0] - from.x).collect::<Vec<_>>());
    let my = median(&mut pairs.iter().map(|(p, ..)| p[1] - from.y).collect::<Vec<_>>());
    Some(Place { x: from.x + dx - mx * (s - 1.0), y: from.y + dy - my * (s - 1.0), w: from.w * s, h: from.h * s })
}

/// The place around `near` that looks most like `patch`, and how much.
fn settle(patch: &Patch, g: &Grey, near: Place) -> (Place, f32) {
    let mut best = (near, patch.like(&Patch::of(g, near)));
    let mut by = 2.0;
    while by > 0.1 {
        let tries = [(by, 0.0, 1.0), (-by, 0.0, 1.0), (0.0, by, 1.0), (0.0, -by, 1.0), (0.0, 0.0, 1.0 + by * 0.012), (0.0, 0.0, 1.0 - by * 0.012)];
        let from = best.0;
        for (dx, dy, s) in tries {
            let p = Place { x: from.x + dx, y: from.y + dy, w: from.w * s, h: from.h * s };
            let like = patch.like(&Patch::of(g, p));
            if like > best.1 {
                best = (p, like);
            }
        }
        if best.0.x == from.x && best.0.y == from.y && best.0.w == from.w {
            by /= 2.0;
        }
    }
    best
}

/// Looks for `patch` everywhere, at about the size it had.
fn search(patch: &Patch, l: &Levels, was: Place) -> Option<Place> {
    let g = &l.0[0];
    let stride = (was.w.min(was.h) / 7.0).max(2.0);
    let (nx, ny) = ((g.w as f32 / stride) as usize, (g.h as f32 / stride) as usize);
    let (best, like) = (0..nx * ny)
        .into_par_iter()
        .map(|i| Place { x: (i % nx) as f32 * stride, y: (i / nx) as f32 * stride, ..was })
        .map(|p| (p, patch.like(&Patch::of(g, p))))
        .max_by(|a, b| a.1.total_cmp(&b.1))?;
    if like < 0.35 {
        return None;
    }
    let (place, like) = settle(patch, g, best);
    (like > 0.72).then_some(place)
}

/// Where the thing at `spot` in picture `first` is in all of them. `None`:
/// stopped.
fn track(pictures: &[Small], first: usize, spot: Spot, carry_on: &mut dyn FnMut(f32) -> bool) -> Option<Vec<Option<Spot>>> {
    let mut found = vec![None; pictures.len()];
    let Some(start) = pictures.get(first).map(|p| Arc::new(Levels::new(p))) else { return Some(found) };
    let (w, h) = (start.0[0].w as f32, start.0[0].h as f32);
    let marked = Place { x: spot.x * w - 0.5, y: spot.y * h - 0.5, w: (spot.w * w).max(12.0), h: (spot.h * h).max(12.0) };
    let looked = Patch::of(&start.0[0], marked);
    let out = |p: Place| Spot { x: (p.x + 0.5) / w, y: (p.y + 0.5) / h, w: p.w / w, h: p.h / h };
    found[first] = Some(out(marked));
    let mut done = 0;
    let ways: [Vec<usize>; 2] = [(first + 1..pictures.len()).collect(), (0..first).rev().collect()];
    for way in ways {
        let (mut at, mut before) = (Some(marked), start.clone());
        let mut last = marked;
        // How it looked a moment ago: things turn and change.
        let mut lately = Patch::of(&start.0[0], marked);
        let mut lost = 0;
        for i in way {
            done += 1;
            if !carry_on(done as f32 / pictures.len() as f32) {
                return None;
            }
            let now = Arc::new(Levels::new(&pictures[i]));
            let next = match at {
                Some(place) => step(&before, &now, place).and_then(|p| {
                    let (p, like) = {
                        let (fixed, like) = settle(&looked, &now.0[0], p);
                        let moved = (fixed.x - p.x).hypot(fixed.y - p.y);
                        if like > 0.8 && moved < 6.0 { (fixed, like) } else { (p, looked.like(&Patch::of(&now.0[0], p))) }
                    };
                    let recent = lately.like(&Patch::of(&now.0[0], p));
                    let inside = p.x > -0.2 * p.w && p.y > -0.2 * p.h && p.x < w + 0.2 * p.w && p.y < h + 0.2 * p.h;
                    let sane = p.w > 6.0 && p.h > 6.0 && p.w < w * 2.0;
                    (inside && sane && (like > 0.5 || recent > 0.55)).then_some(p)
                }),
                // Hidden: does it come back? Not after a long while.
                None if lost <= (RATE * 2.0) as i32 => search(&looked, &now, last),
                None => None,
            };
            match next {
                Some(p) => {
                    lately = Patch::of(&now.0[0], p);
                    (last, lost) = (p, 0);
                    found[i] = Some(out(p));
                }
                None => lost += 1,
            }
            (at, before) = (next, now);
        }
    }
    Some(found)
}

/// Takes the trembling out: every value becomes the middle of those within
/// about `seconds` around it.
pub fn calm(points: &mut [(f64, [f32; 3])], seconds: f64) {
    if seconds <= 0.0 {
        return;
    }
    let was = points.to_vec();
    for (t, v) in points.iter_mut() {
        let (mut sum, mut all) = (0.0, [0.0; 3]);
        for (u, w) in &was {
            let z = (u - *t) / seconds;
            if z.abs() < 3.0 {
                let k = (-0.5 * z * z).exp();
                sum += k;
                (0..3).for_each(|i| all[i] += w[i] as f64 * k);
            }
        }
        *v = all.map(|x| (x / sum) as f32);
    }
}

/// As few of the points as show the same way, no further off than `near`.
pub fn fewer(points: &[(f64, [f32; 3])], near: [f32; 3]) -> Vec<(f64, [f32; 3])> {
    let mut keep = vec![false; points.len()];
    let Some(last) = points.len().checked_sub(1) else { return Vec::new() };
    (keep[0], keep[last]) = (true, true);
    let mut parts = vec![(0, last)];
    while let Some((a, b)) = parts.pop() {
        let (p, q) = (points[a], points[b]);
        let off = |i: usize| {
            let k = ((points[i].0 - p.0) / (q.0 - p.0).max(1e-9)) as f32;
            (0..3).map(|c| (points[i].1[c] - p.1[c] - (q.1[c] - p.1[c]) * k).abs() / near[c]).fold(0.0, f32::max)
        };
        if let Some((i, far)) = (a + 1..b).map(|i| (i, off(i))).max_by(|x, y| x.1.total_cmp(&y.1)) {
            if far > 1.0 {
                keep[i] = true;
                parts.extend([(a, i), (i, b)]);
            }
        }
    }
    points.iter().zip(keep).filter_map(|(p, k)| k.then_some(*p)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A patterned square on a different, patterned ground.
    fn scene(cx: f32, cy: f32, size: f32, drift: f32) -> Small {
        let mut f = Frame::new(320, 240);
        let wave = |x: f32, y: f32, a: f32, b: f32| (x * a).sin() * (y * b).cos();
        for (i, p) in f.data.chunks_exact_mut(4).enumerate() {
            let (x, y) = ((i % 320) as f32, (i / 320) as f32);
            let (u, v) = ((x - cx) / size, (y - cy) / size);
            let g = if u.abs() < 0.5 && v.abs() < 0.5 {
                150.0 + 60.0 * wave(u, v, 13.0, 9.0) + 40.0 * wave(v, u, 21.0, 17.0)
            } else {
                90.0 + 40.0 * wave(x - drift, y, 0.11, 0.07) + 25.0 * wave(y, x - drift, 0.23, 0.19)
            };
            p.copy_from_slice(&[g as u8, g as u8, g as u8, 255]);
        }
        Small::of(&f)
    }

    #[test]
    fn a_moving_growing_thing_is_followed_both_ways() {
        let way = |i: usize| {
            let t = i as f32 / 40.0;
            (60.0 + 200.0 * t, 120.0 + 50.0 * (t * 6.0).sin(), 50.0 * (1.0 + 0.6 * t))
        };
        let pictures: Vec<Small> = (0..=40).map(|i| scene(way(i).0, way(i).1, way(i).2, i as f32 * -1.5)).collect();
        let (x, y, s) = way(15);
        let spot = Spot { x: x / 320.0, y: y / 240.0, w: s / 320.0, h: s / 240.0 };
        let found = track(&pictures, 15, spot, &mut |_| true).unwrap();
        for (i, f) in found.iter().enumerate() {
            let f = f.unwrap_or_else(|| panic!("lost in picture {i}"));
            let (x, y, s) = way(i);
            let off = (f.x * 320.0 - x).hypot(f.y * 240.0 - y);
            assert!(off < 1.5, "picture {i}: {off} points away");
            assert!((f.w * 320.0 / s - 1.0).abs() < 0.06, "picture {i}: {} instead of {s} big", f.w * 320.0);
        }
        assert!(track(&pictures, 15, spot, &mut |_| false).is_none());
    }

    #[test]
    fn a_hidden_thing_is_found_again_and_a_gone_one_is_not_made_up() {
        let mut pictures: Vec<Small> = (0..30).map(|i| scene(60.0 + 5.0 * i as f32, 120.0, 50.0, 0.0)).collect();
        // Out of sight for six pictures, and gone for good at the end.
        for (i, p) in pictures.iter_mut().enumerate() {
            if (10..16).contains(&i) || i >= 25 {
                *p = scene(-500.0, 0.0, 10.0, 0.0);
            }
        }
        let spot = Spot { x: 60.0 / 320.0, y: 0.5, w: 50.0 / 320.0, h: 50.0 / 240.0 };
        let found = track(&pictures, 0, spot, &mut |_| true).unwrap();
        for i in (0..10).chain(17..25) {
            let f = found[i].unwrap_or_else(|| panic!("lost in picture {i}"));
            assert!((f.x * 320.0 - 60.0 - 5.0 * i as f32).abs() < 1.5, "picture {i}");
        }
        assert!(found[11..16].iter().chain(&found[26..]).all(|f| f.is_none()), "{found:?}");
    }

    #[test]
    fn a_way_needs_few_points() {
        let line: Vec<_> = (0..50).map(|i| (i as f64, [i as f32, if i < 25 { 0.0 } else { i as f32 - 25.0 }, 1.0])).collect();
        let few = fewer(&line, [0.1; 3]);
        assert_eq!(few.iter().map(|p| p.0).collect::<Vec<_>>(), [0.0, 25.0, 49.0]);
        let mut shaky: Vec<_> = (0..50).map(|i| (i as f64 / 15.0, [(i % 2) as f32, 0.0, 0.0])).collect();
        calm(&mut shaky, 0.3);
        assert!(shaky[5..45].iter().all(|p| (p.1[0] - 0.5).abs() < 0.02));
    }
}
