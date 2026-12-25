//! Draws text layers: lettering, line breaks, outline, shadow, box, turning
//! and the poses of the in / out animations.
//!
//! A text is drawn once into a small transparent picture and kept, so a
//! still caption costs next to nothing per frame.

use crate::media::Frame;
use crate::model::{TextAlign, TextFont, TextOverlay};
use crate::motion::Pose;
use ab_glyph::{Font, FontRef, GlyphId, OutlineCurve, Point, PxScale, ScaleFont, VariableFont};
use ab_glyph_rasterizer::Rasterizer;
use rayon::prelude::*;
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

/// How tall capitals are compared to the text's size, for every font (what
/// the first font has).
const CAPS: f32 = 0.626;
/// The widest a line may get before it breaks, as a share of the frame.
const MAX_LINE: f32 = 0.94;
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

struct Face {
    font: FontRef<'static>,
    /// From the text's size to this font's own, so all look equally big.
    scale: f32,
}

fn face(bytes: &'static [u8], weight: Option<f32>) -> Face {
    let mut font = FontRef::try_from_slice(bytes).expect("bundled font is valid");
    if let Some(w) = weight {
        font.set_variation(b"wght", w);
    }
    let caps = font.outline(font.glyph_id('H')).map_or(0.7, |o| (o.bounds.max.y - o.bounds.min.y).abs() / font.height_unscaled());
    Face { font, scale: CAPS / caps.max(0.2) }
}

/// The file of a font a text can have.
pub fn font_file(font: TextFont) -> &'static [u8] {
    match font {
        TextFont::Classic => include_bytes!("../assets/DejaVuSans-Bold.ttf"),
        TextFont::Clean => include_bytes!("../assets/fonts/Inter-Bold.ttf"),
        TextFont::Bold => include_bytes!("../assets/fonts/Montserrat-ExtraBold.ttf"),
        TextFont::Tall => include_bytes!("../assets/fonts/Oswald-SemiBold.ttf"),
        TextFont::Elegant => include_bytes!("../assets/fonts/PlayfairDisplay.ttf"),
        TextFont::Hand => include_bytes!("../assets/fonts/Caveat-Bold.ttf"),
        TextFont::Script => include_bytes!("../assets/fonts/Pacifico-Regular.ttf"),
        TextFont::Wide => include_bytes!("../assets/fonts/Unbounded-ExtraBold.ttf"),
        TextFont::Heavy => include_bytes!("../assets/fonts/RubikMonoOne-Regular.ttf"),
        TextFont::Pixel => include_bytes!("../assets/fonts/PressStart2P-Regular.ttf"),
    }
}

/// The licence of the bundled fonts.
pub const FONT_LICENCE: &str = include_str!("../assets/fonts/OFL.txt");
pub const DEJAVU_LICENCE: &str = include_str!("../assets/DejaVu-LICENSE.txt");

/// Every font, in the order of [`TextFont`]'s variants.
fn faces() -> &'static [Face; 10] {
    static FACES: OnceLock<[Face; 10]> = OnceLock::new();
    FACES.get_or_init(|| {
        [
            TextFont::Classic,
            TextFont::Clean,
            TextFont::Bold,
            TextFont::Tall,
            TextFont::Elegant,
            TextFont::Hand,
            TextFont::Script,
            TextFont::Wide,
            TextFont::Heavy,
            TextFont::Pixel,
        ]
        .map(|f| face(font_file(f), (f == TextFont::Elegant).then_some(700.0)))
    })
}

/// One letter or emoji of a text.
#[derive(Clone, Debug, PartialEq)]
enum Piece {
    Glyph(usize, GlyphId),
    Emoji(String),
    /// Something no font has: keeps its place, draws nothing.
    Blank,
}

struct Placed {
    piece: Piece,
    /// Left end of its baseline, from the centre of the text.
    x: f32,
    y: f32,
}

struct Layout {
    /// The text's size in pixels.
    px: f32,
    pieces: Vec<Placed>,
    w: f32,
    h: f32,
}

fn is_emoji(c: char) -> bool {
    matches!(c as u32, 0x1F000..=0x1FAFF | 0x2600..=0x27BF | 0x2B00..=0x2BFF | 0x2300..=0x23FF | 0x25AA..=0x25FE | 0x3030 | 0x303D | 0x3297 | 0x3299)
}

