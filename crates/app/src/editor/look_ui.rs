//! The same settings on several items: a button on a page gives what is set
//! there to all others of the kind, and "Paste look" gives a copied item's
//! settings to the selected one.

use super::sheets::chip_rows;
use super::{stickers, Clipboard, Editor, Selection, Sheet};
use crate::widgets::{self, chip};
use editor_core::alike::{Part, Sample};
use egui::Ui;

impl Editor {
    fn selected_id(&self) -> Option<u64> {
        match self.selection {
            Selection::None | Selection::Filter(_) => None,
            Selection::Clip(id) | Selection::Overlay(id) | Selection::Text(id) | Selection::Audio(id) | Selection::Shape(id) => Some(id),
        }
    }

    /// What the open page sets.
    fn part_here(&self) -> Option<Part> {
        Some(match (self.sheet, self.selection) {
            (Sheet::Filter, Selection::Clip(_) | Selection::Overlay(_)) => Part::Filter,
            (Sheet::Adjust, Selection::Clip(_) | Selection::Overlay(_)) => Part::Adjust,
            (Sheet::Transform, _) => Part::Place,
            (Sheet::Fit, _) => Part::Fit,
            (Sheet::Crop, _) => Part::Crop,
            (Sheet::Mask, _) => Part::Mask,
            (Sheet::Cutout, _) => Part::Cutout,
            (Sheet::Opacity, _) => Part::Opacity,
            (Sheet::Animate, _) => Part::Animation,
            (Sheet::Speed, _) => Part::Speed,
            (Sheet::Volume, _) => Part::Volume,
            (Sheet::Fade, _) => Part::Fade,
            (Sheet::Sound, _) => Part::SoundFx,
            (Sheet::Text | Sheet::Shape, _) => Part::Style,
            _ => return None,
        })
    }

    /// A button that gives what the open page sets to all others of the
    /// kind. Not there when there are no others.
    pub(super) fn to_all_button(&mut self, ui: &mut Ui) {
        let (Some(id), Some(part)) = (self.selected_id(), self.part_here()) else { return };
        let text = |i: u64| self.project.texts.iter().find(|t| t.id == i);
        let sticker = |i: u64| text(i).is_some_and(|t| stickers::is_sticker(&t.text));
        let caption = text(id).is_some_and(|t| t.caption);
        if caption && self.captions_alike && part == Part::Style {
            // They look the same anyway.
            return;
        }
        let mut others = self.project.others_like(id);
        others.retain(|o| sticker(*o) == sticker(id));
        if others.is_empty() {
            return;
        }
        let (kind, one) = match self.selection {
            Selection::Clip(_) => ("clips", "clip"),
            Selection::Overlay(_) => ("layers", "layer"),
            Selection::Shape(_) => ("shapes", "shape"),
            Selection::Audio(_) => ("sounds", "sound"),
            _ if caption => ("captions", "caption"),
            _ if sticker(id) => ("stickers", "sticker"),
            _ => ("texts", "text"),
        };
        let without = self.project.without(id, part, &others);
        let label = format!("To all {kind}");
        let hint = format!("Give this {} to every {one}", part.label().to_lowercase());
        if ui.add_enabled(!without.is_empty(), |ui: &mut Ui| chip(ui, false, &label)).on_hover_text(hint).on_disabled_hover_text(format!("Every {one} has it already")).clicked() {
            self.project.give(id, part, &without);
            let n = without.len();
            let ctx = ui.ctx().clone();
            self.say(&ctx, format!("{} given to {n} other {}", part.label(), if n == 1 { one } else { kind }));
        }
    }

    /// What was copied, as an example for others.
    fn copied(&self) -> Option<Sample> {
        Some(match self.clipboard.as_ref()? {
            Clipboard::Clip(c) | Clipboard::Layer(c, _) => Sample::Clip(Box::new(c.clone())),
            Clipboard::Text(t) => Sample::Text(Box::new(t.clone())),
            Clipboard::Audio(a) => Sample::Audio(Box::new(a.clone())),
            Clipboard::Shape(s) => Sample::Shape(Box::new(s.clone())),
            Clipboard::Filter(_) => return None,
        })
    }

    pub(crate) fn can_paste_look(&self) -> bool {
        let Some(own) = self.selected_id().and_then(|id| self.project.sample(id)) else { return false };
        let sticker = |s: &Sample| matches!(s, Sample::Text(t) if stickers::is_sticker(&t.text));
        self.copied().is_some_and(|c| c.is_like(&own) && c.id() != own.id() && sticker(&c) == sticker(&own))
    }

    /// Forgets what the item was like once the page is left.
    pub(super) fn look_tick(&mut self) {
        if self.sheet != Sheet::PasteLook {
            self.look_before = None;
        }
    }

    pub(super) fn paste_look_ui(&mut self, ui: &mut Ui) {
        let (Some(id), Some(from)) = (self.selected_id(), self.copied()) else { return };
        if self.look_before.as_ref().is_some_and(|b| b.id() != id) {
            // Another item was selected meanwhile: it is not touched unasked.
            self.sheet = Sheet::None;
            return;
        }
        let before = match self.look_before.clone() {
            Some(b) => b,
            None => {
                let Some(own) = self.project.sample(id) else { return };
                for part in from.set_parts() {
                    self.project.take_part(id, &from, part);
                }
                self.look_before = Some(own.clone());
                own
            }
        };
        let Some(now) = self.project.sample(id) else { return };
        let parts: Vec<Part> = from.parts().iter().copied().filter(|p| from.differs(&before, *p)).collect();
        if parts.is_empty() {
            widgets::note(ui, "It has all the settings of what was copied already.");
            return;
        }
        widgets::note(ui, "Taken from what you copied. Tap one to leave it out.");
        let wrap = true;
        let mut turned = None;
        chip_rows(ui, wrap, "look-parts", |ui| {
            for part in &parts {
                if chip(ui, !from.differs(&now, *part), part.label()).clicked() {
                    turned = Some(*part);
                }
            }
        });
        if let Some(turned) = turned {
            let on = |p: Part| !from.differs(&now, p) != (p == turned);
            self.project.put_back(&before);
            for part in parts.into_iter().filter(|p| on(*p)) {
                self.project.take_part(id, &from, part);
            }
        }
    }
}
