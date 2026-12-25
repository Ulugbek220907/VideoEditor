//! Tells the people in a picture from what is behind them, on the device.
//!
//! A small network (MediaPipe's "Selfie Segmentation", see
//! `tools/person_model.py`) looks at the picture at 256 by 256 points and says
//! how likely each is part of a person. That is too coarse to cut along, so
//! the result is then bent to the edges of the picture itself: around every
//! point the likelihood is written as a sum of the colours there (a "guided
//! filter"), and that sum is worked out for each pixel in full size.

use crate::media::Frame;
use crate::model::{Behind, Person};
use rayon::prelude::*;
use std::sync::OnceLock;

/// The network's view of the world, in points each way.
const SIDE: usize = 256;

static MODEL: &[u8] = include_bytes!("../assets/person.bin");

struct Step {
    kind: u16,
    a: usize,
    b: usize,
    out: usize,
    weights: usize,
    bias: usize,
    stride: usize,
}

struct Net {
    tables: Vec<Vec<f32>>,
    steps: Vec<Step>,
    /// The last step that needs each result.
    last: Vec<usize>,
}

/// Numbers on a square of points, all of one point side by side.
struct Layer {
    side: usize,
    deep: usize,
    data: Vec<f32>,
}

fn net() -> &'static Net {
    static NET: OnceLock<Net> = OnceLock::new();
    NET.get_or_init(|| read(MODEL).expect("the bundled model is whole"))
}

fn read(file: &[u8]) -> Option<Net> {
    let mut at = file.strip_prefix(b"PERSON1\0")?;
    let mut take = |n: usize| -> Option<&[u8]> {
        let (now, rest) = at.split_at_checked(n)?;
        at = rest;
        Some(now)
    };
    let short = |b: &[u8]| u16::from_le_bytes([b[0], b[1]]);
    let count = short(take(2)?) as usize;
    let sizes: Vec<usize> = take(count * 4)?.chunks_exact(4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize).collect();
    let mut tables = Vec::with_capacity(count);
    for n in sizes {
        tables.push(take(n * 2)?.chunks_exact(2).map(|b| half(short(b))).collect());
    }
    let count = short(take(2)?) as usize;
    let steps: Vec<Step> = take(count * 14)?
        .chunks_exact(14)
        .map(|b| {
            let n: Vec<usize> = b.chunks_exact(2).map(|b| short(b) as usize).collect();
            Step { kind: n[0] as u16, a: n[1], b: n[2], out: n[3], weights: n[4], bias: n[5], stride: n[6] }
        })
        .collect();
    let mut last = vec![0; steps.iter().map(|s| s.out + 1).max()?];
    for (i, s) in steps.iter().enumerate() {
        last[s.a] = i;
        if matches!(s.kind, 6 | 7) {
            last[s.b] = i;
        }
    }
    Some(Net { tables, steps, last })
}

/// A 16 bit float.
fn half(b: u16) -> f32 {
    let (sign, exp, part) = ((b as u32 >> 15) << 31, (b >> 10) as u32 & 31, b as u32 & 1023);
    match exp {
        0 => f32::from_bits(sign | 0x3f80_0000) * part as f32 / 16_777_216.0,
        _ => f32::from_bits(sign | (exp + 112) << 23 | part << 13),
    }
}

/// `out += a * by`
#[inline(always)]
fn add_scaled(out: &mut [f32], a: &[f32], by: f32) {
    for (o, x) in out.iter_mut().zip(a) {
        *o += x * by;
    }
}

/// Some of the numbers a convolution makes at one point, `B` at a time so that
/// they stay in the processor's registers. `spots` says where in the layer and
/// in the table the points under the window begin.
#[inline(always)]
fn window<const B: usize>(out: &mut [f32], from: usize, x: &Layer, w: &[f32], bias: &[f32], spots: &[(usize, usize)], each: bool) {
    let mut sum: [f32; B] = bias[from..from + B].try_into().expect("as long");
    for &(here, table) in spots {
        if each {
            let (a, w) = (&x.data[here + from..][..B], &w[table + from..][..B]);
            for i in 0..B {
                sum[i] += a[i] * w[i];
            }
        } else {
            let deep = bias.len();
            for (c, v) in x.data[here..here + x.deep].iter().enumerate() {
                let w = &w[table + c * deep + from..][..B];
                for i in 0..B {
                    sum[i] += v * w[i];
                }
            }
        }
    }
    out[from..from + B].copy_from_slice(&sum);
}

