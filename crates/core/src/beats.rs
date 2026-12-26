//! Finds the beat of music: how much starts to sound at each moment, the
//! tempo that fits that best, and then the row of beats that hits the most
//! while keeping that tempo (after Ellis, "Beat Tracking by Dynamic
//! Programming", 2007).

use crate::media::{MediaBackend, Result, CHANNELS, SAMPLE_RATE};
use std::path::Path;

/// Moments looked at per second of sound.
const RATE: f64 = 100.0;
const HOP: usize = SAMPLE_RATE as usize / RATE as usize;
/// Longest sound that is looked at, in seconds.
const LONGEST: f64 = 1800.0;
/// Middles of the bands that are listened to, in Hz.
const BANDS: [f32; 7] = [60.0, 150.0, 350.0, 800.0, 1800.0, 4000.0, 9000.0];

/// A beat: when (seconds), and how strongly the bass comes in there.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Beat {
    pub t: f64,
    pub weight: f32,
}

/// Finds the beats of a sound file.
pub fn find(backend: &dyn MediaBackend, path: &Path) -> Result<Vec<Beat>> {
    let mut reader = backend.open_audio(path, 0.0)?;
    let mut ear = Ear::new();
    let mut block = vec![0f32; 9600 * CHANNELS];
    while ear.starts.len() < (LONGEST * RATE) as usize {
        let n = reader.read(&mut block);
        if n == 0 {
            break;
        }
        block[..n].chunks_exact(CHANNELS).for_each(|s| ear.hear(s[0] + s[1]));
    }
    Ok(track(&ear.starts, &ear.bass))
}

/// Only every `n`th beat, starting with the ones that carry the bass: for 4,
/// mostly the first of each bar.
pub fn every(beats: &[Beat], n: usize) -> Vec<f64> {
    let n = n.max(1);
    let weight = |first: usize| -> f32 {
        let own = beats.iter().skip(first).step_by(n);
        own.clone().map(|b| b.weight).sum::<f32>() / own.count().max(1) as f32
    };
    let first = (0..n).max_by(|a, b| weight(*a).total_cmp(&weight(*b))).unwrap_or(0);
    beats.iter().skip(first).step_by(n).map(|b| b.t).collect()
}

/// A band-pass filter (the "cookbook" biquad).
struct Band {
    b0: f32,
    a1: f32,
    a2: f32,
    x: [f32; 2],
    y: [f32; 2],
    power: f32,
    before: f32,
}

impl Band {
    fn new(middle: f32) -> Self {
        let w = std::f32::consts::TAU * middle / SAMPLE_RATE as f32;
        let alpha = w.sin() / (2.0 * 0.9);
        let a0 = 1.0 + alpha;
        Band { b0: alpha / a0, a1: -2.0 * w.cos() / a0, a2: (1.0 - alpha) / a0, x: [0.0; 2], y: [0.0; 2], power: 0.0, before: f32::NAN }
    }

    fn run(&mut self, x: f32) {
        let y = self.b0 * (x - self.x[1]) - self.a1 * self.y[0] - self.a2 * self.y[1];
        self.x = [x, self.x[0]];
        self.y = [y, self.y[0]];
        self.power += y * y;
    }

    /// How much louder this moment is than the one before.
    fn rise(&mut self) -> f32 {
        // Ears hear loudness on a logarithmic scale; the floor keeps noise
        // in quiet places from counting.
        let now = (self.power / HOP as f32 + 1e-6).ln();
        self.power = 0.0;
        let rise = (now - self.before).max(0.0);
        self.before = now;
        if rise.is_nan() { 0.0 } else { rise }
    }
}

struct Ear {
    bands: Vec<Band>,
    heard: usize,
    /// How much starts at each moment, in all and in the bass alone.
    starts: Vec<f32>,
    bass: Vec<f32>,
}

impl Ear {
    fn new() -> Self {
        Ear { bands: BANDS.iter().map(|b| Band::new(*b)).collect(), heard: 0, starts: Vec::new(), bass: Vec::new() }
    }

