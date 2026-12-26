//! Texts read aloud: where their sounds go on the timeline.

use crate::media::{MediaBackend, Result, CHANNELS, SAMPLE_RATE};
use crate::model::Project;
use std::path::{Path, PathBuf};

/// Lines are read this much faster at most, to keep up with the captions.
const HURRY: f64 = 1.5;

/// A text's sound: the file, how long that is, and the part of it in which
/// something is said.
#[derive(Clone, Debug, PartialEq)]
pub struct Reading {
    pub text: u64,
    pub file: PathBuf,
    pub long: f64,
    pub from: f64,
    pub to: f64,
}

impl Reading {
    /// Listens to the file. `None` when nothing is said in it.
    pub fn of(backend: &dyn MediaBackend, text: u64, file: &Path) -> Result<Option<Reading>> {
        const STEP: usize = SAMPLE_RATE as usize / 100;
        let mut reader = backend.open_audio(file, 0.0)?;
        let mut buffer = vec![0f32; STEP * CHANNELS as usize];
        let mut loud: Vec<f32> = Vec::new();
        loop {
            let mut n = 0;
            while n < buffer.len() {
                match reader.read(&mut buffer[n..]) {
                    0 => break,
                    more => n += more,
                }
            }
            if n == 0 {
                break;
            }
            loud.push(buffer[..n].iter().fold(0.0, |m, v| v.abs().max(m)));
            // Nobody reads one text for half an hour.
            if loud.len() > 180_000 {
                break;
            }
        }
        let most = loud.iter().fold(0f32, |m, v| v.max(m));
        let heard = |v: &f32| *v > (most * 0.02).max(0.002);
        let (Some(a), Some(b)) = (loud.iter().position(heard), loud.iter().rposition(heard)) else { return Ok(None) };
        let long = loud.len() as f64 / 100.0;
        Ok(Some(Reading { text, file: file.to_owned(), long, from: (a as f64 / 100.0 - 0.03).max(0.0), to: (b as f64 / 100.0 + 0.08).min(long) }))
    }
}

impl Project {
    /// Puts readings on the sound tracks, each where its text begins. The
    /// lines of captions never speak over each other: one that takes longer
    /// than its line is read a bit faster, and the next begins after it.
    /// Another text stays on the picture until it is read. `old` tells
    /// whether a sound is an earlier reading of a text, which is replaced.
    pub fn add_readings(&mut self, mut list: Vec<Reading>, old: impl Fn(&Path, u64) -> bool) {
        let end = self.duration();
        let starts: Vec<f64> = self.captions().iter().map(|c| c.start).collect();
        let start_of = |p: &Project, id: u64| p.texts.iter().find(|t| t.id == id).map_or(0.0, |t| t.start);
        list.sort_by(|a, b| start_of(self, a.text).total_cmp(&start_of(self, b.text)));
        let mut busy = 0.0f64;
        for r in list {
            let Some(text) = self.text_mut(r.text) else { continue };
            let long = r.to - r.from;
            let (mut start, mut speed) = (text.start, 1.0);
            if text.caption {
                let next = starts.iter().copied().filter(|s| *s > start + 0.01).fold(end, f64::min);
                start = start.max(busy);
                speed = (long / (next - start).max(0.01)).clamp(1.0, HURRY);
                busy = start + long / speed;
            } else if long > text.duration {
                text.duration = (long + 0.1).min((end - start).max(text.duration));
            }
            self.audio.retain(|a| !old(&a.path, r.text));
            let lane = self.free_audio_lane(start, start + long / speed);
            let id = self.add_audio(r.file, r.long, start);
            if let Some(a) = self.audio.iter_mut().find(|a| a.id == id) {
                (a.src_in, a.src_out, a.speed, a.lane) = (r.from, r.to, speed, lane);
            }
        }
        self.tidy_audio();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ClipKind, MediaInfo, Orientation, Resolution, Settings};
    use crate::subtitles::Line;

    #[test]
    fn lines_do_not_speak_over_each_other() {
        let mut p = Project::new("t", Settings::new(Resolution::K1, Orientation::Portrait));
        let info = MediaInfo { duration: 10.0, width: 10, height: 10, has_video: true, has_audio: false };
        p.add_clip("a.mp4".into(), ClipKind::Video, &info, None);
        let line = |start: f64, end: f64| Line { start, end, text: "x".into(), words: Vec::new() };
        let ids = p.add_captions(&[line(1.0, 2.0), line(2.0, 3.0), line(6.0, 7.0)], &Default::default());
        let reading = |id: u64, to: f64| Reading { text: id, file: format!("{id}.wav").into(), long: to + 0.5, from: 0.1, to: to + 0.1 };
        let all = || vec![reading(ids[1], 1.2), reading(ids[0], 1.8), reading(ids[2], 0.5)];
        let old = |path: &Path, id: u64| path == Path::new(&format!("{id}.wav"));
        p.add_readings(all(), old);
        p.add_readings(all(), old);
        let got: Vec<(f64, f64, f64, u32)> = p.audio.iter().map(|a| (a.start, a.start + a.duration(), a.speed, a.lane)).collect();
        let near = |a: f64, b: f64| (a - b).abs() < 1e-6;
        assert_eq!(got.len(), 3, "read again, they take the place of the first");
        // 1.8 s in one: as fast as allowed, and the next line waits for it.
        assert!(near(got[0].0, 1.0) && near(got[0].2, 1.5) && near(got[0].1, 2.2), "{got:?}");
        assert!(near(got[1].0, 2.2) && near(got[1].1, 3.4), "{got:?}");
        assert!(near(got[2].0, 6.0) && near(got[2].2, 1.0), "{got:?}");
        assert!(got.iter().all(|g| g.3 == 0), "all on one row: {got:?}");

        // Another text stays until it is read.
        let id = p.add_text("A title", 4.0);
        p.add_readings(vec![reading(id, 5.0)], old);
        let text = p.texts.iter().find(|t| t.id == id).unwrap();
        assert!(near(text.duration, 5.1));
    }
}
