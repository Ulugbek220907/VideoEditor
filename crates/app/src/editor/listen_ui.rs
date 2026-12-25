//! Captions from what is said in the video. The app listens itself: nothing
//! leaves the device.

use super::sheets::{chip_rows, section};
use super::{Editor, Sheet};
use crate::lang::{t, tn};
use crate::platform;
use crate::prefs::CaptionPrefs;
use crate::widgets::{Hint, self, chip, gap, icon_button, strong, Icon, TEXT};
use editor_core::export::CANCELLED;
use editor_core::hear::{self, Speaker};
use editor_core::subtitles::lines_from_words;
use editor_speech::{Ask, Speech, LANGUAGES};
use egui::Ui;
use std::sync::atomic::Ordering;

/// How long the lines are, in letters.
const LINES: [(&str, usize); 3] = [("One word", 1), ("Short", 22), ("Long", 42)];

fn language(short: &str) -> Option<usize> {
    LANGUAGES.iter().position(|l| l.0 == short)
}

impl Editor {
    /// Goes to one of the pages about captions.
    pub(super) fn open_captions(&mut self, page: Sheet) {
        if self.wide {
            self.captions_page = page;
        } else {
            self.sheet = page;
        }
    }

    /// The captions' pages where there is no sheet around them, with a way
    /// back.
    pub(super) fn captions_tab(&mut self, ui: &mut Ui) {
        let page = self.captions_page;
        if page != Sheet::Captions {
            ui.horizontal(|ui| {
                if icon_button(ui, Icon::Back, 32.0).hint("Back").clicked() {
                    self.captions_page = page.before();
                }
                ui.label(egui::RichText::new(t(page.title())).font(strong(15.0)).color(TEXT));
            });
            ui.add_space(gap::XS);
        }
        match page {
            Sheet::Listen => self.listen_ui(ui),
            Sheet::Language => self.language_ui(ui),
            _ => self.captions_ui(ui),
        }
    }

    fn keep_caption_prefs(&mut self, change: impl FnOnce(&mut CaptionPrefs)) {
        change(&mut self.prefs.captions);
        self.prefs.save(&self.prefs_path);
    }

    pub(super) fn listen_ui(&mut self, ui: &mut Ui) {
        let wide = self.wide;
        let ctx = ui.ctx().clone();
        let mine = self.prefs.captions.clone();
        section(ui, "Spoken language");
        chip_rows(ui, wide, "language", |ui| {
            if chip(ui, mine.language.is_none(), "Find out").hint("The app hears which language it is").clicked() {
                self.keep_caption_prefs(|p| p.language = None);
            }
            for l in &mine.recent {
                let Some(n) = language(l) else { continue };
                if chip(ui, mine.language.as_ref() == Some(l), LANGUAGES[n].1).clicked() {
                    self.keep_caption_prefs(|p| p.language = Some(l.clone()));
                }
            }
            if chip(ui, false, if mine.recent.is_empty() { "Choose…" } else { "More…" }).clicked() {
                self.open_captions(Sheet::Language);
            }
        });
        let (videos, sounds) = (Speaker::Videos.is_in(&self.project), Speaker::Sounds.is_in(&self.project));
        if videos && sounds {
            section(ui, "Listen to");
            chip_rows(ui, wide, "speaker", |ui| {
                for (whose, name) in [(Speaker::Everything, "Everything"), (Speaker::Videos, "Videos"), (Speaker::Sounds, "Sounds")] {
                    if chip(ui, self.speaker == whose, name).clicked() {
                        self.speaker = whose;
                    }
                }
            });
        }
        section(ui, "Lines");
        chip_rows(ui, wide, "line-length", |ui| {
            for (name, letters) in LINES {
                if chip(ui, mine.letters == letters, name).clicked() {
                    self.keep_caption_prefs(|p| p.letters = letters);
                }
            }
        });
        let mut english = mine.english;
        if widgets::switch(ui, "Translate into English", "", &mut english).changed() {
            self.keep_caption_prefs(|p| p.english = english);
        }
        ui.add_space(gap::S);
        let some = videos || sounds;
        if ui.add_enabled_ui(some, |ui| widgets::wide_icon_button(ui, Some(Icon::Captions), "Write the captions", true)).inner.clicked() {
            self.write_captions(&ctx);
        }
        ui.add_space(gap::S);
        widgets::note(
            ui,
            match (some, self.project.captions().is_empty()) {
                (false, _) => "Nobody can be heard in this project yet: its videos have no sound, or are muted.",
                (_, true) => "This happens on your device, without internet. Read the lines afterwards: names and rare languages are often misheard.",
                (_, false) => "This happens on your device, without internet. The new lines take the place of the captions there are.",
            },
        );
    }