/// A convolution whose table is stored high, wide, taken, made.
fn convolve(x: &Layer, w: &[f32], bias: &[f32], stride: usize, each: bool) -> Layer {
    let deep = bias.len();
    assert!(deep.is_multiple_of(8));
    let one = if each { deep } else { x.deep * deep };
    let size = ((w.len() / one) as f64).sqrt().round() as usize;
    let side = x.side.div_ceil(stride);
    // As much around the picture as makes it come out even, the odd one after.
    let before = ((side - 1) * stride + size).saturating_sub(x.side) / 2;
    let mut data = vec![0f32; side * side * deep];
    let line = |(row, out): (usize, &mut [f32])| {
        let mut spots = Vec::with_capacity(size * size);
        for (col, out) in out.chunks_exact_mut(deep).enumerate() {
            spots.clear();
            for i in 0..size {
                for j in 0..size {
                    let (y, c) = ((row * stride + i).wrapping_sub(before), (col * stride + j).wrapping_sub(before));
                    if y < x.side && c < x.side {
                        spots.push(((y * x.side + c) * x.deep, (i * size + j) * one));
                    }
                }
            }
            for from in (0..deep - deep % 16).step_by(16) {
                window::<16>(out, from, x, w, bias, &spots, each);
            }
            if !deep.is_multiple_of(16) {
                window::<8>(out, deep - 8, x, w, bias, &spots, each);
            }
        }
    };
    let rows = data.chunks_exact_mut(side * deep).enumerate();
    // Small layers are done before other cores have even woken up.
    if side * side * one * size * size > 400_000 {
        rows.collect::<Vec<_>>().into_par_iter().for_each(line);
    } else {
        rows.for_each(line);
    }
    Layer { side, deep, data }
}

/// Twice the size, the points between made of their neighbours.
fn double(x: &Layer) -> Layer {
    let (side, deep) = (x.side * 2, x.deep);
    let tap = |i: usize| {
        let c = (i as f32 * 0.5 - 0.25).max(0.0);
        let a = c as usize;
        (a, (a + 1).min(x.side - 1), c - a as f32)
    };
    let mut data = vec![0f32; side * side * deep];
    for (row, out) in data.chunks_exact_mut(side * deep).enumerate() {
        let (y0, y1, fy) = tap(row);
        for (col, out) in out.chunks_exact_mut(deep).enumerate() {
            let (x0, x1, fx) = tap(col);
            for (y, x_, part) in [(y0, x0, (1.0 - fy) * (1.0 - fx)), (y0, x1, (1.0 - fy) * fx), (y1, x0, fy * (1.0 - fx)), (y1, x1, fy * fx)] {
                if part > 0.0 {
                    add_scaled(out, &x.data[(y * x.side + x_) * deep..][..deep], part);
                }
            }
        }
    }
    Layer { side, deep, data }
}

/// Every point becomes four, each with a table of its own.
fn spread(x: &Layer, w: &[f32], bias: &[f32]) -> Layer {
    let (side, deep) = (x.side * 2, bias.len());
    let mut data = vec![0f32; side * side * deep];
    for (row, out) in data.chunks_exact_mut(side * deep).enumerate() {
        for (col, out) in out.chunks_exact_mut(deep).enumerate() {
            let here = &x.data[(row / 2 * x.side + col / 2) * x.deep..][..x.deep];
            for (d, o) in out.iter_mut().enumerate() {
                let w = &w[((d * 2 + row % 2) * 2 + col % 2) * x.deep..][..x.deep];
                *o = bias[d] + here.iter().zip(w).map(|(a, b)| a * b).sum::<f32>();
            }
        }
    }
    Layer { side, deep, data }
}

/// Two layers point by point; the second may have one point for all.
fn join(mut a: Layer, b: &Layer, f: impl Fn(f32, f32) -> f32) -> Layer {
    if b.side == 1 && a.side > 1 {
        for here in a.data.chunks_exact_mut(b.deep) {
            here.iter_mut().zip(&b.data).for_each(|(x, y)| *x = f(*x, *y));
        }
    } else {
        a.data.iter_mut().zip(&b.data).for_each(|(x, y)| *x = f(*x, *y));
    }
    a
}