    fn hear(&mut self, s: f32) {
        // A denormal would slow the filters down in silence.
        let s = s + 1e-9;
        self.bands.iter_mut().for_each(|b| b.run(s));
        self.heard += 1;
        if self.heard == HOP {
            self.heard = 0;
            let rises: Vec<f32> = self.bands.iter_mut().map(Band::rise).collect();
            self.starts.push(rises.iter().sum());
            self.bass.push(rises[0] + rises[1]);
        }
    }
}

fn track(starts: &[f32], bass: &[f32]) -> Vec<Beat> {
    let n = starts.len();
    if n < 2 * RATE as usize {
        return Vec::new();
    }
    // What stands out from the second around it.
    let around = RATE as usize / 2;
    let mut sums = vec![0f64; n + 1];
    starts.iter().enumerate().for_each(|(i, v)| sums[i + 1] = sums[i] + *v as f64);
    let mut o: Vec<f32> = (0..n)
        .map(|i| {
            let (a, b) = (i.saturating_sub(around), (i + around).min(n));
            (starts[i] - ((sums[b] - sums[a]) / (b - a) as f64) as f32).max(0.0)
        })
        .collect();
    let spread = (o.iter().map(|v| v * v).sum::<f32>() / n as f32).sqrt();
    if spread < 0.12 {
        return Vec::new();
    }
    o.iter_mut().for_each(|v| *v /= spread);
    let Some(period) = tempo(&o) else { return Vec::new() };
    // A beat may be a moment early or late.
    let soft: Vec<f32> = (0..n)
        .map(|i| {
            let at = |d: i64| o.get((i as i64 + d) as usize).copied().unwrap_or(0.0);
            at(0) + 0.6 * (at(-1) + at(1)) + 0.15 * (at(-2) + at(2))
        })
        .collect();
    // The best row of beats that ends at each moment.
    const TIGHT: f32 = 90.0;
    let (near, far) = ((period * 0.6) as usize, (period * 1.7) as usize);
    let cost: Vec<f32> = (0..=far).map(|d| if d < near.max(1) { f32::MAX } else { TIGHT * (d as f32 / period as f32).ln().powi(2) }).collect();
    let mut score = soft.clone();
    let mut before = vec![usize::MAX; n];
    for i in near.max(1)..n {
        let mut best = (0.0f32, usize::MAX);
        for d in near.max(1)..=far.min(i) {
            let s = score[i - d] - cost[d];
            if s > best.0 {
                best = (s, i - d);
            }
        }
        score[i] += best.0;
        before[i] = best.1;
    }
    // Back from the best end in the last stretch.
    let tail = n.saturating_sub((period * 1.2) as usize);
    let mut i = (tail..n).max_by(|a, b| score[*a].total_cmp(&score[*b])).unwrap_or(n - 1);
    let mut row = vec![i];
    while before[i] != usize::MAX {
        i = before[i];
        row.push(i);
    }
    row.reverse();
    // Beats in silence before the first and after the last sound are made up.
    let loud = |i: &usize| (i.saturating_sub(3)..(i + 4).min(n)).any(|k| o[k] > 0.5);
    let (Some(a), Some(b)) = (row.iter().position(loud), row.iter().rposition(loud)) else { return Vec::new() };
    row[a..=b]
        .iter()
        .map(|i| Beat { t: *i as f64 / RATE, weight: (i.saturating_sub(2)..(i + 3).min(n)).map(|k| bass[k]).fold(0.0, f32::max) })
        .collect()
}

