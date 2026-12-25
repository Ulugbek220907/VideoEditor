//! The model itself: one half listens to up to 30 seconds of sound, the other
//! writes down what was said, a piece of a word at a time.

use crate::math::{add_scaled, dot, gather, multiply, softmax, Gelu, Rounded, Table, BLOCK};
use crate::mel::BANDS;
use rayon::prelude::*;
use std::collections::HashMap;

/// How many looks at the sound the model takes in at once: 30 seconds.
pub const FRAMES: usize = 3000;
/// How many it makes of them.
const HEARD: usize = FRAMES / 2;
const WIDTH: usize = 512;
const LAYERS: usize = 6;
const HEADS: usize = 8;
const HEAD: usize = WIDTH / HEADS;
/// The most pieces that fit into one text.
pub const PIECES: usize = 448;
/// The parts of the writing half that look at the sound where the word they
/// are writing is said: layer and head.
pub const POINTING: [(usize, usize); 8] = [(3, 1), (4, 2), (4, 3), (4, 7), (5, 1), (5, 2), (5, 4), (5, 6)];

/// The tables in the model's file.
struct File<'a>(HashMap<&'a str, (u8, Vec<usize>, &'a [u8])>);

impl<'a> File<'a> {
    fn open(bytes: &'a [u8]) -> Option<Self> {
        let mut rest = bytes.strip_prefix(b"SPEECH1\0")?;
        let mut take = |n: usize| {
            let (a, b) = rest.split_at_checked(n)?;
            rest = b;
            Some(a)
        };
        let long = |b: &[u8]| u32::from_le_bytes(b.try_into().unwrap()) as usize;
        let mut tables = HashMap::new();
        for _ in 0..long(take(4)?) {
            let n = take(1)?[0] as usize;
            let name = std::str::from_utf8(take(n)?).ok()?;
            let kind = take(2)?;
            let sizes = take(kind[1] as usize * 4)?.chunks_exact(4).map(long).collect();
            let n = long(take(4)?);
            tables.insert(name, (kind[0], sizes, take(n)?));
        }
        Some(File(tables))
    }

    fn get(&self, name: &str, kind: u8, sizes: &[usize]) -> Result<&'a [u8], String> {
        match self.0.get(name) {
            Some((k, s, bytes)) if *k == kind && s == sizes => Ok(bytes),
            _ => Err(format!("the speech model has no usable {name}")),
        }
    }

    fn numbers(&self, name: &str, sizes: &[usize]) -> Result<Vec<f32>, String> {
        let bytes = self.get(name, 0, sizes)?;
        Ok(bytes.chunks_exact(2).map(|b| half::f16::from_le_bytes([b[0], b[1]]).to_f32()).collect())
    }

    fn table(&self, name: &str, rows: usize, cols: usize) -> Result<Table, String> {
        let bytes = self.get(name, 1, &[rows, cols])?;
        let mut t = Table { rows, cols, whole: vec![0; rows * cols], scale: vec![0.0; rows * cols / BLOCK] };
        t.whole.par_chunks_exact_mut(BLOCK).zip(&mut t.scale).zip(bytes.par_chunks_exact(22)).for_each(|((whole, scale), b)| {
            *scale = half::f16::from_le_bytes([b[0], b[1]]).to_f32();
            for (whole, b) in whole.chunks_exact_mut(8).zip(b[2..].chunks_exact(5)) {
                let bits = u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], 0, 0, 0]);
                for (i, w) in whole.iter_mut().enumerate() {
                    *w = (bits >> (5 * i) & 31) as i8 - 16;
                }
            }
        });
        Ok(t)
    }
}

/// Brings numbers to the same middle and spread.
struct Norm {
    shift: Vec<f32>,
    scale: Vec<f32>,
}

impl Norm {
    fn new(f: &File, name: &str) -> Result<Self, String> {
        Ok(Norm { shift: f.numbers(&format!("{name}/beta"), &[WIDTH])?, scale: f.numbers(&format!("{name}/gamma"), &[WIDTH])? })
    }

