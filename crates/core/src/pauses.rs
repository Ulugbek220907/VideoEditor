//! Finds the moments in which nobody speaks, and takes stretches of time out
//! of a project.

use crate::media::Result;
use crate::model::*;
use crate::{hear, MediaBackend};

/// Which pauses are worth cutting, in seconds.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Wish {
    /// Only pauses longer than this.
    pub longer: f64,
    /// How much is left at both ends of a pause, so that no word is clipped.
    pub leave: f64,
}

impl Default for Wish {
    fn default() -> Self {
        Wish { longer: 0.6, leave: 0.12 }
    }
}

/// What has to be listened to: the project with one item to be heard, or with
/// all clips of the main track (`None`).
pub fn heard_alone(p: &Project, id: Option<u64>) -> Project {
    let mut p = p.clone();
    p.overlays.clear();
    p.texts.clear();
    p.shapes.clear();
    p.filters.clear();
    p.library.clear();
    p.clips_muted = false;
    p.audio.retain(|a| Some(a.id) == id);
    p.audio.iter_mut().for_each(|a| (a.volume, a.duck, a.sound) = (1.0, 0.0, Default::default()));
    for c in &mut p.clips {
        c.volume = if c.volume > 0.0 && (id.is_none() || id == Some(c.id)) { 1.0 } else { 0.0 };
        c.sound = Default::default();
    }
    p
}

/// For every hundredth of a second of a project from [`heard_alone`], how
/// likely somebody speaks.
pub fn listen(backend: &dyn MediaBackend, alone: &Project, carry_on: &mut dyn FnMut(f32) -> bool) -> Result<Option<Vec<f32>>> {
    Ok(hear::listen(backend, alone, hear::Speaker::Everything, carry_on)?.map(|s| s.voice))
}

/// The pauses between `from` and `to` (timeline seconds) that are to be cut.
pub fn find(voice: &[f32], from: f64, to: f64, wish: Wish) -> Vec<(f64, f64)> {
    const STEP: f64 = 0.01;
    /// Shorter sounds than this are a click or a knock, not a word.
    const WORD: usize = 7;
    let at = |t: f64| ((t / STEP).round().max(0.0) as usize).min(voice.len());
    let (first, last) = (at(from), at(to));
    // Where somebody speaks.
    let mut said: Vec<(usize, usize)> = Vec::new();
    for (i, v) in voice.iter().enumerate().take(last).skip(first) {
        if *v < 0.5 {
            continue;
        }
        match said.last_mut() {
            // Between two sounds of a word it is quiet for a moment, too.
            Some(s) if i - s.1 <= 12 => s.1 = i + 1,
            _ => said.push((i, i + 1)),
        }
    }
    said.retain(|s| s.1 - s.0 >= WORD);
    if said.is_empty() {
        return Vec::new();
    }
    let mut pauses = Vec::new();
    let mut start = from;
    for (a, b) in said.iter().map(|s| (s.0 as f64 * STEP, s.1 as f64 * STEP)).chain([(to, to)]) {
        // Nothing is left at the very beginning and end: there is no word.
        let head = if start > from { wish.leave } else { 0.0 };
        let tail = if a < to { wish.leave } else { 0.0 };
        if a - start >= wish.longer && a - tail - (start + head) >= MIN_CLIP {
            pauses.push((start + head, a - tail));
        }
        start = b;
    }
    pauses
}

/// Where `t` is once the stretches are gone.
pub fn shrunk(gaps: &[(f64, f64)], t: f64) -> f64 {
    t - gaps.iter().map(|g| (t.min(g.1) - g.0).max(0.0)).sum::<f64>()
}

