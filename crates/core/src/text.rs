//! Draws text layers: lettering, line breaks, outline, shadow, box, turning
//! and the poses of the in / out animations.
//!
//! A text is drawn once into a small transparent picture and kept, so a
//! still caption costs next to nothing per frame.

use crate::fonts::{face, CAPS};
use crate::media::Frame;
use crate::model::{Spoken, TextOverlay};
use crate::motion::Pose;
use crate::shape::{layout, spoken_words, Layout, Piece, Placed};
use ab_glyph::{Font, OutlineCurve, Point};
use ab_glyph_rasterizer::Rasterizer;
use rayon::prelude::*;
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

pub use crate::fonts::font_file;

/// Drawn texts kept for the next frame.
const KEEP: usize = 16;

/// Gives the picture of one emoji (which may be several characters long),
/// about as many pixels high as asked.
pub type EmojiSource = Box<dyn Fn(&str, u32) -> Option<Frame> + Send + Sync>;
static EMOJI: OnceLock<EmojiSource> = OnceLock::new();

/// Lets the platform draw emoji, which the bundled fonts do not have.
pub fn set_emoji_source(source: EmojiSource) {
    let _ = EMOJI.set(source);
}

/// The picture of an emoji, if the platform can draw it.
pub fn emoji(what: &str, size: u32) -> Option<Frame> {
    EMOJI.get().and_then(|draw| draw(what, size))
}

/// The licence of the bundled fonts.
pub const FONT_LICENCE: &str = include_str!("../assets/fonts/OFL.txt");
pub const DEJAVU_LICENCE: &str = include_str!("../assets/DejaVu-LICENSE.txt");

/// How a text is bent: from its own straight axes to a circle's.
struct Bend {
    /// The circle's radius at the middle of the text; 0 when it is straight.
    r: f32,
    /// -1 when the ends go up instead of down.
    way: f32,
    /// Half of the room it takes, and how far its middle is from the origin.
    half: [f32; 2],
    down: f32,
}

impl Bend {
    /// For a text that takes `half` on both sides of its middle.
    fn new(bend: f32, half: [f32; 2]) -> Bend {
        let mut b = Bend { r: 0.0, way: bend.signum(), half, down: 0.0 };
        if bend.abs() < 0.005 {
            return b;
        }
        let turn = bend.abs().min(1.0) * std::f32::consts::TAU * 0.97;
        b.r = (half[0] * 2.0 / turn).max(half[1] * 1.15);
        // Where its edges get to.
        let (mut w, mut top, mut bottom) = (0f32, f32::MAX, f32::MIN);
        for i in 0..=48 {
            for y in [-half[1], half[1]] {
                let (x, y, _) = b.there(half[0] * i as f32 / 48.0, y);
                (w, top, bottom) = (w.max(x), top.min(y), bottom.max(y));
            }
        }
        b.half = [w, (bottom - top) / 2.0];
        b.down = (bottom + top) / 2.0;
        b
    }

    /// Where a point of the straight text is, and how it is turned there.
    fn there(&self, x: f32, y: f32) -> (f32, f32, f32) {
        if self.r <= 0.0 {
            return (x, y, 0.0);
        }
        let (a, from) = (x / self.r, self.r - y * self.way);
        (from * a.sin(), (self.r - from * a.cos()) * self.way - self.down, a * self.way)
    }

    /// The other way around.
    fn back(&self, x: f32, y: f32) -> (f32, f32) {
        if self.r <= 0.0 {
            return (x, y);
        }
        let up = self.r - (y + self.down) * self.way;
        (x.atan2(up) * self.r, (self.r - x.hypot(up)) * self.way)
    }
}

/// Space around the letters inside the box.
fn padding(text: &TextOverlay, px: f32) -> f32 {
    px * if text.background { 0.34 } else { 0.3 }
}

/// Half of a text's width and height with the space around it, as laid out.
fn half_size(text: &TextOverlay, l: &Layout) -> [f32; 2] {
    let pad = padding(text, l.px);
    [l.w / 2.0 + pad, l.h / 2.0 + pad * 0.6]
}

/// Pixel rectangle `[x0, y0, x1, y1]` a text covers in a frame of the given
/// size before it is turned (including the space around it).
pub fn text_bounds(text: &TextOverlay, width: u32, height: u32) -> [f32; 4] {
    // One with keyframes keeps its lines while it grows.
    let (size, scale) = crate::keys::text_layout(text);
    let l = if scale == 1.0 { layout(text, width, height) } else { layout(&TextOverlay { size, ..text.clone() }, width, height) };
    let [hw, hh] = Bend::new(text.bend, half_size(text, &l)).half.map(|v| v * scale);
    let (cx, cy) = (text.x * width as f32, text.y * height as f32);
    [cx - hw, cy - hh, cx + hw, cy + hh]
}

