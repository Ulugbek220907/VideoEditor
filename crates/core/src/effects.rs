//! Effects with a place of their own on the timeline: glitches, blurs,
//! shakes, light, falling snow. Each is a function of the picture and the
//! time only, and everything is measured in parts of the picture, so the
//! small preview and the big export look the same.

use crate::media::Frame;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::f32::consts::{PI, TAU};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Effect {
    Glitch,
    ColorSplit,
    Vhs,
    OldTv,
    Static,
    Blur,
    SoftEdges,
    Miniature,
    ZoomBlur,
    Mosaic,
    Shake,
    Pulse,
    Swing,
    Wave,
    Ripple,
    Flash,
    Blink,
    Glow,
    Dreamy,
    LightLeak,
    Vignette,
    OldFilm,
    CinemaBars,
    Negative,
    Sketch,
    Comic,
    Thermal,
    NightVision,
    Mirror,
    Double,
    Quad,
    Nine,
    Kaleidoscope,
    Snow,
    Rain,
    Bokeh,
    Sparkles,
    Confetti,
}

/// The groups effects are shown in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EffectGroup {
    Glitch,
    Blur,
    Move,
    Light,
    Style,
    Split,
    Falling,
}

impl EffectGroup {
    pub const ALL: [EffectGroup; 7] =
        [EffectGroup::Glitch, EffectGroup::Move, EffectGroup::Light, EffectGroup::Blur, EffectGroup::Style, EffectGroup::Split, EffectGroup::Falling];

    pub fn label(self) -> &'static str {
        match self {
            EffectGroup::Glitch => "Glitch",
            EffectGroup::Blur => "Blur",
            EffectGroup::Move => "Movement",
            EffectGroup::Light => "Light",
            EffectGroup::Style => "Style",
            EffectGroup::Split => "Split",
            EffectGroup::Falling => "Particles",
        }
    }
}

/// How slow and how fast effects can run.
pub const EFFECT_SPEED: (f32, f32) = (0.25, 4.0);

/// When an effect is drawn.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Moment {
    /// Seconds since the effect began, at its own speed.
    pub t: f64,
    /// Seconds since the last beat and how many there were, for effects that
    /// follow the music.
    pub beat: Option<(f64, u32)>,
}

impl Moment {
    /// Time since the last hit and its number, for effects that hit again
    /// and again: on the beat, or every `period` seconds.
    fn hit(&self, period: f64) -> (f32, u32) {
        match self.beat {
            Some((since, n)) => (since as f32, n),
            None => ((self.t.max(0.0) % period) as f32, (self.t.max(0.0) / period) as u32),
        }
    }

    /// Full on a hit, then soon gone.
    fn punch(&self, period: f64) -> f32 {
        (-self.hit(period).0 * 7.0).exp()
    }
}

/// Seconds from one flash to the next at normal speed.
const FLASH: f64 = 0.5;
/// Light that flashes more than three times a second can make people ill
/// (WCAG 2.3.1), so no speed and no music gets it closer together.
const CALM: f64 = 1.0 / 3.0;

