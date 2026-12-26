//! CPU compositor: turns a project and a timeline position into one frame.
//!
//! The same code renders the low resolution preview and the full size export,
//! so what you see while editing is what gets written.

use crate::keys::{keyed, keyed_text};
use crate::media::Frame;
use crate::look::Grade;
use crate::mix::mixed;
use crate::model::{Behind, Clip, Crop, Fit, Person, Project, ShapeItem, TransitionKind};
use crate::motion::{posed, Pose};
use crate::person::{Cut, Matte};
use crate::text::TextPainter;
use rayon::prelude::*;
use std::borrow::Cow;
use std::sync::{Arc, Weak};

/// Supplies the decoded picture of a clip at a source time.
pub trait FrameProvider {
    fn frame(&mut self, clip: &Clip, src_time: f64) -> Option<Arc<Frame>>;
}

pub struct Compositor {
    a: Frame,
    b: Frame,
    texts: TextPainter,
    /// Where the people are in the pictures shown last.
    people: Vec<Seen>,
}

/// A picture that was searched for people.
struct Seen {
    clip: u64,
    crop: Option<Crop>,
    time: f64,
    frame: Weak<Frame>,
    matte: Arc<Matte>,
}

/// How long ago (in the source) a picture may be to help with the next one.
const JUST_BEFORE: f64 = 0.15;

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
            texts: TextPainter::default(),
            people: Vec::new(),
        }
    }

    /// Where the people are in a clip's picture (after its crop).
    fn people(&mut self, clip: &Clip, time: f64, frame: &Arc<Frame>) -> Arc<Matte> {
        let known = self.people.iter().position(|s| s.clip == clip.id && s.crop == clip.crop).map(|i| self.people.swap_remove(i));
        let seen = match known {
            Some(s) if s.frame.as_ptr() == Arc::as_ptr(frame) => s,
            before => {
                let before = before.filter(|s| (time - s.time).abs() < JUST_BEFORE);
                let matte = Arc::new(Matte::new(&kept(frame, clip), before.as_ref().map(|s| &*s.matte)));
                Seen { clip: clip.id, crop: clip.crop, time, frame: Arc::downgrade(frame), matte }
            }
        };
        let matte = seen.matte.clone();
        self.people.push(seen);
        // More than a few pictures at once are rare.
        if self.people.len() > 6 {
            self.people.remove(0);
        }
        matte
    }

    /// The same if the clip needs to know.
    fn people_for(&mut self, clip: &Clip, time: f64, frame: Option<&Arc<Frame>>) -> Option<Arc<Matte>> {
        clip.person.filter(Person::changes)?;
        Some(self.people(clip, time, frame?))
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
            c.source_at(t_video - spans[i].start).clamp(c.start, c.end)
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
                    for (at, clip) in [(i - 1, prev), (i, cur)] {
                        let frame = provider.frame(clip, src_time(at));
                        let people = self.people_for(clip, src_time(at), frame.as_ref());
                        let out = if at == i { &mut self.b } else { &mut self.a };
                        draw_clip(frame.as_deref(), &posed(clip, t_video - spans[at].start), out, seed, people.as_deref());
                    }
                    blend(cur.transition.kind, p, &self.a, &self.b, out);
                } else {
                    let clip = &project.clips[i];
                    let frame = provider.frame(clip, src_time(i));
                    let people = self.people_for(clip, src_time(i), frame.as_ref());
                    draw_clip(frame.as_deref(), &posed(clip, t_video - span.start), out, seed, people.as_deref());
                }
            }
        }
        for overlay in project.overlay_order().into_iter().map(|i| &project.overlays[i]) {
            let clip = &overlay.clip;
            if t >= overlay.start && t < overlay.start + clip.duration() {
                let src_time = clip.source_at(t - overlay.start).clamp(clip.start, clip.end);
                if let Some(frame) = provider.frame(clip, src_time) {
                    let people = self.people_for(clip, src_time, Some(&frame));
                    draw_overlay(&frame, &posed(clip, t - overlay.start), out, seed, people.as_deref());
                }
            }
        }
        // Filters and effects on the timeline change the picture so far (main
        // track and layers), not the shapes and texts drawn over it.
        for f in &project.filters {
            if t >= f.start && t < f.start + f.duration && !f.is_neutral() {
                if let Some(effect) = f.effect {
                    effect.draw(f.strength, project.moment(f, t), out, &mut self.a);
                }
                crate::look::grade_frame(out, f.filter, f.strength, &f.adjust, seed);
            }
        }
        // Shapes and texts behind the people come first, and the people are
        // put in front of them again.
        let shapes = |behind: bool| project.shapes.iter().filter(move |s| s.behind == behind && t >= s.start && t < s.start + s.duration);
        let texts = |behind: bool| project.texts.iter().filter(move |x| x.behind == behind && t >= x.start && t < x.start + x.duration);
        let draw = |painter: &mut TextPainter, behind: bool, out: &mut Frame| {
            for shape in shapes(behind) {
                let local = t - shape.start;
                draw_shape(&posed_shape(&keyed(shape, local), shape.anim.pose(local, shape.duration)), out);
            }
            for text in texts(behind) {
                let local = t - text.start;
                let (text, pose) = keyed_text(text, local, text.anim.pose(local, text.duration));
                painter.draw(&text, local, pose, out);
            }
        };
        if shapes(true).next().is_some() || texts(true).next().is_some() {
            let before = out.clone();
            draw(&mut self.texts, true, out);
            for (i, clip) in project.clips.iter().enumerate() {
                let span = spans[i];
                if !(t_video >= span.start && t_video < span.end) {
                    continue;
                }
                // Between two clips both show a little.
                let into = |s: &crate::model::Span| if s.overlap > 0.0 { ((t_video - s.start) / s.overlap).clamp(0.0, 1.0) } else { 1.0 };
                let shows = into(&span) * spans.get(i + 1).filter(|n| t_video >= n.start).map_or(1.0, |n| 1.0 - into(n));
                if let Some(frame) = provider.frame(clip, src_time(i)) {
                    let people = self.people(clip, src_time(i), &frame);
                    bring_forward(&before, &frame, &posed(clip, t_video - span.start), &people, shows as f32, out);
                }
            }
        }
        draw(&mut self.texts, false, out);
    }
}