/// When each word of a text is said, in seconds from its start.
pub fn word_times(text: &TextOverlay) -> Vec<f32> {
    let words = spoken_words(&text.text);
    if text.words.len() == words.len() {
        return text.words.clone();
    }
    // Longer words take longer to say.
    let long: Vec<f32> = words.iter().map(|w| 2.0 + text.text[w.clone()].chars().count() as f32).collect();
    let k = text.duration as f32 / long.iter().sum::<f32>().max(1.0);
    let mut at = 0.0;
    long.iter()
        .map(|l| {
            at += l * k;
            at - l * k
        })
        .collect()
}

/// The word being said `local` seconds into a text.
fn word_at(text: &TextOverlay, local: f64) -> Option<usize> {
    // A little early: the eye should not have to wait.
    let t = local as f32 + 0.04;
    word_times(text).iter().rposition(|w| *w <= t)
}

/// Corners of a text's box (top-left, top-right, bottom-right, bottom-left)
/// in a frame of the given size, turned as it is.
pub fn text_quad(text: &TextOverlay, width: u32, height: u32) -> [[f32; 2]; 4] {
    let [x0, y0, x1, y1] = text_bounds(text, width, height);
    let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    let (sin, cos) = text.rotation.to_radians().sin_cos();
    [[x0, y0], [x1, y0], [x1, y1], [x0, y1]].map(|[x, y]| {
        let (dx, dy) = (x - cx, y - cy);
        [cx + dx * cos - dy * sin, cy + dx * sin + dy * cos]
    })
}

/// What a drawn text depends on (not where it is or how see-through).
#[derive(PartialEq)]
struct Look {
    /// Without what does not matter here.
    text: TextOverlay,
    turn: f32,
    scale: f32,
    /// How many of its characters are there.
    shown: usize,
    /// The word being said.
    word: Option<usize>,
    size: (u32, u32),
}

/// A drawn text: premultiplied colours, `left` / `top` from its centre.
struct Sprite {
    width: usize,
    height: usize,
    left: i32,
    top: i32,
    data: Vec<[u8; 4]>,
}

#[derive(Default)]
pub struct TextPainter {
    kept: Vec<(Look, Arc<Sprite>)>,
    emoji: HashMap<(String, u32), Option<Arc<Frame>>>,
}

/// Letters that share a colour.
struct Group<'a> {
    pieces: Vec<&'a Placed>,
    color: Option<[u8; 3]>,
    /// How much bigger they are, and around where.
    grow: (f32, f32, f32),
}

/// Black or white, whichever reads better, unless `color` reads well itself.
fn readable(color: [u8; 3], on: [u8; 3]) -> [u8; 3] {
    let light = |c: [u8; 3]| {
        let [r, g, b] = c.map(|v| (v as f32 / 255.0).powf(2.2));
        0.2126 * r + 0.7152 * g + 0.0722 * b + 0.05
    };
    let apart = |a: f32, b: f32| a.max(b) / a.min(b);
    if apart(light(color), light(on)) >= 3.0 {
        color
    } else if light(on) > 0.23 {
        [0, 0, 0]
    } else {
        [255, 255, 255]
    }
}

impl TextPainter {
    /// Draws `text`, `local` seconds after its start, over `out` in the
    /// given pose.
    pub fn draw(&mut self, text: &TextOverlay, local: f64, pose: Pose, out: &mut Frame) {
        let alpha = (text.opacity.clamp(0.0, 1.0) * pose.alpha).clamp(0.0, 1.0);
        if alpha <= 0.0 || pose.scale <= 0.001 {
            return;
        }
        let Some(sprite) = self.sprite(text, local, pose, (out.width, out.height)) else { return };
        let cx = ((text.x + pose.dx) * out.width as f32).round() as i32;
        let cy = ((text.y + pose.dy) * out.height as f32).round() as i32;
        put(&sprite, cx + sprite.left, cy + sprite.top, alpha, out);
    }

    fn sprite(&mut self, text: &TextOverlay, local: f64, pose: Pose, size: (u32, u32)) -> Option<Arc<Sprite>> {
        if text.text.trim().is_empty() {
            return None;
        }
        let mut word = if text.spoken == Spoken::Off { None } else { word_at(text, local) };
        let mut words = Cow::Borrowed(&text.text);
        if text.spoken == Spoken::Single {
            let range = spoken_words(&text.text).into_iter().nth(word.take()?)?;
            words = Cow::Owned(text.text[range].to_owned());
        }
        let bare = TextOverlay { id: 0, text: words.into_owned(), start: 0.0, duration: 0.0, x: 0.0, y: 0.0, rotation: 0.0, opacity: 1.0, anim: Default::default(), keys: Default::default(), words: Vec::new(), caption: false, ..text.clone() };
        let count = layout(&bare, size.0, size.1).count;
        let shown = if pose.reveal >= 1.0 { usize::MAX } else { (count as f32 * pose.reveal).round() as usize };
        let look = Look { text: bare, turn: text.rotation + pose.turn, scale: pose.scale, shown, word, size };
        if let Some(i) = self.kept.iter().position(|(l, _)| *l == look) {
            let hit = self.kept.remove(i);
            let sprite = hit.1.clone();
            self.kept.push(hit);
            return Some(sprite);
        }
        let sprite = Arc::new(self.render(&look));
        self.kept.push((look, sprite.clone()));
        if self.kept.len() > KEEP {
            self.kept.remove(0);
        }
        Some(sprite)
    }

