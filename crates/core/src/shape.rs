//! Lays a text out: finds a font for every letter, joins letters as their
//! script wants it, breaks lines and puts them in the right order.

use crate::fonts::{face, own_font, system_font, East, CAPS};
use crate::model::{TextAlign, TextOverlay};
use ab_glyph::{Font, GlyphId, PxScale, ScaleFont};
use std::collections::VecDeque;
use std::ops::Range;
use std::sync::{Arc, Mutex, OnceLock};
use unicode_segmentation::UnicodeSegmentation;

/// The widest a line may get before it breaks, as a share of the frame.
pub(crate) const MAX_LINE: f32 = 0.94;

/// One letter or emoji of a text.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Piece {
    /// In which font (its number), and which of its letters.
    Glyph(usize, GlyphId),
    Emoji(String),
    /// Something no font has: keeps its place, draws nothing.
    Blank,
}

#[derive(Clone, Debug)]
pub(crate) struct Placed {
    pub piece: Piece,
    /// Left end of its baseline, from the centre of the text.
    pub x: f32,
    pub y: f32,
    /// How much room it takes along the line.
    pub advance: f32,
    pub line: usize,
    /// Which character of the text it belongs to, counted as people do, and
    /// which spoken word.
    pub order: usize,
    pub word: usize,
}

pub(crate) struct Layout {
    /// The text's size in pixels.
    pub px: f32,
    pub pieces: Vec<Placed>,
    pub w: f32,
    pub h: f32,
    pub line_h: f32,
    /// How many characters there are.
    pub count: usize,
}

fn is_emoji(c: char) -> bool {
    matches!(c as u32, 0x1F000..=0x1FAFF | 0x2600..=0x27BF | 0x2B00..=0x2BFF | 0x2300..=0x23FF | 0x25AA..=0x25FE | 0x3030 | 0x303D | 0x3297 | 0x3299)
}

/// Letters of scripts that write without spaces, each a word of its own.
fn stands_alone(c: char) -> bool {
    matches!(c as u32, 0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x323AF)
}

/// Scripts whose letters hang together: no space can go between them.
fn hangs_together(c: char) -> bool {
    matches!(c as u32, 0x0600..=0x07FF | 0x0840..=0x0DFF | 0x0E00..=0x0FFF | 0x1000..=0x109F | 0x1780..=0x17FF | 0x1800..=0x18AF | 0xFB50..=0xFDFF | 0xFE70..=0xFEFC)
}

/// The words of a text as they are spoken, one after another.
pub fn spoken_words(text: &str) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = Vec::new();
    let mut open = false;
    let mut alone = false;
    for (i, c) in text.char_indices() {
        let end = i + c.len_utf8();
        if c.is_whitespace() {
            (open, alone) = (false, false);
        } else if stands_alone(c) {
            out.push(i..end);
            (open, alone) = (true, true);
        } else if open && !(alone && c.is_alphanumeric()) {
            // Marks stay with the word before them.
            if let Some(last) = out.last_mut() {
                last.end = end;
            }
        } else {
            out.push(i..end);
            (open, alone) = (true, false);
        }
    }
    out
}

/// A character as people see it, and what is known about it.
struct Sign<'a> {
    text: &'a str,
    ink: Ink,
    rtl: u8,
    white: bool,
    order: usize,
    word: usize,
}

#[derive(Clone, Copy, PartialEq)]
enum Ink {
    Font(usize),
    Emoji,
    Blank,
}

fn ink(sign: &str, fonts: &[usize], east: East) -> Ink {
    let first = sign.chars().next().unwrap_or(' ');
    if is_emoji(first) || sign.contains(['\u{20E3}', '\u{FE0F}']) || matches!(first as u32, 0x1F1E6..=0x1F1FF) {
        return Ink::Emoji;
    }
    // The chosen font, else one that has all of it, else one that has most.
    let all = |f: usize| sign.chars().all(|c| matches!(c as u32, 0x200B..=0x200F | 0xFE00..=0xFE0F) || face(f).has(c));
    if let Some(f) = fonts.iter().find(|f| all(**f)) {
        return Ink::Font(*f);
    }
    if first.is_whitespace() {
        return Ink::Blank;
    }
    if let Some(f) = system_font(first, east) {
        return Ink::Font(f);
    }
    fonts.iter().find(|f| face(**f).has(first)).map_or(Ink::Blank, |f| Ink::Font(*f))
}

