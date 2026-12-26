//! Colour: what each filter does, and the per pixel colour treatment of a
//! clip (its filter at its strength plus its own adjustments).

use crate::media::Frame;
use crate::model::{Adjust, Filter, Shift};

/// An affine colour transform: three rows of `[r, g, b, offset]`, with the
/// offset in 0..255 units.
pub(crate) type Affine = [[f32; 4]; 3];

pub(crate) const IDENTITY: Affine = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]];

/// Saturation `s`, then contrast `c` around mid grey, then per channel gain,
/// then a constant lift.
pub(crate) fn affine(s: f32, c: f32, gain: [f32; 3], lift: f32) -> Affine {
    const LUMA: [f32; 3] = [0.2126, 0.7152, 0.0722];
    let mut m = [[0f32; 4]; 3];
    for (i, row) in m.iter_mut().enumerate() {
        for j in 0..3 {
            row[j] = (LUMA[j] * (1.0 - s) + if i == j { s } else { 0.0 }) * c * gain[i];
        }
        row[3] = 128.0 * (1.0 - c) * gain[i] + lift;
    }
    m
}

const SEPIA: Affine = [[0.393, 0.769, 0.189, 0.0], [0.349, 0.686, 0.168, 0.0], [0.272, 0.534, 0.131, 0.0]];

/// What a filter does, as settings of one general recipe.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Look {
    pub saturation: f32,
    pub contrast: f32,
    pub gain: [f32; 3],
    /// Added to every channel, 0..255 units.
    pub offset: f32,
    /// Replaces saturation / contrast / gain (sepia).
    pub matrix: Option<Affine>,
    /// Lifts the blacks (and softens the whites), 0..1: the matte look.
    pub fade: f32,
    /// S-curve strength, 0..1: more punch in the mid-tones.
    pub curve: f32,
    /// Colour added to the shadows and to the highlights (split toning),
    /// 0..255 units at full darkness / brightness.
    pub shadows: [f32; 3],
    pub highlights: [f32; 3],
    /// Darker corners, 0..1.
    pub vignette: f32,
    /// Film grain, 0..1.
    pub grain: f32,
}

impl Look {
    pub const NEUTRAL: Look = Look {
        saturation: 1.0,
        contrast: 1.0,
        gain: [1.0; 3],
        offset: 0.0,
        matrix: None,
        fade: 0.0,
        curve: 0.0,
        shadows: [0.0; 3],
        highlights: [0.0; 3],
        vignette: 0.0,
        grain: 0.0,
    };

    /// The look at `k` of its strength (0: neutral, 1: full).
    pub fn mix(&self, k: f32) -> Look {
        let k = k.clamp(0.0, 1.0);
        let n = Look::NEUTRAL;
        let lerp = |a: f32, b: f32| a + (b - a) * k;
        let lerp3 = |a: [f32; 3], b: [f32; 3]| [lerp(a[0], b[0]), lerp(a[1], b[1]), lerp(a[2], b[2])];
        let matrix = self.matrix.map(|m| {
            let mut out = IDENTITY;
            for i in 0..3 {
                for j in 0..4 {
                    out[i][j] = lerp(IDENTITY[i][j], m[i][j]);
                }
            }
            out
        });
        Look {
            saturation: lerp(n.saturation, self.saturation),
            contrast: lerp(n.contrast, self.contrast),
            gain: lerp3(n.gain, self.gain),
            offset: lerp(n.offset, self.offset),
            matrix,
            fade: lerp(0.0, self.fade),
            curve: lerp(0.0, self.curve),
            shadows: lerp3([0.0; 3], self.shadows),
            highlights: lerp3([0.0; 3], self.highlights),
            vignette: lerp(0.0, self.vignette),
            grain: lerp(0.0, self.grain),
        }
    }

    fn affine(&self) -> Affine {
        self.matrix.unwrap_or_else(|| affine(self.saturation, self.contrast, self.gain, self.offset))
    }
}