    /// A text alone on nothing, as if in a frame of the given size:
    /// premultiplied colours, cut to `size`, the text in the middle.
    pub fn alone(&mut self, text: &TextOverlay, size: (u32, u32)) -> Frame {
        let mut out = Frame { width: size.0, height: size.1, data: vec![0; (size.0 * size.1 * 4) as usize] };
        if let Some(s) = self.sprite(text, 0.0, Pose::default(), size) {
            let (left, top) = (size.0 as i32 / 2 + s.left, size.1 as i32 / 2 + s.top);
            for y in 0..size.1 as i32 {
                for x in 0..size.0 as i32 {
                    let (sx, sy) = (x - left, y - top);
                    if (0..s.width as i32).contains(&sx) && (0..s.height as i32).contains(&sy) {
                        let at = ((y as u32 * size.0 + x as u32) * 4) as usize;
                        out.data[at..at + 4].copy_from_slice(&s.data[sy as usize * s.width + sx as usize]);
                    }
                }
            }
        }
        out
    }

    fn render(&mut self, look: &Look) -> Sprite {
        let text = &look.text;
        let l = layout(text, look.size.0, look.size.1);
        let (turn, scale) = (look.turn, look.scale);
        let (sin, cos) = turn.to_radians().sin_cos();
        let px = l.px * scale;
        let half = half_size(text, &l);
        let bend = Bend::new(text.bend, half);
        // From the text's own axes to pixels from its centre, and back.
        let place = |x: f32, y: f32| ((x * cos - y * sin) * scale, (x * sin + y * cos) * scale);
        let unplace = |x: f32, y: f32| bend.back((x * cos + y * sin) / scale, (y * cos - x * sin) / scale);
        let glow = text.glow.clamp(0.0, 1.0);
        let reach = if glow > 0.0 { 0.3 + 0.5 * glow } else { 0.0 };
        let depth = text.depth.clamp(0.0, 1.0) * 0.2;
        // Script letters reach beyond their line, outlines and light too.
        let margin = l.px * (0.5 + text.outline * 0.2 + reach.max(depth) + if text.spoken == Spoken::Pop { 0.3 } else { 0.0 });
        let (hw, hh) = (bend.half[0] + margin, bend.half[1] + margin);
        let (ex, ey) = ((hw * cos.abs() + hh * sin.abs()) * scale, (hw * sin.abs() + hh * cos.abs()) * scale);
        let (left, top) = (-(ex.ceil() as i32), -(ey.ceil() as i32));
        let (width, height) = ((-left * 2) as usize, (-top * 2) as usize);
        let mut data = vec![[0u8; 4]; width * height];
        // The middle of a pixel in the text's axes.
        let spot = |x: usize, y: usize| unplace((x as i32 + left) as f32 + 0.5, (y as i32 + top) as f32 + 0.5);
        // A box with round corners in the text's axes: its middle and half
        // its size.
        let round_box = |data: &mut [[u8; 4]], mid: [f32; 2], half: [f32; 2], color: [u8; 3], alpha: f32| {
            let round = (l.px * 0.28).min(half[1]).min(half[0]);
            data.par_chunks_exact_mut(width).enumerate().for_each(|(y, row)| {
                for (x, p) in row.iter_mut().enumerate() {
                    let (u, v) = spot(x, y);
                    let (qx, qy) = ((u - mid[0]).abs() - half[0] + round, (v - mid[1]).abs() - half[1] + round);
                    let d = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - round;
                    over(p, color, (0.5 - d * scale).clamp(0.0, 1.0) * alpha);
                }
            });
        };
        if text.background && text.box_opacity > 0.0 {
            round_box(&mut data, [0.0, 0.0], half, text.box_color, text.box_opacity);
        }

        let there = |p: &&Placed| p.order < look.shown && (text.spoken != Spoken::Appear || look.word.is_some_and(|w| p.word <= w));
        let base = |line: usize| -l.h / 2.0 + l.line_h * (line as f32 + 0.5) + l.px * CAPS * 0.5;
        let still = (1.0, 0.0, 0.0);
        let mut groups = vec![Group { pieces: Vec::new(), color: None, grow: still }];
        for p in l.pieces.iter().filter(there) {
            // Which words stand out, and how.
            let color = match (text.spoken, look.word) {
                (Spoken::Colour | Spoken::Pop, Some(w)) if p.word == w => Some(text.spoken_color),
                (Spoken::Karaoke, Some(w)) if p.word <= w => Some(text.spoken_color),
                (Spoken::Box, Some(w)) if p.word == w => Some(readable(text.color, text.spoken_color)),
                _ => None,
            };
            let n = match (color, groups.iter().position(|g| g.color == color)) {
                (None, _) => 0,
                (_, Some(n)) if n > 0 => n,
                _ => {
                    groups.push(Group { pieces: Vec::new(), color, grow: still });
                    groups.len() - 1
                }
            };
            groups[n].pieces.push(p);
        }
        let mut boxes = Vec::new();
        for g in groups.iter_mut().skip(1) {
            let seen = |p: &&&Placed| p.piece != Piece::Blank && p.advance > 0.0;
            match text.spoken {
                Spoken::Pop => {
                    let (from, to) = g.pieces.iter().filter(seen).fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p.x), b.max(p.x + p.advance)));
                    let line = g.pieces.first().map_or(0, |p| p.line);
                    g.grow = (1.2, (from + to) / 2.0, base(line) - l.px * CAPS * 0.5);
                }
                Spoken::Box => {
                    // One for each line the word is on. The space after it
                    // does not count.
                    let range = look.word.and_then(|w| spoken_words(&text.text).into_iter().nth(w)).unwrap_or_default();
                    let letters = unicode_segmentation::UnicodeSegmentation::graphemes(&text.text[range], true).count();
                    let first = g.pieces.iter().map(|p| p.order).min().unwrap_or(0);
                    let mut line = None;
                    while let Some(n) = g.pieces.iter().map(|p| p.line).filter(|n| line.is_none_or(|l| *n > l)).min() {
                        line = Some(n);
                        let on = g.pieces.iter().filter(|p| p.line == n && p.order < first + letters);
                        let (from, to) = on.fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p.x), b.max(p.x + p.advance)));
                        if from < to {
                            let mid = [(from + to) / 2.0, base(n) - l.px * CAPS * 0.5];
                            boxes.push((mid, [(to - from) / 2.0 + l.px * 0.16, l.px * (CAPS * 0.5 + 0.24)]));
                        }
                    }
                }
                _ => {}
            }
        }

        // The letters of each group as one mask, and all of them together.
        let mut masks: Vec<Option<Vec<f32>>> = Vec::new();
        for g in &groups {
            let mut raster = Rasterizer::new(width, height);
            let mut any = false;
            for p in &g.pieces {
                let Piece::Glyph(f, id) = p.piece else { continue };
                let Some(outline) = face(f).font.outline(id) else { continue };
                any = true;
                let k = face(f).unit(l.px) * g.grow.0;
                let (x, y) = (g.grow.1 + (p.x - g.grow.1) * g.grow.0, g.grow.2 + (p.y - g.grow.2) * g.grow.0);
                let mid = p.advance * g.grow.0 / 2.0;
                let (ox, oy, a) = bend.there(x + mid, y);
                let (sa, ca) = a.sin_cos();
                let at = |q: Point| {
                    let (dx, dy) = (q.x * k - mid, -q.y * k);
                    let (x, y) = place(ox + dx * ca - dy * sa, oy + dx * sa + dy * ca);
                    ab_glyph_rasterizer::point(x - left as f32, y - top as f32)
                };
                for c in &outline.curves {
                    match *c {
                        OutlineCurve::Line(a, b) => raster.draw_line(at(a), at(b)),
                        OutlineCurve::Quad(a, b, c) => raster.draw_quad(at(a), at(b), at(c)),
                        OutlineCurve::Cubic(a, b, c, d) => raster.draw_cubic(at(a), at(b), at(c), at(d)),
                    }
                }
            }
            masks.push(any.then(|| {
                let mut mask = vec![0f32; width * height];
                raster.for_each_pixel(|i, v| mask[i] = v.min(1.0));
                mask
            }));
        }
        let drawn: Vec<&Vec<f32>> = masks.iter().flatten().collect();
        if !drawn.is_empty() {
            let edge = text.outline.clamp(0.0, 1.0) * 0.16 * px;
            let soft = if text.shadow { px * 0.14 } else { 0.0 };
            if edge > 0.0 || soft > 0.0 || glow > 0.0 || depth > 0.0 || !boxes.is_empty() {
                let all: Cow<Vec<f32>> = match drawn[..] {
                    [one] => Cow::Borrowed(one),
                    _ => Cow::Owned((0..width * height).map(|i| drawn.iter().map(|m| m[i]).fold(0.0, f32::max)).collect()),
                };
                let away = if edge > 0.0 || soft > 0.0 || glow > 0.0 { distance(&all, width, height) } else { Vec::new() };
                if glow > 0.0 {
                    let far = reach * px;
                    data.par_iter_mut().zip(&away).for_each(|(p, d)| {
                        let near = 1.0 - ((d - edge).max(0.0) / far).min(1.0);
                        // Bright at the letters, then a long faint tail.
                        over(p, text.glow_color, (0.55 * near.powi(6) + 0.6 * near.powi(2)).min(1.0) * (0.35 + 0.65 * glow));
                    });
                }
                if soft > 0.0 {
                    let drop = (px * 0.045).round() as usize;
                    for y in drop..height {
                        for x in 0..width {
                            let d = (away[(y - drop) * width + x] - edge).max(0.0) / soft;
                            if d < 1.0 {
                                over(&mut data[y * width + x], [0, 0, 0], 0.62 * (1.0 - d) * (1.0 - d));
                            }
                        }
                    }
                }
                let body = |i: usize| if edge > 0.0 { (edge + 0.5 - away[i]).clamp(0.0, 1.0) } else { all[i] };
                if depth > 0.0 {
                    // Its sides: the letters drawn along to the lower right.
                    let far = (depth * px).round().max(1.0) as usize;
                    let mut above = vec![(0f32, 0usize); width + 1];
                    for y in 0..height {
                        let mut row = vec![(0f32, 0usize); width + 1];
                        for x in 0..width {
                            let (own, (from, steps)) = (body(y * width + x), above[x]);
                            row[x + 1] = if own >= from || steps >= far { (own, 0) } else { (from, steps + 1) };
                            over(&mut data[y * width + x], text.depth_color, row[x + 1].0);
                        }
                        above = row;
                    }
                }
                if edge > 0.0 {
                    data.par_iter_mut().zip(&away).for_each(|(p, d)| over(p, text.outline_color, (edge + 0.5 - d).clamp(0.0, 1.0)));
                }
                // Over the shadow and the outline, so that the word in it stays
                // clean.
                for (mid, half) in boxes {
                    round_box(&mut data, mid, half, text.spoken_color, 1.0);
                }
            }
            for (g, mask) in groups.iter().zip(&masks) {
                let Some(mask) = mask else { continue };
                let color = g.color.unwrap_or(text.color);
                let Some(feet) = text.gradient.filter(|_| g.color.is_none()) else {
                    data.par_iter_mut().zip(mask).for_each(|(p, m)| over(p, color, *m));
                    continue;
                };
                // From the top of the capitals down to the line.
                data.par_chunks_exact_mut(width).zip(mask.par_chunks_exact(width)).enumerate().for_each(|(y, (row, mask))| {
                    for (x, (p, m)) in row.iter_mut().zip(mask).enumerate().filter(|(_, (_, m))| **m > 0.0) {
                        let v = spot(x, y).1;
                        let line = ((v + l.h / 2.0) / l.line_h).max(0.0) as usize;
                        let t = 1.0 - ((base(line) - v) / (l.px * CAPS)).clamp(0.0, 1.0);
                        over(p, std::array::from_fn(|c| (color[c] as f32 + (feet[c] as f32 - color[c] as f32) * t).round() as u8), *m);
                    }
                });
            }
        }

        // Emoji keep their own colours.
        for p in l.pieces.iter().filter(there) {
            let Piece::Emoji(what) = &p.piece else { continue };
            let want = (px.ceil() as u32).clamp(16, 512);
            let picture = self.emoji.entry((what.clone(), want)).or_insert_with(|| emoji(what, want).map(Arc::new)).clone();
            let Some(picture) = picture.filter(|f| f.width > 0 && f.height > 0) else { continue };
            // A square a little bigger than the capitals, centred on them.
            let side = l.px * 0.98;
            let (mx, my, a) = bend.there(p.x + l.px * 0.525, p.y - l.px * CAPS * 0.5);
            let (cx, cy) = place(mx, my);
            let (sin, cos) = (turn.to_radians() + a).sin_cos();
            let reach = (side * scale * 0.71).ceil() as i32;
            let (x0, x1) = ((cx as i32 - reach - left).max(0) as usize, ((cx as i32 + reach - left).max(0) as usize).min(width));
            let (y0, y1) = ((cy as i32 - reach - top).max(0) as usize, ((cy as i32 + reach - top).max(0) as usize).min(height));
            for y in y0..y1 {
                for x in x0..x1 {
                    let (dx, dy) = ((x as i32 + left) as f32 + 0.5 - cx, (y as i32 + top) as f32 + 0.5 - cy);
                    let (u, v) = ((dx * cos + dy * sin) / scale / side + 0.5, (dy * cos - dx * sin) / scale / side + 0.5);
                    if (0.0..1.0).contains(&u) && (0.0..1.0).contains(&v) {
                        let c = soft_pixel(&picture, u * picture.width as f32 - 0.5, v * picture.height as f32 - 0.5);
                        let a = c[3];
                        if a > 0.0 {
                            over(&mut data[y * width + x], [c[0] as u8, c[1] as u8, c[2] as u8], a / 255.0);
                        }
                    }
                }
            }
        }
        Sprite { width, height, left, top, data }
    }
}