impl Net {
    /// How likely every point of a 256 by 256 picture (red, green and blue
    /// from 0 to 1) is part of a person.
    fn look(&self, picture: Vec<f32>) -> Vec<f32> {
        let mut made: Vec<Option<Layer>> = (0..self.last.len()).map(|_| None).collect();
        made[0] = Some(Layer { side: SIDE, deep: 3, data: picture });
        for (i, s) in self.steps.iter().enumerate() {
            // Results nobody needs any more are changed in place.
            let owned = |made: &mut Vec<Option<Layer>>, n: usize| match self.last[n] == i {
                true => made[n].take().expect("made before"),
                false => made[n].as_ref().map(|l| Layer { side: l.side, deep: l.deep, data: l.data.clone() }).expect("made before"),
            };
            let (w, bias) = (&self.tables[s.weights], &self.tables[s.bias]);
            let out = match s.kind {
                6 | 7 => {
                    let mut a = owned(&mut made, s.a);
                    let b = made[s.b].as_ref().expect("made before");
                    if a.side < b.side {
                        a = Layer { side: b.side, deep: b.deep, data: a.data.iter().copied().cycle().take(b.data.len()).collect() };
                    }
                    if s.kind == 6 { join(a, b, |x, y| x + y) } else { join(a, b, |x, y| x * y) }
                }
                2..=4 => {
                    let mut a = owned(&mut made, s.a);
                    match s.kind {
                        2 => a.data.iter_mut().for_each(|x| *x = x.max(0.0)),
                        3 => a.data.iter_mut().for_each(|x| *x *= (*x + 3.0).clamp(0.0, 6.0) / 6.0),
                        _ => a.data.iter_mut().for_each(|x| *x = 1.0 / (1.0 + (-*x).exp())),
                    }
                    a
                }
                _ => {
                    let x = made[s.a].as_ref().expect("made before");
                    match s.kind {
                        0 | 1 => convolve(x, w, bias, s.stride, s.kind == 1),
                        5 => {
                            let mut data = vec![0f32; x.deep];
                            let part = 1.0 / (x.side * x.side) as f32;
                            x.data.chunks_exact(x.deep).for_each(|here| add_scaled(&mut data, here, part));
                            Layer { side: 1, deep: x.deep, data }
                        }
                        8 => double(x),
                        _ => spread(x, w, bias),
                    }
                }
            };
            for n in [s.a, s.b] {
                if self.last[n] == i {
                    made[n] = None;
                }
            }
            made[s.out] = Some(out);
        }
        made.pop().flatten().map(|l| l.data).unwrap_or_default()
    }
}

/// A picture at the network's size, every point the mean of what it covers.
fn small(f: &Frame) -> Vec<f32> {
    let (w, h) = (f.width as usize, f.height as usize);
    let cut = |i: usize, n: usize| (i * n / SIDE, ((i + 1) * n).div_ceil(SIDE).min(n));
    let mut out = vec![0f32; SIDE * SIDE * 3];
    out.par_chunks_exact_mut(SIDE * 3).enumerate().for_each(|(row, out)| {
        let (y0, y1) = cut(row, h);
        for (col, out) in out.chunks_exact_mut(3).enumerate() {
            let (x0, x1) = cut(col, w);
            let mut sum = [0u32; 3];
            for y in y0..y1 {
                for p in f.data[(y * w + x0) * 4..(y * w + x1) * 4].chunks_exact(4) {
                    for c in 0..3 {
                        sum[c] += p[c] as u32;
                    }
                }
            }
            let n = ((y1 - y0) * (x1 - x0)) as f32 * 255.0;
            for c in 0..3 {
                out[c] = sum[c] as f32 / n;
            }
        }
    });
    out
}