impl Effect {
    pub const ALL: [Effect; 38] = [
        Effect::Glitch,
        Effect::ColorSplit,
        Effect::Vhs,
        Effect::OldTv,
        Effect::Static,
        Effect::Shake,
        Effect::Pulse,
        Effect::Swing,
        Effect::Wave,
        Effect::Ripple,
        Effect::Flash,
        Effect::Blink,
        Effect::Glow,
        Effect::Dreamy,
        Effect::LightLeak,
        Effect::Vignette,
        Effect::Blur,
        Effect::SoftEdges,
        Effect::Miniature,
        Effect::ZoomBlur,
        Effect::Mosaic,
        Effect::OldFilm,
        Effect::CinemaBars,
        Effect::Negative,
        Effect::Sketch,
        Effect::Comic,
        Effect::Thermal,
        Effect::NightVision,
        Effect::Mirror,
        Effect::Double,
        Effect::Quad,
        Effect::Nine,
        Effect::Kaleidoscope,
        Effect::Snow,
        Effect::Rain,
        Effect::Bokeh,
        Effect::Sparkles,
        Effect::Confetti,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Effect::Glitch => "Glitch",
            Effect::ColorSplit => "Colour split",
            Effect::Vhs => "VHS",
            Effect::OldTv => "Old TV",
            Effect::Static => "Static",
            Effect::Blur => "Blur",
            Effect::SoftEdges => "Soft edges",
            Effect::Miniature => "Miniature",
            Effect::ZoomBlur => "Zoom blur",
            Effect::Mosaic => "Mosaic",
            Effect::Shake => "Shake",
            Effect::Pulse => "Pulse",
            Effect::Swing => "Swing",
            Effect::Wave => "Wave",
            Effect::Ripple => "Ripple",
            Effect::Flash => "Flash",
            Effect::Blink => "Blink",
            Effect::Glow => "Glow",
            Effect::Dreamy => "Dreamy",
            Effect::LightLeak => "Light leak",
            Effect::Vignette => "Vignette",
            Effect::OldFilm => "Old film",
            Effect::CinemaBars => "Cinema bars",
            Effect::Negative => "Negative",
            Effect::Sketch => "Sketch",
            Effect::Comic => "Comic",
            Effect::Thermal => "Thermal",
            Effect::NightVision => "Night vision",
            Effect::Mirror => "Mirror",
            Effect::Double => "Two",
            Effect::Quad => "Four",
            Effect::Nine => "Nine",
            Effect::Kaleidoscope => "Kaleidoscope",
            Effect::Snow => "Snow",
            Effect::Rain => "Rain",
            Effect::Bokeh => "Bokeh",
            Effect::Sparkles => "Sparkles",
            Effect::Confetti => "Confetti",
        }
    }

    pub fn group(self) -> EffectGroup {
        use Effect::*;
        match self {
            Glitch | ColorSplit | Vhs | OldTv | Static => EffectGroup::Glitch,
            Blur | SoftEdges | Miniature | ZoomBlur | Mosaic => EffectGroup::Blur,
            Shake | Pulse | Swing | Wave | Ripple => EffectGroup::Move,
            Flash | Blink | Glow | Dreamy | LightLeak | Vignette => EffectGroup::Light,
            OldFilm | CinemaBars | Negative | Sketch | Comic | Thermal | NightVision => EffectGroup::Style,
            Mirror | Double | Quad | Nine | Kaleidoscope => EffectGroup::Split,
            Snow | Rain | Bokeh | Sparkles | Confetti => EffectGroup::Falling,
        }
    }

    /// Whether it moves by itself, so that a speed means something.
    pub fn moves(self) -> bool {
        use Effect::*;
        !matches!(self, Blur | SoftEdges | Miniature | ZoomBlur | Mosaic | Glow | Dreamy | Vignette | CinemaBars | Negative | Sketch | Comic | Thermal) && self.group() != EffectGroup::Split
    }

    /// Whether more or less of it makes sense.
    pub fn has_amount(self) -> bool {
        self.group() != EffectGroup::Split
    }

    /// Whether it can follow the beat of the music.
    pub fn has_beat(self) -> bool {
        self.group() != EffectGroup::Falling && self != Effect::CinemaBars
    }

    /// The shortest time (seconds) between two hits.
    pub(crate) fn rest(self) -> f64 {
        if matches!(self, Effect::Flash | Effect::Blink) {
            CALM
        } else {
            0.12
        }
    }

    /// The speed it really runs at when `speed` is asked for.
    pub(crate) fn pace(self, speed: f32) -> f64 {
        let max = if matches!(self, Effect::Flash | Effect::Blink) { FLASH / CALM } else { EFFECT_SPEED.1 as f64 };
        (speed as f64).clamp(EFFECT_SPEED.0 as f64, max)
    }

    /// Whether each hit is an event of its own; the others come and go in
    /// strength when they follow the beat.
    fn hits(self) -> bool {
        matches!(self, Effect::Pulse | Effect::Flash | Effect::Blink | Effect::Glitch)
    }

    /// Changes `out` the way it looks at `when`. `amount` is 0..1; `spare`
    /// is room for a copy of the picture.
    pub fn draw(self, amount: f32, when: Moment, out: &mut Frame, spare: &mut Frame) {
        if out.width < 2 || out.height < 2 {
            return;
        }
        let mut k = amount.clamp(0.0, 1.0);
        if let (Some((_, n)), false) = (when.beat, self.hits()) {
            if self.has_amount() {
                k *= when.punch(1.0);
            } else if n % 2 == 1 {
                // Splits come and go with every beat.
                return;
            }
        }
        if k <= 0.002 {
            return;
        }
        let t = when.t as f32;
        // Pictures that only change for the eye 24 times a second.
        let tick = (when.t * 24.0).max(0.0) as u32;
        let (w, h) = (out.width as f32, out.height as f32);
        let (cx, cy, u) = ((w - 1.0) / 2.0, (h - 1.0) / 2.0, w.min(h));
        match self {
            Effect::Blur => {
                let soft = Soft::new(out, k * 0.05 * u, |p| p);
                each(out, |x, y, _| soft.at(x, y));
            }
            Effect::SoftEdges => {
                let soft = Soft::new(out, 0.035 * u, |p| p);
                let inner = 0.75 - 0.6 * k;
                each(out, |x, y, p| {
                    let d = ((x - cx) / w * 2.0).hypot((y - cy) / h * 2.0);
                    mix(p, soft.at(x, y), ease(d, inner, inner + 0.45))
                });
            }
            Effect::Miniature => {
                let soft = Soft::new(out, 0.02 * u, |p| p);
                let clear = 0.34 - 0.26 * k;
                each(out, |x, y, p| {
                    let p = mix(p, soft.at(x, y), ease(((y - cy) / h).abs(), clear * 0.5, clear * 0.5 + 0.16));
                    // Toy colours.
                    let l = luma(p);
                    p.map(|c| l + (c - l) * (1.0 + 0.35 * k))
                });
            }
            Effect::ZoomBlur => {
                // Blurred at half the size, which is plenty for it; the
                // middle keeps the sharp picture.
                const TAPS: usize = 12;
                let reach = 0.22 * k;
                let half = Soft::halved(out);
                let mut soft = Soft { small: Frame::new(half.small.width, half.small.height), k: half.k };
                each(&mut soft.small, |x, y, _| {
                    let (cx, cy) = ((cx + 0.5) / half.k - 0.5, (cy + 0.5) / half.k - 0.5);
                    // From here to a little nearer the middle.
                    let (dx, dy) = ((cx - x) * reach / (TAPS - 1) as f32, (cy - y) * reach / (TAPS - 1) as f32);
                    let sum = (0..TAPS).map(|i| lanes(&half.small, x + dx * i as f32, y + dy * i as f32)).sum();
                    colour(sum).map(|c| c / TAPS as f32)
                });
                each(out, |x, y, p| mix(p, soft.at(x, y), ease((x - cx).hypot(y - cy) * reach, 1.0, 6.0)));
            }
            Effect::Mosaic => {
                copy(out, spare);
                let size = (u * (0.012 + 0.11 * k * k)).max(2.0);
                // Whole tiles, with the middle one in the middle.
                let (nx, ny) = ((w / size).ceil(), (h / size).ceil());
                let (x0, y0) = ((w - nx * size) / 2.0, (h - ny * size) / 2.0);
                rows(out, |y, row| {
                    let ty = y0 + ((y as f32 - y0) / size).floor() * size;
                    let mut last = (-1.0, [0u8; 3]);
                    for (x, p) in row.chunks_exact_mut(4).enumerate() {
                        let i = ((x as f32 - x0) / size).floor();
                        if i != last.0 {
                            let mut sum = [0.0; 3];
                            for s in 0..16 {
                                let (a, b) = ((s % 4) as f32 + 0.5, (s / 4) as f32 + 0.5);
                                add(&mut sum, near(spare, x0 + (i + a / 4.0) * size, ty + b / 4.0 * size));
                            }
                            last = (i, bytes(sum.map(|c| c / 16.0)));
                        }
                        p[..3].copy_from_slice(&last.1);
                    }
                });
            }
            Effect::Glitch => {
                // Bursts: in some tenths of a second, or right on the beat.
                let slot = (when.t * 10.0).max(0.0) as u32;
                let force = match when.beat {
                    Some((since, _)) => (1.0 - since as f32 * 3.5).max(0.0),
                    None if random(slot / 3, 7) < 0.55 => 0.35 + 0.65 * random(slot, 1),
                    None => 0.0,
                } * k;
                if force <= 0.0 {
                    return;
                }
                copy(out, spare);
                let split = (force * 0.03 * w).round() as i32;
                let bands: Vec<(f32, i32, bool)> = (0..14)
                    .scan(0.0, |y, i| {
                        *y += 0.02 + 0.13 * random(slot, 10 + i);
                        let moved = random(slot, 40 + i) < 0.5;
                        Some((*y * h, if moved { ((random(slot, 70 + i) - 0.5) * 0.3 * force * w) as i32 } else { 0 }, random(slot, 100 + i) < 0.12 * force))
                    })
                    .collect();
                rows(out, |y, row| {
                    let (_, dx, odd) = bands.iter().copied().find(|b| (y as f32) < b.0).unwrap_or((0.0, 0, false));
                    for (x, p) in row.chunks_exact_mut(4).enumerate() {
                        let x = x as i32 + dx;
                        p[0] = near(spare, (x + split) as f32, y as f32)[0] as u8;
                        p[1] = near(spare, x as f32, y as f32)[1] as u8;
                        p[2] = near(spare, (x - split) as f32, y as f32)[2] as u8;
                        if odd {
                            p[1] = 255 - p[1];
                        }
                    }
                });
            }
            Effect::ColorSplit => {
                copy(out, spare);
                let (s, c) = (t * 1.6).sin_cos();
                let (dx, dy) = (k * 0.03 * u * c, k * 0.03 * u * s * 0.6);
                each(out, |x, y, p| [at(spare, x + dx, y + dy)[0], p[1], at(spare, x - dx, y - dy)[2]]);
            }
            Effect::Vhs => {
                copy(out, spare);
                // A torn band that wanders up the picture.
                let band = 1.15 - (t * 0.22).fract() * 1.3;
                let lines = 240f32.min(h / 3.0);
                rows(out, |y, row| {
                    let v = y as f32 / h;
                    let line = (v * 240.0) as u32;
                    let near_band = (1.0 - ((v - band) / 0.035).abs()).max(0.0);
                    let wobble = ((v * 9.0 + t * 3.0).sin() * 0.0016 + (random(line, tick) - 0.5) * 0.0022 + near_band * (random(line / 2, tick) - 0.3) * 0.09) * w * k;
                    let bleed = 0.009 * w * k;
                    let scan = 1.0 - 0.10 * k * ((v * lines).fract() * TAU).sin().max(0.0);
                    let noisy = random(line, tick + 9000) < 0.012 + 0.45 * near_band;
                    for (x, p) in row.chunks_exact_mut(4).enumerate() {
                        let sx = x as f32 + wobble;
                        // The colours are blurrier than the light, and late.
                        let (a, b, c) = (at(spare, sx, y as f32), at(spare, sx - bleed, y as f32), at(spare, sx - 2.0 * bleed, y as f32));
                        let (l, lb, lc) = (luma(a), luma(b), luma(c));
                        let grain = (random(x as u32 / 2 + line * 977, tick) - 0.5) * 26.0 * k;
                        let streak = if noisy && random(x as u32 / 24 + line * 31, tick) < 0.35 { 95.0 * k } else { 0.0 };
                        let mut q = [0.0; 3];
                        for i in 0..3 {
                            let chroma = ((b[i] - lb) + (c[i] - lc)) / 2.0;
                            q[i] = (l * (1.0 - 0.08 * k) + 12.0 * k + chroma * (1.0 + 0.15 * k)) * scan + grain + streak;
                        }
                        p[..3].copy_from_slice(&bytes(q));
                    }
                });
            }
            Effect::OldTv => {
                copy(out, spare);
                let roll = (t * 0.35).fract();
                let flicker = 1.0 + 0.05 * k * (random(tick, 3) - 0.5);
                // Fewer in small pictures, or they would make patterns.
                let lines = 220f32.min(h / 3.0);
                each(out, |x, y, _| {
                    let (a, b) = ((x - cx) / (w / 2.0), (y - cy) / (h / 2.0));
                    // The glass is round.
                    let bulge = (1.0 + 0.09 * k * (a * a + b * b)) / (1.0 + 0.09 * k);
                    let (sa, sb) = (a * bulge, b * bulge);
                    if sa.abs() > 1.0 || sb.abs() > 1.0 {
                        return [0.0; 3];
                    }
                    let (sx, sy) = (cx + sa * w / 2.0, cy + sb * h / 2.0);
                    let d = 0.004 * w * k;
                    let p = [at(spare, sx + d, sy)[0], at(spare, sx, sy)[1], at(spare, sx - d, sy)[2]];
                    let line = 1.0 - 0.28 * k * (0.5 + 0.5 * (sb * lines * PI).cos());
                    let away = ((sb * 0.5 + 0.5 - roll).rem_euclid(1.0) * 6.0).min(1.0);
                    let edge = 1.0 - 0.55 * k * ease(sa.abs().max(sb.abs()), 0.82, 1.0);
                    p.map(|c| c * line * edge * flicker * (1.0 + 0.10 * k * (1.0 - away)) * (1.0 + 0.12 * k))
                });
            }
            Effect::Static => {
                let cell = (u / 360.0).max(1.0);
                each(out, |x, y, p| {
                    let n = random((x / cell) as u32 + (y / cell) as u32 * 7919, tick) * 255.0;
                    mix(p, [n; 3], 0.75 * k)
                });
            }
            Effect::Shake => {
                copy(out, spare);
                let f = t * 11.0;
                let (dx, dy) = ((f * 1.7).sin() * 0.6 + (f * 2.9 + 1.0).sin() * 0.4, (f * 2.1 + 2.0).sin() * 0.6 + (f * 3.3).sin() * 0.4);
                let turn = ((f * 1.3 + 0.5).sin() * 1.6 * k).to_radians();
                let reach = 0.035 * k * u;
                // Big enough to never show an edge.
                let zoom = 1.0 + 0.11 * k;
                spin(out, spare, turn, zoom, dx * reach, dy * reach);
            }
            Effect::Pulse => {
                copy(out, spare);
                spin(out, spare, 0.0, 1.0 + 0.24 * k * when.punch(0.5), 0.0, 0.0);
            }
            Effect::Swing => {
                copy(out, spare);
                let a = (t * PI).sin() * 7.0 * k;
                let max = (7.0 * k).to_radians();
                let long = w.max(h) / u;
                spin(out, spare, a.to_radians(), max.cos() + max.sin() * long, 0.0, 0.0);
            }
            Effect::Wave => {
                copy(out, spare);
                let a = 0.035 * k * u;
                let zoom = 1.0 / (1.0 + 2.0 * a / w.min(h));
                each(out, |x, y, _| {
                    let (x, y) = (cx + (x - cx) * zoom, cy + (y - cy) * zoom);
                    at(spare, x + a * (y / u * 9.0 + t * 4.0).sin(), y + 0.5 * a * (x / u * 7.0 + t * 3.1).sin())
                });
            }
            Effect::Ripple => {
                copy(out, spare);
                let a = 0.028 * k * u;
                each(out, |x, y, _| {
                    let (dx, dy) = (x - cx, y - cy);
                    let r = dx.hypot(dy).max(0.001);
                    let push = a * (r / u * 26.0 - t * 7.0).sin() * (r / u * 3.0).min(1.0);
                    at(spare, x + dx / r * push, y + dy / r * push)
                });
            }
            Effect::Flash => {
                let light = k * when.punch(FLASH);
                each(out, |_, _, p| mix(p, [255.0; 3], light));
            }
            Effect::Blink => {
                let (since, _) = when.hit(FLASH);
                let dark = k * (1.0 - ease(since, 0.05, 0.22));
                each(out, |_, _, p| p.map(|c| c * (1.0 - dark)));
            }
            Effect::Glow => {
                let soft = Soft::new(out, 0.03 * u, |p| {
                    let l = luma(p);
                    p.map(|c| c * ease(l, 110.0, 230.0))
                });
                each(out, |x, y, p| screen(p, soft.at(x, y).map(|c| c * 1.25 * k)));
            }
            Effect::Dreamy => {
                let soft = Soft::new(out, 0.028 * u, |p| p);
                each(out, |x, y, p| {
                    let s = screen(p, soft.at(x, y).map(|c| c * 0.6));
                    mix(p, [s[0] * 1.0 + 6.0, s[1] * 0.96 + 4.0, s[2] * 1.0 + 10.0], 0.75 * k)
                });
            }
            Effect::LightLeak => {
                let long = w.max(h);
                let blobs = [(0.5, [255.0, 120.0, 40.0], 0.0f32, 0.55), (0.35, [255.0, 60.0, 90.0], 2.1, 0.45), (0.27, [255.0, 210.0, 110.0], 4.0, 0.4)]
                    .map(|(s, c, o, r): (f32, [f32; 3], f32, f32)| {
                        let a = t * s + o;
                        (cx + a.cos() * w * 0.62, cy + (a * 1.3).sin() * h * 0.55, c, r * long, 0.7 + 0.3 * (t * 1.7 + o).sin())
                    });
                each(out, |x, y, p| {
                    let mut light = [0.0; 3];
                    for (bx, by, c, r, strength) in blobs {
                        let d = ((x - bx) * (x - bx) + (y - by) * (y - by)) / (r * r);
                        let f = (1.0 - d).max(0.0).powi(2) * strength * k * 1.5;
                        for i in 0..3 {
                            light[i] += c[i] * f;
                        }
                    }
                    screen(p, light)
                });
            }
            Effect::Vignette => each(out, |x, y, p| {
                let d = ((x - cx) / w * 2.0).hypot((y - cy) / h * 2.0) / 1.414;
                let f = 1.0 - 0.95 * k * ease(d, 0.35, 1.05);
                p.map(|c| c * f)
            }),
            Effect::OldFilm => {
                copy(out, spare);
                // Film runs slower, and never quite straight.
                let shot = (when.t * 12.0).max(0.0) as u32;
                let jump = (random(shot, 5) - 0.5) * 0.008 * h * k + if random(shot, 6) < 0.04 { 0.03 * h * k } else { 0.0 };
                let flicker = 1.0 + (random(shot, 8) - 0.5) * 0.18 * k;
                let scratches: Vec<(f32, f32)> = (0..4).filter(|i| random(shot / 5, 20 + i) < 0.45).map(|i| (random(shot / 5, 30 + i) * w + (random(shot, 40 + i) - 0.5) * 0.004 * w, 0.4 + 0.6 * random(shot, 50 + i))).collect();
                let specks: Vec<(f32, f32, f32, bool)> = (0..9).filter(|i| random(shot, 60 + i) < 0.4).map(|i| (random(shot, 70 + i) * w, random(shot, 80 + i) * h, (0.002 + 0.006 * random(shot, 90 + i)) * u, random(shot, 100 + i) < 0.6)).collect();
                let thin = (u / 900.0).max(0.6);
                each(out, |x, y, p| {
                    let raw = at(spare, x, y + jump);
                    let l = luma(raw) * flicker;
                    let mut q = mix(p, [l * 1.07 + 14.0, l * 0.96 + 8.0, l * 0.76], k);
                    q = mix(raw, q, k);
                    for (sx, s) in &scratches {
                        let d = (x - sx).abs();
                        if d < thin {
                            q = mix(q, [235.0, 225.0, 200.0], 0.5 * s * k);
                        }
                    }
                    for (sx, sy, r, dark) in &specks {
                        if (x - sx).hypot((y - sy) * 0.7) < *r {
                            q = mix(q, if *dark { [20.0; 3] } else { [235.0; 3] }, 0.8 * k);
                        }
                    }
                    let grain = (random(x as u32 + y as u32 * 7919, shot) - 0.5) * 34.0 * k;
                    let d = ((x - cx) / w * 2.0).hypot((y - cy) / h * 2.0) / 1.414;
                    let f = 1.0 - 0.7 * k * ease(d, 0.45, 1.1);
                    q.map(|c| (c + grain) * f)
                });
            }
            Effect::CinemaBars => {
                // They close in half a second.
                let bar = 0.22 * k * h.min(w * 1.2) * ease(t, 0.0, 0.5);
                rows(out, |y, row| {
                    let y = y as f32 + 0.5;
                    let shown = (y - bar).min(h - y - bar).clamp(-0.5, 0.5) + 0.5;
                    if shown < 1.0 {
                        row.chunks_exact_mut(4).for_each(|p| (0..3).for_each(|i| p[i] = (p[i] as f32 * shown) as u8));
                    }
                });
            }
            Effect::Negative => each(out, |_, _, p| mix(p, p.map(|c| 255.0 - c), k)),
            Effect::Sketch => {
                let lines = Edges::new(out);
                each(out, |x, y, p| {
                    let ink = 255.0 - (lines.at(x, y) * 1.5 - 14.0).clamp(0.0, 225.0);
                    mix(p, [ink, ink * 0.99, ink * 0.965], k)
                });
            }
            Effect::Comic => {
                let lines = Edges::new(out);
                let dot = u / 90.0;
                each(out, |x, y, p| {
                    let l = luma(p);
                    let flat = ((l / 255.0 * 5.0).floor() + 0.5) / 5.0 * 255.0;
                    let f = flat / l.max(1.0);
                    let mut q = p.map(|c| {
                        let c = c * f;
                        (flat + (c - flat) * 1.5).clamp(0.0, 255.0)
                    });
                    // Dots of print in the shadows.
                    if flat < 120.0 {
                        let (a, b) = (((x + y) / dot * 0.7071).fract() - 0.5, ((x - y) / dot * 0.7071).rem_euclid(1.0) - 0.5);
                        if a.hypot(b) < 0.34 {
                            q = q.map(|c| c * 0.62);
                        }
                    }
                    if lines.at(x, y) > 92.0 {
                        q = [12.0; 3];
                    }
                    mix(p, q, k)
                });
            }
            Effect::Thermal => each(out, |_, _, p| {
                const HEAT: [[f32; 3]; 6] = [[10.0, 0.0, 60.0], [90.0, 0.0, 160.0], [210.0, 30.0, 110.0], [250.0, 110.0, 20.0], [255.0, 210.0, 40.0], [255.0, 255.0, 220.0]];
                let v = (luma(p) / 255.0).clamp(0.0, 1.0) * 5.0;
                let i = (v as usize).min(4);
                mix(p, mix(HEAT[i], HEAT[i + 1], v - i as f32), k)
            }),
            Effect::NightVision => {
                let cell = (u / 540.0).max(1.0);
                each(out, |x, y, p| {
                    let l = (luma(p) / 255.0).powf(0.75) * 235.0 + (random((x / cell) as u32 + (y / cell) as u32 * 7919, tick) - 0.5) * 60.0;
                    let line = 1.0 - 0.12 * (0.5 + 0.5 * (y / h * 300f32.min(h / 3.0) * TAU).sin());
                    let d = ((x - cx) / u).hypot((y - cy) / u) * 2.0;
                    let f = line * (1.0 - 0.8 * ease(d, 0.75, 1.5));
                    mix(p, [l * 0.22 * f, l * f, l * 0.3 * f], k)
                });
            }
            Effect::Mirror => {
                copy(out, spare);
                each(out, |x, y, _| at(spare, if x > cx { 2.0 * cx - x } else { x }, y));
            }
            Effect::Double => {
                // Side by side in wide pictures, one above the other in tall
                // ones; each shows the middle.
                copy(out, spare);
                let wide = w >= h;
                each(out, |x, y, _| if wide { at(spare, x.rem_euclid(w / 2.0) + w / 4.0, y) } else { at(spare, x, y.rem_euclid(h / 2.0) + h / 4.0) });
            }
            Effect::Quad | Effect::Nine => {
                let n = if self == Effect::Quad { 2.0 } else { 3.0 };
                copy(out, spare);
                let step = 0.25 * n;
                each(out, |x, y, _| {
                    let (sx, sy) = ((x + 0.5).rem_euclid(w / n) * n - 0.5, (y + 0.5).rem_euclid(h / n) * n - 0.5);
                    if n == 2.0 {
                        return at(spare, sx, sy);
                    }
                    // A few taps keep small pictures smooth.
                    let sum = [(-step, -step), (step, -step), (-step, step), (step, step)].map(|(a, b)| lanes(spare, sx + a, sy + b)).iter().sum();
                    colour(sum).map(|c| c / 4.0)
                });
            }
            Effect::Kaleidoscope => {
                copy(out, spare);
                let part = TAU / 8.0;
                each(out, |x, y, _| {
                    let (dx, dy) = (x - cx, y - cy);
                    let r = dx.hypot(dy) * (0.5 * u / (0.5 * w).hypot(0.5 * h)).max(0.55);
                    let a = (dy.atan2(dx) + PI / 2.0).rem_euclid(part);
                    let a = if a > part / 2.0 { part - a } else { a } - PI / 2.0;
                    at(spare, cx + r * a.cos(), cy + r * a.sin())
                });
            }
            Effect::Snow => {
                let mut p = Painter::new(out);
                for i in 0..(240.0 * k) as u32 {
                    let near = 0.25 + 0.75 * random(i, 1);
                    let y = (random(i, 2) + t * 0.16 * near).fract() * 1.1 - 0.05;
                    let x = (random(i, 3) + 0.03 * (t * (0.6 + random(i, 4)) + random(i, 5) * TAU).sin() + t * 0.01).rem_euclid(1.0);
                    p.dot(x * w, y * h, (0.003 + 0.013 * near.powi(3)) * u, [255.0; 3], 0.45 + 0.55 * near, 0.6);
                }
            }
            Effect::Rain => {
                let mut p = Painter::new(out);
                for i in 0..(260.0 * k) as u32 {
                    let near = 0.3 + 0.7 * random(i, 1);
                    let y = (random(i, 2) + t * 1.35 * near).fract() * 1.3 - 0.15;
                    // Each time it falls somewhere else.
                    let round = (random(i, 2) + t * 1.35 * near) as u32;
                    let x = random(i, 3 + round % 97) * 1.1 - 0.02;
                    let len = 0.11 * near * h;
                    p.streak(x * w, y * h, -0.09 * len, len, (0.002 * u * near).max(0.4), [220.0, 232.0, 248.0], 0.8 * near);
                }
            }
            Effect::Bokeh => {
                let mut p = Painter::new(out);
                const COLORS: [[f32; 3]; 4] = [[255.0, 190.0, 100.0], [255.0, 130.0, 150.0], [140.0, 190.0, 255.0], [255.0, 235.0, 190.0]];
                for i in 0..(26.0 * k).ceil() as u32 {
                    let r = (0.03 + 0.075 * random(i, 1)) * u;
                    let x = random(i, 2) + 0.05 * (t * 0.35 * (0.5 + random(i, 3)) + random(i, 4) * TAU).sin();
                    let y = (random(i, 5) - t * 0.02 * (0.4 + random(i, 6))).rem_euclid(1.0);
                    let glow = 0.5 + 0.5 * (t * (0.7 + random(i, 7)) + random(i, 8) * TAU).sin();
                    p.dot(x * w, y * h, r, COLORS[(random(i, 9) * 4.0) as usize % 4], 0.5 * glow, 0.12);
                }
            }
            Effect::Sparkles => {
                let mut p = Painter::new(out);
                for i in 0..(60.0 * k).ceil() as u32 {
                    let life = random(i, 1) + t * (0.5 + 0.7 * random(i, 2));
                    let round = life as u32;
                    let glow = (life.fract() * PI).sin().powi(3);
                    let r = (0.025 + 0.065 * random(i, 3 + round)) * u * (0.4 + 0.6 * glow);
                    p.star(random(i, 500 + round) * w, random(i, 900 + round) * h, r, [255.0, 246.0, 214.0], glow);
                }
            }
            Effect::Confetti => {
                let mut p = Painter::new(out);
                const COLORS: [[f32; 3]; 6] = [[255.0, 82.0, 82.0], [255.0, 200.0, 40.0], [60.0, 200.0, 120.0], [64.0, 156.0, 255.0], [186.0, 104.0, 255.0], [255.0, 128.0, 190.0]];
                for i in 0..(120.0 * k).ceil() as u32 {
                    let near = 0.5 + 0.5 * random(i, 1);
                    let y = (random(i, 2) + t * 0.33 * near).fract() * 1.1 - 0.05;
                    let x = (random(i, 3) + 0.04 * (t * (1.0 + random(i, 4)) + random(i, 5) * TAU).sin()).rem_euclid(1.0);
                    let turn = t * (1.5 + 3.0 * random(i, 6)) + random(i, 7) * TAU;
                    // Paper turns over as it falls.
                    let flip = (t * (3.0 + 4.0 * random(i, 8)) + random(i, 9) * TAU).cos();
                    let side = 0.018 * near * u;
                    let c = COLORS[(random(i, 10) * 6.0) as usize % 6].map(|c| c * if flip < 0.0 { 0.72 } else { 1.0 });
                    p.paper(x * w, y * h, side, (side * 0.66 * flip.abs()).max(0.6), turn, c);
                }
            }
        }
    }
}