/// The colour (not premultiplied) and alpha of `f` between its pixels.
fn soft_pixel(f: &Frame, x: f32, y: f32) -> [f32; 4] {
    let (x, y) = (x.clamp(0.0, f.width as f32 - 1.0), y.clamp(0.0, f.height as f32 - 1.0));
    let (x0, y0) = (x as u32, y as u32);
    let (x1, y1) = ((x0 + 1).min(f.width - 1), (y0 + 1).min(f.height - 1));
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let mut sum = [0f32; 4];
    for (xx, yy, w) in [(x0, y0, (1.0 - fx) * (1.0 - fy)), (x1, y0, fx * (1.0 - fy)), (x0, y1, (1.0 - fx) * fy), (x1, y1, fx * fy)] {
        let p = f.pixel(xx, yy);
        let a = p[3] as f32 * w;
        for c in 0..3 {
            sum[c] += p[c] as f32 * a;
        }
        sum[3] += a;
    }
    if sum[3] > 0.0 {
        for c in 0..3 {
            sum[c] /= sum[3];
        }
    }
    sum
}

/// Puts `color` at `alpha` over a premultiplied pixel.
#[inline]
fn over(p: &mut [u8; 4], color: [u8; 3], alpha: f32) {
    if alpha <= 0.002 {
        return;
    }
    let a = (alpha.min(1.0) * 256.0) as u32;
    for c in 0..3 {
        p[c] = ((p[c] as u32 * (256 - a) + color[c] as u32 * a) >> 8) as u8;
    }
    p[3] = (((p[3] as u32 * (256 - a)) >> 8) + ((255 * a) >> 8)).min(255) as u8;
}

