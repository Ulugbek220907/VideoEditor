//! Sound processing for one voice of the mixer: equaliser, voice effects,
//! echo and reverb.

use crate::media::SAMPLE_RATE;
use crate::model::{SoundFx, Voice, EQ_BANDS};
use std::f32::consts::PI;

const SR: f32 = SAMPLE_RATE as f32;

/// A second order filter (RBJ cookbook), with state for two channels.
#[derive(Clone, Copy, Debug)]
pub struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z: [[f32; 2]; 2],
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    LowShelf,
    HighShelf,
    Peak,
    LowPass,
    HighPass,
    BandPass,
}

impl Biquad {
    /// A filter at `freq` Hz with quality `q`, boosting or cutting by
    /// `gain_db` (shelves and peaks).
    pub fn new(kind: Kind, freq: f32, q: f32, gain_db: f32) -> Self {
        let a = 10f32.powf(gain_db / 40.0);
        let w0 = 2.0 * PI * freq.clamp(10.0, SR * 0.45) / SR;
        let (sin, cos) = w0.sin_cos();
        let alpha = sin / (2.0 * q.max(0.05));
        let (b0, b1, b2, a0, a1, a2) = match kind {
            Kind::Peak => (1.0 + alpha * a, -2.0 * cos, 1.0 - alpha * a, 1.0 + alpha / a, -2.0 * cos, 1.0 - alpha / a),
            Kind::LowShelf => {
                let s = 2.0 * a.sqrt() * alpha;
                (
                    a * ((a + 1.0) - (a - 1.0) * cos + s),
                    2.0 * a * ((a - 1.0) - (a + 1.0) * cos),
                    a * ((a + 1.0) - (a - 1.0) * cos - s),
                    (a + 1.0) + (a - 1.0) * cos + s,
                    -2.0 * ((a - 1.0) + (a + 1.0) * cos),
                    (a + 1.0) + (a - 1.0) * cos - s,
                )
            }
            Kind::HighShelf => {
                let s = 2.0 * a.sqrt() * alpha;
                (
                    a * ((a + 1.0) + (a - 1.0) * cos + s),
                    -2.0 * a * ((a - 1.0) + (a + 1.0) * cos),
                    a * ((a + 1.0) + (a - 1.0) * cos - s),
                    (a + 1.0) - (a - 1.0) * cos + s,
                    2.0 * ((a - 1.0) - (a + 1.0) * cos),
                    (a + 1.0) - (a - 1.0) * cos - s,
                )
            }
            Kind::LowPass => ((1.0 - cos) / 2.0, 1.0 - cos, (1.0 - cos) / 2.0, 1.0 + alpha, -2.0 * cos, 1.0 - alpha),
            Kind::HighPass => ((1.0 + cos) / 2.0, -(1.0 + cos), (1.0 + cos) / 2.0, 1.0 + alpha, -2.0 * cos, 1.0 - alpha),
            Kind::BandPass => (alpha, 0.0, -alpha, 1.0 + alpha, -2.0 * cos, 1.0 - alpha),
        };
        Biquad { b0: b0 / a0, b1: b1 / a0, b2: b2 / a0, a1: a1 / a0, a2: a2 / a0, z: [[0.0; 2]; 2] }
    }

    #[inline]
    pub fn run(&mut self, x: f32, ch: usize) -> f32 {
        let z = &mut self.z[ch];
        let y = self.b0 * x + z[0];
        z[0] = self.b1 * x - self.a1 * y + z[1];
        z[1] = self.b2 * x - self.a2 * y;
        y
    }

    /// Gain in dB at `freq` Hz.
    pub fn response_db(&self, freq: f32) -> f32 {
        let w = 2.0 * PI * freq / SR;
        let (c1, s1) = (w.cos(), w.sin());
        let (c2, s2) = ((2.0 * w).cos(), (2.0 * w).sin());
        let num = ((self.b0 + self.b1 * c1 + self.b2 * c2).powi(2) + (self.b1 * s1 + self.b2 * s2).powi(2)).sqrt();
        let den = ((1.0 + self.a1 * c1 + self.a2 * c2).powi(2) + (self.a1 * s1 + self.a2 * s2).powi(2)).sqrt();
        20.0 * (num / den.max(1e-12)).max(1e-12).log10()
    }
}

/// The equaliser's filters for band gains `eq` (dB): a low shelf, three
/// peaks and a high shelf. Flat bands are left out.
pub fn equaliser(eq: &[f32; 5]) -> Vec<Biquad> {
    EQ_BANDS
        .iter()
        .zip(eq)
        .enumerate()
        .filter(|(_, (_, g))| g.abs() > 0.05)
        .map(|(i, (f, g))| {
            let kind = match i {
                0 => Kind::LowShelf,
                4 => Kind::HighShelf,
                _ => Kind::Peak,
            };
            Biquad::new(kind, *f, if kind == Kind::Peak { 1.1 } else { 0.7 }, *g)
        })
        .collect()
}