/// A number from 0 to 1 that always is the same for the same arguments.
fn random(a: u32, b: u32) -> f32 {
    let mut h = a.wrapping_mul(0x9E37_79B1) ^ b.wrapping_mul(0x85EB_CA77);
    h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
    h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
    ((h ^ (h >> 15)) >> 8) as f32 / 16_777_216.0
}

fn copy(from: &Frame, to: &mut Frame) {
    if (to.width, to.height) != (from.width, from.height) {
        *to = Frame::new(from.width, from.height);
    }
    to.data.copy_from_slice(&from.data);
}

fn rows(out: &mut Frame, f: impl Fn(usize, &mut [u8]) + Sync) {
    let stride = out.width as usize * 4;
    out.data.par_chunks_exact_mut(stride).enumerate().for_each(|(y, row)| f(y, row));
}

/// Gives every pixel a new colour from its place and its old one.
fn each(out: &mut Frame, f: impl Fn(f32, f32, [f32; 3]) -> [f32; 3] + Sync) {
    rows(out, |y, row| {
        for (x, p) in row.chunks_exact_mut(4).enumerate() {
            let q = f(x as f32, y as f32, [p[0] as f32, p[1] as f32, p[2] as f32]);
            p[..3].copy_from_slice(&bytes(q));
        }
    });
}