/// Distance of every pixel to the nearest one inside the mask, in pixels.
fn distance(mask: &[f32], width: usize, height: usize) -> Vec<f32> {
    const FAR: f32 = 1e9;
    // Along the rows first.
    let mut grid = vec![FAR; width * height];
    grid.par_chunks_exact_mut(width).zip(mask.par_chunks_exact(width)).for_each(|(row, mask)| {
        let mut last = FAR;
        for (d, m) in row.iter_mut().zip(mask) {
            last = if *m >= 0.5 { 0.0 } else { last + 1.0 };
            *d = last;
        }
        last = FAR;
        for d in row.iter_mut().rev() {
            last = if *d == 0.0 { 0.0 } else { last + 1.0 };
            *d = d.min(last);
        }
    });
    // Then down the columns, combining: the lowest of a set of parabolas.
    let columns: Vec<Vec<f32>> = (0..width)
        .into_par_iter()
        .map(|x| {
            let f = |y: usize| {
                let d = grid[y * width + x];
                if d >= FAR { FAR } else { d * d }
            };
            let mut out = vec![FAR.sqrt(); height];
            let mut hull: Vec<(usize, f32)> = Vec::new();
            for q in 0..height {
                let fq = f(q);
                if fq >= FAR {
                    continue;
                }
                let mut from = f32::MIN;
                while let Some(&(v, z)) = hull.last() {
                    let s = ((fq + (q * q) as f32) - (f(v) + (v * v) as f32)) / (2.0 * (q as f32 - v as f32));
                    if s <= z {
                        hull.pop();
                    } else {
                        from = s;
                        break;
                    }
                }
                hull.push((q, from));
            }
            let mut k = 0;
            for (y, o) in out.iter_mut().enumerate() {
                if hull.is_empty() {
                    break;
                }
                while k + 1 < hull.len() && hull[k + 1].1 < y as f32 {
                    k += 1;
                }
                let dy = y as f32 - hull[k].0 as f32;
                *o = (dy * dy + f(hull[k].0)).sqrt();
            }
            out
        })
        .collect();
    let mut out = vec![0f32; width * height];
    out.par_chunks_exact_mut(width).enumerate().for_each(|(y, row)| {
        for (o, column) in row.iter_mut().zip(&columns) {
            *o = column[y];
        }
    });
    out
}

