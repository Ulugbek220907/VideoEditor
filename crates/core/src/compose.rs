//! CPU compositor: turns a project and a timeline position into one frame.
//!
//! The same code renders the low resolution preview and the full size export,
//! so what you see while editing is what gets written.

use crate::media::Frame;
use crate::look::Grade;
use crate::model::{Clip, Fit, Project, ShapeItem, TextOverlay, TransitionKind};
use ab_glyph::{Font, FontRef, Glyph, PxScale, ScaleFont};
use rayon::prelude::*;
use std::sync::Arc;

static FONT_BYTES: &[u8] = include_bytes!("../assets/DejaVuSans-Bold.ttf");

/// Supplies the decoded picture of a clip at a source time.
pub trait FrameProvider {
    fn frame(&mut self, clip: &Clip, src_time: f64) -> Option<Arc<Frame>>;
}

pub struct Compositor {
    a: Frame,
    b: Frame,
    font: FontRef<'static>,
}

impl Default for Compositor {
    fn default() -> Self {
        Self::new()
    }
}

impl Compositor {
    pub fn new() -> Self {
        Compositor {
            a: Frame::new(0, 0),
            b: Frame::new(0, 0),
            font: FontRef::try_from_slice(FONT_BYTES).expect("bundled font is valid"),
        }
    }

    /// Renders timeline time `t` into `out` (whose size selects the render
    /// resolution).
    pub fn render(&mut self, project: &Project, t: f64, provider: &mut dyn FrameProvider, out: &mut Frame) {
        let spans = project.layout();
        // Holding the last frame at the very end keeps the preview from
        // going black when the playhead rests on the end of the timeline.
        let t_video = match spans.last() {
            Some(last) if t >= last.end => last.end - 0.5 / project.settings.fps as f64,
            _ => t,
        };
        let src_time = |i: usize| {
            let c = &project.clips[i];
            (c.start + (t_video - spans[i].start) * c.speed).clamp(c.start, c.end)
        };
        // Film grain moves 24 times a second.
        let seed = (t * 24.0).max(0.0) as u32;
        match spans.iter().rposition(|s| t_video >= s.start && t_video < s.end) {
            None => clear(out),
            Some(i) => {
                let span = spans[i];
                let in_transition = i > 0 && span.overlap > 0.0 && t_video < span.start + span.overlap;
                if in_transition {
                    let p = ((t_video - span.start) / span.overlap).clamp(0.0, 1.0) as f32;
                    resize(&mut self.a, out.width, out.height);
                    resize(&mut self.b, out.width, out.height);
                    let (prev, cur) = (&project.clips[i - 1], &project.clips[i]);
                    draw_clip(provider.frame(prev, src_time(i - 1)).as_deref(), prev, &mut self.a, seed);
                    draw_clip(provider.frame(cur, src_time(i)).as_deref(), cur, &mut self.b, seed);
                    blend(cur.transition.kind, p, &self.a, &self.b, out);
                } else {
                    let clip = &project.clips[i];
                    draw_clip(provider.frame(clip, src_time(i)).as_deref(), clip, out, seed);
                }
            }
        }
        for overlay in project.overlay_order().into_iter().map(|i| &project.overlays[i]) {
            let clip = &overlay.clip;
            if t >= overlay.start && t < overlay.start + clip.duration() {
                let src_time = (clip.start + (t - overlay.start) * clip.speed).clamp(clip.start, clip.end);
                if let Some(frame) = provider.frame(clip, src_time) {
                    draw_overlay(&frame, clip, out, seed);
                }
            }
        }
        // Filters on the timeline colour the picture so far (main track and
        // layers), not the shapes and texts drawn over it.
        for f in &project.filters {
            if t >= f.start && t < f.start + f.duration && !f.is_neutral() {
                crate::look::grade_frame(out, f.filter, f.strength, &f.adjust, seed);
            }
        }
        for shape in &project.shapes {
            if t >= shape.start && t < shape.start + shape.duration {
                draw_shape(shape, out);
            }
        }
        for text in &project.texts {
            if t >= text.start && t < text.start + text.duration {
                self.draw_text(text, out);
            }
        }
    }

    /// Pixel rectangle `[x0, y0, x1, y1]` a text overlay covers in a frame of
    /// the given size (including its background padding).
    pub fn text_bounds(&self, text: &TextOverlay, width: u32, height: u32) -> [f32; 4] {
        let l = self.layout_text(text, width, height);
        [l.x0 - l.pad, l.y0 - l.pad, l.x0 + l.w + l.pad, l.y0 + l.h + l.pad]
    }

    fn layout_text(&self, text: &TextOverlay, width: u32, height: u32) -> TextLayout {
        let px = (text.size * height as f32).max(4.0);
        let font = self.font.as_scaled(PxScale::from(px));
        let line_h = font.height() + font.line_gap();
        let mut lines = Vec::new();
        let mut max_w = 0f32;
        for line in text.text.split('\n') {
            let mut w = 0f32;
            let mut prev = None;
            for ch in line.chars() {
                let id = font.glyph_id(ch);
                if let Some(p) = prev {
                    w += font.kern(p, id);
                }
                w += font.h_advance(id);
                prev = Some(id);
            }
            max_w = max_w.max(w);
            lines.push((line.to_owned(), w));
        }
        let h = line_h * lines.len() as f32;
        TextLayout {
            px,
            line_h,
            ascent: font.ascent(),
            lines,
            w: max_w,
            h,
            x0: text.x * width as f32 - max_w / 2.0,
            y0: text.y * height as f32 - h / 2.0,
            pad: px * 0.3,
        }
    }

    fn draw_text(&self, text: &TextOverlay, out: &mut Frame) {
        let l = self.layout_text(text, out.width, out.height);
        if text.background {
            fill_rect(out, l.x0 - l.pad, l.y0 - l.pad, l.x0 + l.w + l.pad, l.y0 + l.h + l.pad, [0, 0, 0], 0.55);
        }
        let font = self.font.as_scaled(PxScale::from(l.px));
        let shadow = (l.px * 0.05).max(1.0);
        // Two passes: a dark offset copy for legibility, then the text.
        for (dx, dy, color, alpha) in [(shadow, shadow, [0, 0, 0], 0.6), (0.0, 0.0, text.color, 1.0)] {
            for (n, (line, w)) in l.lines.iter().enumerate() {
                let mut x = l.x0 + (l.w - w) / 2.0 + dx;
                let y = l.y0 + l.line_h * n as f32 + l.ascent + dy;
                let mut prev = None;
                for ch in line.chars() {
                    let id = font.glyph_id(ch);
                    if let Some(p) = prev {
                        x += font.kern(p, id);
                    }
                    let glyph: Glyph = id.with_scale_and_position(l.px, ab_glyph::point(x, y));
                    x += font.h_advance(id);
                    prev = Some(id);
                    if let Some(outline) = self.font.outline_glyph(glyph) {
                        let b = outline.px_bounds();
                        outline.draw(|gx, gy, cov| {
                            let px = b.min.x as i32 + gx as i32;
                            let py = b.min.y as i32 + gy as i32;
                            blend_pixel(out, px, py, color, cov.min(1.0) * alpha);
                        });
                    }
                }
            }
        }
    }
}

