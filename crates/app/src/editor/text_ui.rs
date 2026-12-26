//! Texts: the ready-made styles and the settings of a text.

use crate::lang::{t, tf};
use super::sheets::{color_row, place_at, section};
use super::{Editor, Selection, Sheet};
use crate::platform;
use crate::widgets::{Hint, self, chip, pct, signed, Icon, Slide, ACCENT, DIM, RAISED, TEXT};
use editor_core::{fonts, Anim, Anims, Spoken, TextAlign, TextFont, TextOverlay};
use egui::{pos2, vec2, Color32, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};
use std::path::{Path, PathBuf};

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
    Neon,
    Gold,
    Sunset,
    Chrome,
    Sticker,
    Depth,
    Arch,
    Shorts,
    Highlight,
    Karaoke,
}

impl TextStyle {
    pub(crate) const ALL: [TextStyle; 22] = [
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
        TextStyle::Neon,
        TextStyle::Gold,
        TextStyle::Sunset,
        TextStyle::Chrome,
        TextStyle::Sticker,
        TextStyle::Depth,
        TextStyle::Arch,
        TextStyle::Shorts,
        TextStyle::Highlight,
        TextStyle::Karaoke,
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
            TextStyle::Neon => "Neon",
            TextStyle::Gold => "Gold",
            TextStyle::Sunset => "Sunset",
            TextStyle::Chrome => "Chrome",
            TextStyle::Sticker => "Sticker",
            TextStyle::Depth => "Depth",
            TextStyle::Arch => "Arch",
            TextStyle::Shorts => "Shorts",
            TextStyle::Highlight => "Highlight",
            TextStyle::Karaoke => "Karaoke",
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
            TextStyle::Neon => "Open late",
            TextStyle::Gold => "Congratulations",
            TextStyle::Sunset => "Summer",
            TextStyle::Chrome => "FUTURE",
            TextStyle::Sticker => "Yes please",
            TextStyle::Depth => "GAME ON",
            TextStyle::Arch => "All around the world",
            TextStyle::Shorts => "Every word pops",
            TextStyle::Highlight => "Every word counts",
            TextStyle::Karaoke => "Sing along with me",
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
            TextStyle::Neon => TextOverlay { color: [255, 226, 243], glow: 0.9, glow_color: [236, 40, 150], shadow: false, font: TextFont::Script, ..plain },
            TextStyle::Gold => TextOverlay { color: [255, 246, 190], gradient: Some([196, 120, 14]), font: TextFont::Elegant, ..plain },
            TextStyle::Sunset => TextOverlay { color: [253, 224, 71], gradient: Some([236, 64, 140]), font: TextFont::Bold, ..plain },
            TextStyle::Chrome => TextOverlay { color: WHITE, gradient: Some([104, 128, 160]), outline: 0.2, outline_color: [15, 23, 42], font: TextFont::Wide, ..plain },
            TextStyle::Sticker => TextOverlay { color: [17, 24, 39], outline: 0.8, outline_color: WHITE, font: TextFont::Bold, ..plain },
            TextStyle::Depth => TextOverlay { color: [255, 214, 102], depth: 0.6, depth_color: [190, 18, 60], shadow: false, font: TextFont::Heavy, ..plain },
            TextStyle::Arch => TextOverlay { bend: 0.35, font: TextFont::Bold, ..plain },
            TextStyle::Shorts => TextOverlay { outline: 0.4, outline_color: BLACK, spoken: Spoken::Pop, spoken_color: [250, 204, 21], font: TextFont::Bold, ..plain },
            TextStyle::Highlight => TextOverlay { spoken: Spoken::Box, spoken_color: [124, 58, 237], font: TextFont::Bold, ..plain },
            TextStyle::Karaoke => TextOverlay { spoken: Spoken::Karaoke, spoken_color: [34, 211, 238], ..plain },
        };
        let align = t.align;
        t.copy_look(&look);
        t.align = align;
    }

    /// Whether a text has just this style.
    fn is_on(self, t: &TextOverlay) -> bool {
        let mut like = t.clone();
        self.dress(&mut like);
        like == *t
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
            TextStyle::Script | TextStyle::Pop | TextStyle::Neon | TextStyle::Gold | TextStyle::Sunset | TextStyle::Chrome | TextStyle::Depth => (0.08, 0.5, 0.4),
            TextStyle::Shorts | TextStyle::Highlight | TextStyle::Karaoke => (0.05, 0.5, 0.72),
            _ => (0.065, 0.5, 0.5),
        };
        if self == TextStyle::Comic || self == TextStyle::Pop {
            t.anim = Anims { enter: Anim::Pop, exit: Anim::None, seconds: 0.4 };
        }
    }
}

