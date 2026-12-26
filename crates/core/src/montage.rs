//! A finished video out of a row of photos and clips: how long each is seen,
//! how one becomes the next, how photos move, and one look for all of it.
//! With music, everything happens on its beat.

use crate::model::{Clip, ClipKind, Filter, Fit, Project, Transition, TransitionKind, MIN_CLIP};
use crate::motion::{Anim, Anims, Motion};

/// The kinds of montage there are.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Style {
    #[default]
    Calm,
    Lively,
    Party,
    Film,
}

impl Style {
    pub const ALL: [Style; 4] = [Style::Calm, Style::Lively, Style::Party, Style::Film];

    pub fn label(self) -> &'static str {
        match self {
            Style::Calm => "Calm",
            Style::Lively => "Lively",
            Style::Party => "Party",
            Style::Film => "Film",
        }
    }

    pub fn about(self) -> &'static str {
        match self {
            Style::Calm => "Long, gentle pictures that melt into each other. For weddings, families and holidays.",
            Style::Lively => "Quick changes that slide and zoom, in strong colours. For trips and friends.",
            Style::Party => "Very short pictures with flashes. For music that is loud.",
            Style::Film => "Slow and dark, with the colours of the cinema. For landscapes and stories.",
        }
    }

    /// How long a clip is seen, in seconds, one after the other.
    fn lengths(self) -> &'static [f64] {
        match self {
            Style::Calm => &[3.6, 3.0, 3.6],
            Style::Lively => &[2.0, 1.2, 1.2, 2.0, 1.6],
            Style::Party => &[1.0, 0.6, 0.6, 1.0, 0.6, 0.6, 0.6, 1.4],
            Style::Film => &[4.2, 3.4, 5.0],
        }
    }

    fn changes(self) -> &'static [(TransitionKind, f64)] {
        use TransitionKind::*;
        match self {
            Style::Calm => &[(CrossFade, 0.8)],
            Style::Lively => &[(Slide, 0.35), (Zoom, 0.35), (SlideUp, 0.35), (Wipe, 0.35), (Circle, 0.4)],
            Style::Party => &[(DipToWhite, 0.2), (None, 0.0), (Zoom, 0.2), (None, 0.0), (Spin, 0.25), (None, 0.0)],
            Style::Film => &[(CrossFade, 1.0), (DipToBlack, 0.9)],
        }
    }

    fn moves(self) -> &'static [Motion] {
        match self {
            Style::Calm => &[Motion::ZoomIn, Motion::PanLeft, Motion::ZoomOut, Motion::PanRight],
            Style::Lively => &[Motion::ZoomIn, Motion::PanRight, Motion::ZoomOut, Motion::PanUp, Motion::PanLeft],
            Style::Party => &[Motion::Pulse, Motion::ZoomIn, Motion::ZoomOut],
            Style::Film => &[Motion::ZoomIn, Motion::PanRight, Motion::ZoomOut],
        }
    }

    /// The filter all clips get, and how strong it is.
    pub fn look(self) -> (Filter, f32) {
        match self {
            Style::Calm => (Filter::Warm, 0.35),
            Style::Lively => (Filter::Vivid, 0.6),
            Style::Party => (Filter::Neon, 0.6),
            Style::Film => (Filter::Cinematic, 0.8),
        }
    }
}

/// Beats up to here from a wished moment are taken for it.
const NEAR: f64 = 0.45;

/// When each of `lengths` ends. A moment close to one of the `beats` is moved
/// onto it.
fn cuts(lengths: &[f64], beats: &[f64], most: &[f64]) -> Vec<f64> {
    let mut now = 0.0;
    let mut out = Vec::new();
    // Between two beats this far apart there is always one near enough.
    let gap = beats.windows(2).map(|w| w[1] - w[0]).fold(f64::INFINITY, f64::min);
    let near = NEAR.max(if gap.is_finite() { gap * 0.55 } else { 0.0 });
    for (length, most) in lengths.iter().zip(most) {
        let wish = now + length.min(*most);
        let fits = |b: &&f64| **b > now + (length * 0.4).max(0.3) && **b <= now + most + 1e-6 && (**b - wish).abs() <= near;
        let beat = beats.iter().filter(fits).min_by(|a, b| (**a - wish).abs().total_cmp(&(**b - wish).abs()));
        now = beat.copied().unwrap_or(wish);
        out.push(now);
    }
    out
}

/// Whether filling a frame of the shape `aspect` still shows most of a clip.
fn fills(c: &Clip, aspect: f32) -> bool {
    let (w, h) = c.shown_size();
    let own = w / h;
    (own / aspect).min(aspect / own) > 0.55
}