/// Signs that are written in one go: same font, same direction.
struct Run {
    pieces: Vec<Placed>,
    width: f32,
    rtl: u8,
    white: bool,
}

fn runs(signs: &[Sign], px: f32, spacing: f32) -> Vec<Run> {
    let mut out = Vec::new();
    let mut from = 0;
    while from < signs.len() {
        let s = &signs[from];
        let mut to = from + 1;
        while to < signs.len() && s.ink != Ink::Emoji && (signs[to].ink, signs[to].rtl, signs[to].white) == (s.ink, s.rtl, s.white) {
            to += 1;
        }
        let part = &signs[from..to];
        let mut run = Run { pieces: Vec::new(), width: 0.0, rtl: s.rtl, white: s.white };
        let mut add = |piece, sign: &Sign, dx: f32, dy: f32, advance: f32| {
            run.pieces.push(Placed { piece, x: run.width + dx, y: dy, advance, line: 0, order: sign.order, word: sign.word });
            run.width += advance;
        };
        match s.ink {
            Ink::Emoji => add(Piece::Emoji(s.text.to_owned()), s, 0.0, 0.0, px * 1.05 + spacing),
            Ink::Blank => part.iter().for_each(|s| add(Piece::Blank, s, 0.0, 0.0, px * 0.3 + spacing)),
            Ink::Font(f) => {
                let mut text = String::new();
                let mut starts = Vec::with_capacity(part.len());
                for s in part {
                    starts.push(text.len());
                    text += s.text;
                }
                let k = face(f).unit(px);
                let spacing = if text.contains(hangs_together) { 0.0 } else { spacing };
                let glyphs = face(f).shape(&text, s.rtl % 2 == 1);
                let owner = |at: usize| starts.partition_point(|s| *s <= at).saturating_sub(1);
                for (i, g) in glyphs.iter().enumerate() {
                    let n = owner(g.at);
                    // Room between letters goes after all parts of one.
                    let last = glyphs.get(i + 1).is_none_or(|next| owner(next.at) != n);
                    add(Piece::Glyph(f, g.id), &part[n], g.dx * k, -g.dy * k, g.advance * k + if last { spacing } else { 0.0 });
                }
            }
        }
        out.push(run);
        from = to;
    }
    out
}

/// Runs in the order they are seen: those to the left turn around.
fn in_sight(mut line: Vec<Run>) -> Vec<Run> {
    let top = line.iter().map(|r| r.rtl).max().unwrap_or(0);
    for level in (1..=top).rev() {
        let mut i = 0;
        while i < line.len() {
            let from = i;
            while i < line.len() && line[i].rtl >= level {
                i += 1;
            }
            line[from..i].reverse();
            i += 1;
        }
    }
    line
}

/// The last texts that were laid out: the same ones are asked for all the
/// time.
type Kept = Mutex<VecDeque<(TextOverlay, (u32, u32), Arc<Layout>)>>;

pub(crate) fn layout(text: &TextOverlay, width: u32, height: u32) -> Arc<Layout> {
    static KEPT: OnceLock<Kept> = OnceLock::new();
    // Only what the layout depends on.
    let key = TextOverlay {
        text: text.text.clone(),
        size: text.size,
        font: text.font,
        own_font: text.own_font.clone(),
        align: text.align,
        spacing: text.spacing,
        lines: text.lines,
        ..Default::default()
    };
    let kept = KEPT.get_or_init(Default::default);
    if let Some(l) = kept.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(k, size, _)| *size == (width, height) && *k == key) {
        return l.2.clone();
    }
    let l = Arc::new(lay_out(text, width, height));
    let mut kept = kept.lock().unwrap_or_else(|e| e.into_inner());
    if kept.len() >= 48 {
        kept.pop_front();
    }
    kept.push_back((key, (width, height), l.clone()));
    l
}