impl Project {
    /// Takes stretches of time out of the main track, and out of the sound
    /// `also` if there is one. Everything else stays with the pictures it was
    /// placed on; music goes on through the cuts. Returns the seconds gone.
    pub fn cut_times(&mut self, gaps: &[(f64, f64)], also: Option<u64>) -> f64 {
        let spans = self.layout();
        let mut gone = Vec::new();
        let mut clips = Vec::with_capacity(self.clips.len() + gaps.len());
        for (i, mut clip) in std::mem::take(&mut self.clips).into_iter().enumerate() {
            let span = spans[i];
            // Nothing is cut out of a transition, or so close to it that it
            // would have to be shorter.
            let next = spans.get(i + 1).map_or(0.0, |n| n.overlap);
            let (lo, hi) = (span.start + span.overlap * 2.0, span.end - next * 2.0);
            let mut kept = Vec::new();
            let mut from = span.start;
            for g in gaps {
                let (mut a, mut b) = (g.0.max(lo), g.1.min(hi));
                // No shreds are left at the ends or between two cuts.
                if a - from < MIN_CLIP {
                    a = if from > span.start || span.overlap == 0.0 { from } else { from + MIN_CLIP };
                }
                if span.end - b < MIN_CLIP {
                    b = if next == 0.0 { span.end } else { span.end - MIN_CLIP };
                }
                if b - a < MIN_CLIP / 2.0 {
                    continue;
                }
                if a > from {
                    kept.push((from, a));
                }
                gone.push((a, b));
                from = b;
            }
            if span.end - from > 1e-6 {
                kept.push((from, span.end));
            }
            let whole = kept == [(span.start, span.end)];
            for (n, (a, b)) in kept.iter().enumerate() {
                if whole {
                    break;
                }
                let mut piece = clip.clone();
                (piece.start, piece.end) = (clip.source_at(a - span.start), clip.source_at(b - span.start).min(clip.end));
                if n > 0 {
                    piece.id = self.new_id();
                    piece.transition = Transition::default();
                    piece.anim.enter = Default::default();
                }
                if n + 1 < kept.len() {
                    piece.anim.exit = Default::default();
                }
                clips.push(piece);
            }
            if whole {
                clip.transition = if clips.is_empty() { Transition::default() } else { clip.transition };
                clips.push(clip);
            }
        }
        self.clips = clips;
        if self.clips.is_empty() {
            gone = gaps.to_vec();
        }
        if let Some(id) = also {
            self.cut_sound(id, &gone);
        }
        self.close_up(&gone);
        gone.iter().map(|g| g.1 - g.0).sum()
    }

    /// Splits a sound at the ends of the stretches and takes out what is in
    /// them. The rest stays where it is.
    fn cut_sound(&mut self, id: u64, gaps: &[(f64, f64)]) {
        let mut id = id;
        for g in gaps {
            let Some(a) = self.audio.iter().find(|a| a.id == id) else { return };
            let (start, end) = (a.start, a.start + a.duration());
            if g.1 <= start + 1e-6 || g.0 >= end - 1e-6 {
                continue;
            }
            let middle = if g.0 - start < MIN_CLIP { Some(id) } else { self.split_audio(id, g.0) };
            let Some(middle) = middle else {
                // Only the very end is in it: it is trimmed off.
                if let Some(a) = self.audio_mut(id) {
                    a.src_out = a.source_time(g.0);
                }
                continue;
            };
            let rest = self.split_audio(middle, g.1);
            self.audio.retain(|a| a.id != middle);
            match rest {
                Some(next) => id = next,
                None => return,
            }
        }
    }

