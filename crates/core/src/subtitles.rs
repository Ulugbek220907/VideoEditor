//! Subtitle files (.srt and .vtt), and the captions of a project.

use crate::model::{Project, TextOverlay, MIN_CLIP};
use crate::shape::spoken_words;

/// The endings of files that can be read.
pub const SUBTITLE_EXT: [&str; 2] = ["srt", "vtt"];

/// One line of subtitles, times in seconds.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Line {
    pub start: f64,
    pub end: f64,
    pub text: String,
    /// When each word is said, from the line's start; empty if not known.
    pub words: Vec<f32>,
}

/// Reads a subtitle file.
pub fn read(file: &[u8]) -> Result<Vec<Line>, String> {
    let text = decode(file).replace("\r\n", "\n").replace('\r', "\n");
    let mut lines = Vec::new();
    let mut rows = text.lines().peekable();
    while let Some(row) = rows.next() {
        let Some((start, end)) = times(row) else { continue };
        let mut said = String::new();
        while let Some(row) = rows.peek() {
            if row.trim().is_empty() || times(row).is_some() {
                break;
            }
            said += rows.next().unwrap_or_default();
            said.push('\n');
        }
        // The number of the next one, where the empty line is missing.
        if rows.peek().is_some_and(|r| times(r).is_some()) {
            let cut = said.trim_end().rfind('\n').map_or(0, |n| n + 1);
            if said[cut..].trim().parse::<u32>().is_ok() {
                said.truncate(cut);
            }
        }
        let (text, words) = plain(&said, start);
        if !text.is_empty() && end > start {
            lines.push(Line { start, end, text, words });
        }
    }
    if lines.is_empty() {
        return Err("There are no subtitles in this file".into());
    }
    lines.sort_by(|a, b| a.start.total_cmp(&b.start));
    Ok(lines)
}

/// `00:01:02,500 --> 00:01:04.000`, with or without hours.
fn times(row: &str) -> Option<(f64, f64)> {
    let (a, b) = row.split_once("-->")?;
    Some((moment(a)?, moment(b.split_whitespace().next()?)?))
}

fn moment(s: &str) -> Option<f64> {
    let parts: Vec<f64> = s.trim().split(':').map(|p| p.replace(',', ".").parse().ok()).collect::<Option<_>>()?;
    if !(2..=3).contains(&parts.len()) || parts.iter().any(|p| !p.is_finite() || *p < 0.0) {
        return None;
    }
    Some(parts.iter().fold(0.0, |t, p| t * 60.0 + p))
}

