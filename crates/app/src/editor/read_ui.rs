//! Texts read aloud by the voices that are on the device.

use super::sheets::{chip_rows, section};
use super::{Editor, Selection, Sheet};
use crate::jobs::CANCELLED;
use crate::lang::{self, t, tf, tn};
use crate::platform::{self, Voice};
use crate::widgets::{self, chip, gap, times, Icon, Slide};
use editor_core::readings::Reading;
use egui::{vec2, Ui};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::mpsc::{channel, Receiver};

/// What the page knows.
#[derive(Default)]
pub(super) struct ReadPage {
    voices: Option<Vec<Voice>>,
    asked: Option<Receiver<Vec<Voice>>>,
    /// Only the selected line of the captions, not all of them.
    pub one: bool,
    /// The video's own sound is turned down when all lines are read. Before
    /// that is chosen: when the lines were written from speech, which would
    /// be heard twice.
    quiet: Option<bool>,
    /// Every language is shown, not only the likely ones.
    all_languages: bool,
}

/// A text to be read: its number and what it says.
type Said = (u64, String);

/// The first part of a language's tag: "en" of "en-US".
fn base(tag: &str) -> &str {
    tag.split(['-', '_']).next().unwrap_or(tag)
}

/// Languages written in the letters of `text`, when those say something.
fn written_in(text: &str) -> &'static [&'static str] {
    for c in text.chars() {
        let these: &[&str] = match c as u32 {
            0x0370..=0x03ff => &["el"],
            0x0400..=0x052f => &["ru", "uk", "bg", "sr", "kk", "be", "mk", "mn", "ky", "tg"],
            0x0590..=0x05ff => &["he", "iw"],
            0x0600..=0x06ff => &["ar", "fa", "ur"],
            0x0900..=0x097f => &["hi", "mr", "ne"],
            0x0980..=0x09ff => &["bn"],
            0x0b80..=0x0bff => &["ta"],
            0x0c00..=0x0c7f => &["te"],
            0x0e00..=0x0e7f => &["th"],
            0x10a0..=0x10ff => &["ka"],
            0x0530..=0x058f => &["hy"],
            0x3040..=0x30ff => &["ja"],
            0xac00..=0xd7af | 0x1100..=0x11ff => &["ko"],
            0x4e00..=0x9fff => &["zh", "cmn", "yue", "ja"],
            _ => continue,
        };
        return these;
    }
    &[]
}

/// The voice to begin with: the one used last, if it can read this text at
/// all, or one of the text's or the app's language.
fn fitting_voice<'a>(voices: &'a [Voice], last: Option<&str>, text: &str, app: &str) -> Option<&'a Voice> {
    let letters = written_in(text);
    let can = |v: &&Voice| if letters.is_empty() { !["ru", "uk", "bg", "el", "he", "ar", "fa", "hi", "th", "ka", "ja", "ko", "zh"].contains(&base(&v.tag)) } else { letters.contains(&base(&v.tag)) };
    let of = |tag: &str| voices.iter().filter(can).find(|v| base(&v.tag) == tag);
    (voices.iter().filter(can).find(|v| Some(v.id.as_str()) == last))
        .or_else(|| voices.iter().filter(can).find(|v| app == "en" && v.tag.eq_ignore_ascii_case("en-US")))
        .or_else(|| of(app))
        .or_else(|| letters.iter().find_map(|l| of(l)))
        .or_else(|| voices.iter().filter(can).find(|v| v.tag.eq_ignore_ascii_case("en-US")))
        .or_else(|| of("en"))
        .or_else(|| voices.iter().find(can))
        .or_else(|| voices.first())
}

/// Where the reading of a text is kept. Its name begins like the text and
/// ends with the text's number, by which it is found again.
fn file_for(folder: &Path, (id, text): &Said, voice: &str, rate: f32) -> PathBuf {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (text, voice, rate.to_bits()).hash(&mut h);
    let words: String = text.chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect();
    let mut name = String::new();
    for word in words.split_whitespace() {
        if name.chars().count() + word.chars().count() > 24 && !name.is_empty() {
            break;
        }
        name.extend(word.chars().take(24).chain([' ']));
    }
    folder.join(format!("{name}({id}-{:06x}).wav", h.finish() & 0xff_ffff))
}