impl Project {
    /// Makes a montage of the main track. `beats` are those of its music, in
    /// timeline seconds. Another `turn` makes another one of the same style.
    pub fn montage(&mut self, style: Style, beats: &[f64], turn: usize) {
        let count = self.clips.len();
        if count == 0 {
            return;
        }
        let aspect = self.settings.aspect();
        let pick = |n: usize, i: usize| (i + turn * 2 + turn / 3) % n;
        let lengths: Vec<f64> = (0..count).map(|i| style.lengths()[pick(style.lengths().len(), i)]).collect();
        let there = |c: &Clip| if c.kind == ClipKind::Image { f64::INFINITY } else { c.src_duration - 0.05 };
        let changes: Vec<Transition> = (0..count)
            .map(|i| {
                let (kind, duration) = style.changes()[pick(style.changes().len(), i)];
                if i == 0 || kind == TransitionKind::None {
                    return Transition::default();
                }
                // Very short videos leave less room for it.
                let room = there(&self.clips[i - 1]).min(there(&self.clips[i]));
                Transition { kind, duration: duration.min(room / 3.0) }
            })
            .collect();
        let lap = |i: usize| changes.get(i).filter(|c| c.kind != TransitionKind::None).map_or(0.0, |c| c.duration / 2.0);
        for c in &mut self.clips {
            (c.speed, c.curve) = (1.0, Vec::new());
        }
        // What there is of each to be seen between the middles of its changes.
        let most: Vec<f64> = self.clips.iter().enumerate().map(|(i, c)| (there(c) - lap(i) - lap(i + 1)).max(MIN_CLIP)).collect();
        let cuts = cuts(&lengths, beats, &most);
        let (filter, strength) = style.look();
        let mut before = 0.0;
        let mut photo = 0;
        for (i, c) in self.clips.iter_mut().enumerate() {
            let long = cuts[i] - before + lap(i) + lap(i + 1);
            before = cuts[i];
            if c.kind == ClipKind::Image {
                (c.start, c.end) = (0.0, long);
                c.motion = style.moves()[pick(style.moves().len(), photo)];
                photo += 1;
            } else {
                // From the middle of what is seen of it now.
                let from = ((c.start + c.end - long) / 2.0).min(c.src_duration - 0.02 - long).max(0.0);
                (c.start, c.end) = (from, from + long);
                c.motion = Motion::None;
            }
            c.keys.list.clear();
            c.transition = changes[i];
            c.fit = if fills(c, aspect) { Fit::Fill } else { Fit::Blur };
            (c.filter, c.filter_strength) = (filter, strength);
            c.anim = Anims::default();
        }
        // It opens and closes gently.
        let gentle = |a: &mut Anims| a.seconds = if style == Style::Party { 0.3 } else { 0.8 };
        self.clips[0].anim.enter = Anim::Fade;
        gentle(&mut self.clips[0].anim);
        self.clips[count - 1].anim.exit = Anim::Fade;
        gentle(&mut self.clips[count - 1].anim);
        self.end_music();
    }

    /// Lets long music end with the video, fading away.
    fn end_music(&mut self) {
        let end = self.duration();
        for a in &mut self.audio {
            let long = a.duration();
            if a.start < end - 1.0 && a.start + long > end + 0.05 {
                a.src_out = a.source_time(end).clamp(a.src_in + MIN_CLIP, a.src_duration);
                a.fade_out = 1.5f64.min((end - a.start) / 3.0);
            } else if a.start < end && a.fade_out > 0.0 && a.start + long < end - 0.05 && a.src_out < a.src_duration {
                // Cut shorter by a montage before this one.
                let source = a.source_time(end).min(a.src_duration);
                a.src_out = source.max(a.src_out);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{MediaInfo, Orientation, Resolution, Settings};

    fn project() -> Project {
        let mut p = Project::new("t", Settings::new(Resolution::K1, Orientation::Portrait));
        let photo = |w, h| MediaInfo { duration: 0.0, width: w, height: h, has_video: true, has_audio: false };
        let video = |d| MediaInfo { duration: d, width: 1080, height: 1920, has_video: true, has_audio: true };
        for i in 0..3 {
            p.add_clip(format!("{i}.jpg").into(), ClipKind::Image, &photo(900, 1200), None);
            p.add_clip(format!("{i}.mp4").into(), ClipKind::Video, &video([20.0, 0.9, 6.0][i]), None);
        }
        p.add_clip("wide.jpg".into(), ClipKind::Image, &photo(4000, 1500), None);
        p.add_audio("music.mp3".into(), 60.0, 0.0);
        p
    }

    /// The middles of the changes between clips.
    fn middles(p: &Project) -> Vec<f64> {
        p.layout().windows(2).map(|w| w[0].end - w[1].overlap / 2.0).collect()
    }

    #[test]
    fn every_style_makes_something_whole() {
        for style in Style::ALL {
            for turn in 0..5 {
                let mut p = project();
                p.montage(style, &[], turn);
                p.montage(style, &[], turn);
                for c in p.clips.iter().filter(|c| c.kind == ClipKind::Video) {
                    assert!(c.start >= 0.0 && c.end <= c.src_duration && c.end - c.start >= MIN_CLIP, "{style:?} {turn}: {} {}", c.start, c.end);
                }
                assert!(p.clips.iter().filter(|c| c.kind == ClipKind::Image).all(|c| c.motion != Motion::None));
                assert_eq!(p.clips[6].fit, Fit::Blur);
                assert_eq!(p.clips[0].fit, Fit::Fill);
                let music = &p.audio[0];
                assert!((music.start + music.duration() - p.duration()).abs() < 0.02 && music.fade_out > 0.5, "the music ends with the video");
            }
        }
        // A longer one after a short one gets its music back.
        let mut p = project();
        p.montage(Style::Party, &[], 0);
        let short = p.duration();
        p.montage(Style::Film, &[], 0);
        assert!(p.duration() > short * 2.0);
        assert!((p.audio[0].duration() - p.duration()).abs() < 0.02);
    }

    #[test]
    fn changes_are_on_the_beat() {
        let beats: Vec<f64> = (0..120).map(|i| 0.2 + i as f64 * 0.52).collect();
        for style in Style::ALL {
            let mut p = project();
            p.montage(style, &beats, 1);
            for (i, m) in middles(&p).into_iter().enumerate() {
                // The very short video ends when it ends.
                if i == 3 {
                    continue;
                }
                let off = beats.iter().map(|b| (b - m).abs()).fold(1.0, f64::min);
                assert!(off < 0.02, "{style:?}: a change {off:.2} s off the beat, at {m:.2}");
            }
        }
    }
}