#[inline]
fn bytes(p: [f32; 3]) -> [u8; 3] {
    p.map(|c| c as u8)
}

#[inline]
fn near(f: &Frame, x: f32, y: f32) -> [f32; 3] {
    let x = (x.max(0.0) as usize).min(f.width as usize - 1);
    let y = (y.max(0.0) as usize).min(f.height as usize - 1);
    let i = (y * f.width as usize + x) * 4;
    [f.data[i] as f32, f.data[i + 1] as f32, f.data[i + 2] as f32]
}

/// The colour between pixels; the edge goes on for ever.
#[inline]
fn at(f: &Frame, x: f32, y: f32) -> [f32; 3] {
    colour(lanes(f, x, y))
}

/// The same with the four parts of the colour side by side in one number,
/// 16 bits each: all of them are mixed at once.
#[inline]
fn lanes(f: &Frame, x: f32, y: f32) -> u64 {
    const PARTS: u64 = 0x00FF_00FF_00FF_00FF;
    const HALF: u64 = 0x0080_0080_0080_0080;
    let (w, h) = (f.width as i32, f.height as i32);
    // In 1/256 of a pixel.
    let (x, y) = (((x * 256.0) as i32).clamp(0, (w - 1) << 8), ((y * 256.0) as i32).clamp(0, (h - 1) << 8));
    let (x0, y0, fx, fy) = (x >> 8, y >> 8, (x & 255) as u64, (y & 255) as u64);
    let (right, down) = (((x0 + 1 < w) as usize) * 4, if y0 + 1 < h { w as usize * 4 } else { 0 });
    let i = (y0 as usize * w as usize + x0 as usize) * 4;
    let read = |i: usize| -> u64 {
        let v = u32::from_le_bytes([f.data[i], f.data[i + 1], f.data[i + 2], f.data[i + 3]]) as u64;
        let v = (v | v << 16) & 0x0000_FFFF_0000_FFFF;
        (v | v << 8) & PARTS
    };
    let top = read(i) * (256 - fx) + read(i + right) * fx;
    let bottom = read(i + down) * (256 - fx) + read(i + down + right) * fx;
    let (top, bottom) = (((top + HALF) >> 8) & PARTS, ((bottom + HALF) >> 8) & PARTS);
    ((top * (256 - fy) + bottom * fy + HALF) >> 8) & PARTS
}

