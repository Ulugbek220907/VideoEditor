//! Stickers: colourful emoji that can be put on the picture. They are texts
//! of one emoji, so they move, turn and animate like texts.

use super::{Editor, Selection, Sheet};
use crate::widgets;
use editor_core::{Anim, Anims, Frame, TextOverlay};
use egui::{pos2, Color32, Rect, Sense, Ui, Vec2};
use std::sync::OnceLock;

/// One picture with every sticker, in the order of the list.
const SHEET: &[u8] = include_bytes!("../../assets/stickers/stickers.png");
const LIST: &str = include_str!("../../assets/stickers/stickers.txt");
const CELL: u32 = 128;
const COLUMNS: u32 = 12;

/// Every group of stickers: its name, the place of its first sticker in the
/// sheet, and the stickers.
fn groups() -> Vec<(&'static str, usize, Vec<&'static str>)> {
    let mut first = 0;
    LIST.lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let name = words.next()?;
            let list: Vec<_> = words.collect();
            first += list.len();
            Some((name, first - list.len(), list))
        })
        .collect()
}

fn sheet() -> Option<&'static Frame> {
    static DECODED: OnceLock<Option<Frame>> = OnceLock::new();
    DECODED
        .get_or_init(|| {
            let image = image::load_from_memory(SHEET).ok()?.into_rgba8();
            Some(Frame { width: image.width(), height: image.height(), data: image.into_raw() })
        })
        .as_ref()
}

/// The picture of an emoji: ours when it is among the stickers, otherwise
/// whatever the system draws.
pub(crate) fn emoji_picture(what: &str, size: u32) -> Option<Frame> {
    let Some(place) = place_of(what) else { return crate::platform::emoji(what, size) };
    let sheet = sheet()?;
    let (x, y) = (place % COLUMNS * CELL, place / COLUMNS * CELL);
    let mut out = Frame::new(CELL, CELL);
    for row in 0..CELL {
        let from = (((y + row) * sheet.width + x) * 4) as usize;
        let to = (row * CELL * 4) as usize;
        let length = (CELL * 4) as usize;
        out.data[to..to + length].copy_from_slice(&sheet.data[from..from + length]);
    }
    Some(out)
}

/// All stickers as one texture.
fn texture(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let id = egui::Id::NULL.with("sticker-sheet");
    ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)).or_else(|| {
        let f = sheet()?;
        let image = egui::ColorImage::from_rgba_unmultiplied([f.width as usize, f.height as usize], &f.data);
        let tex = ctx.load_texture("stickers", image, egui::TextureOptions::LINEAR);
        ctx.data_mut(|d| d.insert_temp(id, tex.clone()));
        Some(tex)
    })
}

/// Where the sticker at `place` is in the texture.
fn uv(tex: &egui::TextureHandle, place: u32) -> Rect {
    let (cols, rows) = (COLUMNS as f32, tex.size()[1] as f32 / CELL as f32);
    let (x, y) = ((place % COLUMNS) as f32, (place / COLUMNS) as f32);
    Rect::from_min_max(pos2(x / cols, y / rows), pos2((x + 1.0) / cols, (y + 1.0) / rows))
}

fn place_of(what: &str) -> Option<u32> {
    let plain = what.trim_end_matches('\u{FE0F}');
    groups().into_iter().find_map(|(_, first, list)| list.iter().position(|e| *e == plain).map(|i| (first + i) as u32))
}

/// Draws a sticker into `rect`.
pub(crate) fn paint_sticker(p: &egui::Painter, what: &str, rect: Rect) {
    if let (Some(place), Some(tex)) = (place_of(what), texture(p.ctx())) {
        p.image(tex.id(), rect, uv(&tex, place), Color32::WHITE);
    }
}

impl Editor {
    pub(super) fn stickers_ui(&mut self, ui: &mut Ui) {
        let Some(tex) = texture(ui.ctx()) else { return };
        let groups = groups();
        let names: Vec<&str> = groups.iter().map(|g| g.0).collect();
        self.sticker_tab = self.sticker_tab.min(groups.len() - 1);
        if let Some(i) = widgets::tabs(ui, "stickers", widgets::PANEL, &names, self.sticker_tab) {
            self.sticker_tab = i;
        }
        let (_, first, list) = &groups[self.sticker_tab];
        let mut picked = None;
        // As many in a row as fit, spread evenly.
        let room = ui.available_width();
        let columns = (room / 52.0).floor().max(1.0);
        let size = Vec2::splat((room / columns).min(64.0));
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        for (r, row) in list.chunks(columns as usize).enumerate() {
            ui.horizontal(|ui| {
                for (i, sticker) in row.iter().enumerate() {
                    let place = (first + r * columns as usize + i) as u32;
                    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
                    let grow = if resp.is_pointer_button_down_on() { 0.8 } else if resp.hovered() { 1.0 } else { 0.86 };
                    let at = Rect::from_center_size(rect.center(), Vec2::splat(size.x.min(48.0) * grow));
                    ui.painter().image(tex.id(), at, uv(&tex, place), Color32::WHITE);
                    if resp.clicked() {
                        picked = Some(*sticker);
                    }
                }
            });
        }
        if let Some(sticker) = picked {
            self.add_sticker(sticker);
        }
    }

    pub(crate) fn add_sticker(&mut self, sticker: &str) {
        self.playing = false;
        log::info!("sticker: {sticker}");
        let at = self.start_new(TextOverlay::default().duration);
        let id = self.project.add_text(sticker, at);
        if let Some(t) = self.project.text_mut(id) {
            (t.size, t.x, t.y) = (0.13, 0.5, 0.4);
            t.anim = Anims { enter: Anim::Pop, exit: Anim::None, seconds: 0.4 };
        }
        self.selection = Selection::Text(id);
        self.sheet = Sheet::None;
    }
}

/// Whether a text is just a sticker.
pub(crate) fn is_sticker(text: &str) -> bool {
    let text = text.trim_end_matches('\u{FE0F}');
    LIST.lines().any(|l| l.split_whitespace().skip(1).any(|e| e == text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_sticker_has_a_picture() {
        let all: Vec<_> = groups().into_iter().flat_map(|(_, _, list)| list).collect();
        let sheet = sheet().unwrap();
        assert_eq!(sheet.width, COLUMNS * CELL);
        assert_eq!(sheet.height, (all.len() as u32).div_ceil(COLUMNS) * CELL);
        for sticker in all {
            assert!(is_sticker(sticker));
            let f = emoji_picture(sticker, 64).unwrap();
            let solid = f.data.chunks_exact(4).filter(|p| p[3] > 200).count();
            assert!(solid > 1500, "{sticker} is almost empty: {solid}");
        }
        assert!(!is_sticker("Hello"));
    }
}
