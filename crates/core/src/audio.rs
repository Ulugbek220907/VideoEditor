//! Audio mixer: clip audio and music clips to one stereo stream.

use crate::fx::Chain;
use crate::media::{MediaBackend, CHANNELS, SAMPLE_RATE};
use crate::model::{ClipKind, Project, SoundFx};
use crate::pace::{Pace, SpeedPoint};
use crate::stretch::Player;
use std::path::{Path, PathBuf};

const SR: f64 = SAMPLE_RATE as f64;

struct Voice {
    path: PathBuf,
    /// Source time that plays at timeline frame `begin`.
    src_start: f64,
    speed: f64,
    curve: Vec<SpeedPoint>,
    keep_pitch: bool,
    /// Timeline range in audio frames.
    begin: u64,
    end: u64,
    gain: f32,
    fade_in: u64,
    fade_out: u64,
    /// Volume curve (in source seconds) and effects.
    sound: SoundFx,
    chain: Option<Chain>,
    /// The open source, and the source time it was opened at.
    reader: Option<(Player, f64)>,
    failed: bool,
}

impl Voice {
    fn new(path: &Path, src_start: f64, pace: Pace, keep_pitch: bool, range: (u64, u64), gain: f32, sound: &SoundFx) -> Self {
        let chain = Chain::new(sound);
        // At its own speed there is nothing to keep, and a tape is exact.
        let own_speed = pace.curve.is_empty() && (pace.speed - 1.0).abs() < 1e-6;
        Voice {
            path: path.to_owned(),
            src_start,
            speed: pace.speed,
            curve: pace.curve.to_vec(),
            keep_pitch: keep_pitch && !own_speed,
            begin: range.0,
            end: range.1,
            gain,
            fade_in: 0,
            fade_out: 0,
            sound: sound.clone(),
            chain: (!chain.is_empty()).then_some(chain),
            reader: None,
            failed: false,
        }
    }

    fn fades(self, fade_in: u64, fade_out: u64) -> Self {
        Voice { fade_in, fade_out, ..self }
    }
}

pub struct Mixer {
    voices: Vec<Voice>,
    /// Next audio frame to produce.
    pos: u64,
    total: u64,
    /// First decoder error, if any.
    pub error: Option<String>,
}

impl Mixer {
    /// A mixer positioned at timeline time `start`.
    pub fn new(project: &Project, start: f64) -> Self {
        let frames = |t: f64| (t.max(0.0) * SR).round() as u64;
        let total = frames(project.duration());
        let spans = project.layout();
        let mut voices = Vec::new();
        for (i, clip) in project.clips.iter().enumerate() {
            if clip.kind != ClipKind::Video || !clip.has_audio || clip.volume <= 0.0 {
                continue;
            }
            let fades = (frames(spans[i].overlap), frames(spans.get(i + 1).map_or(0.0, |s| s.overlap)));
            let range = (frames(spans[i].start), frames(spans[i].end));
            voices.push(Voice::new(&clip.path, clip.start, clip.pace(), clip.keep_pitch, range, clip.volume, &clip.sound).fades(fades.0, fades.1));
        }
        for o in &project.overlays {
            let c = &o.clip;
            if c.kind != ClipKind::Video || !c.has_audio || c.volume <= 0.0 {
                continue;
            }
            let range = (frames(o.start), frames(o.start + c.duration()).min(total));
            voices.push(Voice::new(&c.path, c.start, c.pace(), c.keep_pitch, range, c.volume, &c.sound));
        }
        for a in &project.audio {
            if a.volume <= 0.0 || a.duration() <= 0.0 {
                continue;
            }
            let range = (frames(a.start), frames(a.start + a.duration()).min(total));
            voices.push(Voice::new(&a.path, a.src_in, a.pace(), a.keep_pitch, range, a.volume, &a.sound).fades(frames(a.fade_in), frames(a.fade_out)));
        }
        voices.retain(|v| v.begin < v.end);
        Mixer { voices, pos: frames(start), total, error: None }
    }

    /// Total length in audio frames.
    pub fn total_frames(&self) -> u64 {
        self.total
    }

