//! The few sums a speech model is made of, written so that the compiler can
//! do many at once on every kind of processor.

use rayon::prelude::*;

/// How many numbers of a table share a scale.
pub const BLOCK: usize = 32;

/// Builds a function twice: for every processor, and for those with the
/// instructions that do more at once, which is most of them. The right one is
/// chosen while the app runs.
macro_rules! fast {
    ($(#[$doc:meta])* $vis:vis fn $name:ident($($arg:ident: $kind:ty),*) $(-> $out:ty)? $body:block) => {
        $(#[$doc])*
        $vis fn $name($($arg: $kind),*) $(-> $out)? {
            #[inline(always)]
            fn plain($($arg: $kind),*) $(-> $out)? $body
            #[cfg(target_arch = "x86_64")]
            {
                #[target_feature(enable = "avx2,fma")]
                fn quick($($arg: $kind),*) $(-> $out)? {
                    plain($($arg),*)
                }
                if std::arch::is_x86_feature_detected!("avx2") && std::arch::is_x86_feature_detected!("fma") {
                    // SAFETY: the processor has what the function needs.
                    return unsafe { quick($($arg),*) };
                }
            }
            #[cfg(target_arch = "aarch64")]
            {
                #[target_feature(enable = "dotprod")]
                fn quick($($arg: $kind),*) $(-> $out)? {
                    plain($($arg),*)
                }
                if std::arch::is_aarch64_feature_detected!("dotprod") {
                    // SAFETY: the processor has what the function needs.
                    return unsafe { quick($($arg),*) };
                }
            }
            plain($($arg),*)
        }
    };
}

/// `out = a · b`, for tables stored row by row: `a` has `m` rows of `k`, `b`
/// has `k` rows of `n`. With `turned`, `b` is stored as `n` rows of `k`.
#[allow(clippy::too_many_arguments)]
pub fn multiply(out: &mut [f32], a: &[f32], b: &[f32], m: usize, k: usize, n: usize, turned: bool, all_cores: bool) {
    assert!(out.len() == m * n && a.len() == m * k && b.len() == k * n);
    let (b_col, b_row) = if turned { (k as isize, 1) } else { (1, n as isize) };
    let cores = if all_cores { gemm::Parallelism::Rayon(0) } else { gemm::Parallelism::None };
    // SAFETY: the sizes were checked above, and `out` is borrowed alone.
    unsafe {
        gemm::gemm(m, n, k, out.as_mut_ptr(), 1, n as isize, false, a.as_ptr(), 1, k as isize, b.as_ptr(), b_col, b_row, 0.0, 1.0, false, false, false, cores);
    }
}

#[inline(always)]
pub fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut sums = [0f32; 8];
    let (a8, b8) = (a.chunks_exact(8), b.chunks_exact(8));
    let rest: f32 = a8.remainder().iter().zip(b8.remainder()).map(|(x, y)| x * y).sum();
    for (x, y) in a8.zip(b8) {
        for i in 0..8 {
            sums[i] += x[i] * y[i];
        }
    }
    sums.iter().sum::<f32>() + rest
}

/// `out += a * by`
#[inline(always)]
pub fn add_scaled(out: &mut [f32], a: &[f32], by: f32) {
    for (o, x) in out.iter_mut().zip(a) {
        *o += x * by;
    }
}

/// e to the power of `x`, right to about six digits.
#[inline(always)]
fn exp(x: f32) -> f32 {
    const ROUND: f32 = 12_582_912.0;
    let x = x.clamp(-87.0, 87.0);
    let t = x * std::f32::consts::LOG2_E + ROUND;
    let n = t - ROUND;
    let r = x - n * 0.693_359_4 + n * 2.121_944_4e-4;
    let p = 1.0 + r * (1.0 + r * (0.5 + r * (0.166_666_67 + r * (0.041_666_67 + r * 0.008_333_334))));
    // `t`'s lowest bits hold n, which becomes the exponent.
    p * f32::from_bits((t.to_bits() as i32).wrapping_sub(0x4B40_0000).wrapping_add(127).wrapping_shl(23) as u32)
}

fast! {
/// Turns scores into shares that add up to one.
pub fn softmax(x: &mut [f32]) {
    let mut tops = [f32::MIN; 8];
    for c in x.chunks(8) {
        for (t, v) in tops.iter_mut().zip(c) {
            *t = if *v > *t { *v } else { *t };
        }
    }
    let top = tops.iter().fold(f32::MIN, |a, b| a.max(*b));
    let mut sums = [0f32; 8];
    for c in x.chunks_mut(8) {
        for (s, v) in sums.iter_mut().zip(c) {
            *v = exp(*v - top);
            *s += *v;
        }
    }
    let part = 1.0 / sums.iter().sum::<f32>();
    x.iter_mut().for_each(|v| *v *= part);
}
}

fast! {
/// Gathers from many rows of `tells` what matters to `asks`: the more a row of
/// `offers` is like it, the more. The rows are `width` long and the part in
/// question begins at `at`. The shares are left in `shares`.
pub fn gather(asks: &[f32], offers: &[f32], tells: &[f32], width: usize, at: usize, shares: &mut [f32], out: &mut [f32]) {
    let n = asks.len();
    let scale = 1.0 / (n as f32).sqrt();
    for (s, o) in shares.iter_mut().zip(offers.chunks_exact(width)) {
        *s = dot(asks, &o[at..at + n]) * scale;
    }
    softmax(shares);
    for (t, s) in tells.chunks_exact(width).zip(&*shares) {
        add_scaled(out, &t[at..at + n], *s);
    }
}
}

/// The model's bend: `x` times how likely a random number is below it.
pub struct Gelu(Vec<f32>);

impl Gelu {
    const REACH: f32 = 6.0;
    const FINE: f32 = 512.0;

    pub fn new() -> Self {
        let n = (Self::REACH * 2.0 * Self::FINE) as usize;
        Gelu((0..=n + 1).map(|i| i as f64 / Self::FINE as f64 - Self::REACH as f64).map(|x| (x * 0.5 * (1.0 + erf(x / std::f64::consts::SQRT_2))) as f32).collect())
    }

    pub fn apply(&self, x: &mut [f32]) {
        for v in x {
            if *v >= Self::REACH {
                continue;
            }
            let at = (v.max(-Self::REACH) + Self::REACH) * Self::FINE;
            let i = at as usize;
            let part = at - i as f32;
            *v = self.0[i] + (self.0[i + 1] - self.0[i]) * part;
        }
    }
}

fn erf(x: f64) -> f64 {
    // The series near zero, the continued fraction further out.
    let a = x.abs();
    let y = if a < 2.5 {
        let (mut term, mut sum, mut n) = (a, a, 0.0);
        while term.abs() > 1e-17 {
            n += 1.0;
            term *= -a * a / n;
            sum += term / (2.0 * n + 1.0);
        }
        sum * std::f64::consts::FRAC_2_SQRT_PI
    } else {
        let f = (1..=60).rev().fold(a, |f, k| a + k as f64 / 2.0 / f);
        1.0 - (-a * a).exp() / (f * std::f64::consts::PI.sqrt())
    };
    y.copysign(x)
}

/// A table of small whole numbers with a scale for every [`BLOCK`] of them.
pub struct Table {
    pub rows: usize,
    pub cols: usize,
    pub whole: Vec<i8>,
    pub scale: Vec<f32>,
}

/// A row of numbers rounded to whole ones, ready to be multiplied by a table.
#[derive(Default)]
pub struct Rounded {
    whole: Vec<i8>,
    scale: Vec<f32>,
}

impl Rounded {
    fn set(&mut self, x: &[f32]) {
        self.whole.clear();
        self.scale.clear();
        for b in x.chunks_exact(BLOCK) {
            let top = b.iter().fold(0f32, |a, v| if v.abs() > a { v.abs() } else { a });
            let (scale, by) = if top > 0.0 { (top / 127.0, 127.0 / top) } else { (0.0, 0.0) };
            self.scale.push(scale);
            self.whole.extend(b.iter().map(|v| {
                let v = v * by;
                (v + 0.5f32.copysign(v)) as i32 as i8
            }));
        }
    }
}

impl Table {
    pub fn row(&self, row: usize, out: &mut [f32]) {
        let blocks = self.cols / BLOCK;
        for (b, o) in out.chunks_exact_mut(BLOCK).enumerate() {
            let at = row * blocks + b;
            for (o, w) in o.iter_mut().zip(&self.whole[at * BLOCK..]) {
                *o = *w as f32 * self.scale[at];
            }
        }
    }

    /// The whole table as ordinary numbers.
    pub fn spread(&self) -> Vec<f32> {
        let mut out = vec![0.0; self.rows * self.cols];
        out.par_chunks_exact_mut(self.cols).enumerate().for_each(|(r, o)| self.row(r, o));
        out
    }

    /// `out = self · x`
    pub fn times(&self, x: &[f32], out: &mut [f32], rounded: &mut Rounded) {
        assert!(x.len() == self.cols && out.len() == self.rows);
        rounded.set(x);
        let rounded = &*rounded;
        let some = |(n, out): (usize, &mut [f32])| {
            let cells = n * 64 * self.cols..(n * 64 + out.len()) * self.cols;
            rows_times(&self.whole[cells.clone()], &self.scale[cells.start / BLOCK..cells.end / BLOCK], &rounded.whole, &rounded.scale, out);
        };
        if self.rows * self.cols > 900_000 {
            out.par_chunks_mut(64).with_min_len(2).enumerate().for_each(some);
        } else {
            out.chunks_mut(64).enumerate().for_each(some);
        }
    }
}

fast! {
/// Some rows of a table times a rounded row.
fn rows_times(whole: &[i8], scale: &[f32], x: &[i8], x_scale: &[f32], out: &mut [f32]) {
    for ((o, whole), scale) in out.iter_mut().zip(whole.chunks_exact(x.len())).zip(scale.chunks_exact(x_scale.len())) {
        *o = 0.0;
        for (((w, x), s), sx) in whole.chunks_exact(BLOCK).zip(x.chunks_exact(BLOCK)).zip(scale).zip(x_scale) {
            let sum: i32 = w.iter().zip(x).map(|(w, x)| *w as i32 * *x as i32).sum();
            *o += sum as f32 * (s * sx);
        }
    }
}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn powers_and_shares() {
        for x in [-80.0f32, -20.0, -1.0, -0.3, 0.0, 0.5, 1.0, 10.0, 40.0] {
            assert!((exp(x) / x.exp() - 1.0).abs() < 1e-5, "{x}: {} {}", exp(x), x.exp());
        }
        let mut x: Vec<f32> = (0..19).map(|i| (i * 7 % 5) as f32 - 100.0).collect();
        let sum: f32 = x.iter().map(|v| (v + 96.0).exp()).sum();
        let want: Vec<f32> = x.iter().map(|v| (v + 96.0).exp() / sum).collect();
        softmax(&mut x);
        assert!(x.iter().zip(&want).all(|(a, b)| (a - b).abs() < 1e-6));
    }

    #[test]
    fn bends() {
        // From a table of the error function.
        for (x, y) in [(0.5, 0.520_499_878), (1.0, 0.842_700_793), (2.0, 0.995_322_265), (3.0, 0.999_977_91), (-1.0, -0.842_700_793)] {
            assert!((erf(x) - y).abs() < 1e-8, "{x}: {}", erf(x));
        }
        let mut x = [-9.0, -1.0, 0.0, 0.7501, 3.0, 8.0];
        Gelu::new().apply(&mut x);
        for (a, b) in x.iter().zip([0.0, -0.158_655, 0.0, 0.580_100, 2.995_950, 8.0]) {
            assert!((a - b).abs() < 1e-4, "{a} {b}");
        }
    }

    #[test]
    fn tables_multiply_like_ordinary_ones() {
        let (rows, cols) = (700, 64);
        let whole: Vec<i8> = (0..rows * cols).map(|i| ((i * 31 + i / 7) % 32) as i8 - 16).collect();
        let t = Table { rows, cols, whole, scale: (0..rows * cols / BLOCK).map(|i| 0.01 + (i % 5) as f32 * 0.002).collect() };
        let x: Vec<f32> = (0..cols).map(|i| (i as f32 * 0.7).sin()).collect();
        let (mut quick, mut slow) = (vec![0.0; rows], vec![0.0; rows]);
        t.times(&x, &mut quick, &mut Rounded::default());
        multiply(&mut slow, &x, &t.spread(), 1, cols, rows, true, false);
        let most = slow.iter().fold(0f32, |a, v| a.max(v.abs()));
        for (a, b) in quick.iter().zip(&slow) {
            assert!((a - b).abs() < most * 0.01, "{a} {b}");
        }
        assert!((slow[3] - dot(&x, &t.spread()[3 * cols..4 * cols])).abs() < 1e-4);
    }
}
