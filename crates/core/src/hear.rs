//! What is said in a project: its sound, made ready for recognising speech.

use crate::media::Result;
use crate::audio::Mixer;
use crate::{sounds, ClipKind, MediaBackend, Project};
use nnnoiseless::DenoiseState;

/// Whose words are wanted.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Speaker {
    #[default]
    Everything,
    /// The sound of the video clips and layers.
    Videos,
    /// Music and recordings on the sound tracks.
    Sounds,
}

/// A project's sound for a listener who only cares about words.
pub struct Speech {
    /// 16 000 numbers a second.
    pub sound: Vec<f32>,
    /// For every hundredth of a second, how likely somebody speaks.
    pub voice: Vec<f32>,
}

/// The built-in sounds are never words.
fn is_effect(path: &std::path::Path) -> bool {
    path.file_name().is_some_and(|n| sounds::Effect::ALL.iter().any(|s| *n == *s.file_name()))
}

impl Speaker {
    /// The project with only what is wanted, plain and at full volume.
    fn only(self, p: &Project) -> Project {
        let mut p = p.clone();
        let videos = self != Speaker::Sounds;
        for c in p.clips.iter_mut().filter(|_| p.clips_muted) {
            c.volume = 0.0;
        }
        for c in p.clips.iter_mut().chain(p.overlays.iter_mut().map(|o| &mut o.clip)) {
            c.volume = if videos && c.volume > 0.0 { 1.0 } else { 0.0 };
            c.sound = Default::default();
        }
        p.audio.retain(|a| self != Speaker::Videos && a.volume > 0.0 && !is_effect(&a.path));
        for a in &mut p.audio {
            (a.volume, a.duck, a.sound) = (1.0, 0.0, Default::default());
        }
        p
    }

    /// Whether there is anything to hear.
    pub fn is_in(self, p: &Project) -> bool {
        let videos = p.clips.iter().filter(|_| !p.clips_muted).chain(p.overlays.iter().map(|o| &o.clip)).any(|c| c.kind == ClipKind::Video && c.has_audio && c.volume > 0.0);
        let sounds = p.audio.iter().any(|a| a.volume > 0.0 && !is_effect(&a.path));
        match self {
            Speaker::Everything => videos || sounds,
            Speaker::Videos => videos,
            Speaker::Sounds => sounds,
        }
    }
}

/// Listens to a project from start to end. `carry_on` is told how far it is
/// and can stop it: then nothing is returned.
pub fn listen(backend: &dyn MediaBackend, project: &Project, whose: Speaker, carry_on: &mut dyn FnMut(f32) -> bool) -> Result<Option<Speech>> {
    let mut mixer = Mixer::new(&whose.only(project), 0.0);
    let total = mixer.total_frames().max(1);
    let mut denoiser = DenoiseState::new();
    let mut thin = Thin::new();
    let mut out = Speech { sound: Vec::with_capacity(total as usize / 3), voice: Vec::with_capacity(total as usize / 480 + 1) };
    // A hundredth of a second at a time, which is what the denoiser hears.
    let (mut both, mut mono, mut rest) = ([0f32; 960], [0f32; 480], [0f32; 480]);
    loop {
        let n = mixer.mix(backend, &mut both);
        if n == 0 {
            break;
        }
        both[n..].fill(0.0);
        for (m, b) in mono.iter_mut().zip(both.chunks_exact(2)) {
            *m = (b[0] + b[1]) / 2.0;
        }
        thin.push(&mono, &mut out.sound);
        mono.iter_mut().for_each(|v| *v *= 32_767.0);
        out.voice.push(denoiser.process_frame(&mut rest, &mono));
        if out.voice.len() % 100 == 0 && !carry_on(out.voice.len() as f32 * 480.0 / total as f32) {
            return Ok(None);
        }
    }
    match mixer.error {
        // A file that is gone is no reason not to hear the others.
        Some(e) if out.voice.iter().all(|v| *v < 0.1) => Err(e),
        _ => Ok(Some(out)),
    }
}