struct TextLayout {
    px: f32,
    line_h: f32,
    ascent: f32,
    lines: Vec<(String, f32)>,
    w: f32,
    h: f32,
    x0: f32,
    y0: f32,
    pad: f32,
}

fn resize(f: &mut Frame, w: u32, h: u32) {
    if f.width != w || f.height != h {
        *f = Frame::new(w, h);
    }
}

fn clear(f: &mut Frame) {
    f.data.par_chunks_exact_mut(4).for_each(|p| p.copy_from_slice(&[0, 0, 0, 255]));
}

fn blend_pixel(out: &mut Frame, x: i32, y: i32, color: [u8; 3], alpha: f32) {
    if x < 0 || y < 0 || x >= out.width as i32 || y >= out.height as i32 || alpha <= 0.0 {
        return;
    }
    let i = (y as usize * out.width as usize + x as usize) * 4;
    let a = (alpha * 256.0) as u32;
    for c in 0..3 {
        let d = out.data[i + c] as u32;
        out.data[i + c] = ((d * (256 - a) + color[c] as u32 * a) >> 8) as u8;
    }
}

fn fill_rect(out: &mut Frame, x0: f32, y0: f32, x1: f32, y1: f32, color: [u8; 3], alpha: f32) {
    let (x0, x1) = (x0.round().max(0.0) as i32, (x1.round() as i32).min(out.width as i32));
    let (y0, y1) = (y0.round().max(0.0) as i32, (y1.round() as i32).min(out.height as i32));
    for y in y0..y1 {
        for x in x0..x1 {
            blend_pixel(out, x, y, color, alpha);
        }
    }
}

/// Where a clip's picture lands in a frame: centre, scale (frame pixels per
/// source pixel) and rotation.
struct Placement {
    cx: f32,
    cy: f32,
    scale: f32,
    cos: f32,
    sin: f32,
}

fn placement(clip: &Clip, src_w: f32, src_h: f32, w: f32, h: f32) -> Placement {
    let (fit, fill) = ((w / src_w).min(h / src_h), (w / src_w).max(h / src_h));
    let base = if clip.fit == Fit::Fill { fill } else { fit };
    let t = &clip.xform;
    let (sin, cos) = t.rotation.to_radians().sin_cos();
    Placement { cx: w * (0.5 + t.x), cy: h * (0.5 + t.y), scale: base * t.scale.max(0.01), cos, sin }
}

/// Corners of a clip's picture (top-left, top-right, bottom-right,
/// bottom-left of the source) in a frame of the given size.
pub fn clip_quad(clip: &Clip, width: f32, height: f32) -> [[f32; 2]; 4] {
    let (sw, sh) = (clip.src_width.max(1) as f32, clip.src_height.max(1) as f32);
    let p = placement(clip, sw, sh, width, height);
    let (hw, hh) = (sw * p.scale / 2.0, sh * p.scale / 2.0);
    [(-hw, -hh), (hw, -hh), (hw, hh), (-hw, hh)].map(|(x, y)| [p.cx + x * p.cos - y * p.sin, p.cy + x * p.sin + y * p.cos])
}

/// Whether a clip's picture covers the whole frame, leaving no empty
/// (black) edges.
pub fn covers_frame(clip: &Clip, width: f32, height: f32) -> bool {
    let q = clip_quad(clip, width, height);
    // The picture is convex: every frame corner must be on the inner side of
    // all four of its edges (with half a pixel of slack).
    let side = |a: [f32; 2], b: [f32; 2], p: [f32; 2]| {
        let (ex, ey) = (b[0] - a[0], b[1] - a[1]);
        (ex * (p[1] - a[1]) - ey * (p[0] - a[0])) / ex.hypot(ey).max(1e-6)
    };
    [[0.0, 0.0], [width, 0.0], [width, height], [0.0, height]].iter().all(|p| {
        let d: Vec<f32> = (0..4).map(|i| side(q[i], q[(i + 1) % 4], *p)).collect();
        d.iter().all(|v| *v >= -0.5) || d.iter().all(|v| *v <= 0.5)
    })
}

/// The size ([`crate::model::Transform::scale`]) at which a clip, centred and
/// turned as it is, just covers the frame.
pub fn cover_scale(clip: &Clip, width: f32, height: f32) -> f32 {
    let (sw, sh) = (clip.src_width.max(1) as f32, clip.src_height.max(1) as f32);
    let unit = Clip { xform: crate::model::Transform { scale: 1.0, ..clip.xform }, ..clip.clone() };
    let p = placement(&unit, sw, sh, width, height);
    let (pw, ph) = (sw * p.scale, sh * p.scale);
    let (c, s) = (p.cos.abs(), p.sin.abs());
    // The frame, turned into the picture's axes, must fit inside it.
    ((width * c + height * s) / pw).max((width * s + height * c) / ph)
}

/// Precomputed bilinear taps for one axis: `(index0, index1, weight1 0..=256)`
/// for every destination coordinate in `range`.
struct Axis {
    range: std::ops::Range<usize>,
    taps: Vec<(u32, u32, u32)>,
}

fn axis(dst_len: u32, src_len: u32, scale: f64) -> Axis {
    let size = src_len as f64 * scale;
    let origin = (dst_len as f64 - size) / 2.0;
    let lo = origin.round().clamp(0.0, dst_len as f64) as usize;
    let hi = (origin + size).round().clamp(0.0, dst_len as f64) as usize;
    let max = src_len.saturating_sub(1) as f64;
    let taps = (lo..hi)
        .map(|d| {
            let s = ((d as f64 + 0.5 - origin) / scale - 0.5).clamp(0.0, max);
            let i0 = s.floor();
            (i0 as u32, (i0 + 1.0).min(max) as u32, ((s - i0) * 256.0) as u32)
        })
        .collect();
    Axis { range: lo..hi, taps }
}