/// The mean of the points at most `reach` away along the rows and down the
/// columns, for `N` numbers at every point.
fn mean<const N: usize>(x: &[[f32; N]], reach: (usize, usize)) -> Vec<[f32; N]> {
    let add = |sum: &mut [f32; N], p: &[f32; N], by: f32| (0..N).for_each(|i| sum[i] += p[i] * by);
    let r = reach.0.min(SIDE / 2);
    let count = |i: usize, r: usize| 1.0 / ((i + r).min(SIDE - 1) + 1 - i.saturating_sub(r)) as f32;
    let mut along = vec![[0f32; N]; SIDE * SIDE];
    along.par_chunks_exact_mut(SIDE).zip(x.par_chunks_exact(SIDE)).for_each(|(out, row)| {
        let mut sum = [0f32; N];
        row[..r].iter().for_each(|p| add(&mut sum, p, 1.0));
        for (c, out) in out.iter_mut().enumerate() {
            if let Some(p) = row.get(c + r) {
                add(&mut sum, p, 1.0);
            }
            if c > r {
                add(&mut sum, &row[c - r - 1], -1.0);
            }
            *out = sum.map(|v| v * count(c, r));
        }
    });
    // Down the columns, whole rows at a time, in a few parts at once.
    let r = reach.1.min(SIDE / 2);
    let mut out = vec![[0f32; N]; SIDE * SIDE];
    out.par_chunks_mut(SIDE * 32).enumerate().for_each(|(part, out)| {
        let first = part * 32;
        let mut sums = vec![[0f32; N]; SIDE];
        let mut line = |y: usize, by: f32| sums.iter_mut().zip(&along[y * SIDE..][..SIDE]).for_each(|(s, p)| add(s, p, by));
        (first.saturating_sub(r)..(first + r).min(SIDE)).for_each(|y| line(y, 1.0));
        for (i, out) in out.chunks_exact_mut(SIDE).enumerate() {
            let y = first + i;
            let mut line = |y: usize, by: f32| sums.iter_mut().zip(&along[y * SIDE..][..SIDE]).for_each(|(s, p)| add(s, p, by));
            if y + r < SIDE {
                line(y + r, 1.0);
            }
            if i > 0 && y > r {
                line(y - r - 1, -1.0);
            }
            out.iter_mut().zip(&sums).for_each(|(o, s)| *o = s.map(|v| v * count(y, r)));
        }
    });
    out
}

/// What the points around a place (0 to 1 across and down) have there.
#[inline]
fn between<const N: usize>(points: &[[f32; N]], x: f32, y: f32) -> [f32; N] {
    let tap = |v: f32| {
        let c = (v * SIDE as f32 - 0.5).clamp(0.0, (SIDE - 1) as f32);
        let a = (c as usize).min(SIDE - 2);
        (a, c - a as f32)
    };
    let ((x, fx), (y, fy)) = (tap(x), tap(y));
    let i = y * SIDE + x;
    let (a, b, c, d) = (&points[i], &points[i + 1], &points[i + SIDE], &points[i + SIDE + 1]);
    std::array::from_fn(|k| (a[k] * (1.0 - fx) + b[k] * fx) * (1.0 - fy) + (c[k] * (1.0 - fx) + d[k] * fx) * fy)
}

/// Where the people are in a picture.
pub struct Matte {
    /// What the network was shown.
    picture: Vec<f32>,
    /// What the network said.
    said: Vec<f32>,
    /// At every point of the network's view: how much each colour counts, and
    /// what to add.
    sums: Vec<[f32; 4]>,
}

/// How far around a point its colours are compared, in points.
const REACH: usize = 5;
/// Colours closer than this (squared, 0 to 1) count as the same.
const SAME: f32 = 0.0004;

impl Matte {
    /// Finds the people in `f`. `before` is the picture shown just before it,
    /// if there was one: where the network is unsure it stays with that, so
    /// that edges do not flicker.
    pub fn new(f: &Frame, before: Option<&Matte>) -> Matte {
        if f.width == 0 || f.height == 0 {
            return Matte { picture: vec![0.0; SIDE * SIDE * 3], said: vec![0.0; SIDE * SIDE], sums: vec![[0.0; 4]; SIDE * SIDE] };
        }
        let picture = small(f);
        let mut said = net().look(picture.clone());
        if let Some(b) = before {
            for (now, was) in said.iter_mut().zip(&b.said) {
                let unsure = 1.0 - (*now * 2.0 - 1.0).powi(2);
                *now += (was - *now) * unsure * 0.7;
            }
        }
        let sums = bend(&picture, &said);
        Matte { picture, said, sums }
    }

    /// Whether there is anybody at all.
    pub fn is_empty(&self) -> bool {
        self.said.iter().filter(|v| **v > 0.5).count() < SIDE * SIDE / 1000
    }

