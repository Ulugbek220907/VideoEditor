//! Sound effects made by the app itself. Each one is worked out from
//! scratch, so they take no room, need no internet and belong to whoever
//! uses them: no licence, no credits.

use crate::fx::Chain;
use crate::media::SAMPLE_RATE;
use crate::model::SoundFx;
use std::f32::consts::{PI, TAU};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

const SR: f32 = SAMPLE_RATE as f32;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Effect {
    Whoosh,
    Swoosh,
    Swish,
    Riser,
    Downer,
    Boom,
    Impact,
    Rewind,
    Glitch,
    Pop,
    Click,
    Typing,
    Notification,
    Message,
    Success,
    Error,
    Camera,
    Beep,
    Boing,
    SlideUp,
    SlideDown,
    Coin,
    PowerUp,
    GameOver,
    Laser,
    Bubbles,
    Magic,
    SadTrombone,
    Joke,
    Kick,
    Snare,
    Clap,
    HiHat,
    Crash,
    DrumRoll,
    Applause,
    Heartbeat,
    Clock,
    DoorBell,
    Bell,
    Phone,
    Alarm,
    Siren,
    Rain,
    Thunder,
    Wind,
    Waves,
    Fire,
    Crickets,
}

/// The groups sounds are shown in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Group {
    Moves,
    Signals,
    Fun,
    Drums,
    Life,
    Nature,
}

impl Group {
    pub const ALL: [Group; 6] = [Group::Moves, Group::Fun, Group::Signals, Group::Drums, Group::Life, Group::Nature];

    pub fn label(self) -> &'static str {
        match self {
            Group::Moves => "Transitions",
            Group::Signals => "Clicks",
            Group::Fun => "Fun",
            Group::Drums => "Drums",
            Group::Life => "Everyday",
            Group::Nature => "Nature",
        }
    }
}