impl Filter {
    /// The recipe of this filter.
    pub fn look(self) -> Look {
        let n = Look::NEUTRAL;
        match self {
            Filter::None => n,
            Filter::Mono => Look { saturation: 0.0, contrast: 1.05, ..n },
            Filter::Sepia => Look { matrix: Some(SEPIA), ..n },
            Filter::Warm => Look { saturation: 1.05, gain: [1.10, 1.0, 0.86], ..n },
            Filter::Cool => Look { gain: [0.88, 1.0, 1.12], ..n },
            Filter::Vivid => Look { saturation: 1.45, contrast: 1.1, ..n },
            Filter::Faded => Look { saturation: 0.7, contrast: 0.8, offset: 14.0, ..n },
            Filter::Film => Look {
                saturation: 0.9,
                gain: [1.04, 1.0, 0.95],
                curve: 0.35,
                fade: 0.12,
                shadows: [0.0, 8.0, 6.0],
                highlights: [10.0, 4.0, -6.0],
                grain: 0.25,
                ..n
            },
            Filter::Vintage => Look {
                saturation: 0.65,
                gain: [1.08, 1.0, 0.85],
                curve: 0.15,
                fade: 0.25,
                highlights: [14.0, 8.0, -10.0],
                vignette: 0.45,
                grain: 0.35,
                ..n
            },
            Filter::Retro => Look {
                saturation: 1.1,
                curve: 0.4,
                fade: 0.1,
                shadows: [-6.0, 10.0, 18.0],
                highlights: [16.0, 14.0, -20.0],
                grain: 0.3,
                ..n
            },
            Filter::Matte => Look { saturation: 0.85, contrast: 0.95, curve: 0.1, fade: 0.35, ..n },
            Filter::Bleach => Look { saturation: 0.45, contrast: 1.25, curve: 0.3, ..n },
            Filter::Cinematic => Look {
                saturation: 0.95,
                contrast: 1.08,
                curve: 0.25,
                shadows: [-14.0, 6.0, 16.0],
                highlights: [18.0, 6.0, -14.0],
                vignette: 0.25,
                ..n
            },
            Filter::Moody => Look {
                saturation: 0.7,
                contrast: 1.05,
                gain: [0.95, 1.0, 1.05],
                offset: -8.0,
                fade: 0.12,
                shadows: [-4.0, 2.0, 10.0],
                vignette: 0.4,
                ..n
            },
            Filter::Dramatic => Look { saturation: 0.75, contrast: 1.35, curve: 0.35, vignette: 0.5, ..n },
            Filter::Noir => Look { saturation: 0.0, contrast: 1.35, curve: 0.4, vignette: 0.55, grain: 0.2, ..n },
            Filter::Golden => Look { saturation: 1.1, gain: [1.12, 1.03, 0.82], curve: 0.1, highlights: [16.0, 8.0, -8.0], ..n },
            Filter::Summer => Look { saturation: 1.25, contrast: 1.05, gain: [1.06, 1.02, 0.94], offset: 8.0, ..n },
            Filter::Pastel => Look {
                saturation: 0.75,
                contrast: 0.85,
                offset: 12.0,
                fade: 0.2,
                shadows: [6.0, 0.0, 8.0],
                highlights: [10.0, 0.0, 8.0],
                ..n
            },
            Filter::Arctic => Look { saturation: 0.85, gain: [0.9, 1.0, 1.12], offset: 6.0, highlights: [-4.0, 4.0, 10.0], ..n },
            Filter::Sunset => Look { saturation: 1.15, gain: [1.12, 0.96, 0.9], shadows: [10.0, -4.0, 12.0], highlights: [14.0, -2.0, 6.0], ..n },
            Filter::Neon => Look { saturation: 1.5, contrast: 1.15, shadows: [12.0, -6.0, 22.0], highlights: [-8.0, 12.0, 14.0], ..n },
        }
    }
}

/// The colour treatment of one clip, worked out once per frame: a matrix
/// (8.8 fixed point), a tone curve, split toning by brightness, and the
/// vignette and grain, which depend on where the pixel is.
pub struct Grade {
    pub(crate) matrix: Option<[[i32; 4]; 3]>,
    pub(crate) curve: Option<Box<[u8; 256]>>,
    tint: Option<Box<[[i16; 3]; 256]>>,
    hues: Option<Box<[[f32; 3]; HUES]>>,
    vignette: f32,
    grain: f32,
    seed: u32,
}