#[inline]
fn sample(src: &[u8], stride: usize, x: (u32, u32, u32), y: (u32, u32, u32)) -> [u32; 3] {
    let r0 = y.0 as usize * stride;
    let r1 = y.1 as usize * stride;
    let (a, b) = (x.0 as usize * 4, x.1 as usize * 4);
    let (fx, fy) = (x.2, y.2);
    let mut out = [0u32; 3];
    for c in 0..3 {
        let top = src[r0 + a + c] as u32 * (256 - fx) + src[r0 + b + c] as u32 * fx;
        let bot = src[r1 + a + c] as u32 * (256 - fx) + src[r1 + b + c] as u32 * fx;
        out[c] = (top * (256 - fy) + bot * fy) >> 16;
    }
    out
}

/// A tiny, heavily blurred, darkened copy of a frame for [`Fit::Blur`].
fn blurred(src: &Frame) -> Frame {
    let long = src.width.max(src.height) as f32;
    let k = (long / 40.0).max(1.0);
    let w = ((src.width as f32 / k).round() as u32).max(2);
    let h = ((src.height as f32 / k).round() as u32).max(2);
    let mut small = vec![[0u32; 3]; (w * h) as usize];
    // Box-average downscale.
    for y in 0..h {
        let (y0, y1) = (y * src.height / h, ((y + 1) * src.height / h).max(y * src.height / h + 1));
        for x in 0..w {
            let (x0, x1) = (x * src.width / w, ((x + 1) * src.width / w).max(x * src.width / w + 1));
            let mut acc = [0u32; 3];
            // Sampling a sparse grid is plenty for something this blurry.
            let (sy, sx) = (((y1 - y0) / 4).max(1), ((x1 - x0) / 4).max(1));
            let mut n = 0;
            for yy in (y0..y1).step_by(sy as usize) {
                for xx in (x0..x1).step_by(sx as usize) {
                    let p = src.pixel(xx, yy);
                    for c in 0..3 {
                        acc[c] += p[c] as u32;
                    }
                    n += 1;
                }
            }
            small[(y * w + x) as usize] = acc.map(|v| v / n);
        }
    }
    // Two 3x3 box blur passes.
    for _ in 0..2 {
        let prev = small.clone();
        for y in 0..h as i32 {
            for x in 0..w as i32 {
                let mut acc = [0u32; 3];
                let mut n = 0;
                for dy in -1..=1 {
                    for dx in -1..=1 {
                        let (xx, yy) = (x + dx, y + dy);
                        if xx >= 0 && yy >= 0 && xx < w as i32 && yy < h as i32 {
                            let p = prev[(yy * w as i32 + xx) as usize];
                            for c in 0..3 {
                                acc[c] += p[c];
                            }
                            n += 1;
                        }
                    }
                }
                small[(y * w as i32 + x) as usize] = acc.map(|v| v / n);
            }
        }
    }
    let mut out = Frame::new(w, h);
    for (p, s) in out.data.chunks_exact_mut(4).zip(&small) {
        for c in 0..3 {
            p[c] = (s[c] * 6 / 10) as u8;
        }
    }
    out
}

/// How a clip's picture is painted at each of its pixels: the colour
/// treatment, plus opacity, background removal and the mask.
struct Paint<'a> {
    grade: Grade,
    /// 0..=256.
    opacity: u32,
    key: Option<&'a crate::model::ChromaKey>,
    mask: Option<&'a crate::model::Mask>,
    /// Size of the source picture, for the mask and the vignette.
    sw: f32,
    sh: f32,
}

impl<'a> Paint<'a> {
    fn new(clip: &'a Clip, src: &Frame, seed: u32) -> Self {
        Paint {
            grade: Grade::new(clip.filter, clip.filter_strength, &clip.adjust, seed),
            opacity: (clip.opacity.clamp(0.0, 1.0) * 256.0) as u32,
            key: clip.key.as_ref(),
            mask: clip.mask.as_ref(),
            sw: src.width as f32,
            sh: src.height as f32,
        }
    }

    /// Colour of the source pixel `raw` found at source position `(sx, sy)`
    /// (pixel centres at whole numbers), and how much of it shows (0..=256).
    #[inline]
    fn pixel(&self, raw: [u32; 3], sx: f32, sy: f32) -> ([u8; 3], u32) {
        let c = if self.grade.spatial() { self.grade.apply_at(raw, sx, sy, self.sw, self.sh) } else { self.grade.apply(raw) };
        let mut a = self.opacity;
        if let Some(key) = self.key {
            a = (a * key_alpha(key, raw)) >> 8;
        }
        if let Some(mask) = self.mask {
            if a > 0 {
                a = (a as f32 * mask.coverage(sx + 0.5, sy + 0.5, self.sw, self.sh)) as u32;
            }
        }
        (c, a)
    }

    /// The opacity alone (for the blurred background).
    #[inline]
    fn fade(&self, p: [u8; 3]) -> [u8; 3] {
        if self.opacity >= 256 {
            p
        } else {
            p.map(|c| ((c as u32 * self.opacity) >> 8) as u8)
        }
    }
}

/// `c` shown at `a` (0..=256) over black.
#[inline]
fn over_black(c: [u8; 3], a: u32) -> [u8; 3] {
    if a >= 256 {
        c
    } else {
        c.map(|v| ((v as u32 * a) >> 8) as u8)
    }
}

