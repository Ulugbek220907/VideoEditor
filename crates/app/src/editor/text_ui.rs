//! Texts: the ready-made styles and the settings of a text.

use super::sheets::{color_row, place_at, section};
use super::{Editor, Selection, Sheet};
use crate::widgets::{self, chip, pct, text_font, Icon, Slide, ACCENT, DIM, RAISED, TEXT};
use editor_core::{Anim, Anims, TextAlign, TextFont, TextOverlay};
use egui::{pos2, vec2, Color32, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};

/// Ready-made text styles.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum TextStyle {
    Plain,
    Title,
    Caption,
    Subtitle,
    Label,
    Headline,
    Comic,
    Note,
    Script,
    Elegant,
    Retro,
    Pop,
}

impl TextStyle {
    pub(crate) const ALL: [TextStyle; 12] = [
        TextStyle::Plain,
        TextStyle::Title,
        TextStyle::Caption,
        TextStyle::Subtitle,
        TextStyle::Label,
        TextStyle::Headline,
        TextStyle::Comic,
        TextStyle::Note,
        TextStyle::Script,
        TextStyle::Elegant,
        TextStyle::Retro,
        TextStyle::Pop,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            TextStyle::Plain => "Plain",
            TextStyle::Title => "Title",
            TextStyle::Caption => "Caption",
            TextStyle::Subtitle => "Subtitle",
            TextStyle::Label => "Label",
            TextStyle::Headline => "Headline",
            TextStyle::Comic => "Comic",
            TextStyle::Note => "Note",
            TextStyle::Script => "Script",
            TextStyle::Elegant => "Elegant",
            TextStyle::Retro => "Retro",
            TextStyle::Pop => "Pop",
        }
    }

    pub(crate) fn sample(self) -> &'static str {
        match self {
            TextStyle::Plain => "Your text",
            TextStyle::Title => "Big title",
            TextStyle::Caption => "Caption",
            TextStyle::Subtitle => "A line of subtitles",
            TextStyle::Label => "NEW",
            TextStyle::Headline => "BREAKING",
            TextStyle::Comic => "WOW",
            TextStyle::Note => "note to self",
            TextStyle::Script => "Lovely",
            TextStyle::Elegant => "Chapter one",
            TextStyle::Retro => "LEVEL 1",
            TextStyle::Pop => "Hey!",
        }
    }

    /// The letters, colours, outline and box of the style. The words, their
    /// size and their place stay.
    pub(crate) fn dress(self, t: &mut TextOverlay) {
        const WHITE: [u8; 3] = [255, 255, 255];
        const BLACK: [u8; 3] = [0, 0, 0];
        let plain = TextOverlay { font: TextFont::Clean, ..Default::default() };
        let look = match self {
            TextStyle::Plain => plain,
            TextStyle::Title => TextOverlay { font: TextFont::Bold, ..plain },
            TextStyle::Caption => TextOverlay { color: [255, 221, 45], outline: 0.45, outline_color: BLACK, shadow: false, font: TextFont::Bold, ..plain },
            TextStyle::Subtitle => TextOverlay { background: true, box_color: BLACK, box_opacity: 0.6, shadow: false, ..plain },
            TextStyle::Label => TextOverlay { color: BLACK, background: true, box_color: [250, 204, 21], box_opacity: 1.0, shadow: false, font: TextFont::Bold, ..plain },
            TextStyle::Headline => TextOverlay { background: true, box_color: [220, 38, 38], box_opacity: 1.0, shadow: false, font: TextFont::Tall, ..plain },
            TextStyle::Comic => TextOverlay { color: WHITE, outline: 0.7, outline_color: [225, 29, 72], font: TextFont::Heavy, ..plain },
            TextStyle::Note => TextOverlay { font: TextFont::Hand, ..plain },
            TextStyle::Script => TextOverlay { color: [255, 214, 224], font: TextFont::Script, ..plain },
            TextStyle::Elegant => TextOverlay { color: [250, 240, 220], font: TextFont::Elegant, ..plain },
            TextStyle::Retro => TextOverlay { color: [74, 222, 128], font: TextFont::Pixel, ..plain },
            TextStyle::Pop => TextOverlay { color: [124, 58, 237], outline: 0.6, outline_color: WHITE, font: TextFont::Wide, ..plain },
        };
        (t.font, t.color, t.outline, t.outline_color, t.shadow) = (look.font, look.color, look.outline, look.outline_color, look.shadow);
        (t.background, t.box_color, t.box_opacity) = (look.background, look.box_color, look.box_opacity);
    }

    /// The whole style for a new text, with its usual size and place.
    pub(crate) fn apply(self, t: &mut TextOverlay) {
        self.dress(t);
        (t.size, t.x, t.y) = match self {
            TextStyle::Title => (0.1, 0.5, 0.42),
            TextStyle::Caption => (0.05, 0.5, 0.78),
            TextStyle::Subtitle => (0.042, 0.5, 0.86),
            TextStyle::Label => (0.05, 0.25, 0.12),
            TextStyle::Headline => (0.07, 0.5, 0.18),
            TextStyle::Comic => (0.1, 0.5, 0.35),
            TextStyle::Retro => (0.05, 0.5, 0.3),
            TextStyle::Script | TextStyle::Pop => (0.08, 0.5, 0.4),
            _ => (0.065, 0.5, 0.5),
        };
        if self == TextStyle::Comic || self == TextStyle::Pop {
            t.anim = Anims { enter: Anim::Pop, exit: Anim::None, seconds: 0.4 };
        }
    }
}