fn resize(f: &mut Frame, w: u32, h: u32) {
    if f.width != w || f.height != h {
        *f = Frame::new(w, h);
    }
}

fn clear(f: &mut Frame) {
    f.data.par_chunks_exact_mut(4).for_each(|p| p.copy_from_slice(&[0, 0, 0, 255]));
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
    let (sw, sh) = clip.shown_size();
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
    let (sw, sh) = clip.shown_size();
    let unit = Clip { xform: crate::model::Transform { scale: 1.0, ..clip.xform }, ..clip.clone() };
    let p = placement(&unit, sw, sh, width, height);
    let (pw, ph) = (sw * p.scale, sh * p.scale);
    let (c, s) = (p.cos.abs(), p.sin.abs());
    // The frame, turned into the picture's axes, must fit inside it.
    ((width * c + height * s) / pw).max((width * s + height * c) / ph)
}

/// The part of a clip's picture its crop keeps.
fn kept<'a>(src: &'a Frame, clip: &Clip) -> Cow<'a, Frame> {
    let Some(crop) = clip.crop.map(crate::model::Crop::tidy).filter(|c| !c.is_full()) else { return Cow::Borrowed(src) };
    let (sw, sh) = (src.width as f32, src.height as f32);
    let (w, h) = (((crop.w * sw).round() as u32).clamp(1, src.width), ((crop.h * sh).round() as u32).clamp(1, src.height));
    let (x, y) = (((crop.x * sw).round() as u32).min(src.width - w) as usize, ((crop.y * sh).round() as u32).min(src.height - h) as usize);
    let (stride, row) = (src.width as usize * 4, w as usize * 4);
    let mut data = Vec::with_capacity(row * h as usize);
    for line in y..y + h as usize {
        let from = line * stride + x * 4;
        data.extend_from_slice(&src.data[from..from + row]);
    }
    Cow::Owned(Frame { width: w, height: h, data })
}

/// The picture as it is drawn from: what the crop keeps, with sharp edges.
fn ready<'a>(src: &'a Frame, clip: &Clip) -> Cow<'a, Frame> {
    let part = kept(src, clip);
    if clip.adjust.sharpness > 0.0 {
        return Cow::Owned(crate::look::sharpened(&part, clip.adjust.sharpness));
    }
    part
}

/// What a transition looks like at `p` (0 to 1) between two pictures of the
/// same size.
pub fn transition_frame(kind: TransitionKind, p: f32, a: &Frame, b: &Frame) -> Frame {
    let mut out = Frame::new(a.width, a.height);
    if (a.width, a.height) == (b.width, b.height) {
        blend(kind, p.clamp(0.0, 1.0), a, b, &mut out);
    }
    out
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
    cut: Option<Cut<'a>>,
    /// Size of the source picture, for the mask and the vignette.
    sw: f32,
    sh: f32,
}

impl<'a> Paint<'a> {
    fn new(clip: &'a Clip, src: &Frame, seed: u32, people: Option<&'a Matte>) -> Self {
        Paint {
            grade: Grade::new(clip.filter, clip.filter_strength, &clip.adjust, seed),
            opacity: (clip.opacity.clamp(0.0, 1.0) * 256.0) as u32,
            key: clip.key.as_ref(),
            mask: clip.mask.as_ref(),
            cut: people.zip(clip.person).map(|(m, how)| Cut::new(m, how, src.width as f32 / src.height as f32)),
            sw: src.width as f32,
            sh: src.height as f32,
        }
    }