/// Splits text into what is drawn as one: single characters, and whole emoji
/// (with skin tones, flags and joined families kept together).
fn clusters(text: &str) -> Vec<&str> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut out = Vec::new();
    let mut i = 0;
    let extends = |c: char| matches!(c as u32, 0xFE0E | 0xFE0F | 0x20E3 | 0x200D | 0x1F3FB..=0x1F3FF | 0xE0020..=0xE007F);
    let flag = |c: char| (0x1F1E6..=0x1F1FF).contains(&(c as u32));
    while i < chars.len() {
        let start = i;
        let first = chars[i].1;
        i += 1;
        if flag(first) && i < chars.len() && flag(chars[i].1) {
            i += 1;
        }
        while i < chars.len() && (extends(chars[i].1) || chars[i - 1].1 == '\u{200D}') {
            i += 1;
        }
        let end = chars.get(i).map_or(text.len(), |c| c.0);
        out.push(&text[chars[start].0..end]);
    }
    out
}

fn piece(cluster: &str, font: usize) -> Piece {
    let first = cluster.chars().next().unwrap_or(' ');
    if is_emoji(first) || cluster.contains(['\u{20E3}', '\u{FE0F}']) {
        return Piece::Emoji(cluster.to_owned());
    }
    // The chosen font, else one that has the letter.
    for f in [font, 1, 0] {
        let id = faces()[f].font.glyph_id(first);
        if id.0 != 0 {
            return Piece::Glyph(f, id);
        }
    }
    Piece::Blank
}

fn layout(text: &TextOverlay, width: u32, height: u32) -> Layout {
    let px = (text.size * height as f32).max(4.0);
    let font = text.font as usize;
    let own = faces()[font].font.as_scaled(PxScale::from(px * faces()[font].scale));
    let line_h = (own.height() + own.line_gap()).min(px * 1.3);
    // The letters of a line sit in its middle whatever the font's metrics.
    let base = line_h * 0.5 + px * CAPS * 0.5;
    let max_w = width as f32 * MAX_LINE;
    let advance = |p: &Piece, prev: Option<&Piece>| match p {
        Piece::Glyph(f, id) => {
            let scaled = faces()[*f].font.as_scaled(PxScale::from(px * faces()[*f].scale));
            let kern = match prev {
                Some(Piece::Glyph(g, before)) if g == f => scaled.kern(*before, *id),
                _ => 0.0,
            };
            (kern, scaled.h_advance(*id))
        }
        Piece::Emoji(_) => (0.0, px * 1.05),
        Piece::Blank => (0.0, px * 0.3),
    };

    let mut lines: Vec<(Vec<(Piece, f32)>, f32)> = Vec::new();
    for paragraph in text.text.split('\n') {
        // Letters with their left ends; where the last space was, to break at.
        let mut line: Vec<(Piece, f32)> = Vec::new();
        let (mut x, mut space) = (0f32, None::<(usize, f32)>);
        for cluster in clusters(paragraph) {
            let p = piece(cluster, font);
            let (kern, adv) = advance(&p, line.last().map(|l| &l.0));
            let white = cluster.starts_with(char::is_whitespace);
            if !white && x + kern + adv > max_w && !line.is_empty() {
                let (cut, end) = space.unwrap_or((line.len(), x));
                let rest = line.split_off(cut);
                let from = rest.first().map_or(x, |r| r.1);
                lines.push((std::mem::take(&mut line), end));
                line = rest.into_iter().map(|(p, at)| (p, at - from)).collect();
                x -= from;
                space = None;
            }
            line.push((p, x + kern));
            let before = x;
            x += kern + adv;
            if white {
                // Break after the space; the line ends before it.
                space = Some((line.len(), before));
            }
        }
        lines.push((line, x));
    }

    let w = lines.iter().map(|l| l.1).fold(0.0, f32::max);
    let h = line_h * lines.len() as f32;
    let mut pieces = Vec::new();
    for (n, (line, line_w)) in lines.into_iter().enumerate() {
        let left = match text.align {
            TextAlign::Left => -w / 2.0,
            TextAlign::Center => -line_w / 2.0,
            TextAlign::Right => w / 2.0 - line_w,
        };
        let y = -h / 2.0 + line_h * n as f32 + base;
        pieces.extend(line.into_iter().map(|(piece, x)| Placed { piece, x: left + x, y }));
    }
    Layout { px, pieces, w, h }
}

/// Space around the letters inside the box.
fn padding(text: &TextOverlay, px: f32) -> f32 {
    px * if text.background { 0.34 } else { 0.3 }
}