/// Whether a sound is a reading of the text `id`.
fn is_reading_of(path: &Path, id: u64) -> bool {
    path.file_stem().is_some_and(|n| n.to_string_lossy().rsplit_once('(').is_some_and(|(_, end)| end.starts_with(&format!("{id}-")) && end.ends_with(')')))
}

/// Whether a file's name that ends in "(…" is one of [`file_for`].
pub(crate) fn is_reading(end: &str) -> bool {
    let parts = end.strip_suffix(").wav").and_then(|e| e.split_once('-'));
    parts.is_some_and(|(id, hash)| id.bytes().all(|b| b.is_ascii_digit()) && !id.is_empty() && hash.len() == 6 && hash.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Whether a sound is a reading of some text.
pub(super) fn is_reading_of_any(path: &Path) -> bool {
    path.file_name().is_some_and(|n| n.to_string_lossy().rsplit_once(" (").is_some_and(|(_, end)| is_reading(end)))
}

impl Editor {
    fn voices(&mut self, ctx: &egui::Context) -> Option<Vec<Voice>> {
        if let Some(list) = self.reading.asked.as_ref().and_then(|rx| rx.try_recv().ok()) {
            (self.reading.voices, self.reading.asked) = (Some(list), None);
        }
        // Asked again when there were none: some may have been added.
        if self.reading.voices.is_none() && self.reading.asked.is_none() {
            let (tx, rx) = channel();
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                // The same everywhere in tests.
                let voices = if cfg!(test) { platform::voices_in("a\tde\tDeutsch\nb\ten\tEnglish\nc\ten\tEnglish") } else { platform::voices() };
                log::info!("voices: {}", voices.len());
                let _ = tx.send(voices);
                ctx.request_repaint();
            });
            self.reading.asked = Some(rx);
        }
        self.reading.voices.clone()
    }

    pub(super) fn read_ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let wide = self.wide;
        let Selection::Text(id) = self.selection else { return };
        let Some(text) = self.project.texts.iter().find(|x| x.id == id) else { return };
        let (caption, words) = (text.caption, text.text.clone());
        let lines = self.project.captions().len();
        if caption && lines > 1 {
            chip_rows(ui, wide, "read-what", |ui| {
                if chip(ui, !self.reading.one, "All lines").clicked() {
                    self.reading.one = false;
                }
                if chip(ui, self.reading.one, "This line").clicked() {
                    self.reading.one = true;
                }
            });
        }
        let Some(voices) = self.voices(&ctx) else {
            widgets::note(ui, "Looking for the voices of this device…");
            return;
        };
        let Some(now) = fitting_voice(&voices, self.prefs.voice.as_deref(), &words, lang::now().code).cloned() else {
            widgets::note(ui, "There is no voice on this device that could read it. Voices are added in the system's settings.");
            ui.add_space(gap::S);
            if widgets::wide_icon_button(ui, None, "Open the settings", true).clicked() {
                platform::more_voices();
                self.reading.voices = None;
            }
            return;
        };
        let mut chosen = None;
        // Plain enough without a heading where there is little room.
        let heading = |ui: &mut Ui, text: &str| if wide { section(ui, text) } else { ui.add_space(gap::S) };
        heading(ui, "Language");
        chip_rows(ui, wide, "read-language", |ui| {
            let mut languages: Vec<&Voice> = Vec::new();
            for v in &voices {
                if !languages.iter().any(|l| base(&l.tag) == base(&v.tag)) {
                    languages.push(v);
                }
            }
            languages.sort_by_key(|v| v.language.to_lowercase());
            let few = languages.len() <= 6 || self.reading.all_languages;
            // The chosen one, the app's, and English.
            let likely = |v: &Voice| [base(&now.tag), lang::now().code, "en"].contains(&base(&v.tag));
            for v in languages.iter().filter(|v| few || likely(v)) {
                let mut name = v.language.clone();
                if let Some(first) = name.chars().next() {
                    name.replace_range(..first.len_utf8(), &first.to_uppercase().to_string());
                }
                if chip(ui, base(&v.tag) == base(&now.tag), &name).clicked() && base(&v.tag) != base(&now.tag) {
                    chosen = Some((*v).clone());
                }
            }
            if !few && chip(ui, false, "More…").clicked() {
                self.reading.all_languages = true;
            }
        });
        let same: Vec<&Voice> = voices.iter().filter(|v| base(&v.tag) == base(&now.tag)).collect();
        if same.len() > 1 {
            heading(ui, "Voice");
            chip_rows(ui, wide, "read-voice", |ui| {
                let regions = same.iter().any(|v| v.tag != same[0].tag);
                for (i, v) in same.iter().enumerate() {
                    let n = 1 + same[..i].iter().filter(|o| o.tag == v.tag).count();
                    let region = v.tag.rsplit(['-', '_']).next().filter(|r| regions && *r != v.tag).unwrap_or_default().to_uppercase();
                    let several = same.iter().filter(|o| o.tag == v.tag).count() > 1;
                    let name = match (v.name.is_empty(), region.is_empty(), several) {
                        (false, ..) => v.name.clone(),
                        (_, true, _) => tf!("Voice {n}", n = n),
                        (_, _, true) => format!("{region} {n}"),
                        _ => region,
                    };
                    if chip(ui, v.id == now.id, &name).clicked() {
                        chosen = Some((*v).clone());
                    }
                }
            });
        }
        let before = self.prefs.reading_speed;
        let resp = Slide::new("Speed", 0.5..=2.0, &times).neutral(1.0).log().ui(ui, &mut self.prefs.reading_speed);
        if chosen.is_some() || (before != self.prefs.reading_speed && !resp.dragged()) || resp.drag_stopped() {
            if let Some(v) = &chosen {
                self.prefs.voice = Some(v.id.clone());
            }
            self.prefs.save(&self.prefs_path);
        }
        let voice = chosen.unwrap_or(now);
        let dub = caption && !self.reading.one;
        let spoken = self.project.captions().iter().any(|c| !c.words.is_empty());
        let mut quiet = self.reading.quiet.unwrap_or(spoken);
        if dub && widgets::switch(ui, "Turn down the video's own sound", "", &mut quiet).changed() {
            self.reading.quiet = Some(quiet);
        }
        ui.add_space(gap::S);
        let mut all: Vec<Said> = if dub { self.project.captions().iter().map(|c| (c.id, c.text.clone())).collect() } else { vec![(id, words)] };
        all.iter_mut().for_each(|s| s.1 = s.1.split_whitespace().collect::<Vec<_>>().join(" "));
        all.retain(|s| s.1.chars().any(char::is_alphanumeric));
        let this = all.iter().find(|s| s.0 == id).cloned();
        ui.add_enabled_ui(!all.is_empty(), |ui| {
            let half = (ui.available_width() - gap::S) / 2.0;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap::S;
                let mut part = |icon, text, filled| ui.allocate_ui(vec2(half, 52.0), |ui| widgets::wide_icon_button(ui, Some(icon), text, filled).clicked()).inner;
                if part(Icon::Play, "Listen", false) {
                    if let Some(this) = this {
                        self.read(&ctx, vec![this], &voice, true, false);
                    }
                }
                if part(Icon::Read, "Add it", true) {
                    self.read(&ctx, all, &voice, false, dub && quiet);
                }
            });
        });
        widgets::note(ui, "Read by a voice of your device, without internet.");
    }

    /// Has the texts read, and then plays that or puts it on the timeline.
    fn read(&mut self, ctx: &egui::Context, all: Vec<Said>, voice: &Voice, only_listen: bool, quiet: bool) {
        let folder = self.prefs_path.with_file_name("recordings");
        let (voice, rate, backend) = (voice.clone(), self.prefs.reading_speed, self.backend.clone());
        self.start_job(ctx, "Reading it aloud", move |tell, stop| {
            std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
            let mut done = Vec::new();
            for (i, said) in all.iter().enumerate() {
                tell(i as f32 / all.len() as f32);
                if stop.load(Ordering::Relaxed) {
                    return Err(CANCELLED.into());
                }
                let file = file_for(&folder, said, &voice.id, rate);
                if !file.exists() {
                    // Never half a file under its own name.
                    let part = folder.join(format!("reading-{}.wav", std::process::id()));
                    platform::read_aloud(&said.1, &voice, rate, &part).map_err(|e| tf!("It could not be read aloud: {e}", e = e))?;
                    std::fs::rename(&part, &file).map_err(|e| e.to_string())?;
                }
                match Reading::of(&*backend, said.0, &file)? {
                    Some(reading) => done.push(reading),
                    None => {
                        let _ = std::fs::remove_file(&file);
                        return Err(t("This voice stays silent. Is it one for the language of the text?").into());
                    }
                }
            }
            Ok(Box::new(move |editor: &mut Editor, ctx: &egui::Context| {
                if only_listen {
                    if let Some(r) = done.into_iter().next() {
                        editor.stop_hearing();
                        editor.hear(r.file, r.long);
                    }
                } else {
                    editor.take_readings(ctx, done, quiet);
                }
            }))
        });
    }

    fn take_readings(&mut self, ctx: &egui::Context, done: Vec<Reading>, quiet: bool) {
        self.stop_hearing();
        let count = done.len();
        self.project.add_readings(done, is_reading_of);
        if quiet {
            for c in self.project.clips.iter_mut() {
                c.volume = c.volume.min(0.15);
            }
        }
        log::info!("read aloud: {count}");
        platform::haptic();
        if !self.wide {
            self.sheet = Sheet::None;
        }
        self.say(ctx, tn!(count, "It is read aloud now|{n} lines are read aloud now"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn voice(id: &str, tag: &str) -> Voice {
        Voice { id: id.into(), tag: tag.into(), language: tag.into(), name: String::new() }
    }

    #[test]
    fn a_voice_that_can_read_the_text() {
        let all = [voice("a", "de-DE"), voice("b", "en-GB"), voice("c", "en-US"), voice("d", "ru-RU"), voice("e", "ja-JP")];
        let id = |last: Option<&str>, text: &str, app: &str| fitting_voice(&all, last, text, app).unwrap().id.clone();
        assert_eq!(id(None, "Hello", "de"), "a");
        assert_eq!((id(None, "Hello", "uz"), id(None, "Hello", "en")), ("c".into(), "c".into()));
        assert_eq!(id(Some("b"), "Hello", "de"), "b");
        assert_eq!(id(Some("b"), "Привет", "de"), "d");
        assert_eq!(id(Some("d"), "Hello", "ru"), "c");
        assert_eq!(id(None, "こんにちは", "de"), "e");
        assert_eq!(fitting_voice(&[], None, "Hello", "en"), None);
    }

    #[test]
    fn readings_are_found_again_by_their_text() {
        let f = Path::new("/r");
        let a = file_for(f, &(6, "Hello, everyone out there! How are you?".into()), "v", 1.0);
        assert_eq!(a.parent(), Some(f));
        assert!(a.file_name().unwrap().to_string_lossy().starts_with("Hello everyone out there (6-"), "{a:?}");
        assert!(is_reading_of(&a, 6) && !is_reading_of(&a, 66) && !is_reading_of(Path::new("/r/Voice 6.wav"), 6));
        assert_ne!(a, file_for(f, &(6, "Hello, everyone out there! How are you?".into()), "v", 1.1));
        assert_eq!(crate::timeline::file_name(&a), "Hello everyone out there");
        assert_eq!(crate::timeline::file_name(Path::new("/r/Song (12-final).wav")), "Song (12-final).wav");
        assert!(is_reading_of(&file_for(f, &(12, "Донаудампфшиффахртсгезельшафтскапитен".into()), "v", 1.0), 12));
    }

    #[test]
    fn voices_from_the_system() {
        let got = platform::voices_in("en-us-x-iob-local\ten-US\tEnglish\nen-US-language\ten-US\tEnglish\nru-language\tru\tRussian\nMicrosoft Zira Desktop\ten-US\tEnglish (United States)\n\nbroken\n");
        let short: Vec<_> = got.iter().map(|v| (v.id.as_str(), v.language.as_str(), v.name.as_str())).collect();
        assert_eq!(short, [("Microsoft Zira Desktop", "English", "Zira"), ("en-us-x-iob-local", "English", ""), ("ru-language", "Russian", "")]);
    }
}