impl Effect {
    pub const ALL: [Effect; 49] = [
        Effect::Whoosh,
        Effect::Swoosh,
        Effect::Swish,
        Effect::Riser,
        Effect::Downer,
        Effect::Boom,
        Effect::Impact,
        Effect::Rewind,
        Effect::Glitch,
        Effect::Boing,
        Effect::SlideUp,
        Effect::SlideDown,
        Effect::Coin,
        Effect::PowerUp,
        Effect::GameOver,
        Effect::Laser,
        Effect::Bubbles,
        Effect::Magic,
        Effect::SadTrombone,
        Effect::Joke,
        Effect::Pop,
        Effect::Click,
        Effect::Typing,
        Effect::Notification,
        Effect::Message,
        Effect::Success,
        Effect::Error,
        Effect::Camera,
        Effect::Beep,
        Effect::Kick,
        Effect::Snare,
        Effect::Clap,
        Effect::HiHat,
        Effect::Crash,
        Effect::DrumRoll,
        Effect::Applause,
        Effect::Heartbeat,
        Effect::Clock,
        Effect::DoorBell,
        Effect::Bell,
        Effect::Phone,
        Effect::Alarm,
        Effect::Siren,
        Effect::Rain,
        Effect::Thunder,
        Effect::Wind,
        Effect::Waves,
        Effect::Fire,
        Effect::Crickets,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Effect::Whoosh => "Whoosh",
            Effect::Swoosh => "Swoosh",
            Effect::Swish => "Swish",
            Effect::Riser => "Riser",
            Effect::Downer => "Downer",
            Effect::Boom => "Boom",
            Effect::Impact => "Impact",
            Effect::Rewind => "Rewind",
            Effect::Glitch => "Glitch",
            Effect::Pop => "Pop",
            Effect::Click => "Click",
            Effect::Typing => "Typing",
            Effect::Notification => "Notification",
            Effect::Message => "Message",
            Effect::Success => "Success",
            Effect::Error => "Error",
            Effect::Camera => "Camera",
            Effect::Beep => "Censor beep",
            Effect::Boing => "Boing",
            Effect::SlideUp => "Slide up",
            Effect::SlideDown => "Slide down",
            Effect::Coin => "Coin",
            Effect::PowerUp => "Power up",
            Effect::GameOver => "Game over",
            Effect::Laser => "Laser",
            Effect::Bubbles => "Bubbles",
            Effect::Magic => "Magic",
            Effect::SadTrombone => "Sad trombone",
            Effect::Joke => "Ba dum tss",
            Effect::Kick => "Kick",
            Effect::Snare => "Snare",
            Effect::Clap => "Clap",
            Effect::HiHat => "Hi-hat",
            Effect::Crash => "Crash",
            Effect::DrumRoll => "Drum roll",
            Effect::Applause => "Applause",
            Effect::Heartbeat => "Heartbeat",
            Effect::Clock => "Clock",
            Effect::DoorBell => "Doorbell",
            Effect::Bell => "Bell",
            Effect::Phone => "Phone",
            Effect::Alarm => "Alarm",
            Effect::Siren => "Siren",
            Effect::Rain => "Rain",
            Effect::Thunder => "Thunder",
            Effect::Wind => "Wind",
            Effect::Waves => "Waves",
            Effect::Fire => "Fire",
            Effect::Crickets => "Crickets",
        }
    }

    pub fn group(self) -> Group {
        use Effect::*;
        match self {
            Whoosh | Swoosh | Swish | Riser | Downer | Boom | Impact | Rewind | Glitch => Group::Moves,
            Pop | Click | Typing | Notification | Message | Success | Error | Camera | Beep => Group::Signals,
            Boing | SlideUp | SlideDown | Coin | PowerUp | GameOver | Laser | Bubbles | Magic | SadTrombone | Joke => Group::Fun,
            Kick | Snare | Clap | HiHat | Crash | DrumRoll => Group::Drums,
            Applause | Heartbeat | Clock | DoorBell | Bell | Phone | Alarm | Siren => Group::Life,
            Rain | Thunder | Wind | Waves | Fire | Crickets => Group::Nature,
        }
    }

    pub fn file_name(self) -> String {
        format!("{}.wav", self.label())
    }

    /// The sound as a file in `folder`, made there the first time.
    pub fn file(self, folder: &Path) -> std::io::Result<PathBuf> {
        let path = folder.join(self.file_name());
        if !path.exists() {
            std::fs::create_dir_all(folder)?;
            // Never a half written file under the real name.
            static COUNT: AtomicU32 = AtomicU32::new(0);
            let part = folder.join(format!("{}.{}.part", self.label(), COUNT.fetch_add(1, Ordering::Relaxed)));
            std::fs::write(&part, wav(&self.render()))?;
            std::fs::rename(&part, &path)?;
        }
        Ok(path)
    }

    /// The sound in stereo, left and right in turn.
    pub fn render(self) -> Vec<f32> {
        let mut out = self.raw();
        let peak = out.iter().fold(0f32, |m, s| m.max(s.abs())).max(1e-6);
        // Sounds that go on are quieter than those that hit.
        let loud: f32 = if self.group() == Group::Nature { 0.6 } else { 0.85 };
        // A steady tone seems far louder than its peaks tell.
        let part = SR as usize / 2;
        let steady = out.chunks(part).map(|c| (c.iter().map(|s| s * s).sum::<f32>() / part as f32).sqrt()).fold(0f32, f32::max);
        let loud = loud.min(0.26 * peak / steady);
        let n = out.len() / 2;
        let soft = (n / 4).min(240);
        for (i, s) in out.iter_mut().enumerate() {
            let i = i / 2;
            // No clicks at either end.
            let edge = ((i + 1) as f32 / 24.0).min((n - i) as f32 / soft as f32).min(1.0);
            *s *= loud / peak * edge;
        }
        out
    }

    fn raw(self) -> Vec<f32> {
        let mut r = Noise(0x1234_5678 ^ (self as u32 + 1).wrapping_mul(0x9E37_79B1));
        match self {
            Effect::Whoosh => sweep(&mut r, 0.95, |k| (glide(k, &[(0.0, 260.0), (0.45, 2300.0), (1.0, 380.0)]), 1.1, bump(k, 0.45, 2.4))),
            Effect::Swoosh => sweep(&mut r, 0.42, |k| (glide(k, &[(0.0, 700.0), (0.6, 4800.0), (1.0, 2600.0)]), 1.4, bump(k, 0.55, 2.0))),
            Effect::Swish => sweep(&mut r, 0.26, |k| (glide(k, &[(0.0, 2600.0), (1.0, 8200.0)]), 0.9, bump(k, 0.35, 1.6))),
            Effect::Riser => {
                let mut air = sweep(&mut r, 3.0, |k| (glide(k, &[(0.0, 220.0), (1.0, 7800.0)]), 1.6, k * k));
                let mut phase = [0f32; 6];
                let mut f = [Filter::default(); 2];
                for (i, s) in air.chunks_exact_mut(2).enumerate() {
                    let k = i as f32 / (3.0 * SR);
                    let pitch = 110.0 * 2f32.powf(k * 3.0);
                    let mut saw = [0.0; 2];
                    for (n, p) in phase.iter_mut().enumerate() {
                        *p = (*p + pitch * (1.0 + (n as f32 - 2.5) * 0.006) / SR).fract();
                        saw[n % 2] += *p * 2.0 - 1.0;
                    }
                    for ch in 0..2 {
                        let tone = f[ch].low(saw[ch], 300.0 + 5200.0 * k * k, 0.9);
                        s[ch] = s[ch] * 0.8 + tone * 0.13 * k.powf(1.5);
                    }
                }
                air
            }
            Effect::Downer => {
                let mut phase = 0f32;
                let mut f = Filter::default();
                room(0.35, mono(1.8, |t| {
                    let k = t / 1.8;
                    phase = (phase + 520.0 * 2f32.powf(-3.6 * k) / SR).fract();
                    let tone = (phase * 2.0 - 1.0) * 0.6 + (phase * TAU).sin();
                    f.low(tone, 3000.0 * (1.0 - k) + 160.0, 0.8) * (1.0 - k).powf(0.7) * (t * 40.0).min(1.0)
                }))
            }
            Effect::Boom => {
                let mut hit = Drum::new(105.0, 34.0, 9.0);
                let mut f = Filter::default();
                room(0.4, mono(2.6, |t| (hit.next(t) * (-t * 1.9).exp() * 2.2).tanh() + f.low(r.next(), 420.0, 0.7) * (-t * 14.0).exp() * 0.8))
            }
            Effect::Impact => {
                let mut hit = Drum::new(160.0, 42.0, 14.0);
                let (mut f, mut g) = (Filter::default(), Filter::default());
                room(0.75, mono(2.4, |t| {
                    let metal: f32 = [317.0, 463.0, 741.0, 1129.0].iter().map(|f| (t * f * TAU).sin()).sum::<f32>() * 0.1 * (-t * 5.0).exp();
                    let n = r.next();
                    (hit.next(t) * (-t * 3.2).exp() * 2.6).tanh() + f.low(n, 1800.0, 0.8) * (-t * 22.0).exp() + g.high(n, 3000.0, 0.7) * (-t * 9.0).exp() * 0.25 + metal
                }))
            }
            Effect::Rewind => {
                let mut phase = 0f32;
                let mut f = Filter::default();
                mono(1.3, |t| {
                    let wobble = 1.0 + 0.45 * (t * 13.0 * TAU).sin();
                    phase = (phase + (900.0 + 1500.0 * t) * wobble / SR).fract();
                    let chatter = (phase * TAU).sin() * 0.6 + (phase * 2.7 * TAU).sin() * 0.3;
                    let gate = if (t * 26.0).fract() < 0.62 { 1.0 } else { 0.15 };
                    f.band(chatter * gate + r.next() * 0.25, 2100.0, 0.8) * bump(t / 1.3, 0.6, 1.3)
                })
            }
            Effect::Glitch => {
                let (mut held, mut left, mut pitch, mut on) = (0f32, 0u32, 200f32, true);
                let mut phase = 0f32;
                let mut out = mono(0.62, |_| {
                    if left == 0 {
                        left = (SR * (0.012 + 0.055 * r.unit())) as u32;
                        pitch = 90.0 * 2f32.powf(r.unit() * 5.0);
                        on = r.unit() < 0.72;
                    }
                    left -= 1;
                    phase = (phase + pitch / SR).fract();
                    if left.is_multiple_of(9) {
                        held = if phase < 0.5 { 0.6 } else { -0.6 } + r.next() * 0.35;
                    }
                    if on { held } else { 0.0 }
                });
                // Pieces jump from side to side.
                for (i, s) in out.chunks_exact_mut(2).enumerate() {
                    s[(i / 2100) % 2] *= 0.35;
                }
                out
            }
            Effect::Pop => {
                let mut phase = 0f32;
                mono(0.14, |t| {
                    phase += (380.0 + 900.0 * (1.0 - (-t * 55.0).exp())) / SR;
                    (phase * TAU).sin() * (t * 900.0).min(1.0) * (-t * 38.0).exp()
                })
            }
            Effect::Click => {
                let mut f = Filter::default();
                mono(0.05, |t| f.band(r.next(), 3200.0, 1.6) * (-t * 260.0).exp() + (t * 1900.0 * TAU).sin() * (-t * 190.0).exp() * 0.5)
            }
            Effect::Typing => {
                let mut out = silence(1.9);
                let mut at = 0.03;
                while at < 1.75 {
                    let (low, loud) = (1500.0 + 1300.0 * r.unit(), 0.55 + 0.45 * r.unit());
                    let mut f = Filter::default();
                    let key = mono(0.09, |t| {
                        // Down, and the key coming back up.
                        let up = if t > 0.055 { (-(t - 0.055) * 330.0).exp() * 0.35 } else { 0.0 };
                        f.band(r.next(), low, 1.3) * ((-t * 210.0).exp() + up) + (t * 210.0 * TAU).sin() * (-t * 90.0).exp() * 0.35
                    });
                    put(&mut out, &key, at, loud, (r.unit() - 0.5) * 0.5);
                    at += 0.075 + 0.11 * r.unit() + if r.unit() < 0.14 { 0.14 } else { 0.0 };
                }
                out
            }
            Effect::Notification => room(0.25, notes(1.3, &[(0.0, 1318.5), (0.13, 1760.0)], |t, f| bell(t, f, 5.0))),
            Effect::Message => {
                let mut phase = 0f32;
                mono(0.34, |t| {
                    let f = if t < 0.09 { 620.0 } else { 930.0 };
                    phase += f / SR;
                    let age = if t < 0.09 { t } else { t - 0.09 };
                    ((phase * TAU).sin() + 0.25 * (phase * 2.0 * TAU).sin()) * (age * 260.0).min(1.0) * (-age * 13.0).exp()
                })
            }
            Effect::Success => room(0.3, notes(1.7, &[(0.0, 523.25), (0.1, 659.25), (0.2, 783.99), (0.3, 1046.5)], |t, f| bell(t, f, 3.4))),
            Effect::Error => {
                let mut f = Filter::default();
                mono(0.52, |t| {
                    let on = t < 0.17 || (0.24..0.5).contains(&t);
                    let v = ((t * 155.0).fract() * 2.0 - 1.0) + ((t * 116.0).fract() * 2.0 - 1.0);
                    f.low(if on { v } else { 0.0 }, 1500.0, 0.8)
                })
            }
            Effect::Camera => {
                let (mut f, mut g) = (Filter::default(), Filter::default());
                mono(0.34, |t| {
                    let shut = |at: f32, k: f32| if t >= at { (-(t - at) * k).exp() } else { 0.0 };
                    let n = r.next();
                    f.band(n, 2700.0, 1.1) * (shut(0.0, 160.0) + 0.9 * shut(0.115, 120.0)) + g.band(n, 6200.0, 1.4) * (0.5 * shut(0.02, 60.0) + 0.35 * shut(0.14, 45.0)) + (t * 320.0 * TAU).sin() * 0.4 * (shut(0.0, 90.0) + shut(0.115, 80.0))
                })
            }
            Effect::Beep => mono(1.0, |t| (t * 1000.0 * TAU).sin()),
            Effect::Boing => {
                let mut phase = 0f32;
                mono(1.0, |t| {
                    // A spring that swings slower and slower.
                    let f = 190.0 + 130.0 * (-t * 2.2).exp() * (t * 62.0 / (1.0 + t * 0.7)).cos() + 60.0 * t;
                    phase += f / SR;
                    ((phase * TAU).sin() + 0.5 * (phase * 2.0 * TAU).sin() + 0.25 * (phase * 3.0 * TAU).sin()) * (t * 300.0).min(1.0) * (-t * 3.6).exp()
                })
            }
            Effect::SlideUp | Effect::SlideDown => {
                let up = self == Effect::SlideUp;
                let mut phase = 0f32;
                let mut air = Filter::default();
                mono(0.95, |t| {
                    let k = t / 0.95;
                    let k = if up { k } else { 1.0 - k };
                    phase += (480.0 * 2f32.powf(k * 1.9) + 9.0 * (t * 6.5 * TAU).sin()) / SR;
                    ((phase * TAU).sin() + 0.12 * (phase * 2.0 * TAU).sin() + air.band(r.next(), 2600.0, 1.0) * 0.06) * (t * 45.0).min(1.0) * ((0.95 - t) * 16.0).min(1.0)
                })
            }
            Effect::Coin => notes(0.85, &[(0.0, 987.77), (0.075, 1318.5)], |t, f| if f < 1000.0 { square(t, f) * if t < 0.075 { 1.0 } else { 0.0 } } else { square(t, f) * (-t * 5.0).exp() }),
            Effect::PowerUp => {
                let up: Vec<(f32, f32)> = (0..12).map(|i| (i as f32 * 0.055, 261.63 * 2f32.powf([0, 4, 7, 12, 5, 9, 12, 17, 7, 11, 14, 19][i] as f32 / 12.0))).collect();
                notes(0.95, &up, |t, f| square(t, f) * if t < 0.055 || f > 780.0 { (-t * 6.0).exp() } else { 0.0 })
            }
            Effect::GameOver => {
                let down = [(0.0, 523.25), (0.2, 392.0), (0.4, 329.63), (0.6, 440.0), (0.73, 493.88), (0.86, 440.0), (1.0, 415.3), (1.13, 466.16), (1.26, 415.3), (1.4, 392.0)];
                notes(2.3, &down, |t, f| {
                    let long = if f == 392.0 { 0.75 } else { 0.13 };
                    square(t, f) * ((long - t) * 60.0).clamp(0.0, 1.0) * (-t * 1.4).exp()
                })
            }
            Effect::Laser => {
                let mut phase = 0f32;
                mono(0.42, |t| {
                    phase = (phase + (180.0 + 2900.0 * (-t * 13.0).exp()) / SR).fract();
                    ((phase * 2.0 - 1.0) * 0.55 + (phase * TAU).sin()) * (-t * 7.5).exp()
                })
            }
            Effect::Bubbles => {
                let mut out = silence(2.2);
                for _ in 0..19 {
                    let (f, loud, at) = (260.0 + 620.0 * r.unit(), 0.35 + 0.65 * r.unit(), r.unit() * 1.95);
                    let mut phase = 0f32;
                    let one = mono(0.16, |t| {
                        phase += f * (1.0 + 7.0 * t) / SR;
                        (phase * TAU).sin() * (t * 260.0).min(1.0) * (-t * 26.0).exp()
                    });
                    put(&mut out, &one, at, loud, (r.unit() - 0.5) * 1.4);
                }
                room(0.15, out)
            }
            Effect::Magic => {
                let mut out = silence(2.4);
                // Up a scale without a wrong note.
                const STEPS: [f32; 5] = [0.0, 2.0, 4.0, 7.0, 9.0];
                for i in 0..34 {
                    let note = 72.0 + STEPS[i % 5] + 12.0 * (i / 5 % 3) as f32 + if r.unit() < 0.3 { 12.0 } else { 0.0 };
                    let f = 440.0 * 2f32.powf((note - 69.0) / 12.0);
                    let one = mono(0.9, |t| bell(t, f, 6.5));
                    put(&mut out, &one, i as f32 * 0.036 + 0.02 * r.unit(), 0.25 + 0.4 * r.unit(), (r.unit() - 0.5) * 1.6);
                }
                room(0.6, out)
            }
            Effect::SadTrombone => {
                let mut out = silence(3.3);
                for (i, (at, note, long)) in [(0.0, 58.0f32, 0.42f32), (0.5, 57.0, 0.42), (1.0, 56.0, 0.42), (1.5, 55.0, 1.6)].into_iter().enumerate() {
                    let f = 440.0 * 2f32.powf((note - 69.0) / 12.0);
                    let (mut phase, mut mouth) = (0f32, Filter::default());
                    let one = mono(long, |t| {
                        let last = i == 3;
                        let vibrato = if last { 0.028 * (t * 5.5 * TAU).sin() * (t * 2.0).min(1.0) } else { 0.0 };
                        let fall = if last { 1.0 - 0.05 * (t / long) } else { 1.0 - 0.03 * (-t * 25.0).exp() };
                        phase = (phase + f * (1.0 + vibrato) * fall / SR).fract();
                        // "Wah": the mouth opens and closes.
                        let open = 380.0 + 1500.0 * bump(t / long, 0.4, 1.0);
                        mouth.low(phase * 2.0 - 1.0, open, 1.6) * (t * 30.0).min(1.0) * ((long - t) * 14.0).min(1.0)
                    });
                    put(&mut out, &one, at, 1.0, 0.0);
                }
                room(0.3, out)
            }
            Effect::Joke => {
                let mut out = silence(2.3);
                for (at, from) in [(0.0, 210.0), (0.2, 160.0)] {
                    let mut hit = Drum::new(from, from * 0.55, 16.0);
                    let mut f = Filter::default();
                    let one = mono(0.4, |t| hit.next(t) * (-t * 11.0).exp() + f.band(r.next(), 1700.0, 0.8) * (-t * 60.0).exp() * 0.8);
                    put(&mut out, &one, at, 0.95, 0.0);
                }
                let mut kick = Drum::new(140.0, 48.0, 22.0);
                put(&mut out, &mono(0.4, |t| kick.next(t) * (-t * 9.0).exp()), 0.5, 0.8, 0.0);
                put(&mut out, &cymbal(&mut r, 1.7, 2.6), 0.5, 0.65, 0.1);
                out
            }
            Effect::Kick => {
                let mut hit = Drum::new(170.0, 47.0, 26.0);
                let mut f = Filter::default();
                mono(0.5, |t| (hit.next(t) * (-t * 8.5).exp() * 1.7).tanh() + f.high(r.next(), 2500.0, 0.7) * (-t * 320.0).exp() * 0.35)
            }
            Effect::Snare => snare(&mut r, 0.4, 13.0),
            Effect::Clap => clap(&mut r, 0.4),
            Effect::HiHat => {
                let mut c = cymbal(&mut r, 0.2, 34.0);
                let mut f = [Filter::default(); 2];
                c.iter_mut().enumerate().for_each(|(i, s)| *s = f[i % 2].high(*s, 7000.0, 0.8));
                c
            }
            Effect::Crash => cymbal(&mut r, 2.8, 1.7),
            Effect::DrumRoll => {
                let mut out = silence(3.9);
                let mut at = 0.0;
                while at < 2.35 {
                    let one = snare(&mut r, 0.16, 26.0);
                    put(&mut out, &one, at, 0.2 + 0.5 * (at / 2.35).powi(2) + 0.08 * r.unit(), (r.unit() - 0.5) * 0.3);
                    at += 0.036 + 0.006 * r.unit();
                }
                let mut kick = Drum::new(150.0, 48.0, 22.0);
                put(&mut out, &mono(0.5, |t| kick.next(t) * (-t * 8.0).exp()), 2.4, 1.0, 0.0);
                put(&mut out, &cymbal(&mut r, 1.5, 2.8), 2.4, 0.75, 0.0);
                out
            }
            Effect::Applause => {
                let mut out = silence(5.0);
                for _ in 0..42 {
                    // Everybody has their own hands and their own rhythm.
                    let (pace, tone, side, loud) = (0.17 + 0.12 * r.unit(), 850.0 + 1500.0 * r.unit(), (r.unit() - 0.5) * 1.8, 0.2 + 0.8 * r.unit());
                    let mut at = r.unit() * 0.45;
                    let stop = 3.3 + 1.5 * r.unit();
                    while at < stop {
                        let mut f = Filter::default();
                        let one = mono(0.05, |t| f.band(r.next(), tone, 1.1) * (t * 1500.0).min(1.0) * (-t * 95.0).exp());
                        let fade = (at * 2.5 + 0.3).min(1.0) * ((4.9 - at) / 1.6).min(1.0);
                        put(&mut out, &one, at, loud * fade, side);
                        at += pace * (0.9 + 0.2 * r.unit());
                    }
                }
                room(0.45, out)
            }
            Effect::Heartbeat => {
                let mut out = silence(3.6);
                for i in 0..4 {
                    for (at, loud) in [(0.0, 1.0), (0.24, 0.72)] {
                        let mut hit = Drum::new(78.0, 40.0, 16.0);
                        put(&mut out, &mono(0.34, |t| hit.next(t) * (t * 90.0).min(1.0) * (-t * 13.0).exp()), i as f32 * 0.88 + at + 0.02, loud, 0.0);
                    }
                }
                out
            }
            Effect::Clock => {
                let mut out = silence(4.0);
                for i in 0..8 {
                    let tone = if i % 2 == 0 { 2300.0 } else { 1750.0 };
                    let mut f = Filter::default();
                    let one = mono(0.09, |t| f.band(r.next(), tone, 3.0) * (-t * 130.0).exp() + (t * tone * TAU).sin() * (-t * 170.0).exp() * 0.5);
                    put(&mut out, &one, i as f32 * 0.5 + 0.01, 1.0, 0.0);
                }
                room(0.12, out)
            }
            Effect::DoorBell => room(0.2, notes(2.6, &[(0.0, 659.25), (0.62, 523.25)], |t, f| bell(t, f, 2.1))),
            Effect::Bell => room(0.35, mono(4.2, |t| {
                // The overtones of a church bell.
                [(0.5, 0.6, 0.55), (1.0, 1.0, 0.8), (1.19, 0.7, 1.1), (1.5, 0.45, 1.4), (2.0, 0.6, 1.3), (2.66, 0.35, 2.1), (4.0, 0.22, 3.2)].iter().map(|(m, a, d)| (t * 311.0 * m * TAU).sin() * a * (-t * d).exp()).sum::<f32>() * (t * 700.0).min(1.0)
            })),
            Effect::Phone => mono(2.4, |t| {
                let on = (t % 1.2) < 0.8;
                let ring = if ((t % 1.2) * 20.0).fract() < 0.5 { 1050.0 } else { 1330.0 };
                if on { ((t * ring * TAU).sin() + 0.3 * (t * ring * 2.0 * TAU).sin()) * 0.7 } else { 0.0 }
            }),
            Effect::Alarm => mono(2.4, |t| {
                let k = t % 0.8;
                let on = k < 0.44 && (k * 9.0).fract() < 0.55;
                if on { square(t, 2050.0) * 0.6 + (t * 2050.0 * TAU).sin() } else { 0.0 }
            }),
            Effect::Siren => {
                let (mut phase, mut f) = (0f32, Filter::default());
                room(0.25, mono(4.0, |t| {
                    let k = 0.5 - 0.5 * (t * 0.5 * TAU).cos();
                    phase = (phase + (620.0 + 820.0 * k) / SR).fract();
                    f.low(phase * 2.0 - 1.0, 2600.0, 0.8) * (t * 6.0).min(1.0) * ((4.0 - t) * 3.0).min(1.0)
                }))
            }
            Effect::Rain => {
                let (mut hiss, mut body) = ([Filter::default(); 2], [Filter::default(); 2]);
                let mut out = stereo(10.0, |_, ch| {
                    let n = r.next();
                    hiss[ch].band(n, 5200.0, 0.4) * 0.5 + body[ch].band(n, 900.0, 0.5) * 0.35
                });
                for _ in 0..900 {
                    let (f, at, loud) = (1400.0 + 4200.0 * r.unit(), r.unit() * 9.9, r.unit().powi(3));
                    let drop = mono(0.02, |t| (t * f * TAU).sin() * (-t * 320.0).exp());
                    put(&mut out, &drop, at, loud * 0.8, (r.unit() - 0.5) * 2.0);
                }
                looped(out)
            }
            Effect::Thunder => {
                let (mut f, mut g) = ([Filter::default(); 2], [Filter::default(); 2]);
                let rolls: Vec<(f32, f32, f32)> = (0..9).map(|i| (0.12 + i as f32 * 0.42 + 0.3 * r.unit(), 0.3 + 0.7 * r.unit(), 1.6 + 2.0 * r.unit())).collect();
                room(0.6, stereo(6.0, |t, ch| {
                    let n = r.next();
                    let crack = (-t * 9.0).exp() * if t < 0.25 { 0.5 + 0.5 * (t * 90.0).sin().abs() } else { 1.0 };
                    let roll: f32 = rolls.iter().filter(|x| t >= x.0).map(|x| x.1 * ((t - x.0) * 14.0).min(1.0) * (-(t - x.0) * x.2).exp()).sum();
                    let k = 1.0 - t / 6.0;
                    f[ch].low(n, 110.0 + 260.0 * k * k, 0.7) * roll * 3.2 + g[ch].low(n, 2600.0, 0.7) * crack * 0.7
                }))
            }
            Effect::Wind => {
                let (mut f, mut g) = ([Filter::default(); 2], [Filter::default(); 2]);
                looped(stereo(11.0, |t, ch| {
                    let side = ch as f32 * 0.7;
                    let gust = 0.55 + 0.3 * (t * 0.9 + side).sin() + 0.15 * (t * 2.3 + side * 2.0).sin();
                    let n = r.next();
                    f[ch].band(n, 260.0 + 480.0 * gust, 2.6) * gust + g[ch].low(n, 220.0, 0.7) * 0.5 * gust
                }))
            }
            Effect::Waves => {
                let (mut f, mut g) = ([Filter::default(); 2], [Filter::default(); 2]);
                looped(stereo(13.0, |t, ch| {
                    let swell = |t: f32| {
                        let k = (t / 6.0).rem_euclid(1.0);
                        if k < 0.32 { (k / 0.32).powi(2) } else { (1.0 - (k - 0.32) / 0.68).powf(2.2) }
                    };
                    let (a, b) = (swell(t + ch as f32 * 0.25), swell(t + 2.9));
                    let n = r.next();
                    f[ch].low(n, 380.0 + 3600.0 * a, 0.6) * (0.12 + 0.75 * a) + g[ch].low(n, 260.0 + 900.0 * b, 0.6) * (0.1 + 0.5 * b)
                }))
            }
            Effect::Fire => {
                let mut f = [Filter::default(); 2];
                let mut out = stereo(10.0, |t, ch| f[ch].low(r.next(), 300.0 + 90.0 * (t * 3.1).sin(), 0.6) * 0.55);
                for _ in 0..260 {
                    let (tone, at, loud, dry) = (900.0 + 4200.0 * r.unit(), r.unit() * 9.9, r.unit().powi(4), 260.0 + 700.0 * r.unit());
                    let mut g = Filter::default();
                    let snap = mono(0.03, |t| g.band(r.next(), tone, 1.2) * (-t * dry).exp());
                    put(&mut out, &snap, at, 0.15 + 2.4 * loud, (r.unit() - 0.5) * 1.2);
                }
                looped(out)
            }
            Effect::Crickets => {
                let mut out = silence(9.0);
                for i in 0..5 {
                    let (f, side, loud, pace) = (3900.0 + 260.0 * i as f32, (r.unit() - 0.5) * 1.8, 0.35 + 0.65 * r.unit(), 0.62 + 0.3 * r.unit());
                    let mut at = r.unit() * pace;
                    while at < 8.6 {
                        // Three quick chirps, a rest.
                        let one = mono(0.19, |t| {
                            let k = (t / 0.063).fract();
                            (t * f * TAU).sin() * (k * PI).sin().max(0.0).powf(1.5) * (0.6 + 0.4 * (t * 190.0 * TAU).sin())
                        });
                        put(&mut out, &one, at, loud, side);
                        at += pace * (0.95 + 0.1 * r.unit());
                    }
                }
                out
            }
        }
    }
}