/// The words without the tags, and when each is said if the tags tell.
fn plain(said: &str, start: f64) -> (String, Vec<f32>) {
    let mut out = String::new();
    let mut stamps: Vec<(usize, f64)> = Vec::new();
    let mut rest = said;
    while let Some(c) = rest.chars().next() {
        let tag = match c {
            '<' => rest.find('>'),
            '{' if rest.starts_with("{\\") => rest.find('}'),
            _ => None,
        };
        if let Some(end) = tag {
            if let Some(t) = moment(&rest[1..end]) {
                stamps.push((out.len(), t));
            }
            rest = &rest[end + 1..];
        } else {
            out.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    for (code, is) in [("&nbsp;", " "), ("&lrm;", ""), ("&rlm;", ""), ("&lt;", "<"), ("&gt;", ">"), ("&quot;", "\""), ("&#39;", "'"), ("&amp;", "&")] {
        if out.contains(code) {
            // Their places have moved; the times cannot be trusted.
            stamps.clear();
            out = out.replace(code, is);
        }
    }
    let gone = out.len() - out.trim_start().len();
    let text = out.trim().lines().map(str::trim_end).collect::<Vec<_>>().join("\n");
    if stamps.is_empty() {
        return (text, Vec::new());
    }
    let at = |place: usize| stamps.iter().rev().find(|(p, _)| *p <= place + gone).map_or(0.0, |(_, t)| (t - start).max(0.0));
    let words = spoken_words(&text).into_iter().map(|w| at(w.start) as f32).collect();
    (text, words)
}

/// Text of a file in whatever way it is written down.
fn decode(file: &[u8]) -> String {
    let wide = |bytes: &[u8], join: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = bytes.chunks_exact(2).map(|b| join([b[0], b[1]])).collect();
        String::from_utf16_lossy(&units)
    };
    match file {
        [0xEF, 0xBB, 0xBF, rest @ ..] => return String::from_utf8_lossy(rest).into_owned(),
        [0xFF, 0xFE, rest @ ..] => return wide(rest, u16::from_le_bytes),
        [0xFE, 0xFF, rest @ ..] => return wide(rest, u16::from_be_bytes),
        _ => {}
    }
    if let Ok(text) = std::str::from_utf8(file) {
        return text.to_owned();
    }
    // An old file. In Cyrillic ones nearly all letters are above 127, in
    // Western ones only some, one at a time.
    let high = file.iter().filter(|b| **b >= 0xC0).count();
    let pairs = file.windows(2).filter(|w| w[0] >= 0xC0 && w[1] >= 0xC0).count();
    let cyrillic = pairs * 2 > high;
    file.iter().map(|b| if cyrillic { windows_1251(*b) } else { *b as char }).collect()
}

fn windows_1251(b: u8) -> char {
    match b {
        0xC0..=0xFF => char::from_u32(0x410 + (b - 0xC0) as u32).unwrap_or('?'),
        0xA8 => 'Ё',
        0xB8 => 'ё',
        0xA1 => 'Ў',
        0xA2 => 'ў',
        0xAA => 'Є',
        0xBA => 'є',
        0xAF => 'Ї',
        0xBF => 'ї',
        0xB2 => 'І',
        0xB3 => 'і',
        0xAB => '«',
        0xBB => '»',
        0x85 => '…',
        0x91 | 0x92 => '’',
        0x93 | 0x94 => '"',
        0x96 => '–',
        0x97 => '—',
        0xB9 => '№',
        _ => b as char,
    }
}

/// Writes subtitles down as a file; `.vtt` for the web, else `.srt`.
pub fn write(lines: &[Line], vtt: bool) -> String {
    let time = |t: f64| {
        let ms = (t.max(0.0) * 1000.0).round() as u64;
        let dot = if vtt { '.' } else { ',' };
        format!("{:02}:{:02}:{:02}{dot}{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
    };
    let mut out = String::from(if vtt { "WEBVTT\n\n" } else { "" });
    for (n, l) in lines.iter().enumerate() {
        // An empty row would end the line early.
        let text = l.text.lines().filter(|r| !r.trim().is_empty()).collect::<Vec<_>>().join("\n");
        out += &format!("{}\n{} --> {}\n{text}\n\n", n + 1, time(l.start), time(l.end));
    }
    out
}

/// Whether a letter belongs to a script that has no spaces between words.
fn spaceless(c: char) -> bool {
    matches!(c as u32, 0x0E00..=0x0EFF | 0x0F00..=0x0FFF | 0x1000..=0x109F | 0x1780..=0x17FF) || wide(c)
}

/// Chinese and Japanese letters take the room of two.
fn wide(c: char) -> bool {
    matches!(c as u32, 0x2E80..=0x9FFF | 0xF900..=0xFAFF | 0xFF00..=0xFF60 | 0x20000..=0x3FFFF)
}

/// Breaks what was said into lines of at most about `letters` letters: ending
/// where a sentence or a breath does, and otherwise about equally long.
/// `words` are the words with their start and end.
pub fn lines_from_words(words: &[(String, f64, f64)], letters: usize) -> Vec<Line> {
    let words: Vec<(&str, f64, f64)> = words.iter().map(|(w, a, b)| (w.trim(), *a, *b)).filter(|w| !w.0.is_empty()).collect();
    let width = |w: &str| w.chars().map(|c| if wide(c) { 2 } else { 1 }).sum::<usize>();
    let gap = |before: &str, after: &str| !(before.ends_with(spaceless) || after.starts_with(spaceless));
    let ends = |w: &str, marks: &[char]| w.trim_end_matches(['"', '”', '»', '」', ')']).ends_with(marks);
    let mut out: Vec<Line> = Vec::new();
    let mut from = 0;
    while from < words.len() {
        // Up to the end of the sentence, or a longer pause.
        let over = |i: usize| ends(words[i].0, &['.', '!', '?', '…', '。', '！', '？', '؟', '।']) || words.get(i + 1).is_none_or(|n| n.1 - words[i].2 >= 0.8);
        let to = (from..words.len()).find(|i| over(*i)).unwrap() + 1;
        let part = &words[from..to];
        from = to;
        // The best way to break the words up to each one: how bad it is, and
        // where its last line begins.
        let mut best: Vec<(f64, usize)> = vec![(0.0, 0)];
        for end in 1..=part.len() {
            let mut long = 0;
            let mut found = (f64::MAX, end - 1);
            for start in (0..end).rev() {
                long += width(part[start].0) + usize::from(start + 1 < end && gap(part[start].0, part[start + 1].0));
                let one = start + 1 == end;
                if !one && (long > letters || part[end - 1].2 - part[start].1 > 6.0) {
                    break;
                }
                let empty = 1.0 - (long as f64 / letters as f64).min(1.0);
                let mut bad = best[start].0 + empty * empty + 0.15;
                if end < part.len() {
                    // Better after a comma or a breath, and not after a
                    // single word.
                    let pause = (part[end].1 - part[end - 1].2).clamp(0.0, 0.5);
                    bad += if ends(part[end - 1].0, &[',', ';', ':', '،', '、', '，']) { 0.0 } else { 0.3 } - pause * 0.5;
                }
                if one && part.len() > 1 {
                    bad += 0.3;
                }
                if bad < found.0 {
                    found = (bad, start);
                }
            }
            best.push(found);
        }
        let mut cuts = vec![part.len()];
        while *cuts.last().unwrap() > 0 {
            cuts.push(best[*cuts.last().unwrap()].1);
        }
        cuts.reverse();
        for c in cuts.windows(2) {
            let line = &part[c[0]..c[1]];
            let mut text = String::new();
            for (i, w) in line.iter().enumerate() {
                if i > 0 && gap(line[i - 1].0, w.0) {
                    text.push(' ');
                }
                text += w.0;
            }
            let start = line[0].1;
            out.push(Line { start, end: line.iter().fold(start + MIN_CLIP, |e, w| e.max(w.2)), text, words: line.iter().map(|w| (w.1 - start) as f32).collect() });
        }
    }
    // A line stays until the next one starts, if that is soon.
    for i in 0..out.len() {
        let next = out.get(i + 1).map_or(f64::MAX, |n| n.start);
        let l = &mut out[i];
        l.end = if next - l.end < 0.5 { next } else { l.end + 0.3 }.min(next).max(l.start + MIN_CLIP);
    }
    out
}

impl Project {
    /// The captions, in the order they are seen.
    pub fn captions(&self) -> Vec<&TextOverlay> {
        let mut all: Vec<&TextOverlay> = self.texts.iter().filter(|t| t.caption).collect();
        all.sort_by(|a, b| a.start.total_cmp(&b.start));
        all
    }

    /// The captions as subtitles.
    pub fn caption_lines(&self) -> Vec<Line> {
        self.captions().iter().map(|t| Line { start: t.start, end: t.start + t.duration, text: t.text.clone(), words: t.words.clone() }).collect()
    }

    /// Adds lines as captions that look like `look`. Returns their ids.
    pub fn add_captions(&mut self, lines: &[Line], look: &TextOverlay) -> Vec<u64> {
        lines
            .iter()
            .map(|l| {
                let text = TextOverlay { text: l.text.clone(), start: l.start, duration: (l.end - l.start).max(MIN_CLIP), words: l.words.clone(), caption: true, keys: Default::default(), ..look.clone() };
                self.insert_text(text)
            })
            .collect()
    }

    pub fn remove_captions(&mut self) {
        self.texts.retain(|t| !t.caption);
    }

    /// Gives all captions the look, place and movement of one of them.
    pub fn captions_like(&mut self, id: u64) {
        let Some(like) = self.texts.iter().find(|t| t.id == id).cloned() else { return };
        for t in self.texts.iter_mut().filter(|t| t.caption && t.id != id) {
            t.copy_look(&like);
            (t.x, t.y, t.size, t.rotation, t.opacity, t.anim) = (like.x, like.y, like.size, like.rotation, like.opacity, like.anim);
        }
    }

    /// Joins a caption with the one after it. Returns whether there was one.
    pub fn join_captions(&mut self, id: u64) -> bool {
        let order: Vec<u64> = self.captions().iter().map(|t| t.id).collect();
        let Some(next) = order.iter().position(|x| *x == id).and_then(|i| order.get(i + 1)) else { return false };
        let Some(b) = self.texts.iter().find(|t| t.id == *next).cloned() else { return false };
        let Some(a) = self.text_mut(id) else { return false };
        let mut words = crate::text::word_times(a);
        let later = (b.start - a.start) as f32;
        words.extend(crate::text::word_times(&b).iter().map(|w| w + later));
        a.words = if a.words.is_empty() && b.words.is_empty() { Vec::new() } else { words };
        a.text = format!("{} {}", a.text.trim_end(), b.text.trim_start());
        a.duration = (b.start + b.duration - a.start).max(a.duration);
        self.remove_text(b.id);
        true
    }
}

impl TextOverlay {
    /// Takes over how another text looks, but not its words, place or time.
    pub fn copy_look(&mut self, from: &TextOverlay) {
        let own = TextOverlay {
            id: self.id,
            text: std::mem::take(&mut self.text),
            start: self.start,
            duration: self.duration,
            x: self.x,
            y: self.y,
            size: self.size,
            rotation: self.rotation,
            opacity: self.opacity,
            anim: self.anim,
            keys: std::mem::take(&mut self.keys),
            words: std::mem::take(&mut self.words),
            caption: self.caption,
            ..from.clone()
        };
        *self = own;
    }

    /// Whether two texts look the same, whatever they say and where.
    pub fn looks_like(&self, other: &TextOverlay) -> bool {
        let mut like = self.clone();
        like.copy_look(other);
        like == *self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Orientation, Resolution, Settings};

    #[test]
    fn reads_what_the_world_writes() {
        let srt = "\u{FEFF}1\r\n00:00:01,000 --> 00:00:02,500\r\n<i>Hello</i>, world!\r\nSecond row\r\n\r\n2\r\n00:01:00,000 --> 00:01:01,000 X1:40\r\n{\\an8}Bye &amp; thanks\r\n";
        let l = read(srt.as_bytes()).unwrap();
        assert_eq!(l.len(), 2);
        assert_eq!((l[0].start, l[0].end, l[0].text.as_str()), (1.0, 2.5, "Hello, world!\nSecond row"));
        assert_eq!((l[1].start, l[1].text.as_str()), (60.0, "Bye & thanks"));
        // The web's kind, with the time of each word; no empty line between.
        let vtt = "WEBVTT\nKind: captions\n\n00:05.000 --> 00:07.000 align:start\nso<00:00:05.500><c> this</c><00:00:06.000><c> works</c>\n00:08.000 --> 00:09.000\nnext\n";
        let l = read(vtt.as_bytes()).unwrap();
        assert_eq!(l[0].text, "so this works");
        assert_eq!(l[0].words, [0.0, 0.5, 1.0]);
        assert_eq!(l[1].text, "next");
        // Missing empty lines between numbered ones.
        let l = read(b"1\n00:00:01,000 --> 00:00:02,000\nfirst\n2\n00:00:03,000 --> 00:00:04,000\nsecond").unwrap();
        assert_eq!((l[0].text.as_str(), l[1].text.as_str()), ("first", "second"));
        assert!(read(b"just a letter\nto a friend").is_err());
    }

    #[test]
    fn reads_old_files() {
        let head = "1\n00:00:01,000 --> 00:00:02,000\n";
        let mut cp1251 = head.as_bytes().to_vec();
        cp1251.extend([0xCF, 0xF0, 0xE8, 0xE2, 0xE5, 0xF2]);
        assert_eq!(read(&cp1251).unwrap()[0].text, "Привет");
        let mut latin = head.as_bytes().to_vec();
        latin.extend(b"d\xE9j\xE0 vu");
        assert_eq!(read(&latin).unwrap()[0].text, "déjà vu");
        let mut utf16 = vec![0xFF, 0xFE];
        utf16.extend(format!("{head}Ўзбек").encode_utf16().flat_map(u16::to_le_bytes));
        assert_eq!(read(&utf16).unwrap()[0].text, "Ўзбек");
    }

    #[test]
    fn what_is_written_reads_the_same() {
        let lines = vec![Line { start: 0.5, end: 1.25, text: "One\ntwo".into(), words: vec![] }, Line { start: 3661.001, end: 3662.0, text: "Three".into(), words: vec![] }];
        for vtt in [false, true] {
            assert_eq!(read(write(&lines, vtt).as_bytes()).unwrap(), lines);
        }
        assert!(write(&lines, false).contains("01:01:01,001 --> 01:01:02,000"));
    }

    #[test]
    fn speech_becomes_short_lines() {
        let mut t = 0.0;
        let words: Vec<(String, f64, f64)> = "Hello there. This is a rather long sentence, and it goes on and on without an end"
            .split(' ')
            .map(|w| {
                t += 0.4;
                (w.to_owned(), t - 0.4, t - 0.05)
            })
            .collect();
        let lines = lines_from_words(&words, 24);
        assert_eq!(lines[0].text, "Hello there.");
        assert!(lines.iter().all(|l| l.text.chars().count() <= 24 && l.words.len() == l.text.split(' ').count()), "{lines:?}");
        assert!(lines.windows(2).all(|p| p[0].end <= p[1].start + 1e-9), "never two at once");
        assert_eq!(lines.iter().map(|l| l.words.len()).sum::<usize>(), words.len());
        // Lines of about the same length: no word is left over at the end.
        assert_eq!(lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["Hello there.", "This is a rather long", "sentence, and it goes on", "and on without an end"]);
        // One word at a time.
        assert_eq!(lines_from_words(&words, 1).len(), words.len());

        let chinese: Vec<(String, f64, f64)> = "今天我们来做饭。先切洋葱".chars().enumerate().map(|(i, c)| (c.to_string(), i as f64 * 0.2, i as f64 * 0.2 + 0.18)).collect();
        assert_eq!(lines_from_words(&chinese, 24).iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["今天我们来做饭。", "先切洋葱"]);
    }

    #[test]
    fn captions_share_their_look_and_can_be_joined() {
        let mut p = Project::new("t", Settings::new(Resolution::K1, Orientation::Portrait));
        let line = |start: f64, text: &str| Line { start, end: start + 1.0, text: text.into(), words: vec![] };
        let ids = p.add_captions(&[line(2.0, "second one"), line(0.5, "first")], &TextOverlay::default());
        let plain = p.add_text("not a caption", 0.0);
        p.text_mut(ids[0]).unwrap().color = [1, 2, 3];
        p.text_mut(ids[0]).unwrap().y = 0.7;
        p.captions_like(ids[0]);
        let t = p.text_mut(ids[1]).unwrap();
        assert_eq!((t.color, t.y, t.text.as_str(), t.start), ([1, 2, 3], 0.7, "first", 0.5));
        assert_eq!(p.text_mut(plain).unwrap().color, [255, 255, 255]);
        p.text_mut(ids[0]).unwrap().words = vec![0.0, 0.6];
        assert!(p.join_captions(ids[1]));
        let t = p.captions()[0].clone();
        assert_eq!((t.text.as_str(), t.start, t.duration), ("first second one", 0.5, 2.5));
        assert!(t.words[1] == 1.5 && (t.words[2] - 2.1).abs() < 1e-5);
        assert!(!p.join_captions(ids[1]), "it is the last");
        // Cut in two, each half has its own words.
        let second = p.split_text(ids[1], 2.3).unwrap();
        let c = p.captions();
        assert_eq!((c[0].text.as_str(), c[1].text.as_str(), c[1].id), ("first second", "one", second));
        assert_eq!(c[1].words.len(), 1);
    }
}