impl Grade {
    /// `seed` changes the grain from one frame to the next.
    pub fn new(filter: Filter, strength: f32, a: &Adjust, seed: u32) -> Self {
        let mut look = filter.look().mix(strength);
        let more = |have: f32, by: f32| (have + by).clamp(0.0, 1.0);
        look.fade = more(look.fade, a.fade * 0.6);
        look.vignette = more(look.vignette, a.vignette);
        look.grain = more(look.grain, a.grain);
        let f = look.affine();
        let gain = [1.0 + 0.18 * a.warmth + 0.06 * a.tint, 1.0 - 0.12 * a.tint, 1.0 - 0.18 * a.warmth + 0.06 * a.tint];
        let g = affine(1.0 + a.saturation, 1.0 + 0.5 * a.contrast, gain, a.brightness * 64.0);
        // Adjustments are applied after the filter: m = g * f.
        let mut m = [[0f32; 4]; 3];
        for i in 0..3 {
            for j in 0..4 {
                m[i][j] = (0..3).map(|k| g[i][k] * f[k][j]).sum::<f32>() + if j == 3 { g[i][3] } else { 0.0 };
            }
        }
        let close = |x: f32, y: f32| (x - y).abs() < 1e-6;
        let identity = (0..3).all(|i| (0..4).all(|j| close(m[i][j], IDENTITY[i][j])));
        let matrix = (!identity).then(|| m.map(|row| [0, 1, 2, 3].map(|j| (row[j] * 256.0).round() as i32)));
        let tone = look.curve != 0.0 || look.fade != 0.0 || a.highlights != 0.0 || a.shadows != 0.0;
        let curve = tone.then(|| {
            let mut lut = Box::new([0u8; 256]);
            for (i, o) in lut.iter_mut().enumerate() {
                let mut v = i as f32 / 255.0;
                // The filter's S-curve, then its lifted blacks.
                let s = v * v * (3.0 - 2.0 * v);
                v += (s - v) * look.curve;
                v = look.fade * 0.25 + v * (1.0 - look.fade * 0.32);
                v += bumps(a, v);
                *o = (v.clamp(0.0, 1.0) * 255.0).round() as u8;
            }
            lut
        });
        let split = look.shadows != [0.0; 3] || look.highlights != [0.0; 3];
        let tint = split.then(|| {
            let mut lut = Box::new([[0i16; 3]; 256]);
            for (l, o) in lut.iter_mut().enumerate() {
                let v = l as f32 / 255.0;
                let (ws, wh) = ((1.0 - v) * (1.0 - v), v * v);
                for c in 0..3 {
                    o[c] = (look.shadows[c] * ws + look.highlights[c] * wh).round() as i16;
                }
            }
            lut
        });
        let hues = (a.colors != [Shift::default(); 8]).then(|| hue_table(&a.colors));
        Grade { matrix, curve, tint, hues, vignette: look.vignette, grain: look.grain, seed }
    }

    /// Whether the treatment depends on where a pixel is (vignette, grain).
    #[inline]
    pub fn spatial(&self) -> bool {
        self.vignette > 0.0 || self.grain > 0.0
    }

    /// The treated colour of source pixel `p`.
    #[inline]
    pub fn apply(&self, p: [u32; 3]) -> [u8; 3] {
        let mut out = [p[0] as u8, p[1] as u8, p[2] as u8];
        if let Some(m) = &self.matrix {
            for i in 0..3 {
                let v = m[i][0] * p[0] as i32 + m[i][1] * p[1] as i32 + m[i][2] * p[2] as i32 + m[i][3];
                out[i] = (v >> 8).clamp(0, 255) as u8;
            }
        }
        if let Some(lut) = &self.curve {
            out = out.map(|v| lut[v as usize]);
        }
        if let Some(tint) = &self.tint {
            let l = ((54 * out[0] as u32 + 183 * out[1] as u32 + 19 * out[2] as u32) >> 8).min(255) as usize;
            let t = tint[l];
            for c in 0..3 {
                out[c] = (out[c] as i16 + t[c]).clamp(0, 255) as u8;
            }
        }
        if let Some(hues) = &self.hues {
            out = recolored(out, hues);
        }
        out
    }