/// Random numbers that are the same every time.
struct Noise(u32);

impl Noise {
    /// From -1 to 1.
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) as f32 / 8_388_608.0 - 1.0
    }

    /// From 0 to 1.
    fn unit(&mut self) -> f32 {
        self.next() * 0.5 + 0.5
    }
}

/// A filter whose frequency can change all the time.
#[derive(Clone, Copy, Default)]
struct Filter {
    a: f32,
    b: f32,
}

impl Filter {
    /// What is under, around and over `freq`.
    fn run(&mut self, x: f32, freq: f32, q: f32) -> (f32, f32, f32) {
        let g = (PI * freq.clamp(10.0, SR * 0.45) / SR).tan();
        let k = 1.0 / q;
        let high = (x - (g + k) * self.a - self.b) / (1.0 + g * (g + k));
        let band = g * high + self.a;
        let low = g * band + self.b;
        self.a = g * high + band;
        self.b = g * band + low;
        (low, band * k, high)
    }

    fn low(&mut self, x: f32, freq: f32, q: f32) -> f32 {
        self.run(x, freq, q).0
    }

    fn band(&mut self, x: f32, freq: f32, q: f32) -> f32 {
        self.run(x, freq, q).1
    }

    fn high(&mut self, x: f32, freq: f32, q: f32) -> f32 {
        self.run(x, freq, q).2
    }
}

