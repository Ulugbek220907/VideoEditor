//! Plays sound from a source faster or slower: like a tape, where the pitch
//! follows the speed, or with the pitch kept, by laying short pieces of the
//! source over each other where they fit best (WSOLA).

use crate::media::{AudioReader, CHANNELS};

/// A piece of sound, in audio frames, and the half by which two overlap.
const PIECE: usize = 2048;
const HALF: usize = PIECE / 2;
/// How far around its place a piece may be taken from to fit.
const SEARCH: i64 = 600;

/// A stretch of decoded source around the point being played.
struct Tape {
    reader: Box<dyn AudioReader>,
    /// Interleaved source frames starting at frame index `first`.
    buf: Vec<f32>,
    first: i64,
    ended: bool,
}

impl Tape {
    /// Makes frames `from..to` available, as far as the source has them, and
    /// forgets what is before `from`.
    fn hold(&mut self, from: i64, to: i64) {
        while !self.ended && self.first + (self.buf.len() / CHANNELS) as i64 <= to {
            let drop = ((from - self.first).max(0) as usize * CHANNELS).min(self.buf.len());
            self.buf.drain(..drop);
            self.first += (drop / CHANNELS) as i64;
            let old = self.buf.len();
            self.buf.resize(old + 8192, 0.0);
            let n = self.reader.read(&mut self.buf[old..]);
            self.buf.truncate(old + n - n % CHANNELS);
            self.ended = n == 0;
        }
    }

    #[inline]
    fn at(&self, frame: i64) -> [f32; 2] {
        let i = (frame - self.first) * CHANNELS as i64;
        if i < 0 || i as usize + 1 >= self.buf.len() {
            return [0.0; 2];
        }
        [self.buf[i as usize], self.buf[i as usize + 1]]
    }

    fn mono(&self, frame: i64) -> f32 {
        let [l, r] = self.at(frame);
        l + r
    }
}

pub(crate) struct Player {
    tape: Tape,
    keep_pitch: bool,
    /// Frames given out so far.
    done: u64,
    /// The finished piece being given out, and the tail the next piece is
    /// laid over.
    out: Vec<[f32; 2]>,
    tail: Vec<[f32; 2]>,
    /// Where in the source the tail goes on.
    follow: i64,
    /// Source position (frames) and speed over the current small step.
    pos: f64,
    step: f64,
}

/// A tape's speed is worked out anew this often, in frames.
const STEP: u64 = 240;

impl Player {
    pub fn new(reader: Box<dyn AudioReader>, keep_pitch: bool) -> Self {
        Player {
            tape: Tape { reader, buf: Vec::new(), first: 0, ended: false },
            keep_pitch,
            done: 0,
            out: Vec::new(),
            tail: Vec::new(),
            follow: 0,
            pos: 0.0,
            step: 1.0,
        }
    }

    /// The next frame. `place` tells which source frame belongs to a frame
    /// of the output, both counted from where the reader started.
    pub fn next(&mut self, place: &dyn Fn(u64) -> f64) -> [f32; 2] {
        let s = if self.keep_pitch { self.stretched(place) } else { self.taped(place) };
        self.done += 1;
        s
    }

    fn taped(&mut self, place: &dyn Fn(u64) -> f64) -> [f32; 2] {
        if self.done.is_multiple_of(STEP) {
            self.pos = place(self.done).max(0.0);
            self.step = (place(self.done + STEP) - self.pos) / STEP as f64;
        }
        let i = self.pos.floor() as i64;
        let frac = (self.pos - i as f64) as f32;
        self.tape.hold(i, i + 1);
        let (a, b) = (self.tape.at(i), self.tape.at(i + 1));
        self.pos += self.step;
        [a[0] + (b[0] - a[0]) * frac, a[1] + (b[1] - a[1]) * frac]
    }

    fn stretched(&mut self, place: &dyn Fn(u64) -> f64) -> [f32; 2] {
        let k = (self.done % HALF as u64) as usize;
        if k == 0 {
            self.next_piece(place(self.done).max(0.0).round() as i64);
        }
        self.out[k]
    }