/// Draws a clip's picture into `dst` with its fit mode, colour treatment,
/// opacity, background removal and mask; the main track has only black
/// behind it.
fn draw_clip(src: Option<&Frame>, clip: &Clip, dst: &mut Frame, seed: u32) {
    let Some(src) = src.filter(|s| s.width > 0 && s.height > 0) else {
        clear(dst);
        return;
    };
    if !clip.xform.is_identity() {
        return draw_clip_transformed(src, clip, dst, seed);
    }
    let (w, h) = (dst.width, dst.height);
    let fit = (w as f64 / src.width as f64).min(h as f64 / src.height as f64);
    let fill = (w as f64 / src.width as f64).max(h as f64 / src.height as f64);
    let scale = if clip.fit == Fit::Fill { fill } else { fit };
    let xs = axis(w, src.width, scale);
    let ys = axis(h, src.height, scale);
    let covers = xs.range.len() == w as usize && ys.range.len() == h as usize;

    // A masked picture shows black around it, not its blurred copy.
    let bg = (clip.fit == Fit::Blur && !covers && clip.mask.is_none()).then(|| blurred(src));
    let bg_axes = bg.as_ref().map(|b| {
        let s = (w as f64 / b.width as f64).max(h as f64 / b.height as f64);
        (axis(w, b.width, s), axis(h, b.height, s))
    });

    let look = Paint::new(clip, src, seed);
    let stride = src.width as usize * 4;
    dst.data.par_chunks_exact_mut(w as usize * 4).enumerate().for_each(|(y, row)| {
        let in_y = ys.range.contains(&y);
        // Background for the whole row first (only where the clip is absent).
        if !covers {
            match (&bg, &bg_axes) {
                (Some(bg), Some((bx, by))) => {
                    let ty = by.taps[y - by.range.start];
                    let bstride = bg.width as usize * 4;
                    for (x, px) in row.chunks_exact_mut(4).enumerate() {
                        if in_y && xs.range.contains(&x) {
                            continue;
                        }
                        let p = sample(&bg.data, bstride, bx.taps[x - bx.range.start], ty);
                        let p = look.fade(look.grade.apply(p));
                        px.copy_from_slice(&[p[0], p[1], p[2], 255]);
                    }
                }
                _ => {
                    for (x, px) in row.chunks_exact_mut(4).enumerate() {
                        if !(in_y && xs.range.contains(&x)) {
                            px.copy_from_slice(&[0, 0, 0, 255]);
                        }
                    }
                }
            }
        }
        if in_y {
            let ty = ys.taps[y - ys.range.start];
            let sy = ty.0 as f32 + ty.2 as f32 / 256.0;
            let out = &mut row[xs.range.start * 4..xs.range.end * 4];
            for (px, tx) in out.chunks_exact_mut(4).zip(&xs.taps) {
                let raw = sample(&src.data, stride, *tx, ty);
                let (c, a) = look.pixel(raw, tx.0 as f32 + tx.2 as f32 / 256.0, sy);
                let p = over_black(c, a);
                px.copy_from_slice(&[p[0], p[1], p[2], 255]);
            }
        }
    });
}

/// The general path for a moved, scaled, rotated or mirrored clip: every
/// output pixel is mapped back into the source picture.
fn draw_clip_transformed(src: &Frame, clip: &Clip, dst: &mut Frame, seed: u32) {
    let (w, h) = (dst.width, dst.height);
    let (sw, sh) = (src.width as f32, src.height as f32);
    let p = placement(clip, sw, sh, w as f32, h as f32);
    let inv = 1.0 / p.scale;
    let mirror = if clip.xform.mirror { -1.0 } else { 1.0 };
    let (max_x, max_y) = (sw - 1.0, sh - 1.0);

    let bg = (clip.fit == Fit::Blur && clip.mask.is_none()).then(|| blurred(src));
    let bg_axes = bg.as_ref().map(|b| {
        let s = (w as f64 / b.width as f64).max(h as f64 / b.height as f64);
        (axis(w, b.width, s), axis(h, b.height, s))
    });
    let look = Paint::new(clip, src, seed);
    let stride = src.width as usize * 4;
    dst.data.par_chunks_exact_mut(w as usize * 4).enumerate().for_each(|(y, row)| {
        let dy = y as f32 + 0.5 - p.cy;
        for (x, px) in row.chunks_exact_mut(4).enumerate() {
            let dx = x as f32 + 0.5 - p.cx;
            let sx = (dx * p.cos + dy * p.sin) * inv * mirror + sw / 2.0 - 0.5;
            let sy = (dy * p.cos - dx * p.sin) * inv + sh / 2.0 - 0.5;
            let rgb = if sx > -0.5 && sx < max_x + 0.5 && sy > -0.5 && sy < max_y + 0.5 {
                let (sx, sy) = (sx.clamp(0.0, max_x), sy.clamp(0.0, max_y));
                let (x0, y0) = (sx.floor(), sy.floor());
                let tx = (x0 as u32, (x0 + 1.0).min(max_x) as u32, ((sx - x0) * 256.0) as u32);
                let ty = (y0 as u32, (y0 + 1.0).min(max_y) as u32, ((sy - y0) * 256.0) as u32);
                let raw = sample(&src.data, stride, tx, ty);
                let (c, a) = look.pixel(raw, sx, sy);
                over_black(c, a)
            } else if let (Some(bg), Some((bx, by))) = (&bg, &bg_axes) {
                let t = sample(&bg.data, bg.width as usize * 4, bx.taps[x - bx.range.start], by.taps[y - by.range.start]);
                look.fade(look.grade.apply(t))
            } else {
                [0, 0, 0]
            };
            px.copy_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
        }
    });
}

/// How visible a pixel is after background removal, 0..=256.
#[inline]
fn key_alpha(key: &crate::model::ChromaKey, p: [u32; 3]) -> u32 {
    let d: f32 = (0..3).map(|i| (p[i] as f32 - key.color[i] as f32).powi(2)).sum::<f32>().sqrt() / 441.7;
    // A short ramp past the tolerance keeps edges from looking cut out.
    (((d - key.tolerance) / 0.08).clamp(0.0, 1.0) * 256.0) as u32
}

/// Blends an overlay's picture over what is already in `dst`.
fn draw_overlay(src: &Frame, clip: &Clip, dst: &mut Frame, seed: u32) {
    if src.width == 0 || src.height == 0 {
        return;
    }
    let (w, h) = (dst.width, dst.height);
    let (sw, sh) = (src.width as f32, src.height as f32);
    let p = placement(clip, sw, sh, w as f32, h as f32);
    let inv = 1.0 / p.scale;
    let mirror = if clip.xform.mirror { -1.0 } else { 1.0 };
    let (max_x, max_y) = (sw - 1.0, sh - 1.0);
    let look = Paint::new(clip, src, seed);
    let stride = src.width as usize * 4;
    // Only the rows the picture can reach need any work.
    let reach = (sw.hypot(sh) * p.scale / 2.0).ceil();
    let (y0, y1) = ((p.cy - reach).floor().max(0.0) as usize, ((p.cy + reach).ceil().max(0.0) as usize).min(h as usize));
    let (x0, x1) = ((p.cx - reach).floor().max(0.0) as usize, ((p.cx + reach).ceil().max(0.0) as usize).min(w as usize));
    if y0 >= y1 || x0 >= x1 {
        return;
    }
    dst.data.par_chunks_exact_mut(w as usize * 4).enumerate().skip(y0).take(y1 - y0).for_each(|(y, row)| {
        let dy = y as f32 + 0.5 - p.cy;
        for (x, px) in row.chunks_exact_mut(4).enumerate().skip(x0).take(x1 - x0) {
            let dx = x as f32 + 0.5 - p.cx;
            let sx = (dx * p.cos + dy * p.sin) * inv * mirror + sw / 2.0 - 0.5;
            let sy = (dy * p.cos - dx * p.sin) * inv + sh / 2.0 - 0.5;
            if !(sx > -0.5 && sx < max_x + 0.5 && sy > -0.5 && sy < max_y + 0.5) {
                continue;
            }
            let (sx, sy) = (sx.clamp(0.0, max_x), sy.clamp(0.0, max_y));
            let (fx, fy) = (sx.floor(), sy.floor());
            let tx = (fx as u32, (fx + 1.0).min(max_x) as u32, ((sx - fx) * 256.0) as u32);
            let ty = (fy as u32, (fy + 1.0).min(max_y) as u32, ((sy - fy) * 256.0) as u32);
            let raw = sample(&src.data, stride, tx, ty);
            let (c, a) = look.pixel(raw, sx, sy);
            // Transparent parts of PNG logos stay transparent.
            let i = fy as usize * stride + fx as usize * 4 + 3;
            let a = a * src.data[i] as u32 / 255;
            if a == 0 {
                continue;
            }
            for k in 0..3 {
                px[k] = ((px[k] as u32 * (256 - a) + c[k] as u32 * a) >> 8) as u8;
            }
        }
    });
}