#[inline]
fn colour(v: u64) -> [f32; 3] {
    [(v & 0xFFFF) as f32, (v >> 16 & 0xFFFF) as f32, (v >> 32 & 0xFFFF) as f32]
}

#[inline]
fn add(sum: &mut [f32; 3], p: [f32; 3]) {
    (0..3).for_each(|i| sum[i] += p[i]);
}

#[inline]
fn mix(a: [f32; 3], b: [f32; 3], k: f32) -> [f32; 3] {
    [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k, a[2] + (b[2] - a[2]) * k]
}

/// Adds light without ever going over white.
#[inline]
fn screen(p: [f32; 3], light: [f32; 3]) -> [f32; 3] {
    [0, 1, 2].map(|i| 255.0 - (255.0 - p[i]) * (255.0 - light[i].min(255.0)) / 255.0)
}

#[inline]
fn luma(p: [f32; 3]) -> f32 {
    0.299 * p[0] + 0.587 * p[1] + 0.114 * p[2]
}

/// 0 up to `a`, 1 from `b`, smooth in between.
#[inline]
fn ease(v: f32, a: f32, b: f32) -> f32 {
    let k = ((v - a) / (b - a).max(1e-6)).clamp(0.0, 1.0);
    k * k * (3.0 - 2.0 * k)
}