/// The equaliser's overall gain in dB at `freq` Hz, for drawing its curve.
pub fn eq_response(eq: &[f32; 5], freq: f32) -> f32 {
    equaliser(eq).iter().map(|b| b.response_db(freq)).sum()
}

/// The filters (and drive) of a voice effect.
fn voice_filters(voice: Voice) -> (Vec<Biquad>, f32) {
    use Kind::*;
    match voice {
        Voice::None | Voice::Robot => (Vec::new(), 0.0),
        Voice::Telephone => (vec![Biquad::new(HighPass, 400.0, 0.7, 0.0), Biquad::new(LowPass, 3000.0, 0.7, 0.0), Biquad::new(Peak, 1500.0, 1.0, 4.0)], 0.0),
        Voice::Radio => (vec![Biquad::new(HighPass, 250.0, 0.7, 0.0), Biquad::new(LowPass, 5000.0, 0.7, 0.0)], 2.5),
        Voice::Megaphone => (vec![Biquad::new(BandPass, 1500.0, 0.8, 0.0), Biquad::new(Peak, 2500.0, 1.2, 6.0)], 4.0),
        Voice::Underwater => (vec![Biquad::new(LowPass, 500.0, 1.2, 0.0), Biquad::new(LowPass, 700.0, 0.7, 0.0)], 0.0),
    }
}

/// A feedback delay line, for the echo and the reverb's combs.
struct Delay {
    buf: Vec<f32>,
    at: usize,
}

impl Delay {
    fn new(len: usize) -> Self {
        Delay { buf: vec![0.0; len.max(1)], at: 0 }
    }

    #[inline]
    fn read(&self) -> f32 {
        self.buf[self.at]
    }

    #[inline]
    fn write(&mut self, v: f32) {
        self.buf[self.at] = v;
        self.at = (self.at + 1) % self.buf.len();
    }
}

/// A small Schroeder reverb: four damped combs and two all-passes per
/// channel (the right channel's lines a little longer, for width).
struct Reverb {
    combs: [[Delay; 4]; 2],
    damp: [[f32; 4]; 2],
    passes: [[Delay; 2]; 2],
}

impl Reverb {
    fn new() -> Self {
        let scale = SR / 44_100.0;
        let len = |n: usize, ch: usize| ((n + ch * 23) as f32 * scale) as usize;
        let combs = [0, 1].map(|ch| [1116, 1188, 1277, 1356].map(|n| Delay::new(len(n, ch))));
        let passes = [0, 1].map(|ch| [556, 441].map(|n| Delay::new(len(n, ch))));
        Reverb { combs, damp: [[0.0; 4]; 2], passes }
    }

    fn run(&mut self, x: f32, ch: usize) -> f32 {
        let mut out = 0.0;
        for (k, comb) in self.combs[ch].iter_mut().enumerate() {
            let y = comb.read();
            // Damping: highs die out faster, like a real room.
            self.damp[ch][k] = y * 0.6 + self.damp[ch][k] * 0.4;
            comb.write(x * 0.015 + self.damp[ch][k] * 0.84);
            out += y;
        }
        for pass in self.passes[ch].iter_mut() {
            let b = pass.read();
            pass.write(out + b * 0.5);
            out = b - out;
        }
        out
    }
}

/// Everything after the volume, for one voice.
pub struct Chain {
    filters: Vec<Biquad>,
    drive: f32,
    robot: bool,
    phase: f32,
    echo: f32,
    echo_lines: Option<[Delay; 2]>,
    reverb: f32,
    room: Option<Box<Reverb>>,
}

impl Chain {
    pub fn new(fx: &SoundFx) -> Self {
        let (voice, drive) = voice_filters(fx.voice);
        let mut filters = equaliser(&fx.eq);
        filters.extend(voice);
        let echo_len = (SR * 0.32) as usize;
        Chain {
            filters,
            drive,
            robot: fx.voice == Voice::Robot,
            phase: 0.0,
            echo: fx.echo.clamp(0.0, 1.0),
            echo_lines: (fx.echo > 0.0).then(|| [Delay::new(echo_len), Delay::new(echo_len + 997)]),
            reverb: fx.reverb.clamp(0.0, 1.0),
            room: (fx.reverb > 0.0).then(|| Box::new(Reverb::new())),
        }
    }

    /// Whether the chain changes anything.
    pub fn is_empty(&self) -> bool {
        self.filters.is_empty() && self.drive == 0.0 && !self.robot && self.echo_lines.is_none() && self.room.is_none()
    }

