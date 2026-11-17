//! Audio mixer: clip audio and music clips to one stereo stream.

use crate::media::{AudioReader, MediaBackend, CHANNELS, SAMPLE_RATE};
use crate::model::{ClipKind, Project};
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
    reader: Option<Resampler>,
    failed: bool,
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
            voices.push(Voice {
                path: clip.path.clone(),
                src_start: clip.start,
                speed: clip.speed,
                begin: frames(spans[i].start),
                end: frames(spans[i].end),
                gain: clip.volume,
                fade_in: frames(spans[i].overlap),
                fade_out: frames(spans.get(i + 1).map_or(0.0, |s| s.overlap)),
                reader: None,
                failed: false,
            });
        }
        for o in &project.overlays {
            let c = &o.clip;
            if c.kind != ClipKind::Video || !c.has_audio || c.volume <= 0.0 {
                continue;
            }
            voices.push(Voice {
                path: c.path.clone(),
                src_start: c.start,
                speed: c.speed,
                begin: frames(o.start),
                end: frames(o.start + c.duration()).min(total),
                gain: c.volume,
                fade_in: 0,
                fade_out: 0,
                reader: None,
                failed: false,
            });
        }
        for a in &project.audio {
            if a.volume <= 0.0 || a.duration() <= 0.0 {
                continue;
            }
            voices.push(Voice {
                path: a.path.clone(),
                src_start: a.src_in,
                speed: 1.0,
                begin: frames(a.start),
                end: frames(a.start + a.duration()).min(total),
                gain: a.volume,
                fade_in: frames(a.fade_in),
                fade_out: frames(a.fade_out),
                reader: None,
                failed: false,
            });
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
            for f in a..b {
                let rel = f - v.begin;
                let mut g = v.gain;
                if rel < v.fade_in {
                    g *= rel as f32 / v.fade_in as f32;
                }
                if len - rel < v.fade_out {
                    g *= (len - rel) as f32 / v.fade_out as f32;
                }
                let s = reader.next();
                let o = (f - from) as usize * CHANNELS;
                out[o] += s[0] * g;
                out[o + 1] += s[1] * g;
            }
        }
        out.iter_mut().for_each(|s| *s = s.clamp(-1.0, 1.0));
        self.pos = to;
        out.len()
    }
}