/// A skin that is hit: its pitch drops from one to the other.
struct Drum {
    from: f32,
    to: f32,
    drop: f32,
    phase: f32,
}

impl Drum {
    fn new(from: f32, to: f32, drop: f32) -> Drum {
        Drum { from, to, drop, phase: 0.0 }
    }

    fn next(&mut self, t: f32) -> f32 {
        self.phase += (self.to + (self.from - self.to) * (-t * self.drop).exp()) / SR;
        (self.phase * TAU).sin()
    }
}

fn silence(seconds: f32) -> Vec<f32> {
    vec![0.0; (seconds * SR) as usize * 2]
}

/// The same on both sides.
fn mono(seconds: f32, mut f: impl FnMut(f32) -> f32) -> Vec<f32> {
    (0..(seconds * SR) as usize).flat_map(|i| [f(i as f32 / SR); 2]).collect()
}

fn stereo(seconds: f32, mut f: impl FnMut(f32, usize) -> f32) -> Vec<f32> {
    let mut out = silence(seconds);
    out.iter_mut().enumerate().for_each(|(i, s)| *s = f((i / 2) as f32 / SR, i % 2));
    out
}

/// Adds `sound` at `at` seconds, `side` from -1 (left) to 1 (right).
fn put(out: &mut [f32], sound: &[f32], at: f32, loud: f32, side: f32) {
    let from = (at * SR) as usize * 2;
    let gain = [(1.0 - side).clamp(0.0, 1.0) * loud, (1.0 + side).clamp(0.0, 1.0) * loud];
    if from < out.len() {
        out[from..].iter_mut().zip(sound).enumerate().for_each(|(i, (o, s))| *o += s * gain[i % 2]);
    }
}

