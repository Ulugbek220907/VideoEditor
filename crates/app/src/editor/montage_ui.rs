//! A whole video made out of the clips in one go.

use super::beats::BEAT;
use super::read_ui::is_reading_of_any;
use super::{Editor, Selection};
use crate::looks::Swatch;
use crate::platform::haptic;
use crate::widgets::{self, gap, picture_tile, Icon};
use editor_core::beats::every;
use editor_core::montage::Style;
use editor_core::ClipKind;
use egui::{Sense, Ui};

/// What the page is set to.
pub(super) struct MontagePage {
    style: Style,
    on_beat: bool,
    /// How often one was made of the style.
    turn: usize,
    made: Option<Style>,
    /// Music was asked for. The editor opens the picker for it.
    pub(super) wants_music: bool,
}

impl Default for MontagePage {
    fn default() -> Self {
        MontagePage { style: Style::Lively, on_beat: true, turn: 0, made: None, wants_music: false }
    }
}

impl Editor {
    /// The longest sound that is not somebody speaking for the video.
    fn music(&self) -> Option<u64> {
        let sounds = self.project.audio.iter().filter(|a| !is_reading_of_any(&a.path) && a.src_duration > 8.0);
        sounds.max_by(|a, b| a.src_duration.total_cmp(&b.src_duration)).map(|a| a.id)
    }

    pub(super) fn montage_ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        if let Some((path, at)) = self.project.clips.first().map(|c| (c.path.clone(), if c.kind == ClipKind::Image { 0.0 } else { (c.start + c.end) / 2.0 })) {
            self.previews.want(&ctx, &self.backend, &path, at, &self.looks.items);
        }
        let side = ((ui.available_width() - 3.0 * gap::S) / 4.0).min(96.0).floor();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap::S;
            for s in Style::ALL {
                let tile = self.previews.tile(&Swatch::Filter(s.look().0));
                if picture_tile(ui, side, tile, self.montage.style == s, s.label(), Sense::click()).clicked() {
                    self.montage.style = s;
                }
            }
        });
        let style = self.montage.style;
        ui.scope(|ui| {
            // Always as high, so that nothing jumps.
            ui.set_min_height(38.0);
            widgets::note(ui, style.about());
        });
        let music = self.music();
        let mut ready = true;
        let mut beats = Vec::new();
        if let Some(id) = music {
            widgets::switch(ui, "On the beat", "Pictures change with the music", &mut self.montage.on_beat);
            if self.montage.on_beat {
                let path = self.project.audio.iter().find(|a| a.id == id).map(|a| a.path.clone()).unwrap_or_default();
                match self.beats_of(&ctx, &path) {
                    None => {
                        ready = false;
                        ui.label(egui::RichText::new(crate::lang::t("Listening to the music…")).size(13.0).color(BEAT));
                    }
                    Some(found) => {
                        if let Some(a) = self.project.audio.iter().find(|a| a.id == id) {
                            let own = if a.beats.is_empty() { every(&found, 1) } else { a.beats.clone() };
                            // All of them, also those after the end it has now.
                            beats = own.iter().filter(|b| **b >= a.src_in).map(|b| a.start + a.pace().lapse(a.src_in, *b)).collect();
                        }
                    }
                }
            }
        } else {
            widgets::note(ui, "Add music first, and the pictures change on its beat.");
            ui.add_space(gap::XS);
            if widgets::wide_icon_button(ui, Some(Icon::Music), "Add music", false).clicked() {
                self.montage.wants_music = true;
            }
        }
        ui.add_space(gap::S);
        let again = self.montage.made == Some(style);
        if ui.add_enabled_ui(ready, |ui| widgets::wide_icon_button(ui, Some(Icon::Magic), if again { "Another one" } else { "Make it" }, true).clicked()).inner {
            self.montage.turn = if again { self.montage.turn + 1 } else { 0 };
            self.montage.made = Some(style);
            self.project.montage(style, &beats, self.montage.turn);
            self.selection = Selection::None;
            haptic();
            // It shows itself.
            self.time = 0.0;
            self.playing = true;
        }
        widgets::note(ui, "It cuts your clips to length and gives them movement, changes and one look. Undo brings back what was.");
    }
}