/// Takes every third number of a sound, without what is too high to be kept.
struct Thin {
    window: Vec<f32>,
    /// The last numbers of before, and the new ones.
    line: Vec<f32>,
}

impl Thin {
    const REACH: usize = 24;

    fn new() -> Self {
        let mut window: Vec<f32> = (0..=2 * Self::REACH)
            .map(|i| {
                let x = i as f64 - Self::REACH as f64;
                // Up to 7.4 of the 8 kHz there is room for.
                let cut = 7_400.0 / 24_000.0;
                let wave = if x == 0.0 { cut } else { (std::f64::consts::PI * cut * x).sin() / (std::f64::consts::PI * x) };
                (wave * (0.5 + 0.5 * (std::f64::consts::PI * x / (Self::REACH + 1) as f64).cos())) as f32
            })
            .collect();
        let sum: f32 = window.iter().sum();
        window.iter_mut().for_each(|w| *w /= sum);
        // Starts in the middle, so that nothing comes late.
        Thin { window, line: vec![0.0; Self::REACH] }
    }

    fn push(&mut self, sound: &[f32], out: &mut Vec<f32>) {
        self.line.extend_from_slice(sound);
        let mut at = 0;
        while at + self.window.len() <= self.line.len() {
            out.push(self.window.iter().zip(&self.line[at..]).map(|(w, v)| w * v).sum());
            at += 3;
        }
        self.line.drain(..at);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thinned_sound_keeps_its_tones() {
        let tone = |hz: f32| -> Vec<f32> {
            let mut out = Vec::new();
            let mut thin = Thin::new();
            let sound: Vec<f32> = (0..48_000).map(|i| (i as f32 * hz * std::f32::consts::TAU / 48_000.0).sin()).collect();
            sound.chunks(480).for_each(|c| thin.push(c, &mut out));
            out
        };
        let low = tone(1000.0);
        assert!((15_980..=16_000).contains(&low.len()), "{}", low.len());
        for (i, v) in low.iter().enumerate().skip(50) {
            let want = (i as f32 * 1000.0 * std::f32::consts::TAU / 16_000.0).sin();
            assert!((v - want).abs() < 0.02, "{i}: {v} {want}");
        }
        assert!(tone(12_000.0)[50..].iter().all(|v| v.abs() < 0.01));
    }

    #[test]
    fn only_words_are_listened_to() {
        use crate::{MediaInfo, Settings};
        let mut p = Project::new("p", Settings::new(crate::Resolution::K1, crate::Orientation::Portrait));
        assert!(!Speaker::Everything.is_in(&p));
        let info = MediaInfo { duration: 4.0, width: 100, height: 100, has_video: true, has_audio: true };
        p.add_clip("a.mp4".into(), ClipKind::Video, &info, None);
        p.clips[0].volume = 0.3;
        p.add_audio(sounds::Effect::ALL[0].file_name().into(), 1.0, 0.0);
        assert!(Speaker::Videos.is_in(&p) && !Speaker::Sounds.is_in(&p));
        p.add_audio("voice.wav".into(), 3.0, 1.0);
        assert!(Speaker::Sounds.is_in(&p));
        let all = Speaker::Everything.only(&p);
        assert_eq!((all.clips[0].volume, all.audio.len()), (1.0, 1));
        assert_eq!(Speaker::Sounds.only(&p).clips[0].volume, 0.0);
        p.clips_muted = true;
        assert_eq!(Speaker::Everything.only(&p).clips[0].volume, 0.0);
        assert!(!Speaker::Videos.is_in(&p));
        p.clips_muted = false;
        p.clips[0].volume = 0.0;
        assert!(!Speaker::Videos.is_in(&p), "muted");
        assert_eq!(Speaker::Everything.only(&p).clips[0].volume, 0.0);
    }
}