    /// Like [`Grade::apply`], for the pixel at `(x, y)` of a `w` x `h`
    /// picture (for the vignette and the grain).
    #[inline]
    pub fn apply_at(&self, p: [u32; 3], x: f32, y: f32, w: f32, h: f32) -> [u8; 3] {
        let mut out = self.apply(p);
        if self.vignette > 0.0 {
            let (u, v) = (x / w.max(1.0) - 0.5, y / h.max(1.0) - 0.5);
            let d = ((u * u + v * v) * 2.0).min(1.0);
            let t = ((d - 0.2) / 0.8).clamp(0.0, 1.0);
            let k = 1.0 - self.vignette * 0.85 * t * t * (3.0 - 2.0 * t);
            out = out.map(|c| (c as f32 * k) as u8);
        }
        if self.grain > 0.0 {
            let n = hash(x as u32, y as u32, self.seed) as i32 - 128;
            let g = (n as f32 * self.grain * 0.22) as i32;
            out = out.map(|c| (c as i32 + g).clamp(0, 255) as u8);
        }
        out
    }
}

/// Steps around the colour wheel, for [`hue_table`].
const HUES: usize = 1536;

/// Turn (in steps of the wheel), saturation and light for every hue: the
/// settings of the two named colours it is between, blending over smoothly.
fn hue_table(colors: &[Shift; 8]) -> Box<[[f32; 3]; HUES]> {
    let mut table = Box::new([[0.0; 3]; HUES]);
    for (i, o) in table.iter_mut().enumerate() {
        let hue = i as f32 * 360.0 / HUES as f32;
        let k = (0..8).rev().find(|k| hue >= Adjust::COLORS[*k].1).unwrap_or(0);
        let next = (k + 1) % 8;
        let (from, to) = (Adjust::COLORS[k].1, if next == 0 { 360.0 } else { Adjust::COLORS[next].1 });
        let t = (hue - from) / (to - from);
        let t = t * t * (3.0 - 2.0 * t);
        let mix = |f: fn(&Shift) -> f32| f(&colors[k]) * (1.0 - t) + f(&colors[next]) * t;
        *o = [mix(|s| s.hue) * 30.0 / 360.0 * HUES as f32, mix(|s| s.saturation), mix(|s| s.light)];
    }
    table
}