    /// How much of the pixel with colour `rgb` (0 to 255) is a person, 0 to 1.
    /// `x` and `y` run from 0 to 1 across the picture.
    #[inline]
    pub fn at(&self, x: f32, y: f32, rgb: [u32; 3]) -> f32 {
        let s = between(&self.sums, x, y);
        let v = s[0] * rgb[0] as f32 + s[1] * rgb[1] as f32 + s[2] * rgb[2] as f32 + s[3];
        // Nearly nothing is nothing, and nearly all is all.
        ((v - 0.2) / 0.6).clamp(0.0, 1.0)
    }
}

/// A picture's people and what is done to what is behind them.
pub struct Cut<'a> {
    matte: &'a Matte,
    how: Person,
    /// The picture without the people, blurred.
    blurred: Vec<[f32; 3]>,
    /// How much of the line around the people is at every point.
    line: Vec<[f32; 1]>,
}

impl<'a> Cut<'a> {
    /// `wide` is the picture's width divided by its height.
    pub fn new(matte: &'a Matte, how: Person, wide: f32) -> Self {
        let blurred = if how.behind == Behind::Blur { matte.blurred(how.blur, wide) } else { Vec::new() };
        let line = if how.line > 0.0 { matte.line(how.line, wide) } else { Vec::new() };
        Cut { matte, how, blurred, line }
    }

    /// The colour of a pixel, and how much of it shows, 0 to 1. `raw` is its
    /// colour in the picture, `graded` gives a colour its filter.
    #[inline]
    pub fn pixel(&self, x: f32, y: f32, raw: [u32; 3], graded: impl Fn([u32; 3]) -> [u8; 3]) -> ([u8; 3], f32) {
        let part = if self.how.behind == Behind::Same && self.line.is_empty() { 1.0 } else { self.matte.at(x, y, raw) };
        if part >= 1.0 {
            return (graded(raw), 1.0);
        }
        let (mut back, mut shows): ([f32; 3], f32) = match self.how.behind {
            Behind::Nothing => ([0.0; 3], 0.0),
            Behind::Color => (self.how.color.map(f32::from), 1.0),
            Behind::Blur => (graded(between(&self.blurred, x, y).map(|v| v as u32)).map(f32::from), 1.0),
            Behind::Same => (graded(raw).map(f32::from), 1.0),
            Behind::Grey => {
                let c = graded(raw);
                ([c[0] as f32 * 0.299 + c[1] as f32 * 0.587 + c[2] as f32 * 0.114; 3], 1.0)
            }
        };
        if !self.line.is_empty() {
            let [k] = between(&self.line, x, y);
            let color = self.how.line_color.map(f32::from);
            back = if shows > 0.0 { std::array::from_fn(|i| back[i] + (color[i] - back[i]) * k) } else { color };
            shows = shows.max(k);
        }
        let whole = part + (1.0 - part) * shows;
        if whole <= 0.0 {
            return ([0; 3], 0.0);
        }
        let c = graded(raw);
        (std::array::from_fn(|i| ((c[i] as f32 * part + back[i] * (1.0 - part) * shows) / whole + 0.5) as u8), whole)
    }
}

impl Matte {
    /// How much of every point is a person.
    fn parts(&self) -> impl Iterator<Item = f32> + '_ {
        self.sums.iter().zip(self.picture.chunks_exact(3)).map(|(s, c)| ((s[0] * c[0] + s[1] * c[1] + s[2] * c[2]) * 255.0 + s[3]).clamp(0.0, 1.0))
    }

    /// The picture blurred, without letting the people run into what is
    /// behind them.
    fn blurred(&self, strength: f32, wide: f32) -> Vec<[f32; 3]> {
        let mut x: Vec<[f32; 4]> = self
            .parts()
            .zip(self.picture.chunks_exact(3))
            .map(|(p, c)| {
                let much = (1.0 - p).powi(2) + 1e-4;
                [c[0] * much * 255.0, c[1] * much * 255.0, c[2] * much * 255.0, much]
            })
            .collect();
        let r = 0.6 + strength.clamp(0.0, 1.0) * 0.04 * SIDE as f32;
        let reach = ((r / wide.max(0.05)).round().max(1.0) as usize, r.round().max(1.0) as usize);
        for _ in 0..3 {
            x = mean(&x, reach);
        }
        x.iter().map(|p| [p[0] / p[3], p[1] / p[3], p[2] / p[3]]).collect()
    }

    /// How much of a line around the people is at every point.
    fn line(&self, strength: f32, wide: f32) -> Vec<[f32; 1]> {
        // Hair and creases would make it ragged, so the edge is smoothed.
        let even: Vec<[f32; 1]> = self.parts().map(|p| [p]).collect();
        let far: Vec<f32> = mean(&even, (3, 3)).iter().map(|p| if p[0] >= 0.5 { 0.0 } else { 1e6 }).collect();
        // Distances (squared, in points down) along the rows, then across.
        let far = turned(&nearest(&turned(&nearest(&far, wide)), 1.0));
        let thick = strength.clamp(0.0, 1.0) * 0.03 * SIDE as f32;
        let soft = wide.max(1.0);
        let line: Vec<[f32; 1]> = far.iter().map(|d| [((thick - d.sqrt()) / soft + 0.5).clamp(0.0, 1.0)]).collect();
        mean(&line, (1, 1))
    }
}