fn rgb(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

/// Draws words the way a style has them, `size` points big and in the middle
/// of `rect` (or from its left edge).
pub(crate) fn paint_words(p: &egui::Painter, rect: Rect, look: &TextOverlay, words: &str, size: f32, left: bool) {
    let layout = |color| p.layout_no_wrap(words.to_owned(), text_font(look.font, size), color);
    let ink = layout(rgb(look.color));
    let at = if left { rect.left_center() - vec2(0.0, ink.size().y / 2.0) } else { rect.center() - ink.size() / 2.0 };
    if look.background {
        let pad = vec2(size * 0.34, size * 0.06);
        p.rect_filled(Rect::from_min_size(at, ink.size()).expand2(pad), size * 0.22, rgb(look.box_color).gamma_multiply(look.box_opacity));
    }
    if look.outline > 0.0 {
        let edge = layout(rgb(look.outline_color));
        let r = (look.outline * size * 0.13).max(1.0);
        for k in 0..12 {
            let a = k as f32 * std::f32::consts::TAU / 12.0;
            p.galley_with_override_text_color(at + Vec2::angled(a) * r, edge.clone(), rgb(look.outline_color));
        }
    }
    p.galley(at, ink, rgb(look.color));
}

/// The parts of a text's settings.
const TABS: [&str; 6] = ["Style", "Font", "Colour", "Outline", "Box", "Place"];

impl Editor {
    pub(super) fn text_ui(&mut self, ui: &mut Ui, id: u64) {
        let wide = self.wide;
        let Some(t) = self.project.text_mut(id) else { return };
        // A new text's words are replaced by what is typed first.
        let focus = std::mem::take(&mut self.focus_text);
        let resp = widgets::text_input(ui, "text-words", &mut t.text, "Type your text", true, focus);
        if focus && wide {
            resp.scroll_to_me(None);
        }
        ui.add_space(2.0);
        if wide {
            for (i, name) in TABS.iter().enumerate() {
                section(ui, name);
                self.text_tab(ui, id, i);
                ui.add_space(4.0);
            }
        } else {
            let mut names = TABS.to_vec();
            names.push("Animate");
            if let Some(i) = widgets::tabs(ui, "text", widgets::PANEL, &names, self.text_tab) {
                self.text_tab = i;
            }
            // The same height for every tab, so nothing jumps.
            let top = ui.cursor().top();
            match self.text_tab {
                6 => self.animate_ui(ui),
                i => self.text_tab(ui, id, i),
            }
            let used = ui.cursor().top() - top;
            ui.add_space((150.0 - used).max(0.0));
        }
    }

    fn text_tab(&mut self, ui: &mut Ui, id: u64, tab: usize) {
        let wide = self.wide;
        let (out_w, out_h) = self.project.settings.size();
        let Some(t) = self.project.text_mut(id) else { return };
        match tab {
            0 => super::sheets::chip_rows(ui, wide, "text-styles", |ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                for style in TextStyle::ALL {
                    let mut look = TextOverlay::default();
                    style.dress(&mut look);
                    let on = (t.font, t.color, t.outline, t.background, t.box_color) == (look.font, look.color, look.outline, look.background, look.box_color);
                    let size = if wide { vec2(78.0, 58.0) } else { vec2(84.0, 74.0) };
                    let resp = style_tile(ui, size, on, style.label(), |p, r| paint_words(p, r, &look, "Abc", 21.0, false));
                    if resp.clicked() {
                        style.dress(t);
                    }
                }
            }),
            1 => {
                super::sheets::chip_rows(ui, wide, "text-fonts", |ui| {
                    ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                    for font in TextFont::ALL {
                        let size = if wide { vec2(78.0, 54.0) } else { vec2(84.0, 64.0) };
                        let look = TextOverlay { font, ..Default::default() };
                        if style_tile(ui, size, t.font == font, font.label(), |p, r| paint_words(p, r, &look, "Abc", 20.0, false)).clicked() {
                            t.font = font;
                        }
                    }
                });
                Slide::new("Size", 0.02..=0.3, &|v| format!("{:.0}", v * 1000.0)).log().ui(ui, &mut t.size);
            }
            2 => {
                if let Some(c) = color_row(ui, "text-colour", t.color) {
                    t.color = c;
                }
                Slide::new("Opacity", 0.05..=1.0, &pct).neutral(1.0).ui(ui, &mut t.opacity);
                widgets::switch(ui, "Soft shadow", "", &mut t.shadow);
            }
            3 => {
                if let Some(c) = color_row(ui, "outline-colour", t.outline_color) {
                    t.outline_color = c;
                    if t.outline == 0.0 {
                        t.outline = 0.4;
                    }
                }
                Slide::new("Thickness", 0.0..=1.0, &pct).ui(ui, &mut t.outline);
            }
            4 => {
                if let Some(c) = color_row(ui, "box-colour", t.box_color) {
                    t.box_color = c;
                    t.background = true;
                }
                ui.add_enabled_ui(t.background, |ui| Slide::new("Opacity", 0.05..=1.0, &pct).ui(ui, &mut t.box_opacity));
                widgets::switch(ui, "Box behind the text", "", &mut t.background);
            }
            _ => {
                ui.horizontal(|ui| {
                    if let Some((col, row)) = widgets::align_pad(ui) {
                        let b = editor_core::text::text_bounds(t, out_w, out_h);
                        t.x = place_at(col, (b[2] - b[0]) / out_w as f32 / 2.0);
                        t.y = place_at(row, (b[3] - b[1]) / out_h as f32 / 2.0);
                    }
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            for (align, icon) in [(TextAlign::Left, Icon::AlignLeft), (TextAlign::Center, Icon::AlignCenter), (TextAlign::Right, Icon::AlignRight)] {
                                if widgets::icon_toggle(ui, icon, widgets::hit(ui), t.align == align).on_hover_text("Line up the lines").clicked() {
                                    t.align = align;
                                }
                            }
                        });
                        if chip(ui, false, "Straighten").clicked() {
                            t.rotation = 0.0;
                        }
                    });
                });
                Slide::new("Size", 0.02..=0.3, &|v| format!("{:.0}", v * 1000.0)).log().ui(ui, &mut t.size);
                Slide::new("Rotate", -180.0..=180.0, &widgets::degrees).neutral(0.0).ui(ui, &mut t.rotation);
            }
        }
    }

    pub(crate) fn add_text(&mut self) {
        let id = self.project.add_text("Your text", self.time);
        self.selection = Selection::Text(id);
        self.sheet = Sheet::Text;
        self.text_tab = 0;
        self.focus_text = true;
    }

    /// Adds a text in one of the ready-made styles at the playhead.
    pub(crate) fn add_styled_text(&mut self, style: TextStyle) {
        let id = self.project.add_text(style.sample(), self.time);
        if let Some(t) = self.project.text_mut(id) {
            style.apply(t);
        }
        self.selection = Selection::Text(id);
        self.sheet = Sheet::Text;
        self.focus_text = true;
    }
}

/// A tile with a drawn sample and its name under it.
fn style_tile(ui: &mut Ui, size: Vec2, on: bool, name: &str, draw: impl FnOnce(&egui::Painter, Rect)) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    p.rect_filled(rect, 12, if resp.hovered() { RAISED.gamma_multiply(1.25) } else { RAISED });
    let pic = Rect::from_min_max(rect.min, pos2(rect.right(), rect.bottom() - 18.0));
    draw(&p, pic);
    p.text(pos2(rect.center().x, rect.bottom() - 6.0), egui::Align2::CENTER_BOTTOM, name, egui::FontId::proportional(11.0), if on { TEXT } else { DIM });
    if on {
        p.rect_stroke(rect, 12, Stroke::new(2.0, ACCENT), StrokeKind::Inside);
    }
    resp
}
