//! From the pieces the model writes to words with times.

use crate::model::POINTING;
use std::ops::Range;

/// Joins pieces into words. With `spaces`, a word begins with one; otherwise
/// each whole letter is a word. Marks stay with the word before them.
pub fn split(pieces: &[usize], letters: &[Vec<u8>], spaces: bool) -> Vec<(String, Range<usize>)> {
    let mut out: Vec<(String, Range<usize>)> = Vec::new();
    let mut open: Vec<u8> = Vec::new();
    let mut from = 0;
    for (i, p) in pieces.iter().enumerate() {
        open.extend(letters.get(*p).map_or(&[][..], |l| l));
        // A letter may continue in the next piece.
        let last = i + 1 == pieces.len();
        let part = match std::str::from_utf8(&open) {
            Err(e) if e.error_len().is_none() && !last => continue,
            _ => String::from_utf8_lossy(&open).replace('\u{FFFD}', ""),
        };
        open.clear();
        let mark = part.trim().chars().all(|c| !c.is_alphanumeric()) && !part.trim().starts_with(['¿', '¡', '"', '“', '‘', '«', '(', '「', '『', '$', '€', '£', '#']);
        let begins = if spaces { part.starts_with(char::is_whitespace) && !mark } else { !mark };
        match out.last_mut() {
            Some((word, at)) if !begins => {
                word.push_str(&part);
                at.end = i + 1;
            }
            _ => out.push((part, from..i + 1)),
        }
        from = i + 1;
    }
    out.retain(|(w, _)| !w.trim().is_empty());
    out
}

/// Finds when each piece begins from where the model looked while writing it.
/// `looks` has a row for every piece and one for the end.
pub fn line_up(looks: &[&[f32]], moments: usize) -> Vec<usize> {
    let rows = looks.len();
    let mut map = vec![0f32; rows * moments];
    let mut smooth = Vec::new();
    for head in 0..POINTING.len() {
        let at = |row: usize, m: usize| looks[row][head * moments + m];
        // Moments that every piece looks at say nothing about any of them.
        let stats: Vec<(f32, f32)> = (0..moments)
            .map(|m| {
                let middle = (0..rows).map(|r| at(r, m)).sum::<f32>() / rows as f32;
                let spread = ((0..rows).map(|r| (at(r, m) - middle).powi(2)).sum::<f32>() / rows as f32).sqrt();
                (middle, spread.max(1e-9))
            })
            .collect();
        for r in 0..rows {
            let line: Vec<f32> = (0..moments).map(|m| (at(r, m) - stats[m].0) / stats[m].1).collect();
            for m in 0..moments {
                // The middle one of seven, which leaves out single flashes.
                smooth.clear();
                smooth.extend((0..7).map(|k| line[(m + k).saturating_sub(3).min(moments - 1)]));
                smooth.sort_by(f32::total_cmp);
                map[r * moments + m] += smooth[3];
            }
        }
    }
    // The way through the map that sees most, going only on in both.
    let mut best = vec![f32::MIN; rows * moments];
    let mut came = vec![0u8; rows * moments];
    for r in 0..rows {
        for m in 0..moments {
            let get = |r: usize, m: usize| best[r * moments + m];
            let (way, sum) = match (r, m) {
                (0, 0) => (0, 0.0),
                (0, _) => (2, get(0, m - 1)),
                (_, 0) => (1, get(r - 1, 0)),
                _ => {
                    let (both, piece, time) = (get(r - 1, m - 1), get(r - 1, m), get(r, m - 1));
                    if both >= piece && both >= time { (0, both) } else if piece >= time { (1, piece) } else { (2, time) }
                }
            };
            came[r * moments + m] = way;
            best[r * moments + m] = sum + map[r * moments + m];
        }
    }
    let mut starts = vec![0; rows];
    let (mut r, mut m) = (rows - 1, moments - 1);
    loop {
        starts[r] = m;
        match (r, m, came[r * moments + m]) {
            (0, 0, _) => return starts,
            (_, _, 0) => (r, m) = (r - 1, m - 1),
            (_, _, 1) => r -= 1,
            _ => m -= 1,
        }
    }
}

/// Where in a word's time somebody really speaks: pauses before and after it
/// are often counted as part of it.
pub fn spoken_part(voice: &[f32], at: Range<usize>) -> Range<usize> {
    let end = at.end.min(voice.len());
    let mut best = at.start..at.start;
    let mut open: Option<Range<usize>> = None;
    for i in at.start..end {
        if voice[i] >= 0.35 {
            open = Some(match open.take() {
                Some(o) if i - o.end < 12 => o.start..i + 1,
                _ => i..i + 1,
            });
            if let Some(o) = &open {
                if o.len() > best.len() {
                    best = o.clone();
                }
            }
        }
    }
    if best.len() >= 6 { best } else { at }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn letters(l: &[&[u8]]) -> Vec<Vec<u8>> {
        l.iter().map(|b| b.to_vec()).collect()
    }

    #[test]
    fn pieces_become_words() {
        let l = letters(&[b" Hel", b"lo", b",", b" wor", b"ld", b"!", b" -", "é".as_bytes()]);
        let words = split(&[0, 1, 2, 3, 4, 5], &l, true);
        assert_eq!(words, [(" Hello,".to_owned(), 0..3), (" world!".to_owned(), 3..6)]);
        // A letter in two pieces.
        let l = letters(&[b" caf", &[0xC3], &[0xA9], "你".as_bytes(), "好".as_bytes(), "。".as_bytes()]);
        assert_eq!(split(&[0, 1, 2], &l, true), [(" café".to_owned(), 0..3)]);
        assert_eq!(split(&[3, 4, 5], &l, false), [("你".to_owned(), 0..1), ("好。".to_owned(), 1..3)]);
        // Cut off in the middle of a letter.
        assert_eq!(split(&[0, 1], &l, true), [(" caf".to_owned(), 0..2)]);
    }

    #[test]
    fn pieces_are_found_in_the_sound() {
        // Four pieces, each looking at a stretch of its own.
        let ends = [0, 20, 30, 60, 80];
        let looks: Vec<Vec<f32>> = (0..4)
            .map(|r| (0..POINTING.len()).flat_map(|_| (0..80).map(move |m| if (ends[r]..ends[r + 1]).contains(&m) { 0.05 } else { 0.001 })).collect())
            .collect();
        let starts = line_up(&looks.iter().map(|l| &l[..]).collect::<Vec<_>>(), 80);
        for (s, want) in starts.iter().zip(ends) {
            assert!(s.abs_diff(want) <= 1, "{starts:?}");
        }
    }

    #[test]
    fn pauses_are_no_part_of_a_word() {
        let mut voice = vec![0.0; 100];
        voice[60..90].fill(1.0);
        voice[70..75].fill(0.0);
        assert_eq!(spoken_part(&voice, 10..95), 60..90);
        assert_eq!(spoken_part(&voice, 10..50), 10..50);
    }
}
