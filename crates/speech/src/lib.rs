//! Writes down what is said in a recording, with the time of every word. All
//! of it happens on the device: the model is OpenAI's Whisper "base", which
//! knows 99 languages, and nothing is sent anywhere.

mod math;
mod mel;
mod model;
mod words;

pub use mel::{RATE, STEP};
use model::{Heard, Model, Page, FRAMES, PIECES};
use std::ops::Range;
use std::sync::OnceLock;

// The pieces that are not part of the text.
const END: usize = 50_257;
const BEGIN: usize = 50_258;
const FIRST_LANGUAGE: usize = 50_259;
const TRANSLATE: usize = 50_358;
const TRANSCRIBE: usize = 50_359;
const NOTHING_SAID: usize = 50_362;
/// The first of the pieces that say when: each is a fiftieth of a second on.
const TIME: usize = 50_364;
/// Every piece there is.
const ALL: usize = TIME + 1501;

/// Pieces that describe sounds rather than speech, like brackets and notes.
const NOT_SPEECH: [u16; 82] = [
    1, 2, 7, 8, 9, 10, 14, 25, 26, 27, 28, 29, 31, 58, 59, 60, 61, 62, 63, 90, 91, 92, 93, 359, 503, 522, 542, 873, 893, 902, 918, 922, 931, 1350, 1853, 1982, 2460, 2627, 3246, 3253, 3268, 3536, 3846, 3961, 4183, 4667, 6585, 6647,
    7273, 9061, 9383, 10428, 10929, 11938, 12033, 12331, 12562, 13793, 14157, 14635, 15265, 15618, 16553, 16604, 18362, 18956, 20075, 21675, 22520, 26130, 26161, 26435, 28279, 29464, 31650, 32302, 32470, 36865, 42863, 47425, 49870, 50254,
];

/// The languages, in the model's order: short name, own name.
pub const LANGUAGES: [(&str, &str); 99] = [
    ("en", "English"), ("zh", "中文"), ("de", "Deutsch"), ("es", "Español"), ("ru", "Русский"), ("ko", "한국어"), ("fr", "Français"), ("ja", "日本語"), ("pt", "Português"), ("tr", "Türkçe"), ("pl", "Polski"),
    ("ca", "Català"), ("nl", "Nederlands"), ("ar", "العربية"), ("sv", "Svenska"), ("it", "Italiano"), ("id", "Bahasa Indonesia"), ("hi", "हिन्दी"), ("fi", "Suomi"), ("vi", "Tiếng Việt"), ("he", "עברית"),
    ("uk", "Українська"), ("el", "Ελληνικά"), ("ms", "Bahasa Melayu"), ("cs", "Čeština"), ("ro", "Română"), ("da", "Dansk"), ("hu", "Magyar"), ("ta", "தமிழ்"), ("no", "Norsk"), ("th", "ไทย"), ("ur", "اردو"),
    ("hr", "Hrvatski"), ("bg", "Български"), ("lt", "Lietuvių"), ("la", "Latina"), ("mi", "Māori"), ("ml", "മലയാളം"), ("cy", "Cymraeg"), ("sk", "Slovenčina"), ("te", "తెలుగు"), ("fa", "فارسی"), ("lv", "Latviešu"),
    ("bn", "বাংলা"), ("sr", "Српски"), ("az", "Azərbaycan"), ("sl", "Slovenščina"), ("kn", "ಕನ್ನಡ"), ("et", "Eesti"), ("mk", "Македонски"), ("br", "Brezhoneg"), ("eu", "Euskara"), ("is", "Íslenska"), ("hy", "Հայերեն"),
    ("ne", "नेपाली"), ("mn", "Монгол"), ("bs", "Bosanski"), ("kk", "Қазақ"), ("sq", "Shqip"), ("sw", "Kiswahili"), ("gl", "Galego"), ("mr", "मराठी"), ("pa", "ਪੰਜਾਬੀ"), ("si", "සිංහල"), ("km", "ខ្មែរ"), ("sn", "chiShona"),
    ("yo", "Yorùbá"), ("so", "Soomaali"), ("af", "Afrikaans"), ("oc", "Occitan"), ("ka", "ქართული"), ("be", "Беларуская"), ("tg", "Тоҷикӣ"), ("sd", "سنڌي"), ("gu", "ગુજરાતી"), ("am", "አማርኛ"), ("yi", "ייִדיש"),
    ("lo", "ລາວ"), ("uz", "Oʻzbekcha"), ("fo", "Føroyskt"), ("ht", "Kreyòl ayisyen"), ("ps", "پښتو"), ("tk", "Türkmençe"), ("nn", "Nynorsk"), ("mt", "Malti"), ("sa", "संस्कृतम्"), ("lb", "Lëtzebuergesch"),
    ("my", "မြန်မာ"), ("bo", "བོད་ཡིག"), ("tl", "Tagalog"), ("mg", "Malagasy"), ("as", "অসমীয়া"), ("tt", "Татар"), ("haw", "ʻŌlelo Hawaiʻi"), ("ln", "Lingála"), ("ha", "Hausa"), ("ba", "Башҡорт"), ("jw", "Basa Jawa"),
    ("su", "Basa Sunda"),
];

