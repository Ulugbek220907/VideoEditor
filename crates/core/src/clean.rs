//! Takes the noise out of recorded speech. A steady noise (hiss, a fan) is
//! learned from the quiet moments and taken away; the small neural network
//! of RNNoise then removes everything else that is not a voice. All of it
//! works on what is read from a file, before anything else is done to it.

use crate::media::{AudioReader, MediaBackend, Result, CHANNELS, SAMPLE_RATE};
use nnnoiseless::DenoiseState;
use rustfft::num_complex::Complex;
use rustfft::{Fft, FftPlanner};
use std::collections::VecDeque;
use std::path::Path;
use std::sync::Arc;

const BLOCK: usize = DenoiseState::FRAME_SIZE;
/// The network needs a moment to hear what is noise: it starts to listen
/// this many seconds early.
const EARLY: f64 = 0.8;
/// Both steps look at two blocks at a time and so are one block late.
const LATE: usize = 2;
/// It works on samples as big as those of a 16 bit file.
const SCALE: f32 = 32767.0;

/// Opens the sound of `path` at `from` (seconds) without its noise.
/// `amount` (0..1) is how much of the noise goes.
pub fn open(backend: &dyn MediaBackend, path: &Path, from: f64, amount: f32) -> Result<Box<dyn AudioReader>> {
    let early = from.clamp(0.0, EARLY);
    let inner = backend.open_audio(path, from - early)?;
    Ok(Box::new(Cleaner::new(inner, amount, (early * SAMPLE_RATE as f64).round() as usize)))
}

/// Takes away the noise that is always there. Each block of sound is split
/// into its frequencies; those no louder than the noise are turned down.
struct Hiss {
    fft: Arc<dyn Fft<f32>>,
    back: Arc<dyn Fft<f32>>,
    window: Vec<f32>,
    /// The block before, and the second half of what came out for it.
    before: Vec<f32>,
    tail: Vec<Complex<f32>>,
    /// For each frequency: its loudness, evened out, and how quiet it got in
    /// the last moments and in those before them.
    level: Vec<f32>,
    low: [Vec<f32>; 2],
    /// Loudness over the noise and gain in the last block.
    last: Vec<f32>,
    blocks: usize,
}

impl Hiss {
    const SIZE: usize = BLOCK * 2;
    /// Frequencies are the same on both sides of the middle.
    const BINS: usize = BLOCK + 1;
    /// Blocks (of 10 ms) in which every voice takes a breath.
    const MEMORY: usize = 90;

    fn new() -> Hiss {
        let mut plan = FftPlanner::new();
        Hiss {
            fft: plan.plan_fft_forward(Self::SIZE),
            back: plan.plan_fft_inverse(Self::SIZE),
            window: (0..Self::SIZE).map(|i| ((i as f32 + 0.5) / Self::SIZE as f32 * std::f32::consts::PI).sin()).collect(),
            before: vec![0.0; BLOCK * CHANNELS],
            tail: vec![Complex::default(); BLOCK],
            level: vec![0.0; Self::BINS],
            low: [vec![f32::MAX; Self::BINS], vec![f32::MAX; Self::BINS]],
            last: vec![0.0; Self::BINS],
            blocks: 0,
        }
    }