    fn apply(&self, x: &mut [f32]) {
        for row in x.chunks_exact_mut(WIDTH) {
            let middle = row.iter().sum::<f32>() / WIDTH as f32;
            row.iter_mut().for_each(|v| *v -= middle);
            let by = 1.0 / (dot(row, row) / WIDTH as f32 + 1e-5).sqrt();
            for ((v, scale), shift) in row.iter_mut().zip(&self.scale).zip(&self.shift) {
                *v = *v * by * scale + shift;
            }
        }
    }
}

/// A table with something added to each result. Listening works on many rows
/// at once and has ordinary numbers; writing goes piece by piece and keeps to
/// the small ones, which come out of the memory faster.
struct Many {
    weight: Vec<f32>,
    bias: Vec<f32>,
}

struct One {
    weight: Table,
    bias: Vec<f32>,
}

impl Many {
    fn new(f: &File, name: &str, rows: usize, cols: usize) -> Result<Self, String> {
        Ok(Many { weight: f.table(&format!("{name}/weight"), rows, cols)?.spread(), bias: f.numbers(&format!("{name}/bias"), &[rows])? })
    }

    fn apply(&self, x: &[f32]) -> Vec<f32> {
        let rows = self.bias.len();
        let cols = self.weight.len() / rows;
        let n = x.len() / cols;
        let mut out = vec![0.0; n * rows];
        multiply(&mut out, x, &self.weight, n, cols, rows, true, true);
        out.par_chunks_exact_mut(rows).for_each(|o| add_scaled(o, &self.bias, 1.0));
        out
    }
}

impl One {
    fn new(f: &File, name: &str, rows: usize, cols: usize) -> Result<Self, String> {
        Ok(One { weight: f.table(&format!("{name}/weight"), rows, cols)?, bias: f.numbers(&format!("{name}/bias"), &[rows])? })
    }

    fn apply(&self, x: &[f32], rounded: &mut Rounded) -> Vec<f32> {
        let mut out = vec![0.0; self.bias.len()];
        self.weight.times(x, &mut out, rounded);
        add_scaled(&mut out, &self.bias, 1.0);
        out
    }
}

struct Listen {
    attend_norm: Norm,
    /// What each moment asks for, what it offers and what it tells.
    asks: Many,
    attend_out: Many,
    think_norm: Norm,
    think_in: Many,
    think_out: Many,
}

struct Write {
    self_norm: Norm,
    self_asks: One,
    self_out: One,
    sound_norm: Norm,
    sound_asks: One,
    /// What the sound offers and tells; used on all of it at once.
    sound_tells: Many,
    sound_out: One,
    think_norm: Norm,
    think_in: One,
    think_out: One,
}

pub struct Model {
    first: (Vec<f32>, Vec<f32>),
    second: (Vec<f32>, Vec<f32>),
    places: Vec<f32>,
    listen: Vec<Listen>,
    listen_norm: Norm,
    pieces: Table,
    piece_places: Vec<f32>,
    write: Vec<Write>,
    write_norm: Norm,
    gelu: Gelu,
    /// The pieces' letters, as bytes: a letter can be in two pieces.
    pub words: Vec<Vec<u8>>,
}

/// What was heard in one stretch, prepared for writing: for each layer what
/// the sound offers and tells, one head after the other.
pub struct Heard {
    layers: Vec<(Vec<f32>, Vec<f32>)>,
    /// How many of the moments have sound in them.
    pub moments: usize,
}

/// A text being written.
#[derive(Clone)]
pub struct Page {
    layers: Vec<(Vec<f32>, Vec<f32>)>,
    pub length: usize,
    /// For every piece read, where in the sound each of the [`POINTING`]
    /// parts looked.
    pub looks: Vec<Vec<f32>>,
}