/// Corners of a shape (top-left, top-right, bottom-right, bottom-left of
/// its own box) in a frame of the given size.
pub fn shape_quad(s: &ShapeItem, width: f32, height: f32) -> [[f32; 2]; 4] {
    let (cx, cy) = (s.x * width, s.y * height);
    let (hw, hh) = (s.w * height / 2.0, s.h * height / 2.0);
    let (sin, cos) = s.rotation.to_radians().sin_cos();
    [(-hw, -hh), (hw, -hh), (hw, hh), (-hw, hh)].map(|(x, y)| [cx + x * cos - y * sin, cy + x * sin + y * cos])
}

/// Draws a shape layer over `dst`.
fn draw_shape(s: &ShapeItem, dst: &mut Frame) {
    let (w, h) = (dst.width as f32, dst.height as f32);
    let (cx, cy) = (s.x * w, s.y * h);
    let half = [(s.w * h / 2.0).max(0.5), (s.h * h / 2.0).max(0.5)];
    let stroke = (s.stroke * h).max(0.0);
    let line = s.kind == crate::model::ShapeKind::Line;
    let opacity = s.opacity.clamp(0.0, 1.0);
    if opacity <= 0.0 || (!s.filled && stroke <= 0.0 && !line) {
        return;
    }
    let (sin, cos) = s.rotation.to_radians().sin_cos();
    let reach = half[0].hypot(half[1]) + stroke + 2.0;
    let (y0, y1) = ((cy - reach).floor().max(0.0) as usize, ((cy + reach).ceil().max(0.0) as usize).min(dst.height as usize));
    let (x0, x1) = ((cx - reach).floor().max(0.0) as usize, ((cx + reach).ceil().max(0.0) as usize).min(dst.width as usize));
    if y0 >= y1 || x0 >= x1 {
        return;
    }
    let width = dst.width as usize;
    dst.data.par_chunks_exact_mut(width * 4).enumerate().skip(y0).take(y1 - y0).for_each(|(y, row)| {
        for (x, px) in row.chunks_exact_mut(4).enumerate().skip(x0).take(x1 - x0) {
            let p = crate::sdf::unrotate([x as f32 + 0.5 - cx, y as f32 + 0.5 - cy], sin, cos);
            let d = s.kind.distance(p, half, stroke);
            // A line is all outline: it is drawn in the outline colour.
            let (fill, edge) = if line {
                (crate::sdf::coverage(d, 1.0), 0.0)
            } else {
                let fill = if s.filled { crate::sdf::coverage(d, 1.0) } else { 0.0 };
                let edge = if stroke > 0.0 { crate::sdf::coverage(d.abs() - stroke / 2.0, 1.0) } else { 0.0 };
                (fill, edge)
            };
            let fill_color = if line { s.stroke_color } else { s.fill };
            for (cov, color) in [(fill, fill_color), (edge, s.stroke_color)] {
                let a = (cov * opacity * 256.0) as u32;
                if a == 0 {
                    continue;
                }
                for k in 0..3 {
                    px[k] = ((px[k] as u32 * (256 - a) + color[k] as u32 * a) >> 8) as u8;
                }
            }
        }
    });
}

