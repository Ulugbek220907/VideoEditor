//! The captions: what is said, line by line, with everything to write them,
//! to bring them in from a subtitle file and to take them out as one.

use crate::lang::{tf, tn};
use super::text_ui::TextStyle;
use super::{Editor, Selection, Sheet};
use crate::platform;
use crate::widgets::{Hint, self, chip, fmt_time, gap, hit, Icon, ACCENT, DIM, RAISED, TEXT};
use editor_core::subtitles::{self, Line};
use editor_core::{TextOverlay, MIN_CLIP};
use egui::{pos2, vec2, Align2, FontId, Rect, Sense, Ui};

/// How captions look at first: easy to read on any picture.
fn first_look() -> TextOverlay {
    let mut look = TextOverlay::default();
    TextStyle::Caption.apply(&mut look);
    look.color = [255, 255, 255];
    look
}

/// What was done with a line.
enum Did {
    Go,
    Play,
    Split,
    Join,
    Delete,
}

impl Editor {
    /// Does to the other captions what was just done to the selected one.
    pub(super) fn captions_tick(&mut self) {
        let now = match self.selection {
            Selection::Text(id) if self.captions_alike => self.project.texts.iter().find(|t| t.id == id && t.caption),
            _ => None,
        };
        let Some(now) = now.cloned() else {
            self.caption_was = None;
            return;
        };
        if let Some(was) = self.caption_was.take().filter(|w| w.id == now.id) {
            let place = |t: &TextOverlay| (t.x, t.y, t.size, t.rotation, t.opacity, t.anim);
            if !was.looks_like(&now) || place(&was) != place(&now) {
                self.project.captions_like(now.id);
            }
        }
        self.caption_was = Some(now);
    }

    /// How the captions look: like those that are there.
    pub(super) fn caption_look(&self) -> TextOverlay {
        let selected = match self.selection {
            Selection::Text(id) => self.project.texts.iter().find(|t| t.id == id && t.caption),
            _ => None,
        };
        selected.or_else(|| self.project.captions().first().copied()).cloned().unwrap_or_else(first_look)
    }

    /// Puts lines in place of the captions there are.
    pub(super) fn take_subtitles(&mut self, lines: &[Line]) {
        let look = self.caption_look();
        let before = self.project.captions().len();
        self.project.remove_captions();
        self.project.add_captions(lines, &look);
        self.selection = Selection::None;
        self.sheet = if self.wide { Sheet::None } else { Sheet::Captions };
        let count = lines.len();
        let late = lines.iter().filter(|l| l.start >= self.project.duration()).count();
        self.tip = Some(match (late, before) {
            (0, 0) => tn!(count, "{n} caption added|{n} captions added"),
            (0, _) => tn!(count, "{n} caption in place of the ones before. Undo brings those back.|{n} captions in place of the ones before. Undo brings those back."),
            _ => tn!(count, "{n} caption added, {late} after the end of the video|{n} captions added, {late} of them after the end of the video", late = late),
        });
    }

    /// A new line at the playhead, or after the line that is there.
    fn add_caption(&mut self) {
        let look = self.caption_look();
        let mut start = self.start_new(2.5);
        let mut end = f64::MAX;
        for c in self.project.captions() {
            if c.start + c.duration > start + 0.05 && c.start <= start + 0.05 {
                start = c.start + c.duration;
            } else if c.start > start {
                end = end.min(c.start);
            }
        }
        let end = end.min(start + 2.5).max(start + 0.3);
        let ids = self.project.add_captions(&[Line { start, end, text: "New line".into(), words: Vec::new() }], &look);
        self.selection = Selection::Text(ids[0]);
        self.time = start.min(self.project.duration());
        self.focus_text = true;
    }

    fn save_captions(&mut self, ctx: &egui::Context) {
        let lines = self.project.caption_lines();
        let file = self.prefs_path.with_file_name("captions.srt");
        if let Err(e) = std::fs::write(&file, subtitles::write(&lines, false)) {
            self.say(ctx, tf!("The captions could not be written: {e}", e = e));
            return;
        }
        let name: String = self.project.name.chars().map(|c| if "/\\:*?\"<>|".contains(c) { ' ' } else { c }).collect();
        platform::save_file(&file, &format!("{}.srt", name.trim()), "application/x-subrip");
        self.saving = true;
    }