/// A text as a picture, just as it will be on the video, `size` points big in
/// `room` points. Kept by the interface.
fn picture(ctx: &egui::Context, look: &TextOverlay, words: &str, size: f32, room: Vec2) -> (egui::TextureHandle, TextOverlay, (u32, u32)) {
    let k = ctx.pixels_per_point();
    let (w, h) = ((room.x * k).round().max(1.0), (room.y * k).round().max(1.0));
    // Capitals as tall as those of the interface's font at this size.
    let text = TextOverlay { text: words.to_owned(), size: size * 1.16 * k / h, x: 0.5, y: 0.5, rotation: 0.0, anim: Anims::default(), keys: Default::default(), words: Vec::new(), ..look.clone() };
    let pixels = (w as u32, h as u32);
    let key = egui::Id::NULL.with(("text-picture", format!("{text:?}"), pixels));
    if let Some(tex) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(key)) {
        return (tex, text, pixels);
    }
    let f = editor_core::text::TextPainter::default().alone(&text, pixels);
    let image = egui::ColorImage::from_rgba_premultiplied([w as usize, h as usize], &f.data);
    let tex = ctx.load_texture("words", image, egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(key, tex.clone()));
    (tex, text, pixels)
}

/// Draws words the way a style has them, `size` points big and in the middle
/// of `rect` (or from its left edge).
pub(crate) fn paint_words(p: &egui::Painter, rect: Rect, look: &TextOverlay, words: &str, size: f32, left: bool) {
    let (tex, text, (w, h)) = picture(p.ctx(), look, words, size, rect.size());
    let mut at = rect;
    if left {
        let b = editor_core::text::text_bounds(&text, w, h);
        let pad = if look.background { 0.0 } else { size * 0.35 };
        at = rect.translate(vec2(-(b[0] / w as f32 * rect.width()) - pad, 0.0));
    }
    p.image(tex.id(), at, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
}

/// The parts of a text's settings.
const TABS: [&str; 10] = ["Style", "Font", "Colour", "Outline", "Shadow", "Glow", "Box", "Shape", "Words", "Place"];
/// With the animations, which are a page of their own on computers.
#[cfg(test)]
pub(super) const PARTS: usize = TABS.len() + 1;
/// How tall the settings are on phones, whichever part is open.
const TAB_H: f32 = 156.0;

/// What a text without its own font is written in when one goes missing, and
/// how samples of fonts look.
fn sample_of(font: TextFont, own: Option<&str>) -> TextOverlay {
    TextOverlay { font, own_font: own.map(str::to_owned), shadow: false, ..Default::default() }
}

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
                n if n == TABS.len() => self.animate_ui(ui),
                i => self.text_tab(ui, id, i),
            }
            let used = ui.cursor().top() - top;
            #[cfg(test)]
            {
                self.taller = if widgets::touch(ui.ctx()) && ui.available_width() >= 340.0 { used - TAB_H - ui.spacing().item_spacing.y } else { 0.0 };
            }
            ui.add_space((TAB_H - used).max(0.0));
        }
    }

    fn text_tab(&mut self, ui: &mut Ui, id: u64, tab: usize) {
        let wide = self.wide;
        let (out_w, out_h) = self.project.settings.size();
        let Some(t) = self.project.text_mut(id) else { return };
        match tab {
            0 => super::sheets::chip_rows(ui, wide, "text-styles", |ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                let mut tile = |ui: &mut Ui, style: &TextStyle, size: Vec2| {
                    let mut look = TextOverlay::default();
                    style.dress(&mut look);
                    if style_tile(ui, size, style.is_on(t), style.label(), |p, r| paint_words(p, r, &look, "Abc", 21.0, false)).clicked() {
                        style.dress(t);
                    }
                };
                if wide {
                    TextStyle::ALL.iter().for_each(|s| tile(ui, s, vec2(78.0, 58.0)));
                } else {
                    // Two rows, to see more at once.
                    for column in TextStyle::ALL.chunks(2) {
                        ui.vertical(|ui| column.iter().for_each(|s| tile(ui, s, vec2(84.0, 72.0))));
                    }
                }
            }),
            1 => {
                let size = if wide { vec2(78.0, 54.0) } else { vec2(84.0, 64.0) };
                let mut bring = false;
                super::sheets::chip_rows(ui, wide, "text-fonts", |ui| {
                    ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                    let add = style_tile(ui, size, false, "Add font", |p, r| Icon::Plus.paint(p, r.center() + vec2(0.0, 3.0), ACCENT));
                    bring = add.hint("Use a font file of your own (.ttf or .otf)").clicked();
                    for name in fonts::own_fonts() {
                        let on = t.own_font.as_deref() == Some(&name);
                        let label = Path::new(&name).file_stem().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                        let look = sample_of(TextFont::Clean, Some(&name));
                        let resp = style_tile(ui, size, on, &label, |p, r| paint_words(p, r, &look, "Abc", 20.0, false));
                        if on {
                            // The cross on the one in use takes it away.
                            let c = resp.rect.right_top() + vec2(-12.0, 12.0);
                            ui.painter().circle_filled(c, 9.0, Color32::from_black_alpha(170));
                            Icon::Close.paint_sized(ui.painter(), c, TEXT, 0.55);
                            let cross = Rect::from_center_size(resp.rect.right_top() + vec2(-18.0, 18.0), vec2(36.0, 36.0));
                            if ui.interact(cross, ui.scope_id().with(("remove-font", &name)), Sense::click()).hint("Remove this font from the app").clicked() {
                                fonts::remove_font(&name);
                                t.own_font = None;
                                self.tip = Some(tf!("{name} is no longer in the app", name = label));
                                continue;
                            }
                        }
                        if resp.clicked() {
                            t.own_font = Some(name);
                        }
                    }
                    for font in TextFont::ALL {
                        let on = t.own_font.is_none() && t.font == font;
                        if style_tile(ui, size, on, font.label(), |p, r| paint_words(p, r, &sample_of(font, None), "Abc", 20.0, false)).clicked() {
                            (t.font, t.own_font) = (font, None);
                        }
                    }
                });
                Slide::new("Size", 0.02..=0.3, &|v| format!("{:.0}", v * 1000.0)).log().ui(ui, &mut t.size);
                if bring {
                    self.bring(platform::Files::Fonts);
                }
            }
            2 => {
                let fade = &mut self.text_fade;
                super::sheets::chip_rows(ui, wide, "text-colours", |ui| {
                    if chip(ui, !*fade, "Colour").clicked() {
                        *fade = false;
                    }
                    if chip(ui, *fade, "Fades to").hint("The colour at the feet of the letters").clicked() {
                        *fade = true;
                    }
                    if ui.add_enabled(t.gradient.is_some(), |ui: &mut Ui| chip(ui, false, "One colour")).clicked() {
                        (t.gradient, *fade) = (None, false);
                    }
                });
                if *fade {
                    if let Some(c) = color_row(ui, "text-colour-2", t.gradient.unwrap_or(t.color)) {
                        t.gradient = Some(c);
                    }
                } else if let Some(c) = color_row(ui, "text-colour", t.color) {
                    t.color = c;
                }
                Slide::new("Opacity", 0.05..=1.0, &pct).neutral(1.0).ui(ui, &mut t.opacity);
            }
            3 => {
                if let Some(c) = color_row(ui, "outline-colour", t.outline_color) {
                    t.outline_color = c;
                    if t.outline == 0.0 {
                        t.outline = 0.4;
                    }
                }
                Slide::new("Thickness", 0.0..=1.0, &pct).neutral(0.0).ui(ui, &mut t.outline);
            }
            4 => {
                widgets::switch(ui, "Soft shadow", "", &mut t.shadow);
                if let Some(c) = color_row(ui, "depth-colour", t.depth_color) {
                    t.depth_color = c;
                    if t.depth == 0.0 {
                        t.depth = 0.5;
                    }
                }
                Slide::new("Depth", 0.0..=1.0, &pct).neutral(0.0).ui(ui, &mut t.depth);
            }
            5 => {
                if let Some(c) = color_row(ui, "glow-colour", t.glow_color) {
                    t.glow_color = c;
                    if t.glow == 0.0 {
                        t.glow = 0.7;
                    }
                }
                Slide::new("Glow", 0.0..=1.0, &pct).neutral(0.0).ui(ui, &mut t.glow);
            }
            6 => {
                if let Some(c) = color_row(ui, "box-colour", t.box_color) {
                    t.box_color = c;
                    t.background = true;
                }
                ui.add_enabled_ui(t.background, |ui| Slide::new("Opacity", 0.05..=1.0, &pct).ui(ui, &mut t.box_opacity));
                widgets::switch(ui, "Box behind the text", "", &mut t.background);
            }
            7 => {
                Slide::new("Curve", -1.0..=1.0, &signed).neutral(0.0).ui(ui, &mut t.bend);
                Slide::new("Letters", -0.1..=0.6, &signed).neutral(0.0).ui(ui, &mut t.spacing);
                Slide::new("Lines", 0.7..=2.0, &pct).neutral(1.0).ui(ui, &mut t.lines);
            }
            8 => {
                super::sheets::chip_rows(ui, wide, "text-spoken", |ui| {
                    for s in Spoken::ALL {
                        if chip(ui, t.spoken == s, s.label()).clicked() {
                            t.spoken = s;
                        }
                    }
                });
                let coloured = !matches!(t.spoken, Spoken::Off | Spoken::Appear | Spoken::Single);
                ui.add_enabled_ui(coloured, |ui| {
                    if let Some(c) = color_row(ui, "spoken-colour", t.spoken_color) {
                        t.spoken_color = c;
                    }
                });
                widgets::note(ui, match t.spoken {
                    Spoken::Off => "Lets the words follow the voice, one after another",
                    _ if t.words.is_empty() => "The words are spread over the text's time. Auto captions know when each one is said.",
                    _ => "Each word at the moment it is said",
                });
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
                            let size = widgets::hit(ui).min((ui.available_width() - 8.0) / 3.0);
                            for (align, icon) in [(TextAlign::Left, Icon::AlignLeft), (TextAlign::Center, Icon::AlignCenter), (TextAlign::Right, Icon::AlignRight)] {
                                if widgets::icon_toggle(ui, icon, size, t.align == align).hint("Line up the lines").clicked() {
                                    t.align = align;
                                }
                            }
                        });
                        if !wide {
                            size_and_turn(ui, t);
                        }
                    });
                });
                if wide {
                    size_and_turn(ui, t);
                }
            }
        }
    }

    /// Asks for files of a kind that is not put on the timeline itself.
    pub(super) fn bring(&mut self, files: platform::Files) {
        self.playing = false;
        if platform::OWN_PICKER {
            platform::pick(files, files == platform::Files::Fonts);
            self.bringing = Some(files);
            return;
        }
        #[cfg(not(target_os = "android"))]
        {
            let (title, name, endings): (_, _, &[&str]) = match files {
                platform::Files::Fonts => ("Add fonts", "Fonts", &fonts::FONT_EXT),
                _ => ("Open subtitles", "Subtitles", &editor_core::subtitles::SUBTITLE_EXT),
            };
            if let Some(paths) = rfd::FileDialog::new().set_title(t(title)).add_filter(t(name), endings).pick_files() {
                self.brought(files, paths);
            }
        }
    }

    /// Takes in what was brought.
    pub(super) fn brought(&mut self, files: platform::Files, paths: Vec<PathBuf>) {
        let mut problem = None;
        for path in paths {
            let bytes = platform::read_file(&path).map_err(|e| e.to_string());
            let done = bytes.and_then(|bytes| match files {
                platform::Files::Fonts => fonts::add_font(&bytes).map(|name| {
                    if let Selection::Text(id) = self.selection {
                        if let Some(t) = self.project.text_mut(id) {
                            t.own_font = Some(name);
                        }
                    }
                }),
                _ => editor_core::subtitles::read(&bytes).map(|lines| self.take_subtitles(&lines)),
            });
            if let Err(e) = done {
                problem = Some(format!("{}: {e}", editor_core::media::display_name(&path)));
            }
        }
        if problem.is_some() {
            self.tip = problem;
        }
    }

    pub(crate) fn add_text(&mut self) {
        let at = self.start_new(TextOverlay::default().duration);
        let id = self.project.add_text(t("Your text"), at);
        self.selection = Selection::Text(id);
        self.sheet = Sheet::Text;
        self.text_tab = 0;
        self.focus_text = true;
    }

    /// Adds a text in one of the ready-made styles at the playhead.
    pub(crate) fn add_styled_text(&mut self, style: TextStyle) {
        let at = self.start_new(TextOverlay::default().duration);
        let id = self.project.add_text(t(style.sample()), at);
        if let Some(t) = self.project.text_mut(id) {
            style.apply(t);
        }
        self.selection = Selection::Text(id);
        self.sheet = Sheet::Text;
        self.focus_text = true;
    }
}

fn size_and_turn(ui: &mut Ui, t: &mut TextOverlay) {
    Slide::new("Size", 0.02..=0.3, &|v| format!("{:.0}", v * 1000.0)).log().ui(ui, &mut t.size);
    Slide::new("Turn", -180.0..=180.0, &widgets::degrees).neutral(0.0).ui(ui, &mut t.rotation);
}

/// A tile with a drawn sample and its name under it.
fn style_tile(ui: &mut Ui, size: Vec2, on: bool, name: &str, draw: impl FnOnce(&egui::Painter, Rect)) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    p.rect_filled(rect, 12, if resp.hovered() { RAISED.gamma_multiply(1.25) } else { RAISED });
    let pic = Rect::from_min_max(rect.min, pos2(rect.right(), rect.bottom() - 18.0));
    draw(&p, pic);
    widgets::caption(&p, pos2(rect.center().x, rect.bottom() - 6.0), name, 11.0, if on { TEXT } else { DIM }, rect.width() - 6.0);
    if on {
        p.rect_stroke(rect, 12, Stroke::new(2.0, ACCENT), StrokeKind::Inside);
    }
    widgets::named(&resp, ui, on, t(name));
    resp
}