    /// Moves everything that is not on the main track to where the pictures
    /// are that it was placed on.
    fn close_up(&mut self, gaps: &[(f64, f64)]) {
        let to = |t: f64| shrunk(gaps, t);
        // Where something of this length goes, and how long it is then.
        let fit = |start: f64, long: f64| {
            let (a, b) = (to(start), to(start + long));
            (a, if b - a < MIN_CLIP { long.min(1.0) } else { b - a })
        };
        self.texts.retain(|t| !t.caption || to(t.start + t.duration) - to(t.start) >= MIN_CLIP / 2.0);
        for t in &mut self.texts {
            let was = t.start;
            (t.start, t.duration) = fit(t.start, t.duration);
            let local = |s: f64| to(was + s) - t.start;
            t.words.iter_mut().for_each(|w| *w = local(*w as f64) as f32);
            t.keys.list.iter_mut().for_each(|k| k.t = local(k.t));
        }
        for s in &mut self.shapes {
            let was = s.start;
            (s.start, s.duration) = fit(s.start, s.duration);
            s.keys.list.iter_mut().for_each(|k| k.t = to(was + k.t) - s.start);
        }
        for f in &mut self.filters {
            (f.start, f.duration) = fit(f.start, f.duration);
        }
        for o in &mut self.overlays {
            let long;
            (o.start, long) = fit(o.start, o.clip.duration());
            if long < o.clip.duration() - 1e-6 {
                o.clip.end = o.clip.source_at(long);
            }
        }
        for a in &mut self.audio {
            let long;
            (a.start, long) = fit(a.start, a.duration());
            if long < a.duration() - 1e-6 {
                a.src_out = a.source_time(a.start + long);
            }
        }
        self.tidy_audio();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn voice(parts: &[(f64, f32)]) -> Vec<f32> {
        parts.iter().flat_map(|(s, v)| std::iter::repeat_n(*v, (s * 100.0).round() as usize)).collect()
    }

    fn near(a: &[(f64, f64)], b: &[(f64, f64)]) -> bool {
        a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a.0 - b.0).abs() < 0.011 && (a.1 - b.1).abs() < 0.011)
    }

    #[test]
    fn pauses_between_words() {
        let v = voice(&[(0.9, 0.0), (1.0, 0.9), (0.3, 0.1), (1.0, 0.8), (0.5, 0.0), (0.03, 1.0), (0.5, 0.1), (0.8, 0.9), (1.0, 0.0)]);
        let wish = Wish { longer: 0.6, leave: 0.1 };
        // The short quiet moment stays, the click does not end a pause.
        let got = find(&v, 0.0, 6.03, wish);
        assert!(near(&got, &[(0.0, 0.8), (3.3, 4.13), (5.13, 6.03)]), "{got:?}");
        assert!(near(&find(&v, 0.0, 6.03, Wish { longer: 1.02, ..wish }), &[(3.3, 4.13)]));
        assert!(find(&voice(&[(3.0, 0.0)]), 0.0, 3.0, wish).is_empty(), "with nobody speaking there is nothing to keep");
    }

    fn project() -> Project {
        let info = MediaInfo { duration: 10.0, width: 160, height: 90, has_video: true, has_audio: true };
        let mut p = Project::new("t", Settings::new(Resolution::K1, Orientation::Portrait));
        p.add_clip("a.mp4".into(), ClipKind::Video, &info, None);
        p.add_clip("b.mp4".into(), ClipKind::Video, &info, None);
        p
    }

    #[test]
    fn everything_stays_with_its_picture() {
        let mut p = project();
        p.clips[0].speed = 2.0;
        // 0..5 and 5..15 on the timeline.
        let title = p.add_text("title", 6.0);
        p.texts[0].duration = 4.0;
        let line = |start: f64, end: f64| crate::subtitles::Line { start, end, text: "one two".into(), words: vec![0.0, 1.5] };
        p.add_captions(&[line(2.0, 4.0), line(7.1, 7.9)], &Default::default());
        let music = p.add_audio("m.mp3".into(), 60.0, 0.0);
        let voice = p.add_audio("v.wav".into(), 6.0, 6.0);
        let gone = p.cut_times(&[(0.0, 1.0), (2.5, 3.0), (7.0, 8.0)], Some(voice));
        assert!((gone - 2.5).abs() < 1e-9);
        assert!((p.video_duration() - 12.5).abs() < 1e-9);
        let parts: Vec<(f64, f64)> = p.clips.iter().map(|c| (c.start, c.end)).collect();
        assert_eq!(parts, [(2.0, 5.0), (6.0, 10.0), (0.0, 2.0), (3.0, 10.0)]);
        let mut ids: Vec<u64> = p.clips.iter().map(|c| c.id).collect();
        ids.dedup();
        assert_eq!(ids.len(), 4);
        let t = p.texts.iter().find(|t| t.id == title).unwrap();
        assert_eq!((t.start, t.duration), (4.5, 3.0));
        // The first line loses its pause, the second was in one.
        let c: Vec<_> = p.texts.iter().filter(|t| t.caption).collect();
        assert_eq!(c.len(), 1);
        assert_eq!((c[0].start, c[0].duration, c[0].words.clone()), (1.0, 1.5, vec![0.0, 1.0]));
        let m = p.audio.iter().find(|a| a.id == music).unwrap();
        assert_eq!((m.start, m.src_in), (0.0, 0.0));
        let v: Vec<_> = p.audio.iter().filter(|a| a.id != music).map(|a| (a.start, a.src_in, a.src_out)).collect();
        assert_eq!(v, [(4.5, 0.0, 1.0), (5.5, 2.0, 6.0)]);
    }

    #[test]
    fn transitions_are_left_alone() {
        let mut p = project();
        p.clips[1].transition = Transition { kind: TransitionKind::CrossFade, duration: 1.0 };
        let before = p.clone();
        assert_eq!(p.cut_times(&[(9.2, 9.8)], None), 0.0);
        assert_eq!(p, before);
        let gone = p.cut_times(&[(7.0, 12.0)], None);
        assert!((gone - 2.0).abs() < 1e-9, "{gone}");
        assert_eq!(p.clips.len(), 4);
        assert!((p.layout()[2].overlap - 1.0).abs() < 1e-9);
    }
}