    /// Fills `out` (interleaved stereo) with the next block. Returns the
    /// number of samples written; less than `out.len()` at the end.
    pub fn mix(&mut self, backend: &dyn MediaBackend, out: &mut [f32]) -> usize {
        let want = (out.len() / CHANNELS) as u64;
        let n = want.min(self.total.saturating_sub(self.pos));
        let out = &mut out[..n as usize * CHANNELS];
        out.fill(0.0);
        let (from, to) = (self.pos, self.pos + n);
        for v in &mut self.voices {
            if v.failed || v.end <= from || v.begin >= to {
                if v.end <= from {
                    v.reader = None;
                }
                continue;
            }
            let (a, b) = (from.max(v.begin), to.min(v.end));
            if v.reader.is_none() {
                let from = Pace { speed: v.speed, curve: &v.curve }.travel(v.src_start, (a - v.begin) as f64 / SR);
                match backend.open_audio(&v.path, from) {
                    Ok(reader) => v.reader = Some((Player::new(reader, v.keep_pitch), from)),
                    Err(e) => {
                        self.error.get_or_insert(e);
                        v.failed = true;
                        continue;
                    }
                }
            }
            let pace = Pace { speed: v.speed, curve: &v.curve };
            let (reader, opened) = v.reader.as_mut().unwrap();
            let opened = *opened;
            // Which frame of the source, from where it was opened, belongs
            // to a frame since then.
            let place = |f: u64| (pace.travel(opened, f as f64 / SR) - opened) * SR;
            let len = v.end - v.begin;
            let curve = !v.sound.envelope.is_empty();
            for f in a..b {
                let rel = f - v.begin;
                let mut g = v.gain;
                if rel < v.fade_in {
                    g *= rel as f32 / v.fade_in as f32;
                }
                if len - rel < v.fade_out {
                    g *= (len - rel) as f32 / v.fade_out as f32;
                }
                if curve {
                    g *= v.sound.gain_at(pace.travel(v.src_start, rel as f64 / SR));
                }
                let raw = reader.next(&place);
                let mut s = [raw[0] * g, raw[1] * g];
                if let Some(chain) = v.chain.as_mut() {
                    s = chain.run(s);
                }
                let o = (f - from) as usize * CHANNELS;
                out[o] += s[0];
                out[o + 1] += s[1];
            }
        }
        out.iter_mut().for_each(|s| *s = s.clamp(-1.0, 1.0));
        self.pos = to;
        out.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::{AudioReader, EncodeParams, Frame, Result, VideoEncoder, VideoReader};
    use crate::model::{MediaInfo, Orientation, Resolution, Settings, VolumePoint};

    /// Sound files of constant level 0.5; their name is their length.
    struct Flat;
    struct FlatReader(usize);
    impl AudioReader for FlatReader {
        fn read(&mut self, out: &mut [f32]) -> usize {
            let n = out.len().min(self.0);
            out[..n].fill(0.5);
            self.0 -= n;
            n
        }
    }
    impl MediaBackend for Flat {
        fn probe(&self, _: &Path) -> Result<MediaInfo> {
            Err("unused".into())
        }
        fn open_video(&self, _: &Path, _: f64, _: f64, _: u32, _: u32) -> Result<Box<dyn VideoReader>> {
            Err("unused".into())
        }
        fn open_audio(&self, path: &Path, start: f64) -> Result<Box<dyn AudioReader>> {
            let length: f64 = path.to_str().unwrap().parse().unwrap();
            Ok(Box::new(FlatReader((((length - start).max(0.0)) * SR) as usize * CHANNELS)))
        }
        fn create_encoder(&self, _: &EncodeParams) -> Result<Box<dyn VideoEncoder>> {
            Err("unused".into())
        }
        fn thumbnail(&self, _: &Path, _: f64, _: u32, _: u32) -> Result<Frame> {
            Err("unused".into())
        }
    }

    fn mix_all(p: &Project) -> Vec<f32> {
        let mut m = Mixer::new(p, 0.0);
        let mut out = Vec::new();
        let mut block = vec![0f32; 4800 * CHANNELS];
        loop {
            let n = m.mix(&Flat, &mut block);
            if n == 0 {
                break;
            }
            out.extend_from_slice(&block[..n]);
        }
        out
    }

    /// Left channel level at timeline time `t`.
    fn at(samples: &[f32], t: f64) -> f32 {
        samples[(t * SR) as usize * CHANNELS]
    }

    #[test]
    fn volume_curve_and_speed() {
        let mut p = Project::new("t", Settings::new(Resolution::K1, Orientation::Landscape));
        let id = p.add_audio("4".into(), 4.0, 0.0);
        let a = p.audio_mut(id).unwrap();
        // Silent at the start, rising to full at 2 s, then level.
        a.sound.envelope = vec![VolumePoint { t: 0.0, gain: 0.0 }, VolumePoint { t: 2.0, gain: 1.0 }];
        let s = mix_all(&p);
        assert_eq!(s.len(), (4.0 * SR) as usize * CHANNELS);
        assert!(at(&s, 0.01) < 0.01);
        assert!((at(&s, 1.0) - 0.25).abs() < 0.01, "{}", at(&s, 1.0));
        assert!((at(&s, 3.0) - 0.5).abs() < 1e-4);
        // Twice as fast: half as long, and the curve follows the source.
        p.set_audio_speed(id, 2.0);
        assert_eq!(p.audio[0].duration(), 2.0);
        let s = mix_all(&p);
        assert_eq!(s.len(), (2.0 * SR) as usize * CHANNELS);
        assert!((at(&s, 0.5) - 0.25).abs() < 0.01, "{}", at(&s, 0.5));
        // Splitting a fast sound cuts the source at the right place.
        let second = p.split_audio(id, 1.0).unwrap();
        assert_eq!(p.audio[0].src_out, 2.0);
        assert_eq!(p.audio.iter().find(|a| a.id == second).unwrap().src_in, 2.0);
    }

    #[test]
    fn effects_change_the_sound() {
        let mut p = Project::new("t", Settings::new(Resolution::K1, Orientation::Landscape));
        let id = p.add_audio("2".into(), 2.0, 0.0);
        let plain = mix_all(&p);
        p.audio_mut(id).unwrap().sound.eq = [0.0, 0.0, 0.0, 0.0, -12.0];
        let eq = mix_all(&p);
        // A constant level is all bass: a treble cut leaves it alone, a
        // bass cut takes it down.
        assert!((at(&eq, 1.0) - at(&plain, 1.0)).abs() < 0.02);
        p.audio_mut(id).unwrap().sound.eq = [-12.0, 0.0, 0.0, 0.0, 0.0];
        assert!(at(&mix_all(&p), 1.0) < 0.2);
    }
}