/// Lays a drawn text over the frame with its top left corner at `(x, y)`.
fn put(s: &Sprite, x: i32, y: i32, alpha: f32, out: &mut Frame) {
    let (x0, x1) = (x.max(0), (x + s.width as i32).min(out.width as i32));
    let (y0, y1) = (y.max(0), (y + s.height as i32).min(out.height as i32));
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let a = (alpha * 256.0) as u32;
    let stride = out.width as usize * 4;
    out.data.par_chunks_exact_mut(stride).skip(y0 as usize).take((y1 - y0) as usize).enumerate().for_each(|(n, row)| {
        let from = ((y0 - y) as usize + n) * s.width + (x0 - x) as usize;
        let src = &s.data[from..from + (x1 - x0) as usize];
        for (px, p) in row[x0 as usize * 4..x1 as usize * 4].chunks_exact_mut(4).zip(src) {
            if p[3] == 0 {
                continue;
            }
            let keep = 256 - (((p[3] as u32 + 1) * a) >> 8);
            for c in 0..3 {
                px[c] = ((px[c] as u32 * keep + p[c] as u32 * a) >> 8).min(255) as u8;
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::TextFont;

    fn text(s: &str) -> TextOverlay {
        TextOverlay { text: s.into(), size: 0.2, font: TextFont::Clean, shadow: false, ..Default::default() }
    }

    fn draw(t: &TextOverlay, w: u32, h: u32) -> Frame {
        let mut f = Frame::new(w, h);
        TextPainter::default().draw(t, 0.0, Pose::default(), &mut f);
        f
    }

    fn lit(f: &Frame) -> usize {
        f.data.chunks_exact(4).filter(|p| p[0] > 128).count()
    }

    #[test]
    fn every_font_draws_latin_and_cyrillic() {
        for font in TextFont::ALL {
            for s in ["Hello", "Привет", "Oʻzbekiston Ўзбек Қ Ғ Ҳ"] {
                let t = TextOverlay { font, ..text(s) };
                let l = layout(&t, 1920, 1080);
                assert!(l.pieces.iter().all(|p| p.piece != Piece::Blank), "{font:?} {s}");
                assert!(lit(&draw(&TextOverlay { size: 0.1, ..t }, 960, 540)) > 200, "{font:?} {s}");
            }
        }
    }

    #[test]
    fn all_fonts_look_about_as_big() {
        let height = |font| {
            let f = draw(&TextOverlay { font, size: 0.5, ..text("H") }, 400, 400);
            let rows: Vec<u32> = (0..400).filter(|y| (0..400).any(|x| f.pixel(x, *y)[0] > 128)).collect();
            (rows[rows.len() - 1] - rows[0]) as f32
        };
        let first = height(TextFont::Classic);
        for font in TextFont::ALL {
            assert!((height(font) - first).abs() <= first * 0.06, "{font:?} {} {first}", height(font));
        }
    }

    #[test]
    fn outline_box_and_opacity() {
        let plain = lit(&draw(&text("HI"), 400, 200));
        let mut t = text("HI");
        t.color = [255, 0, 0];
        t.outline = 1.0;
        t.outline_color = [255, 255, 255];
        let f = draw(&t, 400, 200);
        let ring = f.data.chunks_exact(4).filter(|p| p[1] > 200).count();
        assert!(ring > plain / 3, "{ring} {plain}");
        // A box covers its corner region; half see-through text is grey.
        let mut t = text("HI");
        (t.background, t.box_color, t.box_opacity) = (true, [0, 255, 0], 1.0);
        let b = text_bounds(&t, 400, 200);
        assert_eq!(draw(&t, 400, 200).pixel(b[0] as u32 + 4, 100)[1], 255);
        let mut t = text("H");
        (t.size, t.opacity) = (1.0, 0.5);
        let max = draw(&t, 200, 200).data.chunks_exact(4).map(|p| p[0]).max().unwrap();
        assert!((max as i32 - 127).abs() < 4, "{max}");
    }

    #[test]
    fn turned_text_stands_up() {
        let mut t = text("wide words");
        let q = text_quad(&t, 400, 400);
        assert!((q[1][1] - q[0][1]).abs() < 0.01);
        t.rotation = 90.0;
        let f = draw(&t, 400, 400);
        let xs = (0..400).filter(|x| (0..400).any(|y| f.pixel(*x, y)[0] > 128)).count();
        let ys = (0..400).filter(|y| (0..400).any(|x| f.pixel(x, *y)[0] > 128)).count();
        assert!(ys > xs * 3, "{xs} x {ys}");
        let q = text_quad(&t, 400, 400);
        assert!((q[1][0] - q[0][0]).abs() < 0.01 && q[1][1] > q[0][1]);
    }

    #[test]
    fn typing_reveals_letters_in_place() {
        let t = text("ABCDEF");
        let mut p = TextPainter::default();
        let (mut half, mut all) = (Frame::new(600, 200), Frame::new(600, 200));
        p.draw(&t, 0.0, Pose { reveal: 0.5, ..Pose::default() }, &mut half);
        p.draw(&t, 0.0, Pose::default(), &mut all);
        assert!(lit(&half) > 0 && lit(&half) < lit(&all));
        // Written letters are where they will stay.
        assert!(half.data.chunks_exact(4).zip(all.data.chunks_exact(4)).all(|(h, a)| h[0] <= a[0].saturating_add(1)));
    }

    #[test]
    fn words_stand_out_when_they_are_said() {
        let mut t = text("one two three");
        (t.size, t.duration, t.spoken_color, t.words) = (0.2, 3.0, [255, 0, 0], vec![0.0, 1.0, 2.0]);
        let look = |t: &TextOverlay, at: f64| {
            let mut f = Frame::new(900, 300);
            TextPainter::default().draw(t, at, Pose::default(), &mut f);
            f
        };
        // How many pixels of a colour there are, and where on average.
        let count = |f: &Frame, red: bool| {
            let at: Vec<usize> = f.data.chunks_exact(4).enumerate().filter(|(_, p)| p[0] > 200 && (p[1] < 60) == red).map(|(i, _)| i % 900).collect();
            (at.len(), at.iter().sum::<usize>() / at.len().max(1))
        };
        t.spoken = Spoken::Colour;
        let (first, last) = (count(&look(&t, 0.5), true), count(&look(&t, 2.5), true));
        assert!(first.0 > 100 && last.0 > 100 && first.1 < 350 && last.1 > 500, "{first:?} {last:?}");
        t.spoken = Spoken::Karaoke;
        assert_eq!(count(&look(&t, 2.5), false).0, 0, "all said");
        t.spoken = Spoken::Appear;
        assert!(lit(&look(&t, 0.5)) * 2 < lit(&look(&t, 2.5)));
        t.spoken = Spoken::Box;
        assert!(count(&look(&t, 0.5), true).0 > first.0 * 2);
        // An outline does not run into the box: captions have a black one, and
        // black letters in it could not be read.
        let boxed = |outline: f32| {
            let t = TextOverlay { outline, outline_color: [0, 0, 0], spoken_color: [250, 204, 21], ..t.clone() };
            look(&t, 0.5).data.chunks_exact(4).filter(|p| p[0] > 200 && p[1] > 160 && p[2] < 90).count()
        };
        let (with, without) = (boxed(0.45), boxed(0.0));
        assert!(without > 100 && with * 20 > without * 19, "{with} of {without}");
        t.spoken = Spoken::Pop;
        assert!(count(&look(&t, 0.5), true).0 > first.0 * 5 / 4);
        t.spoken = Spoken::Single;
        let middle = count(&look(&t, 1.5), false);
        assert!(middle.1.abs_diff(450) < 20, "it stands in the middle: {middle:?}");
        // Without times the words share the text's time.
        t.words.clear();
        let times = word_times(&t);
        assert_eq!(times.len(), 3);
        assert!(times[0] == 0.0 && times[2] > times[1] && times[2] < 3.0);
    }

    #[test]
    fn bent_text_stays_in_its_box() {
        for bend in [-1.0, -0.4, 0.15, 0.6, 1.0] {
            let t = TextOverlay { bend, size: 0.08, ..text("a text on a circle") };
            let f = draw(&t, 600, 600);
            let b = text_bounds(&t, 600, 600);
            let mut seen = [f32::MAX, f32::MAX, 0.0, 0.0];
            for y in 0..600u32 {
                for x in 0..600u32 {
                    if f.pixel(x, y)[0] > 128 {
                        let (x, y) = (x as f32, y as f32);
                        seen = [x.min(seen[0]), y.min(seen[1]), x.max(seen[2]), y.max(seen[3])];
                    }
                }
            }
            assert!(seen[0] >= b[0] && seen[1] >= b[1] && seen[2] <= b[2] && seen[3] <= b[3], "{bend}: {seen:?} in {b:?}");
            assert!((b[0] + b[2] - 600.0).abs() < 0.1 && (b[1] + b[3] - 600.0).abs() < 0.1);
            // Bent back it is where it was.
            let bent = Bend::new(bend, [200.0, 40.0]);
            let (x, y, _) = bent.there(-120.0, 13.0);
            let (x, y) = bent.back(x, y);
            assert!((x + 120.0).abs() < 0.01 && (y - 13.0).abs() < 0.01);
        }
        assert!(text_bounds(&TextOverlay { bend: 1.0, ..text("a text on a circle") }, 600, 600)[1] < text_bounds(&text("a text on a circle"), 600, 600)[1]);
    }

    #[test]
    fn colours_run_down_and_light_shines() {
        let t = TextOverlay { color: [255, 0, 0], gradient: Some([0, 0, 255]), size: 0.6, ..text("H") };
        let f = draw(&t, 300, 300);
        let column = (0..300).max_by_key(|x| (0..300).filter(|y| f.pixel(*x, *y)[3] > 0 && (f.pixel(*x, *y)[0] as u32 + f.pixel(*x, *y)[2] as u32) > 200).count()).unwrap();
        let ink: Vec<[u8; 4]> = (0..300).map(|y| f.pixel(column, y)).filter(|p| p[0] as u32 + p[2] as u32 > 200).collect();
        assert!(ink[2][0] > 220 && ink[ink.len() - 3][2] > 220, "{:?} {:?}", ink[2], ink[ink.len() - 3]);
        let near = |t: &TextOverlay| draw(t, 300, 300).data.chunks_exact(4).filter(|p| p[1] > 30).count();
        let t = text("HI");
        let bright = near(&TextOverlay { glow: 1.0, glow_color: [0, 255, 0], ..t.clone() });
        assert!(bright > near(&t) * 2);
        let deep = near(&TextOverlay { depth: 1.0, depth_color: [0, 255, 0], ..t.clone() });
        assert!(deep > near(&t) * 5 / 4);
    }

    #[test]
    fn alone_it_has_nothing_behind_it() {
        let f = TextPainter::default().alone(&text("A"), (200, 100));
        assert_eq!(f.pixel(0, 0), [0, 0, 0, 0]);
        assert!(lit(&f) > 50);
    }
}