/// Finds how much the light changes around a place.
struct Edges {
    light: Vec<u8>,
    w: usize,
    h: usize,
    /// How far it looks.
    d: usize,
}

impl Edges {
    fn new(f: &Frame) -> Edges {
        let light = f.data.par_chunks_exact(4).map(|p| luma([p[0] as f32, p[1] as f32, p[2] as f32]) as u8).collect();
        Edges { light, w: f.width as usize, h: f.height as usize, d: ((f.width.min(f.height) as f32 / 500.0).round() as usize).max(1) }
    }

    #[inline]
    fn at(&self, x: f32, y: f32) -> f32 {
        let (x, y, d) = (x as usize, y as usize, self.d);
        let (xs, ys) = ([x.saturating_sub(d), x, (x + d).min(self.w - 1)], [y.saturating_sub(d), y, (y + d).min(self.h - 1)]);
        let l = |i: usize, j: usize| self.light[ys[j] * self.w + xs[i]] as f32;
        let gx = l(2, 0) + l(2, 2) - l(0, 0) - l(0, 2) + 1.4 * (l(2, 1) - l(0, 1));
        let gy = l(0, 2) + l(2, 2) - l(0, 0) - l(2, 0) + 1.4 * (l(1, 2) - l(1, 0));
        gx.hypot(gy)
    }
}