impl Model {
    pub fn new(bytes: &[u8]) -> Result<Self, String> {
        let f = File::open(bytes).ok_or("the speech model is damaged")?;
        let listen = |i: usize| {
            let n = format!("encoder/layer_{i}");
            Ok::<_, String>(Listen {
                attend_norm: Norm::new(&f, &format!("{n}/self_attention/layer_norm"))?,
                asks: Many::new(&f, &format!("{n}/self_attention/linear_0"), WIDTH * 3, WIDTH)?,
                attend_out: Many::new(&f, &format!("{n}/self_attention/linear_1"), WIDTH, WIDTH)?,
                think_norm: Norm::new(&f, &format!("{n}/ffn/layer_norm"))?,
                think_in: Many::new(&f, &format!("{n}/ffn/linear_0"), WIDTH * 4, WIDTH)?,
                think_out: Many::new(&f, &format!("{n}/ffn/linear_1"), WIDTH, WIDTH * 4)?,
            })
        };
        let write = |i: usize| {
            let n = format!("decoder/layer_{i}");
            Ok::<_, String>(Write {
                self_norm: Norm::new(&f, &format!("{n}/self_attention/layer_norm"))?,
                self_asks: One::new(&f, &format!("{n}/self_attention/linear_0"), WIDTH * 3, WIDTH)?,
                self_out: One::new(&f, &format!("{n}/self_attention/linear_1"), WIDTH, WIDTH)?,
                sound_norm: Norm::new(&f, &format!("{n}/attention/layer_norm"))?,
                sound_asks: One::new(&f, &format!("{n}/attention/linear_0"), WIDTH, WIDTH)?,
                sound_tells: Many::new(&f, &format!("{n}/attention/linear_1"), WIDTH * 2, WIDTH)?,
                sound_out: One::new(&f, &format!("{n}/attention/linear_2"), WIDTH, WIDTH)?,
                think_norm: Norm::new(&f, &format!("{n}/ffn/layer_norm"))?,
                think_in: One::new(&f, &format!("{n}/ffn/linear_0"), WIDTH * 4, WIDTH)?,
                think_out: One::new(&f, &format!("{n}/ffn/linear_1"), WIDTH, WIDTH * 4)?,
            })
        };
        let places = (0..HEARD)
            .flat_map(|t| {
                let slow = move |i: usize| t as f64 * (-(10_000f64.ln()) * i as f64 / (WIDTH / 2 - 1) as f64).exp();
                (0..WIDTH).map(move |i| if i < WIDTH / 2 { slow(i).sin() } else { slow(i - WIDTH / 2).cos() } as f32)
            })
            .collect();
        let (_, sizes, words) = f.0.get("words").ok_or("the speech model has no words")?;
        let mut rest = *words;
        let mut list = Vec::with_capacity(sizes[0]);
        while let Some((n, more)) = rest.split_first() {
            let (word, more) = more.split_at_checked(*n as usize).ok_or("the speech model's words are damaged")?;
            list.push(word.to_vec());
            rest = more;
        }
        Ok(Model {
            first: (f.numbers("encoder/conv1/weight", &[WIDTH, BANDS, 3])?, f.numbers("encoder/conv1/bias", &[WIDTH])?),
            second: (f.numbers("encoder/conv2/weight", &[WIDTH, WIDTH, 3])?, f.numbers("encoder/conv2/bias", &[WIDTH])?),
            places,
            listen: (0..LAYERS).map(listen).collect::<Result<_, _>>()?,
            listen_norm: Norm::new(&f, "encoder/layer_norm")?,
            pieces: f.table("decoder/embeddings/weight", 51_865, WIDTH)?,
            piece_places: f.numbers("decoder/position_encodings/encodings", &[PIECES, WIDTH])?,
            write: (0..LAYERS).map(write).collect::<Result<_, _>>()?,
            write_norm: Norm::new(&f, "decoder/layer_norm")?,
            gelu: Gelu::new(),
            words: list,
        })
    }