/// A word, or in languages without spaces a letter or a few, and when it was
/// said, in seconds. A space at its beginning is part of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub text: String,
    pub start: f64,
    pub end: f64,
}

/// What is wanted.
#[derive(Clone, Copy, Debug, Default)]
pub struct Ask {
    /// The language as its place in [`LANGUAGES`]; found out when missing.
    pub language: Option<usize>,
    /// English words, whatever is spoken.
    pub into_english: bool,
}

pub struct Speech {
    model: Model,
}

/// A text the model wrote.
struct Text {
    pieces: Vec<usize>,
    /// For each piece, and for the end, where on the page the model was when
    /// it thought of it.
    places: Vec<usize>,
    page: Page,
    /// How sure it was, on average, as a logarithm.
    sure: f32,
}

impl Speech {
    /// `model` is the file that `tools/speech_model.py` makes.
    pub fn new(model: &[u8]) -> Result<Self, String> {
        in_pool(|| Ok(Speech { model: Model::new(model)? }))
    }

    /// Writes down what is said in `sound` ([`RATE`] numbers a second).
    /// `voice` says for every [`STEP`] of it how likely somebody speaks.
    /// `carry_on` is told how much is done and can stop it: then nothing is
    /// returned. The language that was heard comes with the words.
    pub fn write_down(&self, sound: &[f32], voice: &[f32], ask: Ask, carry_on: &mut (dyn FnMut(f32) -> bool + Send)) -> Option<(usize, Vec<Word>)> {
        in_pool(|| {
            let parts = stretches(voice);
            let all = voice.len();
            let mut language = ask.language;
            let mut votes = vec![0f32; LANGUAGES.len()];
            let mut words: Vec<Word> = Vec::new();
            for whole in parts {
                let mut from = whole.start;
                while from < whole.end {
                    // Not so much that only a few words are left over: those
                    // are hard to understand on their own.
                    let left = whole.end - from;
                    let part = from..from + if left <= FRAMES { left } else { FRAMES.min(left - FRAMES / 3) };
                    let share = |of: f32| (part.start as f32 + of * part.len() as f32) / all as f32;
                    let picture = mel::picture(&sound[(part.start * STEP).min(sound.len())..(part.end * STEP).min(sound.len())], FRAMES);
                    let heard = self.model.listen(&picture, part.len(), &mut |p| carry_on(share(p * 0.5)))?;
                    let mut page = self.model.page();
                    let mut scores = self.model.read(&heard, &mut page, BEGIN);
                    math::softmax(&mut scores);
                    let nothing = scores[NOTHING_SAID];
                    let spoken = language.unwrap_or_else(|| {
                        // Every stretch has a vote; one that is hard to
                        // understand does not switch the language.
                        let sum: f32 = scores[FIRST_LANGUAGE..FIRST_LANGUAGE + LANGUAGES.len()].iter().sum();
                        for (v, s) in votes.iter_mut().zip(&scores[FIRST_LANGUAGE..]) {
                            *v += s / sum * part.len() as f32;
                        }
                        most(&votes)
                    });
                    if votes.iter().sum::<f32>() > 6000.0 {
                        language = Some(spoken);
                    }
                    self.model.read(&heard, &mut page, FIRST_LANGUAGE + spoken);
                    // About three words a second, for the progress.
                    let guess = (part.len() as f32 / 25.0).max(10.0);
                    let mut on = |pieces: usize| carry_on(share(0.5 + 0.5 * (pieces as f32 / guess).min(1.0)));
                    let task = if ask.into_english { TRANSLATE } else { TRANSCRIBE };
                    let text = self.best_text(&heard, &page, task, part.len(), &mut on)?;
                    from = part.end;
                    let Some(text) = text.filter(|t| nothing < 0.6 || t.sure > -1.0) else { continue };
                    let mut new = self.timed(&text, &heard, &part, voice, if ask.into_english { 0 } else { spoken });
                    if part.end < whole.end {
                        // Cut off while somebody speaks: go on after the last
                        // whole sentence, or at least a whole word.
                        let late = |w: &Word| step(w.start) > part.start + part.len() / 2;
                        let sentence = (1..new.len()).rev().find(|i| late(&new[*i]) && new[i - 1].text.trim_end().ends_with(['.', '?', '!', '。', '？', '！', '।', '؟']));
                        let pause = || (1..new.len()).filter(|i| late(&new[*i])).max_by(|a, b| (new[*a].start - new[a - 1].end).total_cmp(&(new[*b].start - new[b - 1].end)));
                        if let Some(i) = sentence.or_else(pause) {
                            from = step((new[i].start - 0.1).max(new[i - 1].end));
                            new.truncate(i);
                        }
                    }
                    words.extend(new);
                }
            }
            carry_on(1.0).then(|| (language.unwrap_or_else(|| most(&votes)), words))
        })
    }