/// A pixel with the settings for its hue. Greys have none and stay.
#[inline]
fn recolored(p: [u8; 3], hues: &[[f32; 3]; HUES]) -> [u8; 3] {
    let [r, g, b] = p.map(|v| v as f32);
    let (most, least) = (r.max(g).max(b), r.min(g).min(b));
    let chroma = most - least;
    if chroma < 1.0 {
        return p;
    }
    const SIXTH: f32 = HUES as f32 / 6.0;
    let hue = if most == r { (g - b) / chroma } else if most == g { 2.0 + (b - r) / chroma } else { 4.0 + (r - g) / chroma };
    let hue = (hue * SIXTH).rem_euclid(HUES as f32);
    let [turn, saturation, light] = hues[hue as usize % HUES];
    if turn == 0.0 && saturation == 0.0 && light == 0.0 {
        return p;
    }
    // Pale colours are only a hint of a hue, and the noise in greys is not
    // one at all: they are changed less.
    let pure = (chroma / most.max(1.0) * 2.5).min(1.0) * (chroma / 24.0).min(1.0);
    let luma = |c: [f32; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    let c = chroma * (1.0 + saturation * if saturation > 0.0 { pure } else { 1.0 });
    let h = (hue + turn * pure).rem_euclid(HUES as f32) / SIXTH;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let rgb = match h as u32 {
        0 => [c, x, 0.0],
        1 => [x, c, 0.0],
        2 => [0.0, c, x],
        3 => [0.0, x, c],
        4 => [x, 0.0, c],
        _ => [c, 0.0, x],
    };
    // As bright as it was, but for what is asked.
    let was = luma([r, g, b]);
    let l = was + light * pure * if light > 0.0 { (255.0 - was) * 0.6 } else { was * 0.7 };
    let up = l - luma(rgb);
    let (hi, lo) = (c + up, up);
    // What no longer fits loses colour, not its hue.
    let k = (if hi > 255.0 { (255.0 - l) / (hi - l) } else { 1.0f32 }).min(if lo < 0.0 { l / (l - lo) } else { 1.0 }).clamp(0.0, 1.0);
    rgb.map(|v| (l + (v + up - l) * k + 0.5) as u8)
}

/// A cheap, well mixed hash of a pixel position and a frame seed (0..256).
#[inline]
fn hash(x: u32, y: u32, seed: u32) -> u32 {
    let mut h = x.wrapping_mul(0x8da6_b343) ^ y.wrapping_mul(0xd816_3841) ^ seed.wrapping_mul(0xcb1a_b31f);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    h & 0xff
}

/// Grades a whole frame in place: a filter on the timeline over everything
/// under it. `seed` moves the film grain from frame to frame.
pub fn grade_frame(frame: &mut Frame, filter: Filter, strength: f32, adjust: &Adjust, seed: u32) {
    use rayon::prelude::*;
    let g = Grade::new(filter, strength, adjust, seed);
    let (w, h) = (frame.width, frame.height);
    if w == 0 || h == 0 {
        return;
    }
    if adjust.sharpness > 0.0 {
        *frame = sharpened(frame, adjust.sharpness);
    }
    let spatial = g.spatial();
    frame.data.par_chunks_exact_mut(w as usize * 4).enumerate().for_each(|(y, row)| {
        for (x, px) in row.chunks_exact_mut(4).enumerate() {
            let raw = [px[0] as u32, px[1] as u32, px[2] as u32];
            let c = if spatial { g.apply_at(raw, x as f32, y as f32, w as f32, h as f32) } else { g.apply(raw) };
            px[..3].copy_from_slice(&c);
        }
    });
}

/// The picture with its edges brought out, `amount` 0..1. Only the light
/// changes at them, so that colours do not fringe.
pub fn sharpened(frame: &Frame, amount: f32) -> Frame {
    use rayon::prelude::*;
    let (w, h) = (frame.width as usize, frame.height as usize);
    // The same on small previews as on large exports.
    let reach = (w.min(h) as f32 / 900.0).round().max(1.0) as usize;
    let k = (amount.clamp(0.0, 1.0) * 256.0) as i32;
    let luma = |i: usize| -> i32 {
        let p = &frame.data[i * 4..i * 4 + 3];
        (54 * p[0] as i32 + 183 * p[1] as i32 + 19 * p[2] as i32) >> 8
    };
    let mut out = frame.clone();
    out.data.par_chunks_exact_mut(w.max(1) * 4).enumerate().for_each(|(y, row)| {
        let (up, down) = (y.saturating_sub(reach) * w, (y + reach).min(h - 1) * w);
        for (x, px) in row.chunks_exact_mut(4).enumerate() {
            let here = y * w + x;
            let round = luma(here - reach.min(x)) + luma(here + reach.min(w - 1 - x)) + luma(up + x) + luma(down + x);
            // Strong edges would get a bright line along them.
            let more = (((4 * luma(here) - round) * k) >> 9).clamp(-36, 36);
            for c in &mut px[..3] {
                *c = (*c as i32 + more).clamp(0, 255) as u8;
            }
        }
    });
    out
}

/// What the light settings make of a grey, 0..255.
fn shade(a: &Adjust, grey: f32) -> f32 {
    let v = (((grey - 128.0) * (1.0 + 0.5 * a.contrast) + 128.0 + a.brightness * 64.0) / 255.0).clamp(0.0, 1.0);
    ((v + bumps(a, v)) * 255.0).clamp(0.0, 255.0)
}

/// How much shadows and highlights add to the light `v`, 0..1: bumps centred
/// on the dark and the bright third of the range.
fn bumps(a: &Adjust, v: f32) -> f32 {
    a.shadows * 1.2 * v * (1.0 - v) * (1.0 - v) + a.highlights * 1.2 * v * v * (1.0 - v)
}

/// Settings that make pictures of one clip look their best: light that uses
/// all there is between black and white, no colour cast, and colours that are
/// not dull. Careful: half a correction too little looks better than one too
/// much.
pub fn auto(pictures: &[Frame]) -> Adjust {
    let mut light = [0u32; 256];
    let (mut all, mut grey, mut colour) = (0u32, 0u32, 0f64);
    let mut sums = [0u64; 3];
    for px in pictures.iter().flat_map(|f| f.data.chunks_exact(4)).filter(|p| p[3] > 127) {
        let l = ((54 * px[0] as u32 + 183 * px[1] as u32 + 19 * px[2] as u32) >> 8).min(255);
        light[l as usize] += 1;
        all += 1;
        let (most, least) = (px[0].max(px[1]).max(px[2]) as u32, px[0].min(px[1]).min(px[2]) as u32);
        colour += (most - least) as f64 / most.max(40) as f64;
        // What should be grey, more or less.
        if (30..225).contains(&l) && (most - least) * 100 < most * 30 {
            grey += 1;
            (0..3).for_each(|c| sums[c] += px[c] as u64);
        }
    }
    let mut a = Adjust::default();
    if all == 0 {
        return a;
    }
    let at = |part: f32| -> f32 {
        let mut left = (all as f32 * part) as i64;
        light.iter().position(|n| {
            left -= *n as i64;
            left < 0
        }).unwrap_or(255) as f32
    };
    let (low, middle, high) = (at(0.01), at(0.5), at(0.99));
    // A picture of nearly one shade is meant to be so.
    if high - low > 24.0 {
        // Most of the way to where they should be.
        let to = |v: f32, best: f32, part: f32| v + (best - v) * part;
        let wish = [to(low, 10.0, 0.8), to(middle, 116.0, if middle < 116.0 { 0.6 } else { 0.2 }), to(high, 244.0, 0.8)];
        let mut least = f32::INFINITY;
        let steps = |from: i32, to: i32| (from..=to).map(|v| v as f32 / 10.0);
        for contrast in steps(0, 10) {
            for brightness in steps(-3, 8) {
                for shadows in steps(0, 8) {
                    for highlights in steps(-4, 6) {
                        let b = Adjust { contrast, brightness, shadows, highlights, ..a };
                        let off = |v: f32, wish: f32| (shade(&b, v) - wish).powi(2);
                        let far = [contrast, brightness, shadows, highlights].map(|v| v * v).iter().sum::<f32>();
                        let cost = 2.0 * off(low, wish[0]) + off(middle, wish[1]) + off(high, wish[2]) + 120.0 * far;
                        if cost < least {
                            least = cost;
                            a = b;
                        }
                    }
                }
            }
        }
    }
    if grey as f32 > all as f32 * 0.08 {
        let [r, g, b] = sums.map(|s| (s as f32 / grey as f32).max(1.0));
        a.warmth = ((b - r) / (0.18 * (b + r)) * 0.5).clamp(-0.35, 0.35);
        let rb = (r + b) / 2.0;
        a.tint = ((g - rb) / (0.12 * g + 0.06 * rb) * 0.5).clamp(-0.25, 0.25);
    }
    // Black and white stays black and white.
    let colour = (colour / all as f64) as f32;
    if colour > 0.04 {
        a.saturation = ((0.42 - colour) * 0.8).clamp(0.0, 0.25);
    }
    for v in [&mut a.brightness, &mut a.contrast, &mut a.saturation, &mut a.warmth, &mut a.tint, &mut a.highlights, &mut a.shadows] {
        *v = (*v * 100.0).round() / 100.0;
        if v.abs() < 0.03 {
            *v = 0.0;
        }
    }
    a
}

/// A picture with a filter (at a strength) and adjustments applied, for
/// filter previews.
pub fn graded(frame: &Frame, filter: Filter, strength: f32, adjust: &Adjust) -> Frame {
    let g = Grade::new(filter, strength, adjust, 7);
    let (w, h) = (frame.width as f32, frame.height as f32);
    let mut out = frame.clone();
    for (i, px) in out.data.chunks_exact_mut(4).enumerate() {
        let raw = [px[0] as u32, px[1] as u32, px[2] as u32];
        let (x, y) = ((i as u32 % frame.width) as f32, (i as u32 / frame.width.max(1)) as f32);
        let c = if g.spatial() { g.apply_at(raw, x, y, w, h) } else { g.apply(raw) };
        px[..3].copy_from_slice(&c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_colour_changes_and_the_others_stay() {
        let with = |k: usize, shift: Shift| {
            let mut a = Adjust::default();
            a.colors[k] = shift;
            Grade::new(Filter::None, 1.0, &a, 0)
        };
        let luma = |c: [u8; 3]| 0.2126 * c[0] as f32 + 0.7152 * c[1] as f32 + 0.0722 * c[2] as f32;
        let spread = |c: [u8; 3]| c.iter().max().unwrap() - c.iter().min().unwrap();
        let (leaf, sky, skin, wall) = ([70u32, 150, 60], [90u32, 140, 220], [220u32, 165, 125], [128u32, 126, 127]);
        let raw = |c: [u32; 3]| c.map(|v| v as u8);
        // Grey leaves; everything else as it was.
        let grey = with(3, Shift { saturation: -1.0, ..Default::default() });
        assert!(spread(grey.apply(leaf)) < 14, "{:?}", grey.apply(leaf));
        assert!((luma(grey.apply(leaf)) - luma(raw(leaf))).abs() < 2.0);
        for c in [sky, skin, wall] {
            assert_eq!(grey.apply(c), raw(c));
        }
        // A darker and stronger sky.
        let blue = with(5, Shift { saturation: 0.6, light: -0.5, ..Default::default() });
        let deep = blue.apply(sky);
        assert!(luma(deep) < luma(raw(sky)) - 20.0 && spread(deep) > spread(raw(sky)), "{deep:?}");
        assert_eq!(blue.apply(skin), raw(skin));
        // Skin turned a little to red, as bright as before.
        let warm = with(1, Shift { hue: -0.5, ..Default::default() }).apply(skin);
        assert!(warm[0] as i32 - warm[1] as i32 > 220 - 165 && (luma(warm) - luma(raw(skin))).abs() < 2.0, "{warm:?}");
        // The strongest settings stay within what can be shown, all around.
        for k in 0..8 {
            for (hue, saturation, light) in [(1.0, 1.0, 1.0), (-1.0, 1.0, -1.0), (0.0, 1.0, 0.0)] {
                let g = with(k, Shift { hue, saturation, light });
                for c in [[255, 0, 0], [255, 128, 0], [255, 255, 0], [0, 255, 0], [0, 255, 255], [0, 0, 255], [128, 0, 255], [255, 0, 255], [250, 240, 238], [3, 0, 2]] {
                    let _ = g.apply(c);
                }
                assert_eq!(g.apply(wall), g.apply(wall));
                let near = g.apply(wall);
                assert!((0..3).all(|i| (near[i] as i32 - wall[i] as i32).abs() <= 2), "greys take on colour: {near:?}");
            }
        }
        // Neighbouring hues do not jump apart.
        let g = with(3, Shift { hue: 1.0, saturation: 1.0, light: 0.5 });
        let mut last = g.apply([200, 60, 60]);
        for (from, to) in [([200, 60, 60], [200, 200, 60]), ([200, 200, 60], [60, 200, 60]), ([60, 200, 60], [60, 200, 200]), ([60, 200, 200], [60, 60, 200])] {
            for s in 0..=140i32 {
                let c = [0, 1, 2].map(|i: usize| (from[i] + (to[i] - from[i]) * s / 140) as u32);
                let now = g.apply(c);
                assert!((0..3).all(|i| (now[i] as i32 - last[i] as i32).abs() <= 9), "{c:?}: {last:?} then {now:?}");
                last = now;
            }
        }
    }

    /// A picture with all shades from `low` to `high`, coloured by `gain`.
    fn ramp(low: f32, high: f32, gain: [f32; 3]) -> Frame {
        let mut f = Frame::new(64, 64);
        for (i, px) in f.data.chunks_exact_mut(4).enumerate() {
            let v = low + (high - low) * (i % 64) as f32 / 63.0;
            (0..3).for_each(|c| px[c] = (v * gain[c]).clamp(0.0, 255.0) as u8);
        }
        f
    }

    fn mean(f: &Frame) -> [f32; 3] {
        [0, 1, 2].map(|c| f.data.chunks_exact(4).map(|p| p[c] as f32).sum::<f32>() / (f.width * f.height) as f32)
    }

    #[test]
    fn auto_mends_what_is_wrong_and_nothing_else() {
        // Fine already.
        let a = auto(&[ramp(4.0, 251.0, [1.0; 3])]);
        assert!(a.contrast.abs() < 0.15 && a.brightness.abs() < 0.15 && a.warmth == 0.0 && a.saturation == 0.0, "{a:?}");
        // Too dark, and flat.
        let dark = ramp(10.0, 90.0, [1.0; 3]);
        let a = auto(std::slice::from_ref(&dark));
        let better = graded(&dark, Filter::None, 1.0, &a);
        assert!(better.pixel(0, 0)[1] < 25, "black stays black: {a:?}");
        assert!(mean(&better)[1] > 80.0, "{a:?} {:?}", mean(&better));
        // Bluish.
        let blue = ramp(4.0, 235.0, [0.92, 1.0, 1.08]);
        let a = auto(std::slice::from_ref(&blue));
        let [r0, _, b0] = mean(&blue);
        let [r, _, b] = mean(&graded(&blue, Filter::None, 1.0, &a));
        assert!(a.warmth > 0.1 && b - r < (b0 - r0) * 0.8, "{a:?}: {r} {b}");
        let a = Adjust { contrast: 0.4, brightness: 0.2, shadows: 0.5, highlights: -0.3, ..Default::default() };
        let g = Grade::new(Filter::None, 1.0, &a, 0);
        for v in [5u32, 60, 130, 220] {
            assert!((shade(&a, v as f32) - g.apply([v; 3])[0] as f32).abs() < 2.0, "it reckons as the pictures are drawn");
        }
        assert!(auto(&[]).is_identity());
        assert!(auto(&[ramp(120.0, 121.0, [1.0; 3])]).is_identity());
    }

    #[test]
    fn sharpness_works_on_edges_only() {
        let mut f = Frame::new(20, 6);
        for (i, px) in f.data.chunks_exact_mut(4).enumerate() {
            let v = if i % 20 < 10 { 80 } else { 160 };
            px[..3].copy_from_slice(&[v; 3]);
        }
        let s = sharpened(&f, 1.0);
        assert_eq!(s.pixel(4, 3), f.pixel(4, 3));
        assert!(s.pixel(9, 3)[0] < 80 && s.pixel(10, 3)[0] > 160);
        assert_eq!(sharpened(&f, 0.0).data, f.data);
    }

    #[test]
    fn strength_fades_a_filter_in() {
        let none = Adjust::default();
        let grey = [128, 128, 128];
        let red = [200, 40, 40];
        // At strength 0 every filter leaves pictures alone.
        for f in Filter::ALL {
            let g = Grade::new(f, 0.0, &none, 1);
            assert_eq!(g.apply(red), [200, 40, 40], "{f:?}");
            assert!(!g.spatial());
        }
        // Mono takes the colour out, half way at half strength.
        let full = Grade::new(Filter::Mono, 1.0, &none, 1).apply(red);
        assert!(full[0] == full[1] && full[1] == full[2]);
        let half = Grade::new(Filter::Mono, 0.5, &none, 1).apply(red);
        assert!(half[0] > full[0] && half[0] < 200 && half[1] > 40, "{half:?}");
        // Every filter changes something at full strength.
        for f in Filter::ALL.into_iter().skip(1) {
            let g = Grade::new(f, 1.0, &none, 1);
            let changed = g.apply(red) != [200, 40, 40] || g.apply(grey) != [128, 128, 128] || g.spatial();
            assert!(changed, "{f:?} does nothing");
        }
    }

    #[test]
    fn split_toning_vignette_and_grain() {
        let none = Adjust::default();
        // Cinematic: blue-green shadows, orange highlights.
        let g = Grade::new(Filter::Cinematic, 1.0, &none, 1);
        let dark = g.apply([30, 30, 30]);
        let bright = g.apply([220, 220, 220]);
        assert!(dark[2] > dark[0], "{dark:?}");
        assert!(bright[0] > bright[2], "{bright:?}");
        // The vignette darkens corners, not the middle.
        let corner = g.apply_at([128, 128, 128], 0.0, 0.0, 100.0, 100.0);
        let middle = g.apply_at([128, 128, 128], 50.0, 50.0, 100.0, 100.0);
        assert!(corner[0] + 20 < middle[0], "{corner:?} {middle:?}");
        // Grain varies from pixel to pixel and from frame to frame.
        let film = Grade::new(Filter::Film, 1.0, &none, 1);
        let a: Vec<[u8; 3]> = (0..8).map(|x| film.apply_at([128; 3], x as f32, 3.0, 100.0, 100.0)).collect();
        assert!(a.windows(2).any(|w| w[0] != w[1]));
        let other = Grade::new(Filter::Film, 1.0, &none, 2);
        let b: Vec<[u8; 3]> = (0..8).map(|x| other.apply_at([128; 3], x as f32, 3.0, 100.0, 100.0)).collect();
        assert_ne!(a, b);
    }

    #[test]
    fn previews_are_graded_copies() {
        let mut f = Frame::new(4, 4);
        f.data.chunks_exact_mut(4).for_each(|p| p.copy_from_slice(&[200, 40, 40, 255]));
        let mono = graded(&f, Filter::Mono, 1.0, &Adjust::default());
        let px = mono.pixel(1, 1);
        assert!(px[0] == px[1] && px[1] == px[2] && px[3] == 255);
        assert_eq!(graded(&f, Filter::None, 1.0, &Adjust::default()), f);
    }
}