    /// Looks at three neighbouring moments at a time, taking every `step`th.
    fn neighbours(&self, x: &[f32], (weight, bias): &(Vec<f32>, Vec<f32>), step: usize) -> Vec<f32> {
        let from = weight.len() / 3 / WIDTH;
        let n = x.len() / from;
        let count = n / step;
        // Rows of three moments, in the order the weights are stored in.
        let mut rows = vec![0.0; count * from * 3];
        rows.par_chunks_exact_mut(from * 3).enumerate().for_each(|(i, row)| {
            for k in 0..3 {
                let at = (i * step + k).wrapping_sub(1);
                if at < n {
                    for (j, v) in x[at * from..][..from].iter().enumerate() {
                        row[j * 3 + k] = *v;
                    }
                }
            }
        });
        let mut out = vec![0.0; count * WIDTH];
        multiply(&mut out, &rows, weight, count, from * 3, WIDTH, true, true);
        out.par_chunks_exact_mut(WIDTH).for_each(|o| {
            add_scaled(o, bias, 1.0);
            self.gelu.apply(o);
        });
        out
    }

    /// Listens to a sound picture of [`FRAMES`] rows, of which the first
    /// `frames` have sound. `carry_on` is asked now and then.
    pub fn listen(&self, picture: &[f32], frames: usize, carry_on: &mut dyn FnMut(f32) -> bool) -> Option<Heard> {
        assert_eq!(picture.len(), FRAMES * BANDS);
        let mut x = self.neighbours(picture, &self.first, 1);
        x = self.neighbours(&x, &self.second, 2);
        add_scaled(&mut x, &self.places, 1.0);
        for (i, layer) in self.listen.iter().enumerate() {
            if !carry_on(i as f32 / LAYERS as f32) {
                return None;
            }
            let mut y = x.clone();
            y.par_chunks_mut(WIDTH * 64).for_each(|c| layer.attend_norm.apply(c));
            let y = layer.attend_out.apply(&attend(&layer.asks.apply(&y)));
            add_scaled(&mut x, &y, 1.0);
            let mut y = x.clone();
            y.par_chunks_mut(WIDTH * 64).for_each(|c| layer.think_norm.apply(c));
            let mut y = layer.think_in.apply(&y);
            y.par_chunks_mut(WIDTH * 64).for_each(|c| self.gelu.apply(c));
            add_scaled(&mut x, &layer.think_out.apply(&y), 1.0);
        }
        x.par_chunks_mut(WIDTH * 64).for_each(|c| self.listen_norm.apply(c));
        let split = |layer: &Write| {
            let both = layer.sound_tells.apply(&x);
            // Head after head, so that each reads one piece of the memory.
            let heads = |from: usize| -> Vec<f32> { (0..HEADS).flat_map(|h| both.chunks_exact(WIDTH * 2).flat_map(move |r| &r[from + h * HEAD..][..HEAD])).copied().collect() };
            (heads(0), heads(WIDTH))
        };
        Some(Heard { layers: self.write.iter().map(split).collect(), moments: frames.div_ceil(2).clamp(1, HEARD) })
    }

    pub fn page(&self) -> Page {
        Page { layers: vec![Default::default(); LAYERS], length: 0, looks: Vec::new() }
    }

    /// Reads the next piece of the text and says how likely each piece is to
    /// follow it, as scores.
    pub fn read(&self, heard: &Heard, page: &mut Page, piece: usize) -> Vec<f32> {
        let rounded = &mut Rounded::default();
        let mut x = vec![0.0; WIDTH];
        self.pieces.row(piece, &mut x);
        add_scaled(&mut x, &self.piece_places[page.length * WIDTH..][..WIDTH], 1.0);
        let mut look = Vec::with_capacity(heard.moments * POINTING.len());
        for (i, (layer, (offers, tells))) in self.write.iter().zip(&mut page.layers).enumerate() {
            // What was written so far.
            let mut y = x.clone();
            layer.self_norm.apply(&mut y);
            let all = layer.self_asks.apply(&y, rounded);
            offers.extend_from_slice(&all[WIDTH..WIDTH * 2]);
            tells.extend_from_slice(&all[WIDTH * 2..]);
            let (y, _) = look_up(&all[..WIDTH], offers, tells, false);
            add_scaled(&mut x, &layer.self_out.apply(&y, rounded), 1.0);
            // The sound.
            let mut y = x.clone();
            layer.sound_norm.apply(&mut y);
            let asks = layer.sound_asks.apply(&y, rounded);
            let (offers, tells) = &heard.layers[i];
            let (y, shares) = look_up(&asks, offers, tells, true);
            for (_, head) in POINTING.iter().filter(|p| p.0 == i) {
                look.extend_from_slice(&shares[head * HEARD..][..heard.moments]);
            }
            add_scaled(&mut x, &layer.sound_out.apply(&y, rounded), 1.0);
            // Both together.
            let mut y = x.clone();
            layer.think_norm.apply(&mut y);
            let mut y = layer.think_in.apply(&y, rounded);
            self.gelu.apply(&mut y);
            add_scaled(&mut x, &layer.think_out.apply(&y, rounded), 1.0);
        }
        page.length += 1;
        page.looks.push(look);
        self.write_norm.apply(&mut x);
        let mut scores = vec![0.0; self.pieces.rows];
        self.pieces.times(&x, &mut scores, rounded);
        scores
    }
}

