//! Effects on the timeline: tiles that show each one moving on the picture
//! under the playhead, and their settings.

use super::animate::square;
use super::{Editor, LibraryDrag, Selection, Sheet};
use crate::lang::t;
use crate::widgets::{self, gap, Slide, ACCENT, PANEL, RAISED, TEXT};
use editor_core::effects::EffectGroup;
use editor_core::{Effect, Frame, MediaBackend, Moment, EFFECT_SPEED, FILTER_DURATION, MIN_CLIP};
use egui::{pos2, vec2, Color32, Rect, Sense, Stroke, StrokeKind, Ui};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

/// How often the tiles move, times a second.
const TILE_FPS: f64 = 15.0;
/// After this many seconds the tiles start again.
const TILE_LOOP: f64 = 6.0;
const TILE: (u32, u32) = (132, 112);

/// Small moving pictures of the effects. Only those in sight are drawn.
#[derive(Default)]
pub(super) struct EffectTiles {
    key: Option<(PathBuf, i64)>,
    rx: Option<Receiver<Frame>>,
    still: Option<Frame>,
    tiles: HashMap<Effect, (egui::TextureHandle, u64)>,
    frame: Option<Frame>,
    spare: Option<Frame>,
}

impl EffectTiles {
    /// Asks for the picture of a file to show the effects on.
    fn want(&mut self, ctx: &egui::Context, backend: &Arc<dyn MediaBackend>, source: Option<(PathBuf, f64)>) {
        if let Some(still) = self.rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.rx = None;
            self.still = Some(still);
        }
        if self.still.is_none() {
            self.still = Some(backdrop());
        }
        let Some((path, time)) = source else { return };
        // Half a second apart is close enough.
        let key = (path, (time * 2.0).round() as i64);
        if self.key.as_ref() == Some(&key) || self.rx.is_some() {
            return;
        }
        self.key = Some(key.clone());
        let (tx, rx) = channel();
        self.rx = Some(rx);
        let (backend, ctx) = (backend.clone(), ctx.clone());
        std::thread::spawn(move || {
            let (path, at) = key;
            let read = if editor_core::media::is_image(&path) { editor_core::media::load_thumbnail(&path, 200).ok() } else { backend.thumbnail(&path, at as f64 / 2.0, 200, 200).ok() };
            let _ = tx.send(read.map_or_else(backdrop, |f| square(Some(f), TILE.0, TILE.1, [0; 3])));
            ctx.request_repaint();
        });
    }

    fn tile(&mut self, ctx: &egui::Context, effect: Effect) -> Option<&egui::TextureHandle> {
        let still = self.still.as_ref()?;
        let tick = (ctx.input(|i| i.time) * TILE_FPS) as u64;
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(1.0 / TILE_FPS));
        if self.tiles.get(&effect).is_none_or(|(_, at)| *at != tick) {
            let frame = self.frame.get_or_insert_with(|| Frame::new(TILE.0, TILE.1));
            frame.data.copy_from_slice(&still.data);
            // A little later than its start, where some show nothing yet.
            let t = 0.5 + (tick as f64 / TILE_FPS) % TILE_LOOP;
            effect.draw(0.8, Moment { t, beat: None }, frame, self.spare.get_or_insert_with(|| Frame::new(0, 0)));
            let image = egui::ColorImage::from_rgba_unmultiplied([TILE.0 as usize, TILE.1 as usize], &frame.data);
            match self.tiles.get_mut(&effect) {
                Some((tex, at)) => {
                    tex.set(image, egui::TextureOptions::LINEAR);
                    *at = tick;
                }
                None => {
                    let tex = ctx.load_texture(format!("effect-{effect:?}"), image, egui::TextureOptions::LINEAR);
                    self.tiles.insert(effect, (tex, tick));
                }
            }
        }
        self.tiles.get(&effect).map(|(tex, _)| tex)
    }
}

/// Hills under an evening sky, for when there is no picture yet.
fn backdrop() -> Frame {
    let mut f = Frame::new(TILE.0, TILE.1);
    for (i, p) in f.data.chunks_exact_mut(4).enumerate() {
        let (x, y) = ((i as u32 % TILE.0) as f32 / TILE.0 as f32, (i as u32 / TILE.0) as f32 / TILE.1 as f32);
        let far = 0.62 + 0.06 * (x * 9.0).sin();
        let near = 0.78 + 0.07 * (x * 6.0 + 2.0).sin();
        let c = if (x - 0.62).hypot((y - 0.42) * TILE.1 as f32 / TILE.0 as f32) < 0.11 {
            [255, 224, 150]
        } else if y > near {
            [38, 70, 83]
        } else if y > far {
            [92, 84, 130]
        } else {
            [(120.0 + 130.0 * y) as u8, (110.0 + 60.0 * y) as u8, 190]
        };
        p[..3].copy_from_slice(&c);
    }
    f
}

/// One effect as a moving picture with its name.
fn effect_tile(ui: &mut Ui, tiles: &mut EffectTiles, on: bool, effect: Effect, size: egui::Vec2, drag: bool) -> egui::Response {
    let sense = if drag { Sense::click_and_drag() } else { Sense::click() };
    let (rect, resp) = ui.allocate_exact_size(size + vec2(0.0, 20.0), sense);
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let pic = Rect::from_min_size(rect.min, size);
    p.rect_filled(pic, 12, RAISED);
    let ctx = ui.ctx().clone();
    if let Some(tex) = tiles.tile(&ctx, effect) {
        widgets::rounded_image(&p, tex, pic, 12);
    }
    widgets::caption(&p, pos2(rect.center().x, rect.bottom()), effect.label(), 11.5, if on { ACCENT } else { TEXT }, rect.width());
    if on || resp.hovered() {
        let stroke = if on { Stroke::new(2.5, ACCENT) } else { Stroke::new(1.5, Color32::from_white_alpha(120)) };
        p.rect_stroke(pic, 12, stroke, StrokeKind::Inside);
    }
    resp
}