/// The picture turned (radians), enlarged and moved.
fn spin(out: &mut Frame, from: &Frame, turn: f32, zoom: f32, dx: f32, dy: f32) {
    let (cx, cy) = ((out.width as f32 - 1.0) / 2.0, (out.height as f32 - 1.0) / 2.0);
    let (s, c) = turn.sin_cos();
    let (s, c) = (s / zoom, c / zoom);
    rows(out, |y, row| {
        let y = y as f32 - cy;
        let (x0, y0) = (cx - cx * c + y * s + dx, cy + cx * s + y * c + dy);
        for (x, p) in row.chunks_exact_mut(4).enumerate() {
            let v = lanes(from, x0 + x as f32 * c, y0 - x as f32 * s);
            p[..3].copy_from_slice(&[v as u8, (v >> 16) as u8, (v >> 32) as u8]);
        }
    });
}

/// A blurred copy, kept small: blurry pictures have no details to lose.
struct Soft {
    small: Frame,
    k: f32,
}

impl Soft {
    /// Only made smaller.
    fn halved(src: &Frame) -> Soft {
        Soft::shrunk(src, 2, |p| p)
    }

    /// Every pixel is the average of `k` times `k` of them.
    fn shrunk(src: &Frame, k: usize, keep: impl Fn([f32; 3]) -> [f32; 3] + Sync) -> Soft {
        let (w, h) = (src.width as usize, src.height as usize);
        let (sw, sh) = (w.div_ceil(k), h.div_ceil(k));
        let mut small = Frame::new(sw as u32, sh as u32);
        rows(&mut small, |sy, row| {
            let ys = sy * k..((sy + 1) * k).min(h);
            // Every pixel counts, up to a few lines of each block.
            let skip = (k / 8).max(1);
            for (sx, p) in row.chunks_exact_mut(4).enumerate() {
                let xs = sx * k..((sx + 1) * k).min(w);
                let (mut sum, mut n) = ([0.0; 3], 0.0);
                for y in ys.clone().step_by(skip) {
                    for x in xs.clone().step_by(skip) {
                        let i = (y * w + x) * 4;
                        add(&mut sum, [src.data[i] as f32, src.data[i + 1] as f32, src.data[i + 2] as f32]);
                        n += 1.0;
                    }
                }
                p[..3].copy_from_slice(&bytes(keep(sum.map(|c| c / n))));
            }
        });
        Soft { small, k: k as f32 }
    }

    /// `sigma` is in pixels; `keep` changes the colours before they blur.
    fn new(src: &Frame, sigma: f32, keep: impl Fn([f32; 3]) -> [f32; 3] + Sync) -> Soft {
        let Soft { mut small, k } = Soft::shrunk(src, ((sigma / 1.45).round() as usize).max(1), keep);
        let (sw, sh) = (small.width as usize, small.height as usize);
        let passes = if sigma < 0.7 { 1 } else { 3 };
        let mut other = Frame::new(sw as u32, sh as u32);
        for _ in 0..passes {
            rows(&mut other, |y, row| {
                for (x, p) in row.chunks_exact_mut(4).enumerate() {
                    let i = |dx: usize| (y * sw + (x + dx).saturating_sub(1).min(sw - 1)) * 4;
                    let (a, b, c) = (i(0), i(1), i(2));
                    (0..3).for_each(|n| p[n] = ((small.data[a + n] as u16 + small.data[b + n] as u16 + small.data[c + n] as u16 + 1) / 3) as u8);
                }
            });
            rows(&mut small, |y, row| {
                for (x, p) in row.chunks_exact_mut(4).enumerate() {
                    let i = |dy: usize| ((y + dy).saturating_sub(1).min(sh - 1) * sw + x) * 4;
                    let (a, b, c) = (i(0), i(1), i(2));
                    (0..3).for_each(|n| p[n] = ((other.data[a + n] as u16 + other.data[b + n] as u16 + other.data[c + n] as u16 + 1) / 3) as u8);
                }
            });
        }
        Soft { small, k }
    }

    #[inline]
    fn at(&self, x: f32, y: f32) -> [f32; 3] {
        at(&self.small, (x + 0.5) / self.k - 0.5, (y + 0.5) / self.k - 0.5)
    }
}

/// Draws small things over the picture.
struct Painter<'a> {
    out: &'a mut Frame,
}

impl<'a> Painter<'a> {
    fn new(out: &'a mut Frame) -> Self {
        Painter { out }
    }

    /// Mixes `color` in, as much as `cover` says at each place around
    /// `(x, y)`, up to `rx`, `ry` away.
    fn blot(&mut self, x: f32, y: f32, rx: f32, ry: f32, color: [f32; 3], cover: impl Fn(f32, f32) -> f32) {
        let (w, h) = (self.out.width as i32, self.out.height as i32);
        let (x0, x1) = (((x - rx).floor() as i32).max(0), ((x + rx).ceil() as i32).min(w - 1));
        let (y0, y1) = (((y - ry).floor() as i32).max(0), ((y + ry).ceil() as i32).min(h - 1));
        for py in y0..=y1 {
            for px in x0..=x1 {
                let k = cover(px as f32 - x, py as f32 - y).min(1.0);
                if k > 0.004 {
                    let i = ((py * w + px) * 4) as usize;
                    for (n, c) in color.iter().enumerate() {
                        let v = &mut self.out.data[i + n];
                        *v = (*v as f32 + (c - *v as f32) * k) as u8;
                    }
                }
            }
        }
    }

    /// A round spot; `soft` is how much of it is a fading edge.
    fn dot(&mut self, x: f32, y: f32, r: f32, color: [f32; 3], alpha: f32, soft: f32) {
        let edge = (r * soft).max(1.0);
        self.blot(x, y, r + 1.0, r + 1.0, color, |dx, dy| ((r + 0.5 - dx.hypot(dy)) / edge).clamp(0.0, 1.0) * alpha);
    }