/// Every moment gathers from all moments what matters to it. `all` has what
/// each asks for, offers and tells, one after the other.
fn attend(all: &[f32]) -> Vec<f32> {
    let n = all.len() / (WIDTH * 3);
    let part = |which: usize, head: usize| -> Vec<f32> {
        let from = which * WIDTH + head * HEAD;
        all.chunks_exact(WIDTH * 3).flat_map(|r| &r[from..from + HEAD]).copied().collect()
    };
    let heads: Vec<Vec<f32>> = (0..HEADS)
        .into_par_iter()
        .map(|head| {
            let (mut asks, offers, tells) = (part(0, head), part(1, head), part(2, head));
            let scale = 1.0 / (HEAD as f32).sqrt();
            asks.iter_mut().for_each(|v| *v *= scale);
            let mut out = vec![0.0; n * HEAD];
            // Some rows at a time, which stay close to the processor.
            const ROWS: usize = 125;
            let mut shares = vec![0.0; ROWS * n];
            for (asks, out) in asks.chunks(ROWS * HEAD).zip(out.chunks_mut(ROWS * HEAD)) {
                let rows = asks.len() / HEAD;
                let shares = &mut shares[..rows * n];
                multiply(shares, asks, &offers, rows, HEAD, n, true, false);
                shares.chunks_exact_mut(n).for_each(softmax);
                multiply(out, shares, &tells, rows, n, HEAD, false, false);
            }
            out
        })
        .collect();
    let mut out = vec![0.0; n * WIDTH];
    for (i, row) in out.chunks_exact_mut(WIDTH).enumerate() {
        for (h, o) in heads.iter().zip(row.chunks_exact_mut(HEAD)) {
            o.copy_from_slice(&h[i * HEAD..][..HEAD]);
        }
    }
    out
}

/// The same for a single one that asks; returns the shares as well, one head
/// after the other. `by_head` is how `offers` and `tells` are stored.
fn look_up(asks: &[f32], offers: &[f32], tells: &[f32], by_head: bool) -> (Vec<f32>, Vec<f32>) {
    let n = offers.len() / WIDTH;
    let (mut out, mut shares) = (vec![0.0; WIDTH], vec![0.0; n * HEADS]);
    let one = |(head, (out, shares)): (usize, (&mut [f32], &mut [f32]))| {
        let at = head * HEAD;
        if by_head {
            let all = at * n..(at + HEAD) * n;
            gather(&asks[at..at + HEAD], &offers[all.clone()], &tells[all], HEAD, 0, shares, out);
        } else {
            gather(&asks[at..at + HEAD], offers, tells, WIDTH, at, shares, out);
        }
    };
    if n > 300 {
        out.par_chunks_exact_mut(HEAD).zip(shares.par_chunks_exact_mut(n)).enumerate().for_each(one);
    } else {
        out.chunks_exact_mut(HEAD).zip(shares.chunks_exact_mut(n)).enumerate().for_each(one);
    }
    (out, shares)
}
