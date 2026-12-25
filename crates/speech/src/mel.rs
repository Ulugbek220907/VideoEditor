//! Sound as the model wants to see it: how loud each of 80 pitch ranges is,
//! a hundred times a second.

use rustfft::{num_complex::Complex, FftPlanner};

pub const RATE: usize = 16_000;
/// From one look at the sound to the next.
pub const STEP: usize = 160;
const WINDOW: usize = 400;
pub const BANDS: usize = 80;

/// Pitch to a scale where equal steps sound equal, and back.
fn mel(hz: f64) -> f64 {
    if hz < 1000.0 { hz * 3.0 / 200.0 } else { 15.0 + (hz / 1000.0).ln() * 27.0 / 6.4f64.ln() }
}

fn hertz(mel: f64) -> f64 {
    if mel < 15.0 { mel * 200.0 / 3.0 } else { 1000.0 * ((mel - 15.0) * 6.4f64.ln() / 27.0).exp() }
}

/// Which of the sound's frequencies belong to each range, and how much.
fn bands() -> Vec<(usize, Vec<f32>)> {
    let edges: Vec<f64> = (0..BANDS + 2).map(|i| hertz(mel(8000.0) * i as f64 / (BANDS + 1) as f64)).collect();
    edges
        .windows(3)
        .map(|e| {
            let share = |bin: usize| {
                let f = bin as f64 * RATE as f64 / WINDOW as f64;
                (((f - e[0]) / (e[1] - e[0])).min((e[2] - f) / (e[2] - e[1])).max(0.0) * 2.0 / (e[2] - e[0])) as f32
            };
            let first = (0..=WINDOW / 2).find(|b| share(*b) > 0.0).unwrap_or(0);
            (first, (first..=WINDOW / 2).map(share).take_while(|s| *s > 0.0).collect())
        })
        .collect()
}

/// `frames` rows of [`BANDS`] numbers. The sound is followed by silence where
/// it is shorter.
pub fn picture(sound: &[f32], frames: usize) -> Vec<f32> {
    let fft = FftPlanner::<f32>::new().plan_fft_forward(WINDOW);
    let bands = bands();
    let window: Vec<f32> = (0..WINDOW).map(|i| (0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / WINDOW as f64).cos()) as f32).collect();
    let mut out = Vec::with_capacity(frames * BANDS);
    let mut buffer = vec![Complex::default(); WINDOW];
    let mut scratch = vec![Complex::default(); fft.get_inplace_scratch_len()];
    let mut top = f32::MIN;
    for frame in 0..frames {
        for (i, (b, w)) in buffer.iter_mut().zip(&window).enumerate() {
            // Before the beginning, the sound is mirrored.
            let at = (frame * STEP + i).abs_diff(WINDOW / 2);
            *b = Complex::new(sound.get(at).copied().unwrap_or(0.0) * w, 0.0);
        }
        fft.process_with_scratch(&mut buffer, &mut scratch);
        for (first, shares) in &bands {
            let sum: f32 = shares.iter().zip(&buffer[*first..]).map(|(s, b)| s * b.norm_sqr()).sum();
            let loud = sum.max(1e-10).log10();
            top = top.max(loud);
            out.push(loud);
        }
    }
    for v in &mut out {
        *v = (v.max(top - 8.0) + 4.0) / 4.0;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tone_is_in_its_range() {
        let sound: Vec<f32> = (0..RATE).map(|i| (i as f32 * 1000.0 * std::f32::consts::TAU / RATE as f32).sin() * 0.5).collect();
        let p = picture(&sound, 150);
        assert_eq!(p.len(), 150 * BANDS);
        let row = |f: usize| &p[f * BANDS..][..BANDS];
        let loudest = (0..BANDS).max_by(|a, b| row(50)[*a].total_cmp(&row(50)[*b])).unwrap();
        // 1000 Hz is at a third of the scale: 15 of 45.
        assert!((25..=28).contains(&loudest), "{loudest}");
        // Silence afterwards.
        assert!(row(140).iter().all(|v| *v < row(50)[loudest] - 1.9));
    }
}