/// Combines the outgoing picture `a` and incoming picture `b` at transition
/// progress `p` (0 = all `a`, 1 = all `b`).
fn blend(kind: TransitionKind, p: f32, a: &Frame, b: &Frame, out: &mut Frame) {
    let w = out.width as usize;
    let row = w * 4;
    let mix = |out: &mut [u8], x: &[u8], y: &[u8], wy: u32| {
        for ((o, x), y) in out.iter_mut().zip(x).zip(y) {
            *o = ((*x as u32 * (256 - wy) + *y as u32 * wy) >> 8) as u8;
        }
    };
    let rows = out
        .data
        .par_chunks_exact_mut(row)
        .zip(a.data.par_chunks_exact(row))
        .zip(b.data.par_chunks_exact(row));
    match kind {
        TransitionKind::None | TransitionKind::CrossFade => {
            let wb = (p * 256.0) as u32;
            rows.for_each(|((o, a), b)| mix(o, a, b, wb));
        }
        TransitionKind::DipToBlack => {
            // First half fades `a` out, second half fades `b` in.
            let (from_b, weight) = if p < 0.5 { (false, 1.0 - p * 2.0) } else { (true, p * 2.0 - 1.0) };
            let wk = (weight * 256.0) as u32;
            rows.for_each(|((o, a), b)| {
                let src = if from_b { b } else { a };
                for (o, s) in o.chunks_exact_mut(4).zip(src.chunks_exact(4)) {
                    for c in 0..3 {
                        o[c] = ((s[c] as u32 * wk) >> 8) as u8;
                    }
                    o[3] = 255;
                }
            });
        }
        TransitionKind::Slide => {
            // `b` pushes `a` out to the left.
            let shift = ((p * w as f32).round() as usize).min(w) * 4;
            rows.for_each(|((o, a), b)| {
                o[..row - shift].copy_from_slice(&a[shift..]);
                o[row - shift..].copy_from_slice(&b[..shift]);
            });
        }
        TransitionKind::Wipe => {
            let edge = ((p * w as f32).round() as usize).min(w) * 4;
            rows.for_each(|((o, a), b)| {
                o[..edge].copy_from_slice(&b[..edge]);
                o[edge..].copy_from_slice(&a[edge..]);
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::*;

    /// Provides a solid colour per clip: clip 0 red, clip 1 blue.
    struct Solid(u32, u32);
    impl FrameProvider for Solid {
        fn frame(&mut self, clip: &Clip, _t: f64) -> Option<Arc<Frame>> {
            let mut f = Frame::new(self.0, self.1);
            let color = if clip.path.to_str() == Some("a") { [255, 0, 0, 255] } else { [0, 0, 255, 255] };
            f.data.chunks_exact_mut(4).for_each(|p| p.copy_from_slice(&color));
            Some(Arc::new(f))
        }
    }

    fn project(o: Orientation) -> Project {
        let info = MediaInfo { duration: 4.0, width: 160, height: 90, has_video: true, has_audio: false };
        let mut p = Project::new("t", Settings::new(Resolution::K1, o));
        p.add_clip("a".into(), ClipKind::Video, &info, None);
        p.add_clip("b".into(), ClipKind::Video, &info, None);
        p
    }

    fn render(p: &Project, t: f64, w: u32, h: u32) -> Frame {
        let mut out = Frame::new(w, h);
        Compositor::new().render(p, t, &mut Solid(160, 90), &mut out);
        out
    }

    #[test]
    fn fit_modes_in_portrait() {
        let mut p = project(Orientation::Portrait);
        // Fit: letterboxed, black at the top, red in the middle.
        let f = render(&p, 1.0, 90, 160);
        assert_eq!(f.pixel(45, 5), [0, 0, 0, 255]);
        assert_eq!(f.pixel(45, 80), [255, 0, 0, 255]);
        // Fill: red everywhere.
        p.clips[0].fit = Fit::Fill;
        let f = render(&p, 1.0, 90, 160);
        assert_eq!(f.pixel(45, 5), [255, 0, 0, 255]);
        // Blur: darkened red in the bars, full red in the middle.
        p.clips[0].fit = Fit::Blur;
        let f = render(&p, 1.0, 90, 160);
        let bar = f.pixel(45, 5);
        assert!(bar[0] > 100 && bar[0] < 200 && bar[1] == 0, "{bar:?}");
        assert_eq!(f.pixel(45, 80), [255, 0, 0, 255]);
    }

    #[test]
    fn transitions() {
        let mut p = project(Orientation::Landscape);
        p.clips[1].transition = Transition { kind: TransitionKind::CrossFade, duration: 1.0 };
        // Overlap spans 3.0..4.0; half way is an even mix.
        let m = render(&p, 3.5, 160, 90).pixel(80, 45);
        assert!((m[0] as i32 - 127).abs() <= 2 && (m[2] as i32 - 127).abs() <= 2, "{m:?}");
        assert_eq!(render(&p, 2.0, 160, 90).pixel(80, 45), [255, 0, 0, 255]);
        assert_eq!(render(&p, 5.0, 160, 90).pixel(80, 45), [0, 0, 255, 255]);

        p.clips[1].transition.kind = TransitionKind::Wipe;
        let f = render(&p, 3.5, 160, 90);
        assert_eq!(f.pixel(10, 45), [0, 0, 255, 255]);
        assert_eq!(f.pixel(150, 45), [255, 0, 0, 255]);

        p.clips[1].transition.kind = TransitionKind::Slide;
        let f = render(&p, 3.25, 160, 90);
        assert_eq!(f.pixel(10, 45), [255, 0, 0, 255]);
        assert_eq!(f.pixel(150, 45), [0, 0, 255, 255]);

        p.clips[1].transition.kind = TransitionKind::DipToBlack;
        assert_eq!(render(&p, 3.5, 160, 90).pixel(80, 45), [0, 0, 0, 255]);
    }

    #[test]
    fn filters_and_text() {
        let mut p = project(Orientation::Landscape);
        p.clips[0].filter = Filter::Mono;
        let m = render(&p, 1.0, 160, 90).pixel(80, 45);
        assert!(m[0] == m[1] && m[1] == m[2], "{m:?}");

        p.clips[0].filter = Filter::None;
        let id = p.add_text("HI", 0.0);
        p.text_mut(id).unwrap().size = 0.5;
        let f = render(&p, 1.0, 160, 90);
        let white = f.data.chunks_exact(4).filter(|px| px[..3] == [255, 255, 255]).count();
        assert!(white > 100, "text pixels: {white}");
        // Outside its time range the text is gone.
        let f = render(&p, 3.5, 160, 90);
        assert!(f.data.chunks_exact(4).all(|px| px[..3] != [255, 255, 255]));

        let b = Compositor::new().text_bounds(&p.texts[0], 160, 90);
        assert!(b[0] < 80.0 && b[2] > 80.0 && b[1] < 45.0 && b[3] > 45.0);
    }

    #[test]
    fn transform_moves_scales_rotates() {
        let mut p = project(Orientation::Landscape);
        // Half size: red in the middle, black outside.
        p.clips[0].xform.scale = 0.5;
        let f = render(&p, 1.0, 160, 90);
        assert_eq!(f.pixel(80, 45), [255, 0, 0, 255]);
        assert_eq!(f.pixel(20, 45), [0, 0, 0, 255]);
        assert_eq!(f.pixel(80, 10), [0, 0, 0, 255]);
        // Moved a quarter frame right: the left part is now empty.
        p.clips[0].xform.x = 0.25;
        let f = render(&p, 1.0, 160, 90);
        assert_eq!(f.pixel(75, 45), [0, 0, 0, 255]);
        assert_eq!(f.pixel(120, 45), [255, 0, 0, 255]);
        // Rotated a quarter turn: the 80x45 picture becomes 45 wide, 80 tall.
        p.clips[0].xform = Transform { rotation: 90.0, scale: 0.5, ..Default::default() };
        let f = render(&p, 1.0, 160, 90);
        assert_eq!(f.pixel(80, 10), [255, 0, 0, 255]);
        assert_eq!(f.pixel(45, 45), [0, 0, 0, 255]);
        let q = clip_quad(&p.clips[0], 160.0, 90.0);
        let xs = q.map(|c| c[0]);
        let width = xs.iter().cloned().fold(f32::MIN, f32::max) - xs.iter().cloned().fold(f32::MAX, f32::min);
        assert!((width - 45.0).abs() < 0.5, "{q:?}");
        // The blurred background still fills the frame behind a small clip.
        p.clips[0].fit = Fit::Blur;
        let bar = render(&p, 1.0, 160, 90).pixel(5, 45);
        assert!(bar[0] > 100 && bar[0] < 200, "{bar:?}");
    }

    #[test]
    fn overlays_stack_with_opacity_and_background_removal() {
        let mut p = project(Orientation::Landscape);
        let info = MediaInfo { duration: 4.0, width: 160, height: 90, has_video: true, has_audio: false };
        // A blue layer ("b") at half size over the red main clip, from 1 s.
        let id = p.add_overlay("b".into(), ClipKind::Video, &info, 1.0);
        assert_eq!(render(&p, 0.5, 160, 90).pixel(80, 45), [255, 0, 0, 255]);
        let f = render(&p, 2.0, 160, 90);
        assert_eq!(f.pixel(80, 45), [0, 0, 255, 255]);
        assert_eq!(f.pixel(10, 10), [255, 0, 0, 255]);
        // Half transparent: a mix of both.
        p.any_clip_mut(id).unwrap().opacity = 0.5;
        let m = render(&p, 2.0, 160, 90).pixel(80, 45);
        assert!((m[0] as i32 - 127).abs() <= 2 && (m[2] as i32 - 127).abs() <= 2, "{m:?}");
        // Removing blue makes the layer vanish; removing green leaves it.
        let c = p.any_clip_mut(id).unwrap();
        c.opacity = 1.0;
        c.key = Some(ChromaKey { color: [0, 0, 255], tolerance: 0.2 });
        assert_eq!(render(&p, 2.0, 160, 90).pixel(80, 45), [255, 0, 0, 255]);
        p.any_clip_mut(id).unwrap().key = Some(ChromaKey { color: [0, 255, 0], tolerance: 0.2 });
        assert_eq!(render(&p, 2.0, 160, 90).pixel(80, 45), [0, 0, 255, 255]);
        // A second layer on top wins where they overlap.
        let top = p.add_overlay("a".into(), ClipKind::Video, &info, 1.0);
        p.any_clip_mut(top).unwrap().xform.scale = 0.25;
        let f = render(&p, 2.0, 160, 90);
        assert_eq!(f.pixel(80, 45), [255, 0, 0, 255]);
        assert_eq!(f.pixel(50, 45), [0, 0, 255, 255]);
    }

    #[test]
    fn main_track_opacity_and_background_removal_show_black() {
        let mut p = project(Orientation::Landscape);
        let full = render(&p, 1.0, 160, 90).pixel(80, 45);
        assert_eq!(full, [255, 0, 0, 255]);
        p.clips[0].opacity = 0.5;
        let half = render(&p, 1.0, 160, 90).pixel(80, 45);
        assert!((half[0] as i32 - 127).abs() <= 2 && half[1] == 0, "{half:?}");
        // Also when moved (the general drawing path).
        p.clips[0].xform.x = 0.01;
        let moved = render(&p, 1.0, 160, 90).pixel(80, 45);
        assert!((moved[0] as i32 - 127).abs() <= 2, "{moved:?}");
        p.clips[0].opacity = 1.0;
        p.clips[0].key = Some(ChromaKey { color: [255, 0, 0], tolerance: 0.2 });
        assert_eq!(render(&p, 1.0, 160, 90).pixel(80, 45), [0, 0, 0, 255]);
    }

    #[test]
    fn colour_grading() {
        let mut p = project(Orientation::Landscape);
        let base = render(&p, 1.0, 160, 90).pixel(80, 45);
        assert_eq!(base, [255, 0, 0, 255]);
        p.clips[0].adjust.saturation = -1.0;
        let g = render(&p, 1.0, 160, 90).pixel(80, 45);
        assert!(g[0] == g[1] && g[1] == g[2], "{g:?}");
        p.clips[0].adjust = Adjust { brightness: -0.5, ..Default::default() };
        assert!(render(&p, 1.0, 160, 90).pixel(80, 45)[0] < 235);
        p.clips[0].adjust = Adjust { warmth: -1.0, ..Default::default() };
        assert!(render(&p, 1.0, 160, 90).pixel(80, 45)[0] < 235);
        // Shadows lift dark tones, highlights leave them almost alone.
        let dark = Grade::new(Filter::None, 1.0, &Adjust { shadows: 1.0, ..Default::default() }, 0).apply([60, 60, 60]);
        assert!(dark[0] > 80, "{dark:?}");
        let same = Grade::new(Filter::None, 1.0, &Adjust { highlights: 1.0, ..Default::default() }, 0).apply([20, 20, 20]);
        assert!(same[0] < 24, "{same:?}");
        let id = Grade::new(Filter::None, 1.0, &Adjust::default(), 0);
        assert!(id.matrix.is_none() && id.curve.is_none());
    }

    #[test]
    fn coverage_and_cover_scale() {
        // A 16:9 clip in a 16:9 frame covers it until it is moved or shrunk.
        let mut p = project(Orientation::Landscape);
        let clip = &mut p.clips[0];
        assert!(covers_frame(clip, 1920.0, 1080.0));
        clip.xform.x = 0.1;
        assert!(!covers_frame(clip, 1920.0, 1080.0));
        clip.xform = Transform { scale: 0.9, ..Default::default() };
        assert!(!covers_frame(clip, 1920.0, 1080.0));
        assert!((cover_scale(clip, 1920.0, 1080.0) - 1.0).abs() < 1e-4);
        // Turned a little, it must grow to cover the corners again.
        clip.xform = Transform { rotation: 10.0, ..Default::default() };
        assert!(!covers_frame(clip, 1920.0, 1080.0));
        let s = cover_scale(clip, 1920.0, 1080.0);
        assert!(s > 1.1, "{s}");
        clip.xform.scale = s;
        assert!(covers_frame(clip, 1920.0, 1080.0));
        clip.xform.scale = s * 0.98;
        assert!(!covers_frame(clip, 1920.0, 1080.0));
        // A landscape clip fitted into a portrait frame needs about 3.2x.
        let q = project(Orientation::Portrait);
        assert!(!covers_frame(&q.clips[0], 1080.0, 1920.0));
        let s = cover_scale(&q.clips[0], 1080.0, 1920.0);
        assert!((s - 1920.0 / 607.5).abs() < 0.01, "{s}");
    }

    #[test]
    fn masks_cut_out_part_of_a_picture() {
        let mut p = project(Orientation::Landscape);
        // A circle in the middle: red there, black in the corners.
        p.clips[0].mask = Some(Mask::new(MaskShape::Circle));
        let f = render(&p, 1.0, 160, 90);
        assert_eq!(f.pixel(80, 45), [255, 0, 0, 255]);
        assert_eq!(f.pixel(3, 3), [0, 0, 0, 255]);
        // Inverted: the other way round.
        p.clips[0].mask.as_mut().unwrap().invert = true;
        let f = render(&p, 1.0, 160, 90);
        assert_eq!(f.pixel(80, 45), [0, 0, 0, 255]);
        assert_eq!(f.pixel(3, 3), [255, 0, 0, 255]);
        // A split mask on a layer: its left half shows the clip below.
        let info = MediaInfo { duration: 4.0, width: 160, height: 90, has_video: true, has_audio: false };
        p.clips[0].mask = None;
        let id = p.add_overlay("b".into(), ClipKind::Video, &info, 0.0);
        let c = p.any_clip_mut(id).unwrap();
        c.xform.scale = 1.0;
        c.mask = Some(Mask { rotation: 90.0, ..Mask::new(MaskShape::Linear) });
        let f = render(&p, 1.0, 160, 90);
        assert_eq!(f.pixel(140, 45), [0, 0, 255, 255], "right half: the layer");
        assert_eq!(f.pixel(20, 45), [255, 0, 0, 255], "left half: the clip below");
        // Feathered edges blend smoothly.
        let c = p.any_clip_mut(id).unwrap();
        c.mask = Some(Mask { rotation: 90.0, feather: 0.5, ..Mask::new(MaskShape::Linear) });
        let mid = render(&p, 1.0, 160, 90).pixel(80, 45);
        assert!(mid[0] > 60 && mid[2] > 60, "{mid:?}");
        // Mask positions follow the picture, not the frame.
        let m = Mask { x: 0.3, ..Mask::new(MaskShape::Circle) };
        assert!(m.coverage(100.0, 45.0, 160.0, 90.0) > 0.99);
        assert!(m.coverage(20.0, 45.0, 160.0, 90.0) < 0.01);
    }

    #[test]
    fn shapes_are_drawn_over_layers_and_under_text() {
        let mut p = project(Orientation::Landscape);
        let id = p.add_shape(ShapeKind::Rectangle, 0.0);
        let s = p.shape_mut(id).unwrap();
        (s.fill, s.w, s.h, s.filled) = ([0, 255, 0], 0.5, 0.5, true);
        let f = render(&p, 1.0, 160, 90);
        assert_eq!(f.pixel(80, 45), [0, 255, 0, 255]);
        assert_eq!(f.pixel(10, 10), [255, 0, 0, 255]);
        // Half see-through.
        p.shape_mut(id).unwrap().opacity = 0.5;
        let m = render(&p, 1.0, 160, 90).pixel(80, 45);
        assert!((m[0] as i32 - 127).abs() <= 3 && (m[1] as i32 - 127).abs() <= 3, "{m:?}");
        // An outline only: hollow in the middle, coloured on the edge.
        let s = p.shape_mut(id).unwrap();
        (s.opacity, s.filled, s.stroke, s.stroke_color) = (1.0, false, 0.05, [255, 255, 255]);
        let f = render(&p, 1.0, 160, 90);
        assert_eq!(f.pixel(80, 45), [255, 0, 0, 255]);
        let edge = f.pixel(80, 45 - 22);
        assert!(edge[1] > 200 && edge[2] > 200, "{edge:?}");
        // Gone after its time.
        assert_eq!(render(&p, 3.5, 160, 90).pixel(80, 23), [255, 0, 0, 255]);
        // The quad matches its size: half the frame's height square.
        let q = shape_quad(p.shape(id).unwrap(), 160.0, 90.0);
        assert!((q[1][0] - q[0][0] - 45.0).abs() < 1e-3 && (q[2][1] - q[1][1] - 45.0).abs() < 1e-3);
        // A circle is round in either frame shape.
        let c = p.add_shape(ShapeKind::Ellipse, 0.0);
        let s = p.shape_mut(c).unwrap();
        (s.filled, s.fill, s.stroke, s.w, s.h, s.x) = (true, [255, 255, 255], 0.0, 0.4, 0.4, 0.25);
        let f = render(&p, 1.0, 160, 90);
        assert_eq!(f.pixel(40, 45), [255, 255, 255, 255]);
        assert_eq!(f.pixel(40 + 16, 45), [255, 255, 255, 255]);
        assert_eq!(f.pixel(40 - 16, 45 - 16), [255, 0, 0, 255], "outside the circle's round edge");
    }

    #[test]
    fn timeline_filters_colour_what_is_under_them() {
        let mut p = project(Orientation::Landscape);
        let id = p.add_filter(Filter::Mono, 1.0);
        let grey = |c: [u8; 4]| c[0] == c[1] && c[1] == c[2];
        // Only during its time.
        assert_eq!(render(&p, 0.5, 160, 90).pixel(80, 45), [255, 0, 0, 255]);
        assert!(grey(render(&p, 2.0, 160, 90).pixel(80, 45)));
        assert_eq!(render(&p, 4.5, 160, 90).pixel(80, 45), [0, 0, 255, 255]);
        // Shapes on top keep their colour.
        let s = p.add_shape(ShapeKind::Rectangle, 0.0);
        let shape = p.shape_mut(s).unwrap();
        (shape.fill, shape.w, shape.h, shape.filled) = ([0, 255, 0], 0.3, 0.3, true);
        let f = render(&p, 2.0, 160, 90);
        assert_eq!(f.pixel(80, 45), [0, 255, 0, 255]);
        assert!(grey(f.pixel(5, 5)));
        // No strength, no change; split halves both apply.
        p.filter_item_mut(id).unwrap().strength = 0.0;
        assert_eq!(render(&p, 2.0, 160, 90).pixel(5, 5), [255, 0, 0, 255]);
        p.filter_item_mut(id).unwrap().strength = 1.0;
        let second = p.split_filter(id, 2.5).unwrap();
        assert!(grey(render(&p, 2.0, 160, 90).pixel(5, 5)) && grey(render(&p, 3.0, 160, 90).pixel(5, 5)));
        assert_eq!(p.filter_item(second).unwrap().start, 2.5);
        // Saved and loaded with the project; older projects have none.
        let back = Project::from_json(&p.to_json()).unwrap();
        assert_eq!(back.filters, p.filters);
        let old = p.to_json().replace("\"filters\":", "\"unused\":");
        assert!(Project::from_json(&old).unwrap().filters.is_empty());
    }

    #[test]
    fn filter_strength_in_the_picture() {
        let mut p = project(Orientation::Landscape);
        p.clips[0].filter = Filter::Mono;
        p.clips[0].filter_strength = 0.0;
        assert_eq!(render(&p, 1.0, 160, 90).pixel(80, 45), [255, 0, 0, 255]);
        p.clips[0].filter_strength = 1.0;
        let m = render(&p, 1.0, 160, 90).pixel(80, 45);
        assert!(m[0] == m[1] && m[1] == m[2]);
    }

    #[test]
    fn end_of_timeline_holds_last_frame() {
        let p = project(Orientation::Landscape);
        assert_eq!(render(&p, 8.0, 160, 90).pixel(80, 45), [0, 0, 255, 255]);
    }
}