    /// Gives back the block before this one, without its noise.
    fn run(&mut self, block: &[f32]) -> Vec<f32> {
        /// The quietest a noisy frequency ever seems is well under its
        /// average.
        const BIAS: f32 = 2.4;
        /// What is taken away leaves a little, which sounds more natural.
        const FLOOR: f32 = 0.05;
        // Left and right go through together as one complex sound.
        let mut x: Vec<Complex<f32>> = self.before.chunks_exact(CHANNELS).chain(block.chunks_exact(CHANNELS)).zip(&self.window).map(|(s, w)| Complex::new(s[0] * w, s[1] * w)).collect();
        self.fft.process(&mut x);
        if self.blocks.is_multiple_of(Self::MEMORY) {
            self.low.swap(0, 1);
            self.low[0].fill(f32::MAX);
        }
        let mut gain = vec![1.0f32; Self::BINS];
        for (k, g) in gain.iter_mut().enumerate() {
            let power = x[k].norm_sqr() + x[(Self::SIZE - k) % Self::SIZE].norm_sqr();
            self.level[k] = if self.blocks == 0 { power } else { self.level[k] * 0.85 + power * 0.15 };
            self.low[0][k] = self.low[0][k].min(self.level[k]);
            let noise = self.low[0][k].min(self.low[1][k]) * BIAS + 1e-12;
            let over = power / noise;
            // Mostly what it was a moment ago: no twittering.
            let voice = 0.96 * self.last[k] + 0.04 * (over - 1.0).max(0.0);
            *g = (voice / (1.0 + voice)).max(FLOOR);
            self.last[k] = *g * *g * over;
        }
        for k in 0..Self::SIZE {
            let k0 = k.min(Self::SIZE - k);
            // Neighbours go together.
            let g = (gain[k0.saturating_sub(1)] + 2.0 * gain[k0] + gain[(k0 + 1).min(BLOCK)]) / 4.0;
            x[k] *= g / Self::SIZE as f32;
        }
        self.back.process(&mut x);
        let out = (0..BLOCK).map(|i| x[i] * self.window[i] + self.tail[i]).flat_map(|c| [c.re, c.im]).collect();
        for i in 0..BLOCK {
            self.tail[i] = x[BLOCK + i] * self.window[BLOCK + i];
        }
        self.before.copy_from_slice(block);
        self.blocks += 1;
        out
    }
}

struct Cleaner {
    inner: Box<dyn AudioReader>,
    amount: f32,
    hiss: Hiss,
    states: [Box<DenoiseState<'static>>; CHANNELS],
    /// The blocks as they were read, and how much of each is sound of the
    /// file: what is cleaned comes out [`LATE`] blocks later.
    waiting: VecDeque<(Vec<f32>, usize)>,
    ready: Vec<f32>,
    taken: usize,
    /// Frames still to leave out at the start.
    skip: usize,
}

impl Cleaner {
    fn new(inner: Box<dyn AudioReader>, amount: f32, skip: usize) -> Self {
        Cleaner {
            inner,
            amount: amount.clamp(0.0, 1.0),
            hiss: Hiss::new(),
            states: [DenoiseState::new(), DenoiseState::new()],
            waiting: VecDeque::new(),
            ready: Vec::with_capacity(BLOCK * CHANNELS),
            taken: 0,
            skip,
        }
    }