/// Rows as columns.
fn turned(x: &[f32]) -> Vec<f32> {
    (0..SIDE * SIDE).map(|i| x[i % SIDE * SIDE + i / SIDE]).collect()
}

/// For every point of a row the least of the squared distance to another plus
/// what that one has, for all rows. `step` is how far apart the points are.
fn nearest(x: &[f32], step: f32) -> Vec<f32> {
    let mut out = vec![0f32; SIDE * SIDE];
    out.par_chunks_exact_mut(SIDE).zip(x.par_chunks_exact(SIDE)).for_each(|(out, row)| {
        // The lower edge of parabolas, one standing on every point.
        let (mut on, mut from) = (vec![0usize], vec![f32::NEG_INFINITY]);
        let at = |i: usize| i as f32 * step;
        for i in 1..SIDE {
            loop {
                let j = on[on.len() - 1];
                let cross = ((row[i] + at(i).powi(2)) - (row[j] + at(j).powi(2))) / (2.0 * (at(i) - at(j)));
                if cross <= from[from.len() - 1] {
                    on.pop();
                    from.pop();
                } else {
                    on.push(i);
                    from.push(cross);
                    break;
                }
            }
        }
        let mut k = 0;
        for (i, out) in out.iter_mut().enumerate() {
            while k + 1 < on.len() && from[k + 1] < at(i) {
                k += 1;
            }
            *out = (at(i) - at(on[k])).powi(2) + row[on[k]];
        }
    });
    out
}

/// Writes `said` as sums of the colours of `picture` around every point.
fn bend(picture: &[f32], said: &[f32]) -> Vec<[f32; 4]> {
    // The means of the colours, the likelihood, and each times each.
    let all: Vec<[f32; 13]> = picture
        .chunks_exact(3)
        .zip(said)
        .map(|(c, &p)| (c, ((p - 0.2) / 0.5).clamp(0.0, 1.0)))
        .map(|(c, p)| [c[0], c[1], c[2], p, c[0] * p, c[1] * p, c[2] * p, c[0] * c[0], c[0] * c[1], c[0] * c[2], c[1] * c[1], c[1] * c[2], c[2] * c[2]])
        .collect();
    let sums: Vec<[f32; 4]> = mean(&all, (REACH, REACH))
        .into_par_iter()
        .map(|m| {
            let (r, g, b, p) = (m[0], m[1], m[2], m[3]);
            let with = [m[4] - r * p, m[5] - g * p, m[6] - b * p];
            let (rr, rg, rb) = (m[7] - r * r + SAME, m[8] - r * g, m[9] - r * b);
            let (gg, gb, bb) = (m[10] - g * g + SAME, m[11] - g * b, m[12] - b * b + SAME);
            // The inverse of a table of three by three.
            let (i00, i01, i02) = (gg * bb - gb * gb, rb * gb - rg * bb, rg * gb - rb * gg);
            let (i11, i12, i22) = (rr * bb - rb * rb, rg * rb - rr * gb, rr * gg - rg * rg);
            let whole = 1.0 / (rr * i00 + rg * i01 + rb * i02);
            let k = [
                (i00 * with[0] + i01 * with[1] + i02 * with[2]) * whole,
                (i01 * with[0] + i11 * with[1] + i12 * with[2]) * whole,
                (i02 * with[0] + i12 * with[1] + i22 * with[2]) * whole,
            ];
            // Pixels come with colours up to 255.
            [k[0] / 255.0, k[1] / 255.0, k[2] / 255.0, p - k[0] * r - k[1] * g - k[2] * b]
        })
        .collect();
    mean(&sums, (REACH, REACH))
}