/// Notes that begin one after the other and ring on.
fn notes(seconds: f32, list: &[(f32, f32)], f: impl Fn(f32, f32) -> f32) -> Vec<f32> {
    let mut out = silence(seconds);
    for (at, pitch) in list {
        let one = mono(seconds - at, |t| f(t, *pitch) * (t * 900.0).min(1.0));
        put(&mut out, &one, *at, 1.0, 0.0);
    }
    out
}

fn bell(t: f32, f: f32, decay: f32) -> f32 {
    [(1.0, 1.0, 1.0), (2.0, 0.35, 1.6), (3.01, 0.18, 2.4), (5.2, 0.07, 4.5)].iter().map(|(m, a, d)| (t * f * m * TAU).sin() * a * (-t * decay * d).exp()).sum()
}

fn square(t: f32, f: f32) -> f32 {
    // Rounded a little: the hard edges would whistle.
    ((t * f * TAU).sin() * 4.0).tanh() * 0.5
}

/// Moving air: noise around a frequency, `f` gives it with its width and
/// loudness from start (0) to end (1). It passes from left to right.
fn sweep(r: &mut Noise, seconds: f32, f: impl Fn(f32) -> (f32, f32, f32)) -> Vec<f32> {
    let mut filters = [Filter::default(); 2];
    stereo(seconds, |t, ch| {
        let k = t / seconds;
        let (freq, q, loud) = f(k);
        let side = if ch == 0 { 1.0 - 0.6 * k } else { 0.4 + 0.6 * k };
        filters[ch].band(r.next(), freq, q) * loud * side
    })
}