    /// Cleans the next block; false at the end.
    fn advance(&mut self) -> bool {
        let mut block = vec![0.0; BLOCK * CHANNELS];
        let mut n = 0;
        while n < block.len() {
            let got = self.inner.read(&mut block[n..]);
            if got == 0 {
                break;
            }
            n += got;
        }
        if n == 0 && self.waiting.iter().all(|w| w.1 == 0) {
            return false;
        }
        let quiet = self.hiss.run(&block);
        let (mut input, mut output) = ([0f32; BLOCK], [[0f32; BLOCK]; CHANNELS]);
        // Most phones record one channel twice: no need to do it twice.
        let same = quiet.chunks_exact(CHANNELS).all(|s| s[0] == s[1]);
        for ch in 0..CHANNELS {
            for (i, v) in input.iter_mut().enumerate() {
                *v = quiet[i * CHANNELS + ch] * SCALE;
            }
            if ch == 1 && same {
                output[1] = output[0];
                // What it has heard so far must stay the same as well.
                self.states[1] = self.states[0].clone();
            } else {
                self.states[ch].process_frame(&mut output[ch], &input);
            }
        }
        self.ready.clear();
        self.taken = 0;
        self.waiting.push_back((block, n));
        if self.waiting.len() > LATE {
            let (raw, n) = self.waiting.pop_front().unwrap_or_default();
            for (i, raw) in raw[..n].iter().enumerate() {
                let clean = output[i % CHANNELS][i / CHANNELS] / SCALE;
                self.ready.push(raw + (clean - raw) * self.amount);
            }
        }
        true
    }
}

impl AudioReader for Cleaner {
    fn read(&mut self, out: &mut [f32]) -> usize {
        let mut n = 0;
        while n < out.len() {
            if self.taken == self.ready.len() {
                if !self.advance() {
                    break;
                }
                let skip = (self.skip * CHANNELS).min(self.ready.len());
                self.taken = skip;
                self.skip -= skip / CHANNELS;
                continue;
            }
            let k = (out.len() - n).min(self.ready.len() - self.taken);
            out[n..n + k].copy_from_slice(&self.ready[self.taken..self.taken + k]);
            self.taken += k;
            n += k;
        }
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Samples(Vec<f32>, usize);
    impl AudioReader for Samples {
        fn read(&mut self, out: &mut [f32]) -> usize {
            // In odd pieces, as files come.
            let n = out.len().min(self.0.len() - self.1).min(734);
            out[..n].copy_from_slice(&self.0[self.1..self.1 + n]);
            self.1 += n;
            n
        }
    }

    fn noise(i: usize) -> f32 {
        let mut h = i as u32 + 77;
        for k in [0x9E37_79B1u32, 0x2C1B_3C6D, 0x297A_2D39] {
            h = (h ^ (h >> 15)).wrapping_mul(k);
        }
        ((h ^ (h >> 15)) & 0xFFFF) as f32 / 32768.0 - 1.0
    }

    /// Something like a voice: a pitch that glides, with overtones, in
    /// syllables.
    fn voice(i: usize) -> f32 {
        let t = i as f32 / SAMPLE_RATE as f32;
        let pitch = 130.0 * t + 6.0 * (t * 5.0).sin();
        let syllable = ((t * 4.0 * std::f32::consts::PI).sin()).max(0.0).powf(0.5);
        (1..18).map(|n| (pitch * n as f32 * std::f32::consts::TAU).sin() / n as f32 * if (3..9).contains(&n) { 1.6 } else { 0.7 }).sum::<f32>() * 0.12 * syllable
    }

    fn read_all(mut r: impl AudioReader) -> Vec<f32> {
        let mut all = Vec::new();
        let mut block = [0f32; 1000];
        loop {
            let n = r.read(&mut block);
            if n == 0 {
                return all;
            }
            all.extend_from_slice(&block[..n]);
        }
    }

    fn power(s: &[f32]) -> f32 {
        s.iter().map(|v| v * v).sum::<f32>() / s.len().max(1) as f32
    }

    #[test]
    fn noise_goes_and_the_length_stays() {
        let frames = SAMPLE_RATE as usize * 3 + 123;
        let hiss: Vec<f32> = (0..frames).flat_map(|i| [noise(i) * 0.05; 2]).collect();
        let clean = read_all(Cleaner::new(Box::new(Samples(hiss.clone(), 0)), 1.0, 0));
        assert_eq!(clean.len(), hiss.len());
        let half = hiss.len() / 2;
        let left = power(&clean[half..]) / power(&hiss[half..]);
        assert!(left < 0.02, "hiss is still there: {left}");
        // At nothing it is exactly the file, in time and all.
        let same = read_all(Cleaner::new(Box::new(Samples(hiss.clone(), 0)), 0.0, 0));
        assert_eq!(same, hiss);
        let later = read_all(Cleaner::new(Box::new(Samples(hiss.clone(), 0)), 0.0, 1000));
        assert_eq!(later, hiss[2000..]);
    }

    #[test]
    fn a_voice_stays_in_its_place() {
        let frames = SAMPLE_RATE as usize * 4;
        let speech: Vec<f32> = (0..frames).flat_map(|i| [voice(i); 2]).collect();
        let noisy: Vec<f32> = speech.iter().enumerate().map(|(i, v)| v + noise(i / 2) * 0.03).collect();
        let clean = read_all(Cleaner::new(Box::new(Samples(noisy.clone(), 0)), 1.0, 0));
        let from = SAMPLE_RATE as usize * 2;
        // It fits the voice best without any shift.
        let fit = |shift: i32| (from..from + 40_000).step_by(2).map(|i| clean[i] * speech[(i as i32 + shift * 2) as usize]).sum::<f32>();
        let best = (-600..=600).step_by(12).max_by(|a, b| fit(*a).total_cmp(&fit(*b))).unwrap();
        assert!(best.abs() <= 12, "late by {best}");
        assert!(power(&clean[from..]) > power(&speech[from..]) * 0.4, "the voice is still there");
    }
}