#[cfg(test)]
pub mod tests {
    use super::*;

    #[test]
    fn means_of_what_is_near() {
        let x: Vec<[f32; 2]> = (0..SIDE * SIDE).map(|i| [(i * 7919 % 101) as f32, (i / SIDE) as f32]).collect();
        let m = mean(&x, (5, 5));
        for (col, row) in [(0, 0), (3, 40), (100, 31), (100, 32), (100, 33), (255, 255), (128, 250), (7, 64)] {
            let (mut sum, mut n) = ([0.0; 2], 0.0);
            for y in 0..SIDE {
                for c in 0..SIDE {
                    if y.abs_diff(row) <= 5 && c.abs_diff(col) <= 5 {
                        (0..2).for_each(|i| sum[i] += x[y * SIDE + c][i]);
                        n += 1.0;
                    }
                }
            }
            for i in 0..2 {
                assert!((m[row * SIDE + col][i] - sum[i] / n).abs() < 0.01, "{col} {row}: {} and {}", m[row * SIDE + col][i], sum[i] / n);
            }
        }
    }

    /// A drawn head and shoulders in front of a wall.
    pub fn figure(w: u32, h: u32) -> Frame {
        let mut f = Frame::new(w, h);
        let round = |u: f32, v: f32, x: f32, y: f32, a: f32, b: f32| ((u - x) / a).powi(2) + ((v - y) / b).powi(2) < 1.0;
        for y in 0..h {
            for x in 0..w {
                let (u, v) = (x as f32 / w as f32, y as f32 / h as f32);
                // Both halves of a face are the same.
                let side = 0.5 + (u - 0.5).abs();
                let c = if round(u, v, 0.5, 0.45, 0.045, 0.012) {
                    [170, 60, 60]
                } else if round(u, v, 0.5, 0.39, 0.012, 0.02) {
                    [200, 145, 115]
                } else if round(side, v, 0.55, 0.33, 0.01, 0.011) || round(side, v, 0.55, 0.3, 0.03, 0.006) {
                    [30, 20, 20]
                } else if round(side, v, 0.55, 0.33, 0.024, 0.011) {
                    [250, 250, 250]
                } else if round(u, v, 0.5, 0.36, 0.125, 0.17) {
                    [224, 172, 140]
                } else if round(u, v, 0.5, 0.3, 0.155, 0.17) {
                    [50, 35, 25]
                } else if (u - 0.5).abs() < 0.06 && (0.45..0.68).contains(&v) {
                    [205, 150, 120]
                } else if round(u, v, 0.5, 1.05, 0.36, 0.42) {
                    [40, 60, 120]
                } else {
                    [200, 205, 200]
                };
                let i = ((y * w + x) * 4) as usize;
                f.data[i..i + 3].copy_from_slice(&c);
            }
        }
        f
    }

    #[test]
    fn halves() {
        for (b, v) in [(0x3c00, 1.0), (0xc000, -2.0), (0x3555, 0.333_251_95), (0x0001, 5.960_464_5e-8), (0x0000, 0.0), (0x7bff, 65504.0)] {
            assert_eq!(half(b), v);
        }
    }

    #[test]
    fn a_figure_is_told_from_the_wall() {
        let f = figure(320, 400);
        let m = Matte::new(&f, None);
        assert!(!m.is_empty());
        let at = |x: f32, y: f32| {
            let p = f.pixel((x * 320.0) as u32, (y * 400.0) as u32);
            m.at(x, y, [p[0] as u32, p[1] as u32, p[2] as u32])
        };
        for (x, y) in [(0.5, 0.35), (0.5, 0.8), (0.35, 0.9)] {
            assert!(at(x, y) > 0.95, "{x} {y}: {}", at(x, y));
        }
        for (x, y) in [(0.1, 0.1), (0.9, 0.2), (0.1, 0.5)] {
            assert!(at(x, y) < 0.05, "{x} {y}: {}", at(x, y));
        }
        // The cut follows the drawn edge to about a pixel.
        let edge = 0.5 + 0.155;
        assert!(at(edge - 0.006, 0.3) > 0.7 && at(edge + 0.006, 0.3) < 0.3, "{} {}", at(edge - 0.006, 0.3), at(edge + 0.006, 0.3));
        assert!(Matte::new(&Frame::new(64, 64), None).is_empty());
    }
}
