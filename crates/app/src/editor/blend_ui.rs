//! How a layer and what is under it become one picture.

use super::sheets::chip_rows;
use super::Editor;
use crate::widgets::{self, pct, picture_tile, Slide};
use editor_core::media::{is_image, load_thumbnail};
use editor_core::mix::mixed;
use editor_core::{Frame, MediaBackend, Mix};
use egui::{ColorImage, Sense, TextureHandle, TextureOptions, Ui};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

/// Pictures of two files: the main track's and the layer's, each with its
/// time in thousandths of a second.
type Pair = [(PathBuf, i64); 2];

/// A small picture for every way of mixing, made in the background.
#[derive(Default)]
pub(super) struct Mixes {
    of: Option<Pair>,
    rx: Option<Receiver<Vec<ColorImage>>>,
    tiles: Vec<TextureHandle>,
}

const SIDE: u32 = 120;

/// The middle of a picture as a square, and how solid it is there.
fn square(f: &Frame) -> Vec<[u8; 4]> {
    let side = f.width.min(f.height).max(1);
    let (x0, y0) = ((f.width - side) / 2, (f.height - side) / 2);
    (0..SIDE * SIDE).map(|i| f.pixel(x0 + i % SIDE * side / SIDE, y0 + i / SIDE * side / SIDE)).collect()
}

fn mix_pictures(under: &Frame, over: &Frame) -> Vec<ColorImage> {
    let (under, over) = (square(under), square(over));
    let one = |m: Mix| {
        let table = m.table();
        let pixels = under.iter().zip(&over).map(|(u, o)| {
            let c = mixed(table, u, [o[0], o[1], o[2]]);
            let a = o[3] as u32;
            let v = |k: usize| ((u[k] as u32 * (255 - a) + c[k] as u32 * a) / 255) as u8;
            egui::Color32::from_rgb(v(0), v(1), v(2))
        });
        ColorImage::new([SIDE as usize; 2], pixels.collect())
    };
    Mix::ALL.into_iter().map(one).collect()
}

impl Mixes {
    fn want(&mut self, ctx: &egui::Context, backend: &Arc<dyn MediaBackend>, pair: Pair) {
        if let Some(Ok(images)) = self.rx.as_ref().map(|rx| rx.try_recv()) {
            self.tiles = images.into_iter().enumerate().map(|(i, image)| ctx.load_texture(format!("mix-{i}"), image, TextureOptions::LINEAR)).collect();
            self.rx = None;
        }
        if self.of.as_ref() == Some(&pair) {
            return;
        }
        self.of = Some(pair.clone());
        let (tx, rx) = channel();
        self.rx = Some(rx);
        let (backend, ctx) = (backend.clone(), ctx.clone());
        std::thread::spawn(move || {
            let [under, over] = pair.map(|(path, ms)| if is_image(&path) { load_thumbnail(&path, SIDE * 2) } else { backend.thumbnail(&path, ms as f64 / 1000.0, SIDE * 2, SIDE * 2) });
            // With nothing under the layer it is black there.
            let under = under.unwrap_or_else(|_| Frame::new(SIDE, SIDE));
            if let Ok(over) = over {
                let _ = tx.send(mix_pictures(&under, &over));
                ctx.request_repaint();
            }
        });
    }
}

impl Editor {
    pub(super) fn blend_ui(&mut self, ui: &mut Ui, id: u64) {
        let ctx = ui.ctx().clone();
        let (p, t) = (&self.project, self.time);
        let Some(layer) = p.overlay(id) else { return };
        // Half a second apart is close enough.
        let ms = |t: f64| (t * 2.0).round() as i64 * 500;
        let under = p.clip_at(t).map_or((PathBuf::new(), 0), |i| (p.clips[i].path.clone(), ms(p.clips[i].picture_at(t - p.layout()[i].start))));
        let at = (t - layer.start).clamp(0.0, layer.clip.duration());
        self.mixes.want(&ctx, &self.backend, [under, (layer.clip.path.clone(), ms(layer.clip.picture_at(at)))]);
        let current = layer.clip.mix;
        let mut picked = None;
        let side = if self.wide { 64.0 } else { 70.0 };
        chip_rows(ui, self.wide, "mixes", |ui| {
            ui.spacing_mut().item_spacing = egui::Vec2::splat(if side > 65.0 { 8.0 } else { 6.0 });
            for (i, m) in Mix::ALL.into_iter().enumerate() {
                if picture_tile(ui, side, self.mixes.tiles.get(i), m == current, m.label(), Sense::click()).clicked() {
                    picked = Some(m);
                }
            }
        });
        let Some(c) = self.project.any_clip_mut(id) else { return };
        if let Some(m) = picked {
            c.mix = m;
        }
        Slide::new("Opacity", 0.0..=1.0, &pct).neutral(1.0).ui(ui, &mut c.opacity);
        // As high for one line as for two, or the page would jump.
        ui.scope(|ui| {
            ui.set_min_height(34.0);
            widgets::note(ui, c.mix.about());
        });
    }
}