    /// Colour of the source pixel `raw` found at source position `(sx, sy)`
    /// (pixel centres at whole numbers), and how much of it shows (0..=256).
    #[inline]
    fn pixel(&self, raw: [u32; 3], sx: f32, sy: f32) -> ([u8; 3], u32) {
        let graded = |raw| if self.grade.spatial() { self.grade.apply_at(raw, sx, sy, self.sw, self.sh) } else { self.grade.apply(raw) };
        let (c, mut a) = match &self.cut {
            None => (graded(raw), self.opacity),
            Some(cut) => {
                let (c, shows) = cut.pixel((sx + 0.5) / self.sw, (sy + 0.5) / self.sh, raw, graded);
                (c, (self.opacity as f32 * shows) as u32)
            }
        };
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

/// Whether parts of a clip's picture are cut away. It shows black around it
/// then, not its blurred copy.
fn has_holes(clip: &Clip) -> bool {
    clip.mask.is_some() || clip.person.is_some_and(|p| p.behind == Behind::Nothing)
}

/// Draws a clip's picture into `dst` with its fit mode, colour treatment,
/// opacity, background removal and mask; the main track has only black
/// behind it.
fn draw_clip(src: Option<&Frame>, clip: &Clip, dst: &mut Frame, seed: u32, people: Option<&Matte>) {
    let Some(src) = src.filter(|s| s.width > 0 && s.height > 0) else {
        clear(dst);
        return;
    };
    let part = ready(src, clip);
    let src = &*part;
    if !clip.xform.is_identity() {
        return draw_clip_transformed(src, clip, dst, seed, people);
    }
    let (w, h) = (dst.width, dst.height);
    let fit = (w as f64 / src.width as f64).min(h as f64 / src.height as f64);
    let fill = (w as f64 / src.width as f64).max(h as f64 / src.height as f64);
    let scale = if clip.fit == Fit::Fill { fill } else { fit };
    let xs = axis(w, src.width, scale);
    let ys = axis(h, src.height, scale);
    let covers = xs.range.len() == w as usize && ys.range.len() == h as usize;

    let bg = (clip.fit == Fit::Blur && !covers && !has_holes(clip)).then(|| blurred(src));
    let bg_axes = bg.as_ref().map(|b| {
        let s = (w as f64 / b.width as f64).max(h as f64 / b.height as f64);
        (axis(w, b.width, s), axis(h, b.height, s))
    });

    let look = Paint::new(clip, src, seed, people);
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
fn draw_clip_transformed(src: &Frame, clip: &Clip, dst: &mut Frame, seed: u32, people: Option<&Matte>) {
    let (w, h) = (dst.width, dst.height);
    let (sw, sh) = (src.width as f32, src.height as f32);
    let p = placement(clip, sw, sh, w as f32, h as f32);
    let inv = 1.0 / p.scale;
    let mirror = if clip.xform.mirror { -1.0 } else { 1.0 };
    let (max_x, max_y) = (sw - 1.0, sh - 1.0);

    let bg = (clip.fit == Fit::Blur && !has_holes(clip)).then(|| blurred(src));
    let bg_axes = bg.as_ref().map(|b| {
        let s = (w as f64 / b.width as f64).max(h as f64 / b.height as f64);
        (axis(w, b.width, s), axis(h, b.height, s))
    });
    let look = Paint::new(clip, src, seed, people);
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
fn draw_overlay(src: &Frame, clip: &Clip, dst: &mut Frame, seed: u32, people: Option<&Matte>) {
    if src.width == 0 || src.height == 0 {
        return;
    }
    let part = ready(src, clip);
    let src = &*part;
    let (w, h) = (dst.width, dst.height);
    let (sw, sh) = (src.width as f32, src.height as f32);
    let p = placement(clip, sw, sh, w as f32, h as f32);
    let inv = 1.0 / p.scale;
    let mirror = if clip.xform.mirror { -1.0 } else { 1.0 };
    let (max_x, max_y) = (sw - 1.0, sh - 1.0);
    let look = Paint::new(clip, src, seed, people);
    let mix = clip.mix.table();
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
            let c = mixed(mix, px, c);
            for k in 0..3 {
                px[k] = ((px[k] as u32 * (256 - a) + c[k] as u32 * a) >> 8) as u8;
            }
        }
    });
}

/// Puts the people of a clip's picture back over what was drawn on it since
/// `before`. `shows` is how much of the clip is there, 0 to 1.
fn bring_forward(before: &Frame, src: &Frame, clip: &Clip, people: &Matte, shows: f32, dst: &mut Frame) {
    if src.width == 0 || src.height == 0 {
        return;
    }
    let part = ready(src, clip);
    let src = &*part;
    let (w, h) = (dst.width, dst.height);
    let (sw, sh) = (src.width as f32, src.height as f32);
    let p = placement(clip, sw, sh, w as f32, h as f32);
    let inv = 1.0 / p.scale;
    let mirror = if clip.xform.mirror { -1.0 } else { 1.0 };
    let stride = src.width as usize * 4;
    let shows = shows * clip.opacity.clamp(0.0, 1.0) * 256.0;
    let row = w as usize * 4;
    dst.data.par_chunks_exact_mut(row).zip(before.data.par_chunks_exact(row)).enumerate().for_each(|(y, (row, before))| {
        let dy = y as f32 + 0.5 - p.cy;
        for (x, (px, was)) in row.chunks_exact_mut(4).zip(before.chunks_exact(4)).enumerate() {
            if px == was {
                continue;
            }
            let dx = x as f32 + 0.5 - p.cx;
            let sx = (dx * p.cos + dy * p.sin) * inv * mirror + sw / 2.0;
            let sy = (dy * p.cos - dx * p.sin) * inv + sh / 2.0;
            if !(sx >= 0.0 && sx < sw && sy >= 0.0 && sy < sh) {
                continue;
            }
            let i = sy as usize * stride + sx as usize * 4;
            let raw = [src.data[i] as u32, src.data[i + 1] as u32, src.data[i + 2] as u32];
            let mut a = people.at(sx / sw, sy / sh, raw) * shows;
            if let Some(mask) = &clip.mask {
                a *= mask.coverage(sx, sy, sw, sh);
            }
            let a = a as u32;
            for k in 0..3 {
                px[k] = ((px[k] as u32 * (256 - a) + was[k] as u32 * a) >> 8) as u8;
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

/// The shape as it looks in a pose.
fn posed_shape(s: &ShapeItem, p: Pose) -> ShapeItem {
    ShapeItem {
        x: s.x + p.dx,
        y: s.y + p.dy,
        w: s.w * p.scale,
        h: s.h * p.scale,
        stroke: s.stroke * p.scale,
        rotation: s.rotation + p.turn,
        opacity: s.opacity * p.alpha * p.reveal,
        ..s.clone()
    }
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

/// The colour of `f` at a place given from its centre, turned and scaled;
/// outside it the picture is mirrored, so no edge ever shows.
#[inline]
fn turned(f: &Frame, dx: f32, dy: f32, sin: f32, cos: f32, scale: f32) -> [u32; 3] {
    let (w, h) = (f.width as f32, f.height as f32);
    let back = |v: f32, len: f32| {
        let v = v.rem_euclid(2.0 * len);
        (if v > len { 2.0 * len - v } else { v }).clamp(0.0, len - 1.0)
    };
    let x = back((dx * cos + dy * sin) / scale + w / 2.0, w);
    let y = back((dy * cos - dx * sin) / scale + h / 2.0, h);
    let (x0, y0) = (x.floor(), y.floor());
    let tx = (x0 as u32, (x0 + 1.0).min(w - 1.0) as u32, ((x - x0) * 256.0) as u32);
    let ty = (y0 as u32, (y0 + 1.0).min(h - 1.0) as u32, ((y - y0) * 256.0) as u32);
    sample(&f.data, f.width as usize * 4, tx, ty)
}

/// Combines the outgoing picture `a` and incoming picture `b` at transition
/// progress `p` (0 = all `a`, 1 = all `b`).
fn blend(kind: TransitionKind, p: f32, a: &Frame, b: &Frame, out: &mut Frame) {
    let (w, h) = (out.width as usize, out.height as usize);
    let row = w * 4;
    // Things that move start and stop gently.
    let ease = p * p * (3.0 - 2.0 * p);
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
        TransitionKind::DipToBlack | TransitionKind::DipToWhite => {
            // First half fades `a` out, second half fades `b` in.
            let (from_b, weight) = if p < 0.5 { (false, 1.0 - p * 2.0) } else { (true, p * 2.0 - 1.0) };
            let wk = (weight * 256.0) as u32;
            let add = if kind == TransitionKind::DipToWhite { 255 * (256 - wk) } else { 0 };
            rows.for_each(|((o, a), b)| {
                let src = if from_b { b } else { a };
                for (o, s) in o.chunks_exact_mut(4).zip(src.chunks_exact(4)) {
                    for c in 0..3 {
                        o[c] = ((s[c] as u32 * wk + add) >> 8) as u8;
                    }
                    o[3] = 255;
                }
            });
        }
        TransitionKind::Slide => {
            // `b` pushes `a` out to the left.
            let shift = ((ease * w as f32).round() as usize).min(w) * 4;
            rows.for_each(|((o, a), b)| {
                o[..row - shift].copy_from_slice(&a[shift..]);
                o[row - shift..].copy_from_slice(&b[..shift]);
            });
        }
        TransitionKind::SlideRight => {
            let shift = ((ease * w as f32).round() as usize).min(w) * 4;
            rows.for_each(|((o, a), b)| {
                o[..shift].copy_from_slice(&b[row - shift..]);
                o[shift..].copy_from_slice(&a[..row - shift]);
            });
        }
        TransitionKind::SlideUp | TransitionKind::SlideDown => {
            let shift = ((ease * h as f32).round() as usize).min(h);
            let up = kind == TransitionKind::SlideUp;
            out.data.par_chunks_exact_mut(row).enumerate().for_each(|(y, o)| {
                let (src, from) = match (up, y) {
                    (true, y) if y + shift < h => (a, y + shift),
                    (true, y) => (b, y + shift - h),
                    (false, y) if y >= shift => (a, y - shift),
                    (false, y) => (b, y + h - shift),
                };
                o.copy_from_slice(&src.data[from * row..(from + 1) * row]);
            });
        }
        TransitionKind::Wipe => {
            let edge = ((ease * w as f32).round() as usize).min(w) * 4;
            rows.for_each(|((o, a), b)| {
                o[..edge].copy_from_slice(&b[..edge]);
                o[edge..].copy_from_slice(&a[edge..]);
            });
        }
        TransitionKind::WipeUp => {
            let edge = h - ((ease * h as f32).round() as usize).min(h);
            rows.enumerate().for_each(|(y, ((o, a), b))| o.copy_from_slice(if y >= edge { b } else { a }));
        }
        TransitionKind::Circle => {
            let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
            let soft = (w.min(h) as f32 * 0.01).max(1.0);
            let radius = ease * (cx.hypot(cy) + soft * 2.0) - soft;
            rows.enumerate().for_each(|(y, ((o, a), b))| {
                let dy = y as f32 + 0.5 - cy;
                for (x, ((o, a), b)) in o.chunks_exact_mut(4).zip(a.chunks_exact(4)).zip(b.chunks_exact(4)).enumerate() {
                    let d = (x as f32 + 0.5 - cx).hypot(dy);
                    mix(o, a, b, (((radius - d) / soft + 0.5).clamp(0.0, 1.0) * 256.0) as u32);
                }
            });
        }
        TransitionKind::Blinds => {
            let strip = (w as f32 / 8.0).max(2.0);
            rows.for_each(|((o, a), b)| {
                for (x, ((o, a), b)) in o.chunks_exact_mut(4).zip(a.chunks_exact(4)).zip(b.chunks_exact(4)).enumerate() {
                    let at = (x as f32 + 0.5) % strip / strip;
                    o.copy_from_slice(if at < ease { b } else { a });
                }
            });
        }
        TransitionKind::Pixels => {
            // Blocks grow to the middle, where the pictures swap.
            let block = ((1.0 - (2.0 * p - 1.0).abs()) * w.min(h) as f32 / 9.0).max(1.0) as usize;
            let src = if p < 0.5 { a } else { b };
            out.data.par_chunks_exact_mut(row).enumerate().for_each(|(y, o)| {
                let sy = (y / block * block + block / 2).min(h - 1);
                for (x, o) in o.chunks_exact_mut(4).enumerate() {
                    let sx = (x / block * block + block / 2).min(w - 1);
                    let i = sy * row + sx * 4;
                    o.copy_from_slice(&src.data[i..i + 4]);
                }
            });
        }
        TransitionKind::Zoom | TransitionKind::Spin => {
            // `a` rushes in, `b` comes to rest; they swap half way.
            let turn = if kind == TransitionKind::Spin { 90.0f32 } else { 0.0 };
            let (pa, pb) = (p * p, (1.0 - p) * (1.0 - p));
            let (za, zb) = (1.0 + pa * 2.2, 1.0 + pb * 2.2);
            let ((sa, ca), (sb, cb)) = ((turn * pa).to_radians().sin_cos(), (-turn * pb).to_radians().sin_cos());
            let wb = (((p - 0.35) / 0.3).clamp(0.0, 1.0) * 256.0) as u32;
            out.data.par_chunks_exact_mut(row).enumerate().for_each(|(y, o)| {
                let dy = y as f32 + 0.5 - h as f32 / 2.0;
                for (x, o) in o.chunks_exact_mut(4).enumerate() {
                    let dx = x as f32 + 0.5 - w as f32 / 2.0;
                    let ka = if wb < 256 { turned(a, dx, dy, sa, ca, za) } else { [0; 3] };
                    let kb = if wb > 0 { turned(b, dx, dy, sb, cb, zb) } else { [0; 3] };
                    for c in 0..3 {
                        o[c] = ((ka[c] * (256 - wb) + kb[c] * wb) >> 8) as u8;
                    }
                    o[3] = 255;
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::*;
    use crate::motion::{Anim, Anims, Motion};

    /// Shows the same picture for every clip.
    struct Still(Arc<Frame>);

    impl FrameProvider for Still {
        fn frame(&mut self, _clip: &Clip, _t: f64) -> Option<Arc<Frame>> {
            Some(self.0.clone())
        }
    }

    #[test]
    fn people_without_their_background() {
        let still = Arc::new(crate::person::tests::figure(320, 400));
        let mut p = Project::new("t", Settings::new(Resolution::K1, Orientation::Feed));
        let info = MediaInfo { duration: 0.0, width: 320, height: 400, has_video: true, has_audio: false };
        let id = p.add_clip("a.jpg".into(), ClipKind::Image, &info, None);
        let shown = |p: &Project| {
            let mut out = Frame::new(320, 400);
            Compositor::new().render(p, 1.0, &mut Still(still.clone()), &mut out);
            // The wall next to the head, a cheek, and the shirt.
            [(20, 60), (190, 160), (160, 330)].map(|(x, y)| <[u8; 3]>::try_from(&out.pixel(x, y)[..3]).unwrap())
        };
        let [wall, cheek, shirt] = shown(&p);
        assert_eq!(wall, [200, 205, 200]);
        let near = |a: [u8; 3], b: [u8; 3]| (0..3).all(|i| a[i].abs_diff(b[i]) < 6);
        let mut with = |how: Person| {
            p.clip_mut(id).unwrap().person = Some(how);
            let [w, c, s] = shown(&p);
            assert!(near(c, cheek) && near(s, shirt), "{how:?} leaves the person alone: {c:?} {s:?}");
            w
        };
        assert_eq!(with(Person::default()), [0, 0, 0]);
        assert_eq!(with(Person { behind: Behind::Color, color: [10, 200, 30], ..Default::default() }), [10, 200, 30]);
        assert!(near(with(Person { behind: Behind::Blur, blur: 1.0, ..Default::default() }), wall), "the person does not run into the blur");
        let grey = with(Person { behind: Behind::Grey, ..Default::default() });
        assert!(grey[0] == grey[1] && grey[1] == grey[2] && grey[0].abs_diff(203) < 3, "{grey:?}");
        assert_eq!(with(Person { behind: Behind::Same, line: 0.5, ..Default::default() }), wall);
    }

    #[test]
    fn things_behind_people() {
        let still = Arc::new(crate::person::tests::figure(320, 400));
        let mut p = Project::new("t", Settings::new(Resolution::K1, Orientation::Feed));
        let info = MediaInfo { duration: 0.0, width: 320, height: 400, has_video: true, has_audio: false };
        p.add_clip("a.jpg".into(), ClipKind::Image, &info, None);
        p.shapes.push(ShapeItem { id: 9, x: 0.5, y: 0.4, w: 2.0, h: 0.2, fill: [255, 0, 255], behind: true, ..Default::default() });
        let shown = |p: &Project| {
            let mut out = Frame::new(320, 400);
            Compositor::new().render(p, 1.0, &mut Still(still.clone()), &mut out);
            [(20, 160), (190, 160)].map(|(x, y)| <[u8; 3]>::try_from(&out.pixel(x, y)[..3]).unwrap())
        };
        let [wall, cheek] = shown(&p);
        assert_eq!(wall, [255, 0, 255]);
        assert_eq!(cheek, [224, 172, 140]);
        p.shapes[0].behind = false;
        assert_eq!(shown(&p), [[255, 0, 255]; 2]);
    }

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

        let b = crate::text::text_bounds(&p.texts[0], 160, 90);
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
    fn effects_sit_on_the_timeline() {
        let mut p = project(Orientation::Landscape);
        let plain = render(&p, 1.0, 32, 18);
        let id = p.insert_filter(crate::model::FilterItem::effect(crate::Effect::Negative, 0.5));
        p.filter_item_mut(id).unwrap().strength = 1.0;
        let shown = render(&p, 1.0, 32, 18);
        assert_eq!(shown.pixel(16, 9)[0], 255 - plain.pixel(16, 9)[0]);
        assert_eq!(render(&p, 0.2, 32, 18), render(&project(Orientation::Landscape), 0.2, 32, 18));
        // On the beat it is there with each beat, and gone in between.
        let audio = p.add_audio("a".into(), 10.0, 0.0);
        p.audio_mut(audio).unwrap().beats = vec![1.0, 2.0];
        p.filter_item_mut(id).unwrap().on_beat = true;
        assert_eq!(render(&p, 1.0, 32, 18), shown);
        assert_eq!(render(&p, 1.9, 32, 18), render(&project(Orientation::Landscape), 1.9, 32, 18));
        assert_eq!(render(&p, 0.8, 32, 18), render(&project(Orientation::Landscape), 0.8, 32, 18));
        // Without any beats it is simply there.
        p.audio.clear();
        assert_eq!(render(&p, 1.0, 32, 18), shown);
        let back = Project::from_json(&p.to_json()).unwrap();
        assert_eq!(back.filters, p.filters);
    }

    #[test]
    fn flashes_stay_calm() {
        let mut p = project(Orientation::Landscape);
        let id = p.insert_filter(crate::model::FilterItem::effect(crate::Effect::Flash, 0.0));
        let audio = p.add_audio("a".into(), 10.0, 0.0);
        p.audio_mut(audio).unwrap().beats = (0..40).map(|i| i as f64 * 0.1).collect();
        for on_beat in [false, true] {
            let f = p.filter_item_mut(id).unwrap();
            (f.speed, f.on_beat, f.strength, f.duration) = (4.0, on_beat, 1.0, 3.0);
            let f = f.clone();
            // Counts how often it lights up in two seconds.
            let light: Vec<f64> = (0..240).map(|i| p.moment(&f, i as f64 / 120.0)).map(|m| m.beat.map_or(m.t % 0.5, |b| b.0)).collect();
            let hits = light.windows(2).filter(|w| w[1] < w[0]).count();
            assert!((4..=6).contains(&hits), "{hits} flashes in two seconds");
        }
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
    fn every_transition_goes_from_one_picture_to_the_other() {
        let mut p = project(Orientation::Landscape);
        for kind in TransitionKind::ALL.into_iter().filter(|k| *k != TransitionKind::None) {
            p.clips[1].transition = Transition { kind, duration: 1.0 };
            let red = |t: f64| {
                let f = render(&p, t, 160, 90);
                assert!(f.data.chunks_exact(4).all(|c| c[3] == 255), "{kind:?}");
                f.data.chunks_exact(4).filter(|c| c[0] > 200 && c[2] < 60).count() as f32 / (160.0 * 90.0)
            };
            let blue = |t: f64| {
                let f = render(&p, t, 160, 90);
                f.data.chunks_exact(4).filter(|c| c[2] > 200 && c[0] < 60).count() as f32 / (160.0 * 90.0)
            };
            assert!(red(3.02) > 0.9, "{kind:?} starts with the first clip: {}", red(3.02));
            assert!(blue(3.98) > 0.9, "{kind:?} ends with the second clip: {}", blue(3.98));
        }
    }

    #[test]
    fn motion_and_animations_move_the_picture() {
        let mut p = project(Orientation::Landscape);
        p.clips[0].xform.scale = 0.5;
        let wide = |p: &Project, t: f64| (0..160).filter(|x| render(p, t, 160, 90).pixel(*x, 45)[0] > 128).count();
        let still = wide(&p, 2.0);
        p.clips[0].motion = Motion::ZoomIn;
        assert!(wide(&p, 3.9) > wide(&p, 0.1) + 10);
        assert!((wide(&p, 0.0) as i32 - still as i32).abs() <= 1);
        p.clips[0].motion = Motion::None;
        p.clips[0].anim = Anims { enter: Anim::Fade, exit: Anim::None, seconds: 1.0 };
        let c = render(&p, 0.5, 160, 90).pixel(80, 45);
        assert!((c[0] as i32 - 127).abs() <= 3, "{c:?}");
        assert_eq!(render(&p, 1.5, 160, 90).pixel(80, 45), [255, 0, 0, 255]);
        // Shapes and texts take part too.
        let id = p.add_shape(ShapeKind::Rectangle, 1.0);
        let s = p.shape_mut(id).unwrap();
        (s.fill, s.anim) = ([0, 255, 0], Anims { enter: Anim::None, exit: Anim::Fade, seconds: 1.0 });
        assert_eq!(render(&p, 2.0, 160, 90).pixel(80, 45), [0, 255, 0, 255]);
        let c = render(&p, 3.5, 160, 90).pixel(80, 45);
        assert!(c[1] > 100 && c[1] < 150, "{c:?}");
    }

    #[test]
    fn keyframes_move_everything_and_survive_cutting() {
        use crate::keys::{Glide, Key, Keys};
        let key = |t: f64, x: f32, size: f32| Key { t, x, y: 0.0, size, turn: 0.0, opacity: 1.0 };
        let mut p = project(Orientation::Landscape);
        // A small picture crosses the frame; where its middle is at `t`.
        p.clips[0].keys = Keys { list: vec![key(1.0, -0.4, 0.2), key(3.0, 0.4, 0.2)], glide: Glide::Even };
        let middle = |p: &Project, t: f64| {
            let f = render(p, t, 160, 90);
            let lit: Vec<u32> = (0..160).filter(|x| f.pixel(*x, 45)[0] > 128).collect();
            lit.iter().sum::<u32>() as f32 / lit.len().max(1) as f32 / 160.0
        };
        let before: Vec<f32> = [0.5, 1.5, 2.0, 2.5, 3.5].iter().map(|t| middle(&p, *t)).collect();
        for (at, wanted) in before.iter().zip([0.1, 0.3, 0.5, 0.7, 0.9]) {
            assert!((at - wanted).abs() < 0.02, "{before:?}");
        }
        // Cut in two, it moves on as if nothing happened.
        p.split_at(2.2).unwrap();
        let after: Vec<f32> = [0.5, 1.5, 2.0, 2.5, 3.5].iter().map(|t| middle(&p, *t)).collect();
        assert_eq!(before, after);

        // The same for a shape, cut, and with its start cut away.
        let mut p = project(Orientation::Landscape);
        let id = p.add_shape(ShapeKind::Rectangle, 0.0);
        let s = p.shape_mut(id).unwrap();
        (s.fill, s.duration) = ([0, 255, 0], 4.0);
        s.keys = Keys { list: vec![Key { y: 0.5, ..key(1.0, 0.2, 0.2) }, Key { y: 0.5, ..key(3.0, 0.8, 0.4) }], glide: Glide::Even };
        let green = |p: &Project, t: f64| {
            let f = render(p, t, 160, 90);
            let lit: Vec<u32> = (0..160).filter(|x| f.pixel(*x, 45)[1] > 128).collect();
            (lit.first().copied(), lit.last().copied())
        };
        let times = [0.9, 1.6, 2.4, 3.3];
        let before: Vec<_> = times.iter().map(|t| green(&p, *t)).collect();
        assert!(before[3].1.unwrap() - before[3].0.unwrap() > before[0].1.unwrap() - before[0].0.unwrap() + 10, "it grows: {before:?}");
        p.trim_start(id, 0.8);
        p.split_shape(id, 2.0).unwrap();
        assert_eq!(before, times.iter().map(|t| green(&p, *t)).collect::<Vec<_>>());
    }

    #[test]
    fn a_growing_text_keeps_its_lines() {
        use crate::keys::{keyed, Key, Keys};
        let key = |t: f64, size: f32| Key { t, x: 0.5, y: 0.5, size, turn: 0.0, opacity: 1.0 };
        let mut p = project(Orientation::Portrait);
        let id = p.add_text("Quite a few words that need two lines when they are big", 0.0);
        let text = p.text_mut(id).unwrap();
        text.keys = Keys { list: vec![key(0.0, 0.02), key(2.0, 0.08)], ..Default::default() };
        let tall = |t: f64| {
            let b = crate::text::text_bounds(&keyed(&p.texts[0], t), 1080, 1920);
            (b[3] - b[1]) / keyed(&p.texts[0], t).size
        };
        assert!((tall(0.0) / tall(2.0) - 1.0).abs() < 0.01 && (tall(1.0) / tall(2.0) - 1.0).abs() < 0.01);
    }

    #[test]
    fn cropping_keeps_part_of_the_picture() {
        // A picture 2 pixels wide for every height: red left, blue right.
        let mut src = Frame::new(40, 20);
        for y in 0..20usize {
            for x in 0..40usize {
                let c = if x < 20 { [255, 0, 0, 255] } else { [0, 0, 255, 255] };
                src.data[(y * 40 + x) * 4..][..4].copy_from_slice(&c);
            }
        }
        let mut p = project(Orientation::Landscape);
        let c = &mut p.clips[0];
        (c.src_width, c.src_height) = (40, 20);
        c.crop = Some(Crop { x: 0.5, y: 0.0, w: 0.5, h: 1.0 });
        assert_eq!(c.shown_size(), (20.0, 20.0));
        let q = clip_quad(c, 160.0, 90.0);
        assert!((q[1][0] - q[0][0] - 90.0).abs() < 0.01, "square now: {q:?}");
        for scale in [1.0, 0.5] {
            c.xform.scale = scale;
            let mut out = Frame::new(160, 90);
            draw_clip(Some(&src), c, &mut out, 0, None);
            assert_eq!(out.pixel(80, 45), [0, 0, 255, 255]);
            assert_eq!(out.pixel(20, 45), [0, 0, 0, 255], "nothing beside it");
        }
        // The shape chips: the biggest 9:16 part around the middle.
        let k = Crop::FULL.shaped(1920, 1080, 9.0 / 16.0);
        assert!((k.w * 1920.0 / 1080.0 - 0.5625).abs() < 1e-4 && k.h == 1.0 && (k.x + k.w / 2.0 - 0.5).abs() < 1e-6);
        assert_eq!(Crop { x: 0.9, y: -1.0, w: 0.5, h: 0.0 }.tidy(), Crop { x: 0.5, y: 0.0, w: 0.5, h: Crop::MIN });
    }

    #[test]
    fn end_of_timeline_holds_last_frame() {
        let p = project(Orientation::Landscape);
        assert_eq!(render(&p, 8.0, 160, 90).pixel(80, 45), [0, 0, 255, 255]);
    }
}