    /// The most likely text. Where the model goes round in circles it is made
    /// to try something less likely.
    fn best_text(&self, heard: &Heard, begin: &Page, task: usize, frames: usize, on: &mut dyn FnMut(usize) -> bool) -> Option<Option<Text>> {
        let mut best: Option<Text> = None;
        for loose in [0.0, 0.4, 0.8] {
            let (text, circles) = self.text(heard, begin.clone(), task, frames, loose, on)?;
            if !circles && text.sure > -1.0 {
                return Some(Some(text));
            }
            if !circles && best.as_ref().is_none_or(|b| b.sure < text.sure) {
                best = Some(text);
            }
        }
        Some(best)
    }

    /// Writes one text; also says whether it went round in circles.
    fn text(&self, heard: &Heard, mut page: Page, task: usize, frames: usize, loose: f32, on: &mut dyn FnMut(usize) -> bool) -> Option<(Text, bool)> {
        let mut text = Text { pieces: Vec::new(), places: Vec::new(), page: self.model.page(), sure: 0.0 };
        let mut dice = 0x9E37_79B9_7F4A_7C15u64;
        let mut next = task;
        // Sentences are written between two times.
        let (mut inside, mut time) = (false, 0);
        // Nobody says more than nine pieces a second.
        let longest = (frames * 9 / 100 + 12).min(PIECES / 2 - 8);
        let mut n = 0.0;
        loop {
            if page.length % 8 == 0 && !on(text.pieces.len()) {
                return None;
            }
            let mut scores = self.model.read(heard, &mut page, next);
            scores[END + 1..TIME].fill(f32::MIN);
            scores[ALL.min(TIME + frames / 2 + 1)..].fill(f32::MIN);
            NOT_SPEECH.iter().for_each(|p| scores[*p as usize] = f32::MIN);
            if n == 0.0 {
                // Begins with a time, within the first second.
                scores[..TIME].fill(f32::MIN);
                scores[TIME + 51..].fill(f32::MIN);
            } else if next >= TIME {
                if inside {
                    // After the first time come words.
                    scores[TIME..].fill(f32::MIN);
                    scores[220] = f32::MIN;
                    scores[END] = f32::MIN;
                } else {
                    // After the second the next sentence, or the end.
                    scores[..END].fill(f32::MIN);
                }
            }
            // Never back in time, and a sentence takes some.
            let least = time + if inside { 1 } else { 0 };
            scores[TIME..(TIME + least).min(ALL)].fill(f32::MIN);
            math::softmax(&mut scores);
            // Any time at all may be likelier than the likeliest other piece.
            let times: f32 = scores[TIME..].iter().sum();
            if times > scores[..TIME].iter().fold(0.0, |a: f32, b| a.max(*b)) {
                scores[..TIME].fill(0.0);
            }
            next = most(&scores);
            if loose > 0.0 && next < TIME {
                let some: Vec<f32> = scores.iter().map(|s| s.powf(1.0 / loose)).collect();
                dice ^= dice << 13;
                dice ^= dice >> 7;
                dice ^= dice << 17;
                let mut left = (dice >> 40) as f32 / (1u64 << 24) as f32 * some.iter().sum::<f32>();
                next = some
                    .iter()
                    .position(|s| {
                        left -= s;
                        left < 0.0
                    })
                    .unwrap_or(next);
            }
            text.sure += scores[next].max(1e-10).ln();
            n += 1.0;
            if next < END {
                text.pieces.push(next);
                text.places.push(page.length - 1);
            } else if next >= TIME {
                inside = !inside;
                time = next - TIME;
            }
            let lost = circles(&text.pieces) || text.pieces.len() >= longest || page.length + 1 >= PIECES;
            if next == END || lost {
                text.places.push(page.length - 1);
                text.sure = if lost { f32::MIN } else { text.sure / n };
                text.page = page;
                return Some((text, lost));
            }
        }
    }