    /// A drop of rain: a thin line of `len`, faint at its upper end.
    fn streak(&mut self, x: f32, y: f32, lean: f32, len: f32, thick: f32, color: [f32; 3], alpha: f32) {
        self.blot(x, y, lean.abs() + thick + 1.0, len / 2.0, color, |dx, dy| {
            let along = dy / len + 0.5;
            (thick + 0.5 - (dx - lean * (along - 0.5)).abs()).clamp(0.0, 1.0) * alpha * along
        });
    }

    /// A star with four thin rays.
    fn star(&mut self, x: f32, y: f32, r: f32, color: [f32; 3], alpha: f32) {
        self.blot(x, y, r, r, color, |dx, dy| {
            let (a, b) = (dx.abs() / r, dy.abs() / r);
            let rays = (0.022 / (a * b + 0.022)) * (1.0 - a.max(b)).max(0.0).powi(2);
            let heart = (1.0 - a.hypot(b) * 4.5).max(0.0);
            (rays + heart).min(1.0) * alpha
        });
    }

    /// A piece of paper, turned.
    fn paper(&mut self, x: f32, y: f32, half_w: f32, half_h: f32, turn: f32, color: [f32; 3]) {
        let (s, c) = turn.sin_cos();
        let reach = half_w.hypot(half_h) + 1.0;
        self.blot(x, y, reach, reach, color, |dx, dy| {
            let (a, b) = ((dx * c + dy * s).abs(), (dy * c - dx * s).abs());
            (half_w + 0.5 - a).clamp(0.0, 1.0) * (half_h + 0.5 - b).clamp(0.0, 1.0)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A colourful picture with soft and hard edges.
    fn scene(w: u32, h: u32) -> Frame {
        let mut f = Frame::new(w, h);
        for y in 0..h {
            for x in 0..w {
                let (u, v) = (x as f32 / w as f32, y as f32 / h as f32);
                let ball = (u - 0.45).hypot(v - 0.4) < 0.22;
                let p = if ball { [250, 220, 120] } else { [(40.0 + 150.0 * u) as u8, (60.0 + 90.0 * v) as u8, 150] };
                let i = ((y * w + x) * 4) as usize;
                f.data[i..i + 4].copy_from_slice(&[p[0], p[1], p[2], 255]);
            }
        }
        f
    }

    fn difference(a: &Frame, b: &Frame) -> f64 {
        a.data.iter().zip(&b.data).map(|(a, b)| a.abs_diff(*b) as f64).sum::<f64>() / a.data.len() as f64
    }

    fn drawn(e: Effect, k: f32, when: Moment, w: u32, h: u32) -> Frame {
        let mut f = scene(w, h);
        e.draw(k, when, &mut f, &mut Frame::new(0, 0));
        f
    }

    #[test]
    fn every_effect_shows_and_can_be_turned_down() {
        let plain = scene(120, 200);
        for e in Effect::ALL {
            // Some come in bursts: look at a few moments.
            let most = (0..12).map(|i| difference(&drawn(e, 1.0, Moment { t: 0.6 + i as f64 * 0.13, beat: None }, 120, 200), &plain)).fold(0.0, f64::max);
            assert!(most > 0.8, "{e:?} shows nothing: {most}");
            let f = drawn(e, 1.0, Moment { t: 0.7, beat: None }, 120, 200);
            assert!(f.data.chunks_exact(4).all(|p| p[3] == 255), "{e:?} keeps the picture solid");
            if e.has_amount() {
                assert_eq!(difference(&drawn(e, 0.0, Moment { t: 0.7, beat: None }, 120, 200), &plain), 0.0, "{e:?} at nothing");
                let less = (0..12).map(|i| difference(&drawn(e, 0.3, Moment { t: 0.6 + i as f64 * 0.13, beat: None }, 120, 200), &plain)).fold(0.0, f64::max);
                assert!(less < most, "{e:?}: less is not less ({less} against {most})");
            }
        }
        // All of them are offered, each once.
        let grouped: usize = EffectGroup::ALL.iter().map(|g| Effect::ALL.iter().filter(|e| e.group() == *g).count()).sum();
        assert_eq!(grouped, Effect::ALL.len());
        assert!(Effect::ALL.iter().enumerate().all(|(i, e)| !Effect::ALL[..i].contains(e)));
    }

    #[test]
    fn the_same_moment_is_always_the_same_picture() {
        for e in Effect::ALL {
            let when = Moment { t: 1.234, beat: None };
            assert_eq!(drawn(e, 0.7, when, 64, 36).data, drawn(e, 0.7, when, 64, 36).data, "{e:?}");
        }
    }

    #[test]
    fn small_and_big_pictures_look_alike() {
        // Noise and lines are about pixels; everything else is not.
        for e in [Effect::Blur, Effect::Shake, Effect::Pulse, Effect::Wave, Effect::Glow, Effect::LightLeak, Effect::Mirror, Effect::Quad, Effect::Kaleidoscope, Effect::Bokeh, Effect::ColorSplit] {
            let when = Moment { t: 0.9, beat: None };
            let (small, big) = (drawn(e, 0.8, when, 90, 160), drawn(e, 0.8, when, 360, 640));
            let mut shrunk = Frame::new(90, 160);
            for y in 0..160u32 {
                for x in 0..90u32 {
                    for c in 0..3 {
                        let sum: u32 = (0..16).map(|i| big.pixel(x * 4 + i % 4, y * 4 + i / 4)[c] as u32).sum();
                        shrunk.data[((y * 90 + x) * 4) as usize + c] = (sum / 16) as u8;
                    }
                    shrunk.data[((y * 90 + x) * 4) as usize + 3] = 255;
                }
            }
            let d = difference(&small, &shrunk);
            assert!(d < 4.5, "{e:?} differs by {d}");
        }
    }

    #[test]
    fn effects_follow_the_beat() {
        let plain = scene(80, 80);
        let on = |e, since, n| difference(&drawn(e, 1.0, Moment { t: 5.1, beat: Some((since, n)) }, 80, 80), &plain);
        for e in [Effect::Flash, Effect::Pulse, Effect::Blur, Effect::Shake, Effect::Negative, Effect::Glitch] {
            assert!(on(e, 0.0, 2) > 1.0, "{e:?}");
            assert!(on(e, 1.5, 2) < 0.6, "{e:?} is over long before the next one");
        }
        assert!(on(Effect::Quad, 0.3, 2) > 1.0 && on(Effect::Quad, 0.3, 3) == 0.0);
    }

    #[test]
    fn tiny_pictures_are_fine() {
        for e in Effect::ALL {
            for (w, h) in [(1, 1), (2, 2), (3, 7), (0, 0)] {
                drawn(e, 1.0, Moment { t: 0.4, beat: None }, w, h);
            }
        }
    }
}