/// Goes through the given places (0..1) and values, in even steps to the ear.
fn glide(k: f32, points: &[(f32, f32)]) -> f32 {
    let i = points.iter().position(|p| p.0 >= k).unwrap_or(points.len() - 1).max(1);
    let (a, b) = (points[i - 1], points[i]);
    let u = ((k - a.0) / (b.0 - a.0)).clamp(0.0, 1.0);
    a.1 * (b.1 / a.1).powf(u)
}

/// Up to full at `top` (0..1) and down again.
fn bump(k: f32, top: f32, sharp: f32) -> f32 {
    let u = if k < top { k / top } else { (1.0 - k) / (1.0 - top) };
    (u.clamp(0.0, 1.0) * PI / 2.0).sin().powf(sharp)
}

fn cymbal(r: &mut Noise, seconds: f32, decay: f32) -> Vec<f32> {
    let mut f = [Filter::default(); 2];
    const METAL: [f32; 6] = [2043.0, 3017.0, 3659.0, 5231.0, 5407.0, 8003.0];
    stereo(seconds, |t, ch| {
        let ring: f32 = METAL.iter().enumerate().map(|(i, m)| square(t + ch as f32 * 0.0007 * i as f32, *m)).sum::<f32>() / 4.0;
        f[ch].high(r.next() + ring, 4300.0, 0.7) * ((-t * decay).exp() + 0.6 * (-t * decay * 9.0).exp())
    })
}