    pub(super) fn language_ui(&mut self, ui: &mut Ui) {
        // By name, those in Latin letters first.
        let mut all: Vec<(&str, &str)> = LANGUAGES.to_vec();
        all.sort_by_key(|l| l.1.trim_start_matches('ʻ').replace('Č', "Cz").replace('Í', "I").to_lowercase());
        let mut picked = None;
        ui.horizontal_wrapped(|ui| {
            for (short, name) in all {
                if chip(ui, self.prefs.captions.language.as_deref() == Some(short), name).clicked() {
                    picked = Some(short);
                }
            }
        });
        if let Some(short) = picked {
            self.keep_caption_prefs(|p| {
                p.language = Some(short.to_owned());
                p.recent.retain(|r| r != short);
                p.recent.insert(0, short.to_owned());
                p.recent.truncate(4);
            });
            self.open_captions(Sheet::Listen);
        }
    }

    /// Listens to the project and writes down what is said.
    fn write_captions(&mut self, ctx: &egui::Context) {
        let mine = self.prefs.captions.clone();
        let whose = if self.speaker.is_in(&self.project) { self.speaker } else { Speaker::Everything };
        let (project, backend) = (self.project.clone(), self.backend.clone());
        let ask = Ask { language: mine.language.as_deref().and_then(language), into_english: mine.english };
        self.start_job(ctx, "Listening to the video", move |tell, stop| {
            let began = std::time::Instant::now();
            let going = || !stop.load(Ordering::Relaxed);
            // Reading the files is quick, understanding them is not.
            let mut hear = |p: f32| {
                tell(p * 0.1);
                going()
            };
            let Some(sound) = hear::listen(&*backend, &project, whose, &mut hear)? else { return Err(CANCELLED.into()) };
            let speech = platform::with_speech_model(Speech::new)??;
            let mut write = |p: f32| {
                tell(0.1 + p * 0.9);
                going()
            };
            let Some((heard, words)) = speech.write_down(&sound.sound, &sound.voice, ask, &mut write) else { return Err(CANCELLED.into()) };
            let words: Vec<(String, f64, f64)> = words.into_iter().map(|w| (w.text, w.start, w.end)).collect();
            let mut lines = lines_from_words(&words, mine.letters);
            // Nothing is written past the end of the video.
            let end = project.duration();
            lines.retain(|l| l.start < end - 0.1);
            lines.iter_mut().for_each(|l| l.end = l.end.min(end));
            log::info!("captions: {} lines in {:.1} s from {:.1} s of sound", lines.len(), began.elapsed().as_secs_f32(), sound.sound.len() as f32 / editor_speech::RATE as f32);
            Ok(Box::new(move |editor: &mut Editor, ctx: &egui::Context| {
                if lines.is_empty() {
                    editor.say(ctx, "No words were heard. Is the right language chosen?");
                    return;
                }
                editor.take_subtitles(&lines);
                editor.captions_page = Sheet::Captions;
                let heard = LANGUAGES[heard].1;
                let english = mine.english && heard != LANGUAGES[0].1;
                editor.tip = Some(if english {
                    tn!(lines.len(), "{n} line written in English. Heard: {language}|{n} lines written in English. Heard: {language}", language = heard)
                } else {
                    tn!(lines.len(), "{n} line written. Heard: {language}|{n} lines written. Heard: {language}", language = heard)
                });
            }))
        });
    }
}