    /// Splits a text into words and finds when each was said.
    fn timed(&self, text: &Text, heard: &Heard, part: &Range<usize>, voice: &[f32], language: usize) -> Vec<Word> {
        if text.pieces.is_empty() {
            return Vec::new();
        }
        let looks: Vec<&[f32]> = text.places.iter().map(|p| &text.page.looks[*p][..]).collect();
        let starts = words::line_up(&looks, heard.moments);
        let spaces = !["zh", "ja", "th", "lo", "my", "km", "bo"].contains(&LANGUAGES[language].0);
        let mut out: Vec<Word> = Vec::new();
        for (word, pieces) in words::split(&text.pieces, &self.model.words, spaces) {
            let (from, to) = (starts[pieces.start], starts[pieces.end]);
            // A moment is two steps long.
            let said = words::spoken_part(voice, part.start + from * 2..(part.start + to * 2).min(part.end));
            let second = |step: usize| step as f64 * STEP as f64 / RATE as f64;
            let start = second(said.start).max(out.last().map_or(0.0, |w| w.end));
            out.push(Word { text: word, start, end: second(said.end).max(start + 0.02) });
        }
        out
    }
}

/// The place of the largest number.
fn most(of: &[f32]) -> usize {
    (0..of.len()).max_by(|a, b| of[*a].total_cmp(&of[*b])).unwrap_or(0)
}

/// Seconds as steps.
fn step(seconds: f64) -> usize {
    (seconds * RATE as f64 / STEP as f64) as usize
}

/// Whether the end of a text repeats itself over and over.
fn circles(pieces: &[usize]) -> bool {
    (1..=24).any(|n| {
        let times = if n < 3 { 6 } else { 4 };
        pieces.len() >= n * times && pieces[pieces.len() - n * times..].chunks_exact(n).skip(1).all(|c| c == &pieces[pieces.len() - n..])
    })
}

/// The stretches of a recording in which somebody speaks, in steps. Short
/// ones are put together as long as the model can take them in at once.
fn stretches(voice: &[f32]) -> Vec<Range<usize>> {
    // Where somebody speaks, with short pauses as part of it.
    let mut spans: Vec<Range<usize>> = Vec::new();
    for (i, v) in voice.iter().enumerate() {
        if *v < 0.35 {
            continue;
        }
        match spans.last_mut() {
            Some(s) if i - s.end < 60 => s.end = i + 1,
            _ => spans.push(i..i + 1),
        }
    }
    spans.retain(|s| voice[s.clone()].iter().filter(|v| **v >= 0.35).count() >= 8);
    let mut out: Vec<Range<usize>> = Vec::new();
    for s in spans {
        // A little around it: words begin and end softly.
        let mut s = s.start.saturating_sub(30)..(s.end + 30).min(voice.len());
        match out.last_mut() {
            // Sentences understand each other better together.
            Some(o) if s.end - o.start <= FRAMES && s.start < o.end + 200 => {
                o.end = s.end;
                continue;
            }
            Some(o) => s.start = s.start.max(o.end),
            None => {}
        }
        out.push(s);
    }
    out
}

/// Runs `work` with threads for the fast processor cores: phones have slow
/// ones too, and everything would wait for them.
fn in_pool<T: Send>(work: impl FnOnce() -> T + Send) -> T {
    static POOL: OnceLock<Option<rayon::ThreadPool>> = OnceLock::new();
    let pool = POOL.get_or_init(|| {
        let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
        rayon::ThreadPoolBuilder::new().num_threads(if cores <= 4 { cores } else { (cores / 2).clamp(4, 12) }).thread_name(|i| format!("speech {i}")).build().ok()
    });
    match pool {
        Some(p) => p.install(work),
        None => work(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stretches_go_from_pause_to_pause() {
        let mut voice = vec![0.0; 10_000];
        let mut say = |r: Range<usize>| voice[r].fill(1.0);
        say(200..500);
        say(530..900);
        // Long after: on its own.
        say(1500..1600);
        // More than fits into one go.
        say(3000..5500);
        say(5600..7000);
        // A click.
        say(9000..9004);
        assert_eq!(stretches(&voice), [170..930, 1470..1630, 2970..5530, 5570..7030]);
        assert!(stretches(&[]).is_empty());
    }

    #[test]
    fn circles_are_noticed() {
        assert!(!circles(&[1, 2, 3, 1, 2, 3, 4, 5]));
        assert!(circles(&[9, 1, 2, 3, 1, 2, 3, 1, 2, 3, 1, 2, 3]));
        assert!(!circles(&[5, 5, 5]));
        assert!(circles(&[7, 5, 5, 5, 5, 5, 5]));
    }
}