/// Pixel rectangle `[x0, y0, x1, y1]` a text covers in a frame of the given
/// size before it is turned (including the space around it).
pub fn text_bounds(text: &TextOverlay, width: u32, height: u32) -> [f32; 4] {
    // One with keyframes keeps its lines while it grows.
    let (size, scale) = crate::keys::text_layout(text);
    let l = if scale == 1.0 { layout(text, width, height) } else { layout(&TextOverlay { size, ..text.clone() }, width, height) };
    let pad = padding(text, l.px);
    let (cx, cy) = (text.x * width as f32, text.y * height as f32);
    let (hw, hh) = ((l.w / 2.0 + pad) * scale, (l.h / 2.0 + pad * 0.6) * scale);
    [cx - hw, cy - hh, cx + hw, cy + hh]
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
#[derive(PartialEq, Clone)]
struct Look {
    text: String,
    numbers: [f32; 7],
    colors: [[u8; 3]; 3],
    flags: (bool, bool, TextFont, TextAlign),
    shown: usize,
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

impl TextPainter {
    /// Draws `text` over `out`, in the given pose.
    pub fn draw(&mut self, text: &TextOverlay, pose: Pose, out: &mut Frame) {
        let alpha = (text.opacity.clamp(0.0, 1.0) * pose.alpha).clamp(0.0, 1.0);
        if alpha <= 0.0 || pose.scale <= 0.001 || text.text.trim().is_empty() {
            return;
        }
        let count = clusters(&text.text).iter().filter(|c| **c != "\n").count();
        let look = Look {
            text: text.text.clone(),
            numbers: [text.size, text.outline, text.box_opacity, text.rotation + pose.turn, pose.scale, 0.0, 0.0],
            colors: [text.color, text.box_color, text.outline_color],
            flags: (text.background, text.shadow, text.font, text.align),
            shown: if pose.reveal >= 1.0 { usize::MAX } else { (count as f32 * pose.reveal).round() as usize },
            size: (out.width, out.height),
        };
        let sprite = match self.kept.iter().position(|(l, _)| *l == look) {
            Some(i) => {
                let hit = self.kept.remove(i);
                let sprite = hit.1.clone();
                self.kept.push(hit);
                sprite
            }
            None => {
                let sprite = Arc::new(self.render(text, &look));
                self.kept.push((look, sprite.clone()));
                if self.kept.len() > KEEP {
                    self.kept.remove(0);
                }
                sprite
            }
        };
        let cx = ((text.x + pose.dx) * out.width as f32).round() as i32;
        let cy = ((text.y + pose.dy) * out.height as f32).round() as i32;
        put(&sprite, cx + sprite.left, cy + sprite.top, alpha, out);
    }

    fn render(&mut self, text: &TextOverlay, look: &Look) -> Sprite {
        let l = layout(text, look.size.0, look.size.1);
        let (turn, scale) = (look.numbers[3], look.numbers[4]);
        let (sin, cos) = turn.to_radians().sin_cos();
        let px = l.px * scale;
        // From the text's own axes to pixels from its centre.
        let place = |x: f32, y: f32| ((x * cos - y * sin) * scale, (x * sin + y * cos) * scale);
        // Script letters reach beyond their line, outlines and shadows too.
        let margin = l.px * (0.75 + text.outline * 0.2);
        let (hw, hh) = (l.w / 2.0 + margin, l.h / 2.0 + margin);
        let (ex, ey) = ((hw * cos.abs() + hh * sin.abs()) * scale, (hw * sin.abs() + hh * cos.abs()) * scale);
        let (left, top) = (-(ex.ceil() as i32), -(ey.ceil() as i32));
        let (width, height) = ((-left * 2) as usize, (-top * 2) as usize);
        let mut data = vec![[0u8; 4]; width * height];

        if text.background && text.box_opacity > 0.0 {
            let pad = padding(text, l.px);
            let half = [l.w / 2.0 + pad, l.h / 2.0 + pad * 0.6];
            let round = (l.px * 0.28).min(half[1]);
            data.par_chunks_exact_mut(width).enumerate().for_each(|(y, row)| {
                for (x, p) in row.iter_mut().enumerate() {
                    let (dx, dy) = ((x as i32 + left) as f32 + 0.5, (y as i32 + top) as f32 + 0.5);
                    let (u, v) = ((dx * cos + dy * sin) / scale, (dy * cos - dx * sin) / scale);
                    let (qx, qy) = (u.abs() - half[0] + round, v.abs() - half[1] + round);
                    let d = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - round;
                    over(p, text.box_color, (0.5 - d * scale).clamp(0.0, 1.0) * text.box_opacity);
                }
            });
        }

        // The letters as one mask.
        let mut raster = Rasterizer::new(width, height);
        let mut any = false;
        for p in l.pieces.iter().take(look.shown) {
            let Piece::Glyph(f, id) = p.piece else { continue };
            let Some(outline) = faces()[f].font.outline(id) else { continue };
            any = true;
            let k = l.px * faces()[f].scale / faces()[f].font.height_unscaled();
            let at = |q: Point| {
                let (x, y) = place(p.x + q.x * k, p.y - q.y * k);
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
        if any {
            let mut mask = vec![0f32; width * height];
            raster.for_each_pixel(|i, v| mask[i] = v.min(1.0));
            let edge = text.outline.clamp(0.0, 1.0) * 0.16 * px;
            let soft = if text.shadow { px * 0.14 } else { 0.0 };
            if edge > 0.0 || soft > 0.0 {
                let away = distance(&mask, width, height);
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
                if edge > 0.0 {
                    for (p, d) in data.iter_mut().zip(&away) {
                        over(p, text.outline_color, (edge + 0.5 - d).clamp(0.0, 1.0));
                    }
                }
            }
            for (p, m) in data.iter_mut().zip(&mask) {
                over(p, text.color, *m);
            }
        }

        // Emoji keep their own colours.
        for p in l.pieces.iter().take(look.shown) {
            let Piece::Emoji(what) = &p.piece else { continue };
            let want = (px.ceil() as u32).clamp(16, 512);
            let picture = self.emoji.entry((what.clone(), want)).or_insert_with(|| emoji(what, want).map(Arc::new)).clone();
            let Some(picture) = picture.filter(|f| f.width > 0 && f.height > 0) else { continue };
            // A square a little bigger than the capitals, centred on them.
            let side = l.px * 0.98;
            let (mx, my) = (p.x + l.px * 0.525, p.y - l.px * CAPS * 0.5);
            let (cx, cy) = place(mx, my);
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

    fn text(s: &str) -> TextOverlay {
        TextOverlay { text: s.into(), size: 0.2, font: TextFont::Clean, shadow: false, ..Default::default() }
    }

    fn draw(t: &TextOverlay, w: u32, h: u32) -> Frame {
        let mut f = Frame::new(w, h);
        TextPainter::default().draw(t, Pose::default(), &mut f);
        f
    }

    fn lit(f: &Frame) -> usize {
        f.data.chunks_exact(4).filter(|p| p[0] > 128).count()
    }

    #[test]
    fn long_lines_break_inside_the_frame() {
        let t = text("a caption that is much too long for one line of a phone video");
        let b = text_bounds(&t, 1080, 1920);
        assert!(b[2] - b[0] <= 1080.0 * 1.2, "{b:?}");
        let l = layout(&t, 1080, 1920);
        assert!(l.w <= 1080.0 * MAX_LINE + 0.5, "{}", l.w);
        assert!(l.h > l.px * 3.0);
        // A single word longer than a line is cut rather than lost.
        let l = layout(&text("Donaudampfschifffahrtsgesellschaftskapitän"), 400, 900);
        assert!(l.w <= 400.0 * MAX_LINE + 0.5);
        assert_eq!(l.pieces.len(), 42);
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
        p.draw(&t, Pose { reveal: 0.5, ..Pose::default() }, &mut half);
        p.draw(&t, Pose::default(), &mut all);
        assert!(lit(&half) > 0 && lit(&half) < lit(&all));
        // Written letters are where they will stay.
        assert!(half.data.chunks_exact(4).zip(all.data.chunks_exact(4)).all(|(h, a)| h[0] <= a[0].saturating_add(1)));
    }

    #[test]
    fn emoji_stay_whole() {
        assert_eq!(clusters("a👍🏽b"), ["a", "👍🏽", "b"]);
        assert_eq!(clusters("🇺🇿🇺🇸"), ["🇺🇿", "🇺🇸"]);
        assert_eq!(clusters("👨‍👩‍👧!"), ["👨‍👩‍👧", "!"]);
        assert_eq!(clusters("❤️1️⃣"), ["❤️", "1️⃣"]);
        assert_eq!(piece("❤️", 1), Piece::Emoji("❤️".into()));
        assert!(matches!(piece("7", 1), Piece::Glyph(1, _)));
    }
}