    pub(super) fn captions_ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let list: Vec<(u64, f64, f64, String)> = self.project.captions().iter().map(|t| (t.id, t.start, t.start + t.duration, t.text.replace('\n', " "))).collect();
        if list.is_empty() {
            widgets::note(ui, "What is said, written on the picture line by line. Many people watch without sound.");
            ui.add_space(gap::S);
            if widgets::wide_icon_button(ui, Some(Icon::Captions), "From speech", true).clicked() {
                self.open_captions(Sheet::Listen);
            }
            ui.add_space(gap::S);
            if widgets::wide_icon_button(ui, Some(Icon::Edit), "Write them yourself", false).clicked() {
                self.add_caption();
            }
            ui.add_space(gap::S);
            if widgets::wide_icon_button(ui, Some(Icon::Folder), "Open subtitles (.srt, .vtt)", false).clicked() {
                self.bring(platform::Files::Subtitles);
            }
            return;
        }
        let wide = self.wide;
        if !wide && !list.iter().any(|l| self.selection == Selection::Text(l.0)) {
            // One line is always open, so that the page never jumps.
            let far = |l: &(u64, f64, f64, String)| (l.1 - self.time).max(self.time - l.2).max(0.0);
            if let Some(near) = list.iter().min_by(|a, b| far(a).total_cmp(&far(b))) {
                self.selection = Selection::Text(near.0);
            }
        }
        super::sheets::chip_rows(ui, wide, "captions-do", |ui| {
            if chip(ui, false, "+ Line").hint("A new line at the playhead").clicked() {
                self.add_caption();
            }
            if !wide && chip(ui, false, "Look").clicked() {
                let at = list.iter().find(|l| l.1 <= self.time && self.time < l.2).unwrap_or(&list[0]);
                self.selection = Selection::Text(at.0);
                (self.sheet, self.text_tab) = (Sheet::Text, 0);
            }
            if !wide && chip(ui, false, "Read aloud").clicked() {
                self.reading.one = false;
                self.sheet = Sheet::Read;
            }
            if chip(ui, false, "From speech").hint("Write down what is said in the video").clicked() {
                self.open_captions(Sheet::Listen);
            }
            if chip(ui, false, "Open file").hint("Subtitles from a .srt or .vtt file, in place of these").clicked() {
                self.bring(platform::Files::Subtitles);
            }
            if chip(ui, false, "Save file").hint("As a .srt file, which YouTube and most players understand").clicked() {
                self.save_captions(&ctx);
            }
            if chip(ui, false, "Delete all").clicked() {
                self.project.remove_captions();
                self.selection = Selection::None;
                self.say(&ctx, tn!(list.len(), "{n} caption deleted. Undo brings it back.|{n} captions deleted. Undo brings them back."));
            }
        });
        widgets::switch(ui, "One look for all lines", "", &mut self.captions_alike);
        ui.add_space(gap::XS);

        ui.spacing_mut().item_spacing.y = gap::XS;
        let mut did = None;
        let height = hit(ui);
        for (id, start, end, text) in &list {
            let open = self.selection == Selection::Text(*id);
            let here = *start <= self.time && self.time < *end;
            let tall = if open { height * 2.0 + gap::M } else { height };
            let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), tall), Sense::click());
            if here && self.playing && self.caption_seen != *id {
                self.caption_seen = *id;
                resp.scroll_to_me(Some(egui::Align::Center));
            }
            if !ui.is_rect_visible(rect) {
                continue;
            }
            let p = ui.painter().clone();
            p.rect_filled(rect, 12, if resp.hovered() || open { RAISED.gamma_multiply(1.2) } else { RAISED });
            if here {
                p.rect_filled(Rect::from_min_size(rect.left_top() + vec2(0.0, 8.0), vec2(3.0, rect.height() - 16.0)), 2, ACCENT);
            }
            let row = Rect::from_min_size(rect.min + vec2(0.0, if open { gap::XS } else { 0.0 }), vec2(rect.width(), height));
            p.text(row.left_center() + vec2(12.0, 0.0), Align2::LEFT_CENTER, fmt_time(*start), FontId::proportional(12.0), if here { ACCENT } else { DIM });
            let words = Rect::from_min_max(pos2(row.left() + 66.0, row.top()), pos2(row.right() - gap::XS, row.bottom()));
            if !open {
                widgets::words(&p, words, text, 14.5, TEXT);
                if resp.clicked() {
                    did = Some((*id, Did::Go));
                }
                continue;
            }
            // The open line can be written in, and has its tools below.
            let focus = std::mem::take(&mut self.focus_text);
            let mut field = ui.new_child(egui::UiBuilder::new().max_rect(words).layout(egui::Layout::left_to_right(egui::Align::Center)));
            if let Some(t) = self.project.text_mut(*id) {
                let was = t.text.clone();
                widgets::text_input(&mut field, &format!("caption-{id}"), &mut t.text, "What is said", false, focus);
                if t.text != was && editor_core::spoken_words(&t.text).len() != t.words.len() {
                    t.words.clear();
                }
            }
            let tools = [(Icon::Play, "Play this line", Did::Play), (Icon::Split, "Split at the playhead", Did::Split), (Icon::Join, "Join with the next line", Did::Join), (Icon::Trash, "Delete", Did::Delete)];
            let mut x = words.left();
            for (icon, name, what) in tools {
                let r = Rect::from_min_size(pos2(x, row.bottom()), vec2(height.max(44.0), height));
                let b = ui.interact(r, ui.scope_id().with((name, id)), Sense::click()).hint(name);
                b.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
                if b.hovered() {
                    p.circle_filled(r.center(), 18.0, RAISED.gamma_multiply(1.6));
                }
                icon.paint_sized(&p, r.center(), TEXT, 0.9);
                if b.clicked() {
                    did = Some((*id, what));
                }
                x += r.width() + gap::S;
            }
        }
        let Some((id, what)) = did else { return };
        let Some((_, start, end, _)) = list.iter().find(|l| l.0 == id) else { return };
        match what {
            Did::Go => {
                self.playing = false;
                self.selection = Selection::Text(id);
                self.time = start.min(self.project.duration());
            }
            Did::Play => {
                self.time = *start;
                self.stop_at = Some((*end, *start));
                self.playing = true;
            }
            Did::Split => {
                // At the playhead, or in its middle.
                let inside = self.time > start + MIN_CLIP && self.time < end - MIN_CLIP;
                let at = if inside { self.time } else { (start + end) / 2.0 };
                if self.project.split_text(id, at).is_none() {
                    self.say(&ctx, "This line is too short to split");
                }
            }
            Did::Join => {
                if !self.project.join_captions(id) {
                    self.say(&ctx, "There is no line after this one");
                }
            }
            Did::Delete => {
                self.project.remove_text(id);
                self.selection = Selection::None;
            }
        }
    }
}