fn lay_out(text: &TextOverlay, width: u32, height: u32) -> Layout {
    let px = (text.size * height as f32).max(4.0);
    let font = text.own_font.as_deref().and_then(own_font).unwrap_or(text.font as usize);
    // Two of the app's own fonts have what the chosen one may lack.
    let fonts = [font, 1, 0];
    let own = face(font).font.as_scaled(PxScale::from(px * face(font).scale));
    let line_h = (own.height() + own.line_gap()).clamp(px * 0.9, px * 1.3) * text.lines.clamp(0.5, 3.0);
    // The letters of a line sit in its middle whatever the font's metrics.
    let base = line_h * 0.5 + px * CAPS * 0.5;
    let max_w = width as f32 * MAX_LINE;
    let spacing = text.spacing.clamp(-0.2, 1.0) * px;
    let east = East::of(&text.text);
    let words = spoken_words(&text.text);

    let mut lines: Vec<Vec<Run>> = Vec::new();
    let (mut order, mut start) = (0, 0);
    for paragraph in text.text.split('\n') {
        let bidi = unicode_bidi::BidiInfo::new(paragraph, None);
        let signs: Vec<(usize, Sign)> = paragraph
            .grapheme_indices(true)
            .map(|(at, g)| {
                order += 1;
                let white = g.chars().all(char::is_whitespace);
                let word = words.partition_point(|w| w.start <= start + at).saturating_sub(1);
                (at, Sign { text: g, ink: ink(g, &fonts, east), rtl: bidi.levels.get(at).map_or(0, |l| l.number()), white, order: order - 1, word })
            })
            .collect();
        start += paragraph.len() + 1;
        let (at, signs): (Vec<usize>, Vec<Sign>) = signs.into_iter().unzip();

        let mut line: Vec<Run> = Vec::new();
        let mut x = 0f32;
        let mut from = 0;
        for (end, _) in unicode_linebreak::linebreaks(paragraph) {
            let to = at.partition_point(|a| *a < end);
            if to <= from {
                continue;
            }
            let mut unit = runs(&signs[from..to], px, spacing);
            // What it needs; space at its end may hang over.
            let ink_w = |unit: &[Run]| {
                let tail: f32 = unit.iter().rev().take_while(|r| r.white).map(|r| r.width).sum();
                unit.iter().map(|r| r.width).sum::<f32>() - tail
            };
            let mut need = ink_w(&unit);
            if x + need > max_w && !line.is_empty() {
                lines.push(std::mem::take(&mut line));
                x = 0.0;
            }
            if need > max_w {
                // One word longer than a line is cut where it has to be.
                let mut wide = vec![0f32; to - from];
                for p in unit.iter().flat_map(|r| &r.pieces) {
                    wide[p.order - signs[from].order] += p.advance;
                }
                while to - from > 1 && need > max_w {
                    let mut sum = 0.0;
                    let mut fit = wide.iter().take_while(|w| { sum += **w; sum <= max_w }).count().clamp(1, to - from - 1);
                    let mut part = runs(&signs[from..from + fit], px, spacing);
                    // The last letter may need more without its neighbour.
                    while fit > 1 && ink_w(&part) > max_w {
                        fit -= 1;
                        part = runs(&signs[from..from + fit], px, spacing);
                    }
                    lines.push(part);
                    wide.drain(..fit);
                    from += fit;
                    unit = runs(&signs[from..to], px, spacing);
                    need = ink_w(&unit);
                }
            }
            x += unit.iter().map(|r| r.width).sum::<f32>();
            line.extend(unit);
            from = to;
        }
        lines.push(line);
    }

    // Space at the end of a line does not count.
    let lines: Vec<(Vec<Run>, f32)> = lines
        .into_iter()
        .map(|mut line| {
            while line.last().is_some_and(|r| r.white) {
                line.pop();
            }
            let w = line.iter().map(|r| r.width).sum::<f32>() - if line.is_empty() { 0.0 } else { spacing };
            (in_sight(line), w.max(0.0))
        })
        .collect();
    let w = lines.iter().map(|l| l.1).fold(0.0, f32::max);
    let h = line_h * lines.len() as f32;
    let mut pieces = Vec::new();
    for (n, (line, line_w)) in lines.into_iter().enumerate() {
        let mut x = match text.align {
            TextAlign::Left => -w / 2.0,
            TextAlign::Center => -line_w / 2.0,
            TextAlign::Right => w / 2.0 - line_w,
        };
        let y = -h / 2.0 + line_h * n as f32 + base;
        for run in line {
            pieces.extend(run.pieces.into_iter().map(|p| Placed { x: x + p.x, y: y + p.y, line: n, ..p }));
            x += run.width;
        }
    }
    Layout { px, pieces, w, h, line_h, count: order }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::TextFont;

    fn text(s: &str) -> TextOverlay {
        TextOverlay { text: s.into(), size: 0.2, font: TextFont::Clean, shadow: false, ..Default::default() }
    }

    #[test]
    fn long_lines_break_inside_the_frame() {
        let t = text("a caption that is much too long for one line of a phone video");
        let l = layout(&t, 1080, 1920);
        assert!(l.w <= 1080.0 * MAX_LINE + 0.5, "{}", l.w);
        assert!(l.h > l.px * 3.0);
        // A single word longer than a line is cut rather than lost.
        let l = layout(&text("Donaudampfschifffahrtsgesellschaftskapitän"), 400, 900);
        assert!(l.w <= 400.0 * MAX_LINE + 0.5);
        assert_eq!(l.pieces.len(), 42);
        // Chinese has no spaces to break at.
        let l = layout(&text("这是一个很长的字幕没有任何空格"), 400, 900);
        assert!(l.w <= 400.0 * MAX_LINE + 0.5 && l.h > l.line_h * 1.5);
    }

    #[test]
    fn emoji_stay_whole() {
        let pieces = |s: &str| layout(&text(s), 4000, 400).pieces.iter().map(|p| p.piece.clone()).collect::<Vec<_>>();
        assert!(matches!(&pieces("a👍🏽b")[..], [Piece::Glyph(..), Piece::Emoji(e), Piece::Glyph(..)] if e == "👍🏽"));
        assert_eq!(pieces("🇺🇿🇺🇸"), [Piece::Emoji("🇺🇿".into()), Piece::Emoji("🇺🇸".into())]);
        assert!(matches!(&pieces("👨‍👩‍👧!")[..], [Piece::Emoji(e), Piece::Glyph(..)] if e == "👨‍👩‍👧"));
        assert_eq!(pieces("❤️1️⃣"), [Piece::Emoji("❤️".into()), Piece::Emoji("1️⃣".into())]);
        assert!(matches!(&pieces("7")[..], [Piece::Glyph(1, _)]));
    }

    #[test]
    fn right_to_left_with_numbers() {
        // Hebrew, then a number: the number stands left of the words but
        // reads from left to right itself.
        let l = layout(&text("שלום 123"), 4000, 400);
        let x = |order: usize| l.pieces.iter().find(|p| p.order == order).unwrap().x;
        assert!(x(0) > x(3), "words run to the left");
        assert!(x(5) < x(3), "the number comes after them");
        assert!(x(5) < x(6) && x(6) < x(7), "but is not turned around");
        // An English line with a Hebrew word in it stays English.
        let l = layout(&text("say שלום now"), 4000, 400);
        let x = |order: usize| l.pieces.iter().find(|p| p.order == order).unwrap().x;
        assert!(x(0) < x(7) && x(7) < x(4) && x(4) < x(9));
    }

    #[test]
    fn letters_and_lines_spread() {
        let near = layout(&text("AB\nCD"), 4000, 1000);
        let far = layout(&TextOverlay { spacing: 0.5, lines: 2.0, ..text("AB\nCD") }, 4000, 1000);
        assert!((far.w - near.w - 100.0).abs() < 2.0, "one gap of half the size, none at the end: {} {}", near.w, far.w);
        assert!((far.h - near.h * 2.0).abs() < 1.0);
    }

    #[test]
    fn words_as_they_are_spoken() {
        let words = |s: &str| spoken_words(s).into_iter().map(|r| s[r].to_owned()).collect::<Vec<_>>();
        assert_eq!(words(" Hello, big  world!\nYes "), ["Hello,", "big", "world!", "Yes"]);
        assert_eq!(words("你好，世界 OK"), ["你", "好，", "世", "界", "OK"]);
        let l = layout(&text("Hello big world"), 4000, 400);
        assert_eq!(l.pieces.iter().map(|p| p.word).max(), Some(2));
        assert_eq!(l.pieces.iter().filter(|p| p.word == 1 && p.order > 5).count(), 4, "with the space after it");
    }
}
