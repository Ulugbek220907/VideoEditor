//! The app's own sound effects: a tap plays one, + puts it on the timeline.

use super::{Editor, LibraryDrag, Selection, Sheet};
use crate::lang::{t, tf};
use crate::widgets::{Hint, self, gap, hit, strong, Icon, ACCENT, DIM, PANEL, RAISED, TEXT};
use editor_core::media::SAMPLE_RATE;
use editor_core::sounds::{Effect, Group};
use editor_core::Project;
use egui::{pos2, vec2, Align2, FontId, Rect, Sense, Stroke, Ui};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

/// Bars in the small picture of a sound.
const BARS: usize = 28;

/// A sound that is ready: how it looks and how long it is.
struct Made {
    bars: [f32; BARS],
    seconds: f64,
}

#[derive(Default)]
pub(super) struct Sounds {
    tab: usize,
    made: HashMap<Effect, Made>,
    /// Groups being made in the background.
    coming: Vec<(Group, Receiver<(Effect, Made)>)>,
    /// What is being listened to, and its length.
    pub(super) heard: Option<(PathBuf, f64)>,
}

impl Sounds {
    /// Makes the sounds of a group ready, away from the screen.
    fn want(&mut self, ctx: &egui::Context, group: Group, folder: PathBuf) {
        for (_, rx) in &self.coming {
            self.made.extend(rx.try_iter());
        }
        if self.coming.iter().any(|(g, _)| *g == group) {
            return;
        }
        let (tx, rx) = channel();
        self.coming.push((group, rx));
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            for e in Effect::ALL.into_iter().filter(|e| e.group() == group) {
                let samples = e.render();
                if let Err(err) = e.file(&folder) {
                    log::error!("{}: {err}", e.label());
                }
                if tx.send((e, look(&samples))).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
        });
    }
}

fn look(samples: &[f32]) -> Made {
    let part = samples.len().div_ceil(BARS).max(1);
    let mut bars = [0f32; BARS];
    for (bar, part) in bars.iter_mut().zip(samples.chunks(part)) {
        *bar = part.iter().fold(0f32, |m, s| m.max(s.abs()));
    }
    let top = bars.iter().fold(1e-6f32, |m, b| m.max(*b));
    bars.iter_mut().for_each(|b| *b /= top);
    Made { bars, seconds: samples.len() as f64 / 2.0 / SAMPLE_RATE as f64 }
}

/// What was done with a sound's card.
enum Did {
    Hear,
    Add,
}

/// A card: play on the left, + on the right. `at` (0..1) is how far it has
/// played.
fn card(ui: &mut Ui, effect: Effect, made: Option<&Made>, at: Option<f32>, width: f32) -> (egui::Response, Option<Did>) {
    let height = hit(ui).max(44.0) + 8.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(width, height), Sense::click_and_drag());
    let add = Rect::from_min_max(pos2(rect.right() - height.min(48.0), rect.top()), rect.max);
    let over = resp.interact_pointer_pos().or(resp.hover_pos());
    let on_add = over.is_some_and(|p| add.contains(p));
    if ui.is_rect_visible(rect) {
        let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        let fill = if resp.is_pointer_button_down_on() || resp.hovered() { RAISED.gamma_multiply(1.25) } else { RAISED };
        p.rect_filled(rect, 12, fill);
        if at.is_some() {
            p.rect_stroke(rect, 12, Stroke::new(1.5, ACCENT), egui::StrokeKind::Inside);
        }
        let ink = if made.is_some() { TEXT } else { DIM };
        let left = rect.left() + 12.0;
        let text = p.with_clip_rect(Rect::from_min_max(rect.min, pos2(add.left(), rect.bottom())));
        text.text(pos2(left, rect.top() + 9.0), Align2::LEFT_TOP, t(effect.label()), FontId::proportional(13.0), if at.is_some() { ACCENT } else { ink });
        if let Some(made) = made {
            if width > 165.0 {
                text.text(pos2(add.left() - 2.0, rect.top() + 10.0), Align2::RIGHT_TOP, widgets::seconds(made.seconds), FontId::proportional(11.0), DIM);
            }
            let strip = Rect::from_min_max(pos2(left, rect.top() + 28.0), pos2(add.left() - 2.0, rect.bottom() - 8.0));
            let step = strip.width() / BARS as f32;
            for (i, b) in made.bars.iter().enumerate() {
                let x = strip.left() + (i as f32 + 0.5) * step;
                let h = (b.sqrt() * strip.height() / 2.0).max(0.8);
                let heard = at.is_some_and(|at| (i as f32 + 0.5) / BARS as f32 <= at);
                let color = if heard { ACCENT } else { DIM };
                p.line_segment([pos2(x, strip.center().y - h), pos2(x, strip.center().y + h)], Stroke::new((step * 0.5).clamp(1.0, 2.5), color));
            }
        }
        let c = pos2(add.center().x, rect.center().y);
        p.circle_filled(c, 14.0, if on_add && resp.hovered() { ACCENT } else { PANEL });
        let color = if on_add && resp.hovered() { widgets::ON_ACCENT } else { ink };
        Icon::Plus.paint(&p.with_clip_rect(Rect::from_center_size(c, vec2(22.0, 22.0))), c, color);
    }
    let did = (resp.clicked() && made.is_some()).then_some(if on_add { Did::Add } else { Did::Hear });
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, effect.label()));
    (resp, did)
}

