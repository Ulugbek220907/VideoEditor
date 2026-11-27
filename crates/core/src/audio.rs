//! Audio mixer: clip audio and music clips to one stereo stream.

use crate::fx::Chain;
use crate::media::{AudioReader, MediaBackend, CHANNELS, SAMPLE_RATE};
use crate::model::{ClipKind, Project, SoundFx};
use std::path::PathBuf;

const SR: f64 = SAMPLE_RATE as f64;

/// Streams source audio at a playback speed using linear interpolation
/// (speed changes shift pitch, like a tape).
struct Resampler {
    reader: Box<dyn AudioReader>,
    speed: f64,
    /// Interleaved source frames starting at frame index `first`.
    buf: Vec<f32>,
    first: u64,
    pos: f64,
    eof: bool,
}

impl Resampler {
    fn next(&mut self) -> [f32; 2] {
        let i = self.pos.floor() as u64;
        let frac = (self.pos - i as f64) as f32;
        while !self.eof && self.first + (self.buf.len() / CHANNELS) as u64 <= i + 1 {
            let drop = ((i.saturating_sub(self.first)) as usize * CHANNELS).min(self.buf.len());
            self.buf.drain(..drop);
            self.first += (drop / CHANNELS) as u64;
            let old = self.buf.len();
            self.buf.resize(old + 8192, 0.0);
            let n = self.reader.read(&mut self.buf[old..]);
            self.buf.truncate(old + n - n % CHANNELS);
            self.eof = n == 0;
        }
        let get = |frame: u64, ch: usize| -> f32 {
            frame
                .checked_sub(self.first)
                .and_then(|k| self.buf.get(k as usize * CHANNELS + ch))
                .copied()
                .unwrap_or(0.0)
        };
        let out = [
            get(i, 0) + (get(i + 1, 0) - get(i, 0)) * frac,
            get(i, 1) + (get(i + 1, 1) - get(i, 1)) * frac,
        ];
        self.pos += self.speed;
        out
    }
}

struct Voice {
    path: PathBuf,
    /// Source time that plays at timeline frame `begin`.
    src_start: f64,
    speed: f64,
    /// Timeline range in audio frames.
    begin: u64,
    end: u64,
    gain: f32,
    fade_in: u64,
    fade_out: u64,
    /// Volume curve (in source seconds) and effects.
    sound: SoundFx,
    chain: Option<Chain>,
    reader: Option<Resampler>,
    failed: bool,
}

impl Voice {
    #[allow(clippy::too_many_arguments)]
    fn new(path: PathBuf, src_start: f64, speed: f64, begin: u64, end: u64, gain: f32, fades: (u64, u64), sound: &SoundFx) -> Self {
        let chain = Chain::new(sound);
        Voice {
            path,
            src_start,
            speed,
            begin,
            end,
            gain,
            fade_in: fades.0,
            fade_out: fades.1,
            sound: sound.clone(),
            chain: (!chain.is_empty()).then_some(chain),
            reader: None,
            failed: false,
        }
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
            voices.push(Voice::new(clip.path.clone(), clip.start, clip.speed, frames(spans[i].start), frames(spans[i].end), clip.volume, fades, &clip.sound));
        }
        for o in &project.overlays {
            let c = &o.clip;
            if c.kind != ClipKind::Video || !c.has_audio || c.volume <= 0.0 {
                continue;
            }
            let (begin, end) = (frames(o.start), frames(o.start + c.duration()).min(total));
            voices.push(Voice::new(c.path.clone(), c.start, c.speed, begin, end, c.volume, (0, 0), &c.sound));
        }
        for a in &project.audio {
            if a.volume <= 0.0 || a.duration() <= 0.0 {
                continue;
            }
            let (begin, end) = (frames(a.start), frames(a.start + a.duration()).min(total));
            voices.push(Voice::new(a.path.clone(), a.src_in, a.speed, begin, end, a.volume, (frames(a.fade_in), frames(a.fade_out)), &a.sound));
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
                let offset = (a - v.begin) as f64 / SR * v.speed;
                match backend.open_audio(&v.path, v.src_start + offset) {
                    Ok(reader) => {
                        v.reader =
                            Some(Resampler { reader, speed: v.speed, buf: Vec::new(), first: 0, pos: 0.0, eof: false })
                    }
                    Err(e) => {
                        self.error.get_or_insert(e);
                        v.failed = true;
                        continue;
                    }
                }
            }
            let reader = v.reader.as_mut().unwrap();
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
                    g *= v.sound.gain_at(v.src_start + rel as f64 / SR * v.speed);
                }
                let raw = reader.next();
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
    use crate::media::{EncodeParams, Frame, Result, VideoEncoder, VideoReader};
    use crate::model::{MediaInfo, Orientation, Resolution, Settings, VolumePoint};
    use std::path::Path;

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