    /// Works out the next half piece, with source frame `wanted` at its start.
    fn next_piece(&mut self, wanted: i64) {
        let first = self.tail.is_empty();
        self.tape.hold((wanted - SEARCH).min(self.follow), wanted.max(self.follow) + SEARCH + PIECE as i64);
        let from = if first || wanted == self.follow { wanted } else { self.best_fit(wanted) };
        self.out.clear();
        for i in 0..HALF {
            let new = self.tape.at(from + i as i64);
            self.out.push(if first {
                new
            } else {
                // Both fade along a half cosine; together they are always 1.
                let up = 0.5 - 0.5 * (std::f32::consts::PI * (i as f32 + 0.5) / HALF as f32).cos();
                let old = self.tail[i];
                [old[0] + (new[0] - old[0]) * up, old[1] + (new[1] - old[1]) * up]
            });
        }
        self.follow = from + HALF as i64;
        self.tail.clear();
        self.tail.extend((0..HALF as i64).map(|i| self.tape.at(self.follow + i)));
    }

    /// The start near `wanted` whose sound goes on most like the tail does.
    fn best_fit(&self, wanted: i64) -> i64 {
        let score = |start: i64, stride: usize| -> f32 {
            let (mut dot, mut power) = (0.0f32, 1e-6f32);
            for i in (0..HALF).step_by(stride) {
                let a = self.tail[i][0] + self.tail[i][1];
                let b = self.tape.mono(start + i as i64);
                dot += a * b;
                power += b * b;
            }
            dot / power.sqrt()
        };
        let best = |range: std::ops::RangeInclusive<i64>, by: usize, stride: usize| {
            range.step_by(by).map(|s| (s, score(s, stride))).max_by(|a, b| a.1.total_cmp(&b.1)).map_or(wanted, |b| b.0)
        };
        let low = (wanted - SEARCH).max(0);
        let near = best(low..=wanted + SEARCH, 6, 6);
        best((near - 5).max(low)..=near + 5, 1, 2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Tone(u64, f64);
    impl AudioReader for Tone {
        fn read(&mut self, out: &mut [f32]) -> usize {
            for s in out.chunks_exact_mut(2) {
                s.fill((self.0 as f64 * self.1 * std::f64::consts::TAU / 48_000.0).sin() as f32 * 0.5);
                self.0 += 1;
            }
            out.len()
        }
    }

    /// Pitch by counting how often the sound crosses zero.
    fn pitch(sound: &[f32]) -> f64 {
        let ups = sound.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
        ups as f64 * 48_000.0 / sound.len() as f64
    }

    #[test]
    fn the_pitch_stays_when_asked() {
        for speed in [0.5, 0.8, 1.3, 2.0, 4.0] {
            let place = |f: u64| f as f64 * speed;
            for (keep, wanted) in [(true, 220.0), (false, 220.0 * speed)] {
                let mut p = Player::new(Box::new(Tone(0, 220.0)), keep);
                let sound: Vec<f32> = (0..96_000).map(|_| p.next(&place)[0]).collect();
                let heard = pitch(&sound);
                assert!((heard - wanted).abs() < wanted * 0.02, "{speed} {keep}: {heard}");
                // No holes and no spikes.
                assert!(sound.chunks(480).all(|c| (0.35..0.56).contains(&c.iter().fold(0f32, |a, b| a.max(b.abs())))), "{speed} {keep}");
            }
        }
    }

    #[test]
    fn at_its_own_speed_nothing_changes() {
        let mut p = Player::new(Box::new(Tone(0, 330.0)), true);
        let mut own = Tone(0, 330.0);
        let mut wanted = vec![0f32; 20_000];
        own.read(&mut wanted);
        for w in wanted.chunks_exact(2) {
            assert!((p.next(&|f| f as f64)[0] - w[0]).abs() < 1e-5);
        }
    }
}