impl Editor {
    /// Where the app's own sounds are kept.
    pub(super) fn sounds_folder(&self) -> PathBuf {
        self.prefs_path.with_file_name("sounds")
    }

    /// Ends listening to a sound once it is over.
    pub(super) fn sounds_tick(&mut self, ctx: &egui::Context) {
        if self.playing {
            self.sounds.heard = None;
        } else if let Some((_, end)) = &self.sounds.heard {
            if self.sound.position().is_none_or(|t| t >= *end) {
                self.stop_hearing();
            }
            ctx.request_repaint();
        }
    }

    /// Plays a sound by itself; again: stops it.
    pub(super) fn hear(&mut self, path: PathBuf, seconds: f64) {
        let again = self.sounds.heard.as_ref().is_some_and(|(p, _)| *p == path);
        self.playing = false;
        self.sound_for = None;
        self.stop_hearing();
        if !again {
            let mut alone = Project::new("", self.project.settings);
            alone.add_audio(path.clone(), seconds, 0.0);
            self.sound.play(Arc::new(alone), 0.0);
            self.sounds.heard = Some((path, seconds));
        }
    }

    pub(super) fn stop_hearing(&mut self) {
        if self.sounds.heard.take().is_some() {
            self.sound.stop();
        }
    }

    pub(super) fn add_sound(&mut self, ctx: &egui::Context, effect: Effect, seconds: f64) {
        match effect.file(&self.sounds_folder()) {
            Ok(path) => {
                self.stop_hearing();
                self.playing = false;
                let at = self.start_new(seconds);
                let id = self.project.add_audio(path, seconds, at);
                self.select(Selection::Audio(id));
                if !self.wide {
                    self.sheet = Sheet::None;
                }
            }
            Err(e) => self.say(ctx, tf!("The sound could not be made: {e}", e = e)),
        }
    }

    fn sound_cards(&mut self, ui: &mut Ui, group: Group, columns: usize) {
        let ctx = ui.ctx().clone();
        let folder = self.sounds_folder();
        self.sounds.want(&ctx, group, folder.clone());
        let width = ((ui.available_width() - gap::S * (columns - 1) as f32) / columns as f32).floor();
        let list: Vec<Effect> = Effect::ALL.into_iter().filter(|e| e.group() == group).collect();
        let mut done = None;
        ui.spacing_mut().item_spacing = vec2(gap::S, gap::S);
        for row in list.chunks(columns) {
            ui.horizontal(|ui| {
                for e in row {
                    let made = self.sounds.made.get(e);
                    let path = folder.join(e.file_name());
                    let at = self.sounds.heard.as_ref().filter(|(h, _)| *h == path).map(|(_, end)| (self.sound.position().unwrap_or(0.0) / end) as f32);
                    let (resp, did) = card(ui, *e, made, at, width);
                    if let (Some(did), Some(made)) = (did, made) {
                        done = Some((*e, made.seconds, did));
                    }
                    if self.wide {
                        resp.dnd_set_drag_payload(LibraryDrag::File(path));
                        if resp.dragged() {
                            super::library::drag_preview(ui.ctx(), e.label());
                        }
                        let long = made.map_or_else(String::new, |m| format!("{} · ", widgets::seconds(m.seconds)));
                        resp.hint(format!("{long}{}", t("Click to hear it · + adds it at the playhead · or drag it onto the audio rows")));
                    }
                }
            });
        }
        match done {
            Some((e, seconds, Did::Hear)) => match e.file(&folder) {
                Ok(path) => self.hear(path, seconds),
                Err(err) => self.say(&ctx, tf!("The sound could not be made: {e}", e = err)),
            },
            Some((e, seconds, Did::Add)) => self.add_sound(&ctx, e, seconds),
            None => {}
        }
    }

    /// The page on phones: a tab for each group.
    pub(super) fn sounds_ui(&mut self, ui: &mut Ui) {
        let names = Group::ALL.map(Group::label);
        if let Some(i) = widgets::tabs(ui, "sounds", PANEL, &names, self.sounds.tab) {
            self.sounds.tab = i;
        }
        let columns = (ui.available_width() / 170.0).floor().clamp(2.0, 5.0) as usize;
        self.sound_cards(ui, Group::ALL[self.sounds.tab], columns);
    }

    /// All of them, under the project's own sounds (the library).
    pub(super) fn sounds_list(&mut self, ui: &mut Ui) {
        ui.add_space(gap::S);
        ui.label(egui::RichText::new(t("Sound effects")).font(strong(13.0)).color(TEXT));
        for group in Group::ALL {
            ui.label(egui::RichText::new(t(group.label())).size(12.5).color(DIM));
            self.sound_cards(ui, group, 2);
            ui.add_space(gap::S);
        }
    }
}