/// Moments from one beat to the next.
fn tempo(o: &[f32]) -> Option<f64> {
    // 50 to 200 beats a minute; how well a distance fits, with the ones
    // twice and three times as far helping.
    let (short, long) = ((RATE * 60.0 / 200.0) as usize, (RATE * 60.0 / 50.0) as usize);
    let far = long * 3 + 1;
    let same: Vec<f32> = (0..=far)
        .map(|lag| {
            let n = o.len().saturating_sub(lag);
            o[..n].iter().zip(&o[lag.min(o.len())..]).map(|(a, b)| a * b).sum::<f32>() / n.max(1) as f32
        })
        .collect();
    let near = |lag: f64| {
        let i = lag.round() as usize;
        same[i.saturating_sub(1)..=(i + 1).min(far)].iter().copied().fold(0.0, f32::max)
    };
    let fit = |lag: usize| -> f32 {
        // People mostly feel a beat at about two a second.
        let taste = (-0.5 * ((lag as f32 / 50.0).log2() / 0.9).powi(2)).exp();
        (same[lag] + 0.5 * near(lag as f64 * 2.0) + 0.33 * near(lag as f64 * 3.0)) * taste
    };
    let best = (short..=long).max_by(|a, b| fit(*a).total_cmp(&fit(*b)))?;
    // The peak lies between the whole numbers.
    let (a, b, c) = (same[best - 1], same[best], same[best + 1]);
    let bend = a - 2.0 * b + c;
    let shift = if bend.abs() > 1e-6 { (0.5 * (a - c) / bend).clamp(-0.5, 0.5) } else { 0.0 };
    Some(best as f64 + shift as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Drums: a kick on the beat (stronger on the first of four), a hi-hat on
    /// every half beat, and a steady tone.
    fn drums(bpm: f64, first: f64, seconds: f64) -> Vec<Beat> {
        let sr = SAMPLE_RATE as f64;
        let mut ear = Ear::new();
        let beat = 60.0 / bpm;
        let mut noise = 1u32;
        for i in 0..(seconds * sr) as usize {
            let t = i as f64 / sr;
            noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let hiss = (noise >> 16) as f64 / 32768.0 - 1.0;
            let mut s = 0.03 * (t * 440.0 * std::f64::consts::TAU).sin() + 0.002 * hiss;
            if t >= first {
                let (k, since) = (((t - first) / beat) as usize, (t - first) % beat);
                let hard = if k % 4 == 0 { 0.8 } else { 0.35 };
                s += hard * (-since * 18.0).exp() * (since * 70.0 * std::f64::consts::TAU).sin();
                s += 0.12 * (-((t - first) % (beat / 2.0)) * 70.0).exp() * hiss;
            }
            ear.hear(s as f32 * 2.0);
        }
        track(&ear.starts, &ear.bass)
    }

    #[test]
    fn finds_the_beat() {
        // A slow beat with something on every half is felt twice as fast.
        for (bpm, first, felt) in [(120.0, 0.3, 120.0), (96.0, 1.1, 96.0), (143.0, 0.02, 143.0), (72.0, 0.5, 144.0)] {
            let beats = drums(bpm, first, 24.0);
            let gap = 60.0 / felt;
            let wanted = ((24.0 - first) / gap) as usize;
            assert!(beats.len().abs_diff(wanted) <= 2, "{bpm}: {} beats, not {wanted}", beats.len());
            for b in &beats {
                let off = ((b.t - first) / gap - ((b.t - first) / gap).round()) * gap;
                assert!(off.abs() < 0.03, "{bpm}: {off:.3} off at {:.2}", b.t);
            }
            // The first of each four.
            let bars = every(&beats, 4);
            let k = ((bars[2] - first) / gap).round() as i64;
            assert_eq!(k % (4.0 * felt / bpm) as i64 % 4, 0, "{bpm}");
            assert!((bars[3] - bars[2] - 4.0 * gap).abs() < 0.06);
        }
    }

    #[test]
    fn silence_has_no_beat() {
        assert!(track(&vec![0.0; 3000], &vec![0.0; 3000]).is_empty());
        let mut ear = Ear::new();
        (0..480_000).for_each(|i| ear.hear((i as f32 * 0.05).sin() * 0.3));
        assert_eq!(track(&ear.starts, &ear.bass), vec![]);
        assert_eq!(every(&[], 4), Vec::<f64>::new());
    }
}
