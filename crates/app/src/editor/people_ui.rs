//! What is behind the people in a picture, or one colour of it, taken away or
//! changed.

use super::sheets::{chip_rows, color_row, section};
use super::{Editor, Selection};
use crate::widgets::{self, chip, pct, Slide, DIM};
use editor_core::{Behind, ChromaKey};
use egui::{Color32, Sense, Stroke, Ui, Vec2};

pub(super) const PARTS: [&str; 2] = ["People", "One colour"];

/// What to do with the background, the most used first.
const BEHIND: [(Behind, &str); 5] = [
    (Behind::Nothing, "Remove"),
    (Behind::Blur, "Blur"),
    (Behind::Color, "Colour"),
    (Behind::Grey, "Black and white"),
    (Behind::Same, "Outline only"),
];

/// How thick a line starts.
const LINE: f32 = 0.25;

impl Editor {
    pub(super) fn background_ui(&mut self, ui: &mut Ui, id: u64) {
        if self.wide {
            for (i, name) in PARTS.iter().enumerate() {
                section(ui, name);
                self.background_part(ui, id, i);
                ui.add_space(4.0);
            }
            return;
        }
        if let Some(i) = widgets::tabs(ui, "background", widgets::PANEL, &PARTS, self.background_tab) {
            self.background_tab = i;
            self.picking_key = false;
        }
        self.background_part(ui, id, self.background_tab);
    }

    fn background_part(&mut self, ui: &mut Ui, id: u64, part: usize) {
        let main = matches!(self.selection, Selection::Clip(_));
        match part {
            0 => self.people_ui(ui, id, main),
            _ => self.key_ui(ui, id),
        }
    }

    /// People, found without a green screen.
    fn people_ui(&mut self, ui: &mut Ui, id: u64, main: bool) {
        let wide = self.wide;
        let Some(c) = self.project.any_clip_mut(id) else { return };
        chip_rows(ui, wide, "behind", |ui| {
            if chip(ui, c.person.is_none(), "Off").clicked() {
                c.person = None;
            }
            for (behind, name) in BEHIND {
                if chip(ui, c.person.is_some_and(|p| p.behind == behind), name).clicked() {
                    let mut p = c.person.unwrap_or_default();
                    p.behind = behind;
                    if behind == Behind::Same && p.line == 0.0 {
                        p.line = LINE;
                    }
                    c.person = Some(p);
                }
            }
        });
        let Some(p) = &mut c.person else {
            widgets::note(ui, "Finds the people in the picture by itself, no green screen needed");
            return;
        };
        match p.behind {
            Behind::Nothing if main => widgets::note(ui, "Put the clip on a layer to see the main track behind them"),
            Behind::Blur => {
                Slide::new("Blur", 0.0..=1.0, &pct).ui(ui, &mut p.blur);
            }
            Behind::Color => {
                if let Some(c) = color_row(ui, "behind-colour", p.color) {
                    p.color = c;
                }
            }
            _ => {}
        }
        Slide::new("Outline", 0.0..=1.0, &pct).neutral(0.0).ui(ui, &mut p.line);
        if p.line > 0.0 {
            if let Some(c) = color_row(ui, "people-line", p.line_color) {
                p.line_color = c;
            }
        }
    }

    /// One colour made see-through.
    fn key_ui(&mut self, ui: &mut Ui, id: u64) {
        let wide = self.wide;
        let picking = &mut self.picking_key;
        let Some(c) = self.project.any_clip_mut(id) else { return };
        widgets::note(ui, "Makes one colour see-through: a green screen, or any plain background");
        let tolerance = c.key.map_or(0.2, |k| k.tolerance);
        chip_rows(ui, wide, "keys", |ui| {
            if chip(ui, c.key.is_none(), "Off").clicked() {
                c.key = None;
            }
            if chip(ui, *picking, "Pick from the picture").clicked() {
                *picking = !*picking;
            }
            for (name, color) in [("Green", [0, 200, 0]), ("Blue", [0, 60, 220]), ("White", [255, 255, 255]), ("Black", [0, 0, 0])] {
                if chip(ui, c.key.is_some_and(|k| k.color == color), name).clicked() {
                    c.key = Some(ChromaKey { color, tolerance });
                }
            }
        });
        if let Some(key) = &mut c.key {
            ui.horizontal(|ui| {
                let (swatch, _) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::hover());
                let col = Color32::from_rgb(key.color[0], key.color[1], key.color[2]);
                ui.painter().circle_filled(swatch.center(), 11.0, col);
                ui.painter().circle_stroke(swatch.center(), 12.0, Stroke::new(1.0, DIM));
                Slide::new("Strength", 0.02..=0.7, &pct).ui(ui, &mut key.tolerance);
            });
        }
    }
}