    #[inline]
    pub fn run(&mut self, s: [f32; 2]) -> [f32; 2] {
        let mut out = s;
        for ch in 0..2 {
            let mut x = out[ch];
            for f in self.filters.iter_mut() {
                x = f.run(x, ch);
            }
            if self.drive > 0.0 {
                // A soft clip: louder and gritty, never harsh.
                x = (x * self.drive).tanh() / self.drive.tanh();
            }
            out[ch] = x;
        }
        if self.robot {
            // Ring modulation at a low pitch: a metallic, robotic voice.
            let m = (self.phase * 2.0 * PI).sin();
            self.phase = (self.phase + 55.0 / SR).fract();
            out = [out[0] * m * 1.4, out[1] * m * 1.4];
        }
        if let Some(lines) = &mut self.echo_lines {
            let feedback = 0.25 + 0.35 * self.echo;
            for ch in 0..2 {
                let d = lines[ch].read();
                lines[ch].write(out[ch] + d * feedback);
                out[ch] += d * (0.65 * self.echo);
            }
        }
        if let Some(room) = &mut self.room {
            for ch in 0..2 {
                let wet = room.run(out[ch], ch);
                out[ch] = out[ch] * (1.0 - 0.35 * self.reverb) + wet * self.reverb * 1.6;
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Peak level of a sine at `freq` Hz after the chain, after it settles.
    fn level(chain: &mut Chain, freq: f32) -> f32 {
        let mut peak = 0f32;
        for n in 0..(SR as usize / 2) {
            let x = (2.0 * PI * freq * n as f32 / SR).sin() * 0.5;
            let y = chain.run([x, x]);
            if n > SR as usize / 4 {
                peak = peak.max(y[0].abs());
            }
        }
        peak
    }

    #[test]
    fn equaliser_lifts_and_cuts_its_bands() {
        let flat = SoundFx::default();
        assert!(Chain::new(&flat).is_empty());
        assert!((level(&mut Chain::new(&flat), 1000.0) - 0.5).abs() < 0.01);
        let bass = SoundFx { eq: [12.0, 0.0, 0.0, 0.0, 0.0], ..flat.clone() };
        assert!(level(&mut Chain::new(&bass), 50.0) > 1.5, "+12 dB is about 4x");
        assert!((level(&mut Chain::new(&bass), 5000.0) - 0.5).abs() < 0.05, "highs untouched");
        let cut = SoundFx { eq: [0.0, 0.0, -12.0, 0.0, 0.0], ..flat };
        assert!(level(&mut Chain::new(&cut), 1000.0) < 0.15);
        // The curve drawn for it agrees.
        assert!((eq_response(&[0.0, 0.0, -12.0, 0.0, 0.0], 1000.0) + 12.0).abs() < 0.5);
        assert!(eq_response(&[0.0; 5], 300.0).abs() < 1e-3);
        assert!((eq_response(&[0.0, 0.0, 0.0, 0.0, 9.0], 18000.0) - 9.0).abs() < 1.0);
    }

    #[test]
    fn voices_echo_and_reverb() {
        // The telephone cuts lows and highs.
        let phone = SoundFx { voice: Voice::Telephone, ..SoundFx::default() };
        assert!(level(&mut Chain::new(&phone), 100.0) < 0.1);
        assert!(level(&mut Chain::new(&phone), 1500.0) > 0.4);
        // Underwater muffles.
        let under = SoundFx { voice: Voice::Underwater, ..SoundFx::default() };
        assert!(level(&mut Chain::new(&under), 5000.0) < 0.05);
        // An echo repeats a click about a third of a second later.
        let echo = SoundFx { echo: 1.0, ..SoundFx::default() };
        let mut chain = Chain::new(&echo);
        let mut out = Vec::new();
        for n in 0..SR as usize {
            let x = if n == 0 { 1.0 } else { 0.0 };
            out.push(chain.run([x, x])[0]);
        }
        let later = (SR * 0.3) as usize..(SR * 0.34) as usize;
        assert!(out[later].iter().any(|v| v.abs() > 0.2));
        // Reverb leaves a tail behind a short burst.
        let room = SoundFx { reverb: 1.0, ..SoundFx::default() };
        let mut chain = Chain::new(&room);
        let mut tail = 0f32;
        for n in 0..SR as usize {
            let x = if n < 480 { (n as f32 * 0.3).sin() } else { 0.0 };
            let y = chain.run([x, x]);
            if n > (SR * 0.2) as usize {
                tail = tail.max(y[0].abs());
            }
        }
        assert!(tail > 0.001, "{tail}");
    }
}