fn snare(r: &mut Noise, seconds: f32, decay: f32) -> Vec<f32> {
    let mut hit = Drum::new(280.0, 185.0, 45.0);
    let mut f = Filter::default();
    mono(seconds, |t| hit.next(t) * (-t * decay * 1.7).exp() * 0.7 + f.high(r.next(), 1600.0, 0.8) * (-t * decay).exp() * 0.75)
}

fn clap(r: &mut Noise, seconds: f32) -> Vec<f32> {
    let mut f = Filter::default();
    room(0.2, mono(seconds, |t| {
        // Several hands, never quite together.
        let hits: f32 = [0.0, 0.011, 0.023].iter().filter(|a| t >= **a).map(|a| (-(t - a) * 210.0).exp()).sum::<f32>();
        let tail = if t >= 0.032 { (-(t - 0.032) * 24.0).exp() } else { 0.0 };
        f.band(r.next(), 1250.0, 0.9) * (hits + tail)
    }))
}

fn room(amount: f32, mut sound: Vec<f32>) -> Vec<f32> {
    let mut chain = Chain::new(&SoundFx { reverb: amount, ..SoundFx::default() });
    for s in sound.chunks_exact_mut(2) {
        let out = chain.run([s[0], s[1]]);
        s.copy_from_slice(&out);
    }
    sound
}