impl Editor {
    /// Puts an effect on the timeline from `at`, selects it and opens its
    /// settings.
    pub(crate) fn add_effect(&mut self, effect: Effect, at: f64) -> u64 {
        let id = self.project.insert_filter(editor_core::FilterItem::effect(effect, at));
        self.select(Selection::Filter(id));
        self.sheet = Sheet::Effect;
        id
    }

    /// The main track's picture under the playhead, for tiles to show.
    fn picture_here(&self) -> Option<(PathBuf, f64)> {
        let p = &self.project;
        let i = p.clip_at(self.time)?;
        Some((p.clips[i].path.clone(), p.clips[i].picture_at(self.time - p.layout()[i].start)))
    }

    fn want_effect_tiles(&mut self, ctx: &egui::Context) {
        // Playing on would ask for a new picture all the time.
        let source = if self.playing { None } else { self.picture_here() };
        self.effect_tiles.want(ctx, &self.backend, source);
    }

    pub(super) fn effect_ui(&mut self, ui: &mut Ui, id: u64) {
        let ctx = ui.ctx().clone();
        self.want_effect_tiles(&ctx);
        let Some(current) = self.project.filter_item(id).and_then(|f| f.effect) else { return };
        let group = self.effect_tab.filter(|(of, _)| *of == id).map_or(current.group(), |(_, g)| g);
        let names = EffectGroup::ALL.map(EffectGroup::label);
        let open = EffectGroup::ALL.iter().position(|g| *g == group).unwrap_or(0);
        if let Some(i) = widgets::tabs(ui, "effects", PANEL, &names, open) {
            self.effect_tab = Some((id, EffectGroup::ALL[i]));
        }
        let mut choice = None;
        let tiles = &mut self.effect_tiles;
        super::sheets::chip_rows(ui, self.wide, "effect-row", |ui| {
            for e in Effect::ALL.into_iter().filter(|e| e.group() == group) {
                if effect_tile(ui, tiles, e == current, e, vec2(66.0, 56.0), false).clicked() {
                    choice = Some(e);
                }
            }
        });
        let waiting = self.project.filter_item(id).is_some_and(|f| f.on_beat) && !self.mark_music(&ctx, id);
        let has_music = !self.project.audio.is_empty();
        let Some(f) = self.project.filter_item_mut(id) else { return };
        if let Some(e) = choice {
            f.effect = Some(e);
        }
        let effect = f.effect.unwrap_or(current);
        // Always all of them, so that nothing moves from one to the next.
        ui.add_enabled_ui(effect.has_amount(), |ui| Slide::new("Amount", 0.0..=1.0, &widgets::pct).neutral(0.7).ui(ui, &mut f.strength));
        ui.add_enabled_ui(effect.moves(), |ui| Slide::new("Speed", EFFECT_SPEED.0 as f64..=EFFECT_SPEED.1 as f64, &|v: f64| widgets::times((v * 20.0).round() / 20.0)).log().neutral(1.0).ui(ui, &mut f.speed));
        if self.wide {
            Slide::new("Length", MIN_CLIP..=60.0, &widgets::seconds).log().ui(ui, &mut f.duration);
        }
        let detail = match (effect.has_beat(), has_music) {
            (false, _) => "Not with this effect",
            (_, false) => "Add music first",
            _ if waiting => "Listening to the music…",
            _ => "Hits on every beat of the music",
        };
        ui.add_enabled_ui(has_music && effect.has_beat(), |ui| widgets::switch(ui, "Follow the beat", detail, &mut f.on_beat));
        let (start, end) = (f.start, f.start + f.duration);
        if choice.is_some() {
            self.play_part(start, end.min(start + 2.5));
        }
    }

    /// Every effect, to click or to drag onto the timeline (the library).
    pub(super) fn effects_tab(&mut self, ui: &mut Ui) {
        ui.label(egui::RichText::new(t("Click to add at the playhead, or drag onto the timeline")).color(widgets::DIM).size(12.0));
        let ctx = ui.ctx().clone();
        self.want_effect_tiles(&ctx);
        let current = match self.selection {
            Selection::Filter(id) => self.project.filter_item(id).and_then(|f| f.effect).map(|e| (id, e)),
            _ => None,
        };
        let w = ((ui.available_width() - 2.0 * gap::S) / 3.0).floor();
        let mut choice = None;
        let tiles = &mut self.effect_tiles;
        for group in EffectGroup::ALL {
            ui.label(egui::RichText::new(t(group.label())).size(12.5).color(widgets::DIM));
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(gap::S, gap::S);
                for e in Effect::ALL.into_iter().filter(|e| e.group() == group) {
                    let resp = effect_tile(ui, tiles, current.is_some_and(|(_, c)| c == e), e, vec2(w, w * 0.82), true);
                    if resp.clicked() {
                        choice = Some(e);
                    }
                    resp.dnd_set_drag_payload(LibraryDrag::Effect(e));
                    if resp.dragged() {
                        super::library::drag_preview(ui.ctx(), e.label());
                    }
                }
            });
            ui.add_space(gap::S);
        }
        let Some(e) = choice else { return };
        let id = match current {
            Some((id, _)) => id,
            None => {
                let at = self.start_new(FILTER_DURATION);
                self.add_effect(e, at)
            }
        };
        if let Some(f) = self.project.filter_item_mut(id) {
            f.effect = Some(e);
            let (start, end) = (f.start, f.start + f.duration);
            self.effect_tab = None;
            self.play_part(start, end.min(start + 2.5));
        }
    }
}