/// Blends the last second into the first, so that it can play again and
/// again without a gap.
fn looped(mut sound: Vec<f32>) -> Vec<f32> {
    let over = SR as usize * 2;
    let keep = sound.len() - over;
    for i in 0..over {
        let k = (i / 2) as f32 / SR;
        sound[i] = sound[i] * k.sqrt() + sound[keep + i] * (1.0 - k).sqrt();
    }
    sound.truncate(keep);
    sound
}

/// A sound file: 16 bit, stereo.
pub fn wav(samples: &[f32]) -> Vec<u8> {
    let size = samples.len() as u32 * 2;
    let mut out = Vec::with_capacity(44 + size as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + size).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    out.extend_from_slice(&(SAMPLE_RATE * 4).to_le_bytes());
    out.extend_from_slice(&4u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&size.to_le_bytes());
    out.extend(samples.iter().flat_map(|s| ((s.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes()));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use rayon::prelude::*;

    #[test]
    fn every_sound_can_be_heard() {
        Effect::ALL.par_iter().for_each(|e| {
            let s = e.render();
            let seconds = s.len() as f32 / 2.0 / SR;
            assert!((0.04..13.0).contains(&seconds), "{e:?} lasts {seconds}");
            assert!(s.iter().all(|v| v.is_finite()), "{e:?}");
            let peak = s.iter().fold(0f32, |m, v| m.max(v.abs()));
            assert!((0.3..=0.87).contains(&peak), "{e:?} peaks at {peak}");
            // Both ends are silent.
            assert!(s[0].abs() < 0.05 && s[s.len() - 1].abs() < 0.05, "{e:?} clicks");
            // It begins soon.
            let begin = s.iter().position(|v| v.abs() > peak * 0.05).unwrap() as f32 / 2.0 / SR;
            assert!(begin < 0.4 || *e == Effect::Riser, "{e:?} begins after {begin}");
            let middle = s.iter().sum::<f32>() / s.len() as f32;
            assert!(middle.abs() < 0.02, "{e:?} is off centre by {middle}");
        });
        let grouped: usize = Group::ALL.iter().map(|g| Effect::ALL.iter().filter(|e| e.group() == *g).count()).sum();
        assert_eq!(grouped, Effect::ALL.len());
        assert!(Effect::ALL.iter().enumerate().all(|(i, e)| !Effect::ALL[..i].contains(e)));
    }

    #[test]
    fn files_are_made_once() {
        let folder = std::env::temp_dir().join(format!("sounds-{}", std::process::id()));
        let path = Effect::Pop.file(&folder).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(&bytes[..4], b"RIFF");
        assert_eq!(bytes.len(), 44 + Effect::Pop.render().len() * 2);
        assert_eq!(path.file_name().unwrap(), "Pop.wav");
        std::fs::write(&path, b"kept").unwrap();
        assert_eq!(std::fs::read(Effect::Pop.file(&folder).unwrap()).unwrap(), b"kept");
        std::fs::remove_dir_all(folder).unwrap();
    }
}
