//! The layout for phones and tablets, stacked for one hand: the picture on
//! top, the timeline under it, and the tools at the bottom in reach of the
//! thumb. A tool's settings take the place of the tools; on a tablet held
//! sideways they open beside the picture instead.

use super::keys::{paint_button, KeyButton};
use super::preview::PreviewAsk;
use super::tools::{Act, Kind, Tool};
use super::{Editor, Selection, Sheet};
use crate::lang::t;
use crate::timeline::Action;
use crate::widgets::{self, fmt_time, gap, icon_button, strong, tool_button, Icon, ACCENT, BG, DIM, FINGER, ON_ACCENT, PANEL, RAISED, TEXT};
use crate::Shared;
use egui::{pos2, vec2, Align, Align2, Color32, FontId, Layout, Panel, Rect, Sense, Stroke, Ui, Vec2};

const TRANSPORT_H: f32 = FINGER;
const HEADER_H: f32 = 52.0;
/// The settings beside the picture on tablets held sideways.
const PANE_W: f32 = 360.0;
/// Settings and text get no wider than this.
pub(super) const READABLE_W: f32 = 640.0;

/// How far the bars' buttons are from the side of the screen: a finger's
/// room around an icon then puts the icon itself on the margin (16 points on
/// phones, 24 on tablets).
fn edge(ui: &Ui) -> i8 {
    if ui.available_width() < 600.0 { 4 } else { 12 }
}

fn bar(fill: Color32, x: i8, y: i8) -> egui::Frame {
    egui::Frame::new().fill(fill).inner_margin(egui::Margin::symmetric(x, y))
}

impl Editor {
    pub(super) fn phone_ui(&mut self, ui: &mut Ui, shared: &Shared, back: &mut bool) -> (Option<Action>, PreviewAsk) {
        // A wide video would be a small strip on an upright phone.
        let turn = self.fullscreen && self.project.settings.aspect() > 1.0;
        if turn != self.sideways {
            self.sideways = turn;
            crate::platform::sideways(turn);
        }
        if self.fullscreen {
            self.fullscreen_ui(ui);
            return (None, PreviewAsk::Nothing);
        }
        let edge = edge(ui);
        let sideways = ui.available_width() >= 840.0 && ui.available_width() > ui.available_height();
        Panel::top("top").frame(bar(BG, edge, 4)).show_separator_line(false).show(ui, |ui| self.phone_bar(ui, shared, back));
        let empty = self.project.duration() <= 0.0;
        if self.sheet != Sheet::None && !sideways {
            self.sheet_panel(ui);
        } else {
            Panel::bottom("tools").frame(bar(BG, 0, 4)).show_separator_line(false).show(ui, |ui| self.toolbar(ui, shared));
        }
        self.tl.room = ui.available_height() - TRANSPORT_H;
        let action = Panel::bottom("timeline")
            .frame(bar(PANEL, 0, 0))
            .show_separator_line(false)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let map = self.rows().map;
                let action = self.timeline_ui(ui);
                if map {
                    self.map_ui(ui);
                }
                action
            })
            .inner;
        if self.sheet != Sheet::None && sideways {
            self.sheet_pane(ui);
        }
        Panel::bottom("transport").frame(bar(BG, edge, 0)).show_separator_line(false).show(ui, |ui| {
            ui.add_enabled_ui(!empty, |ui| self.phone_transport(ui));
        });
        self.picture_bottom = ui.available_rect_before_wrap().bottom();
        let ask = egui::CentralPanel::default().frame(bar(BG, 8, 0)).show(ui, |ui| self.preview_ui(ui)).inner;
        (action, ask)
    }

    fn phone_bar(&mut self, ui: &mut Ui, shared: &Shared, back: &mut bool) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap::XS;
            if icon_button(ui, Icon::Back, FINGER).clicked() {
                self.save();
                *back = true;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(gap::M);
                let ready = self.project.duration() > 0.0;
                if ui.add_enabled_ui(ready, |ui| widgets::primary_button(ui, "Export")).inner.clicked() {
                    self.playing = false;
                    self.open_export(shared);
                }
                ui.add_space(gap::XS);
                // The format: its shape drawn small, and its name.
                let o = self.project.settings.orientation;
                let galley = ui.painter().layout_no_wrap(t(o.label()).to_owned(), strong(13.0), TEXT);
                let (rect, resp) = ui.allocate_exact_size(vec2(galley.size().x + 44.0, FINGER), Sense::click());
                let open = self.sheet == Sheet::Settings;
                ui.painter().rect_filled(rect.shrink2(vec2(0.0, 6.0)), 18, if open || resp.is_pointer_button_down_on() { RAISED } else { PANEL });
                let (w, h) = o.ratio();
                let shape = vec2(w as f32, h as f32) * (14.0 / w.max(h) as f32);
                let ink = if open { ACCENT } else { TEXT };
                ui.painter().rect_stroke(Rect::from_center_size(rect.left_center() + vec2(20.0, 0.0), shape), 2, Stroke::new(1.6, ink), egui::StrokeKind::Middle);
                ui.painter().galley_with_override_text_color(rect.left_center() + vec2(33.0, -galley.size().y / 2.0), galley, ink);
                if resp.clicked() {
                    self.select(Selection::None);
                    self.sheet = if open { Sheet::None } else { Sheet::Settings };
                }
                // The project's name in what is left; a tap renames it.
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), FINGER), Sense::click());
                    let mut job = egui::text::LayoutJob::simple_singleline(self.project.name.clone(), strong(15.0), TEXT);
                    job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width());
                    let galley = ui.painter().layout_job(job);
                    ui.painter().galley(pos2(rect.left(), rect.center().y - galley.size().y / 2.0), galley, TEXT);
                    if resp.clicked() {
                        self.renaming = Some(self.project.name.clone());
                    }
                });
            });
        });
    }

    /// Time on the left, play in the middle, undo and the full screen on the
    /// right.
    fn phone_transport(&mut self, ui: &mut Ui) {
        let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), TRANSPORT_H), Sense::hover());
        // Pulled up or down, this bar gives the timeline more or less room.
        if self.sheet == Sheet::None {
            let bar = ui.interact(rect, ui.scope_id().with("room"), Sense::drag());
            let held = egui::Id::unique("timeline-held");
            if bar.drag_started() {
                let from = bar.interact_pointer_pos().map_or(0.0, |p| p.y) + self.timeline_height();
                ui.data_mut(|d| d.insert_temp(held, from));
            }
            if let Some(at) = bar.interact_pointer_pos().filter(|_| bar.dragged()) {
                let from = ui.data(|d| d.get_temp::<f32>(held)).unwrap_or(at.y + self.timeline_height());
                self.resize_timeline(from - at.y);
            }
            if bar.drag_stopped() {
                self.save_prefs();
            }
            let pill = Rect::from_center_size(pos2(rect.center().x, rect.top() + 4.0), vec2(32.0, 3.5));
            ui.painter().rect_filled(pill, 2, if bar.dragged() { TEXT } else { DIM.gamma_multiply(0.6) });
        }
        let p = ui.painter();
        let play = Rect::from_center_size(rect.center(), Vec2::splat(TRANSPORT_H));
        let key = self.key_button();
        let now = p.layout_no_wrap(fmt_time(self.time), strong(13.0), TEXT);
        let total = p.layout_no_wrap(format!(" / {}", fmt_time(self.project.duration())), FontId::proportional(13.0), DIM);
        let y = rect.center().y - now.size().y / 2.0;
        let x = rect.left() + gap::M;
        let next = x + now.size().x;
        p.galley(pos2(x, y), now, TEXT);
        // On narrow phones the button for keyframes takes this place.
        if key.is_none() || next + total.size().x <= play.left() - FINGER {
            p.galley(pos2(next, y), total, DIM);
        }

        let resp = ui.interact(play, ui.scope_id().with("play"), Sense::click());
        if resp.is_pointer_button_down_on() {
            ui.painter().circle_filled(play.center(), 21.0, RAISED);
        }
        let ink = if ui.is_enabled() { TEXT } else { DIM.gamma_multiply(0.5) };
        let icon = if self.playing { Icon::Pause } else { Icon::Play };
        icon.paint_sized(ui.painter(), play.center(), ink, 1.25);
        if resp.clicked() {
            self.toggle_play();
        }

        if let Some(what) = key {
            let r = play.translate(vec2(-FINGER, 0.0));
            let on = what != KeyButton::Off;
            let resp = ui.interact(r, ui.scope_id().with("keyframe"), if on { Sense::click() } else { Sense::hover() });
            let held = on && resp.is_pointer_button_down_on();
            if held {
                ui.painter().circle_filled(r.center(), 21.0, RAISED);
            }
            let ink = match what {
                KeyButton::Off => DIM.gamma_multiply(0.45),
                KeyButton::Add => TEXT,
                KeyButton::Remove => ACCENT,
            };
            paint_button(ui.painter(), r.center(), what, ink, if held { RAISED } else { BG }, 1.0);
            if resp.clicked() {
                let ctx = ui.ctx().clone();
                self.toggle_key(&ctx);
            }
        }

        let button = |k: f32, icon: Icon, on: bool, name: &str| {
            let r = Rect::from_center_size(rect.right_center() - vec2((k + 0.5) * FINGER, 0.0), vec2(FINGER, TRANSPORT_H));
            let resp = ui.interact(r, ui.scope_id().with(name), if on { Sense::click() } else { Sense::hover() });
            if on && resp.is_pointer_button_down_on() {
                ui.painter().circle_filled(r.center(), 21.0, RAISED);
            }
            icon.paint(ui.painter(), r.center(), if on { TEXT } else { DIM.gamma_multiply(0.45) });
            on && resp.clicked()
        };
        let enabled = self.project.duration() > 0.0;
        let full = button(0.0, Icon::Expand, enabled, "full");
        let redo = button(1.0, Icon::Redo, !self.redo.is_empty(), "redo");
        let undo = button(2.0, Icon::Undo, !self.undo.is_empty(), "undo");
        if undo || redo {
            self.playing = false;
            self.step_history(undo);
        }
        if full {
            self.fullscreen = true;
            self.playing = true;
            if self.time >= self.project.duration() - 0.05 {
                self.time = 0.0;
            }
        }
    }

    /// The row of tools. With something selected, going back is always on
    /// the left and deleting always on the right.
    fn toolbar(&mut self, ui: &mut Ui, shared: &Shared) {
        let ctx = ui.ctx().clone();
        // Splitting has a button of its own above.
        let split = self.rows().map;
        let tools: Vec<Tool> = self.tool_list().into_iter().filter(|t| t.enabled && !(split && t.kind == Kind::Act(Act::Split))).collect();
        let selected = self.selection != Selection::None;
        let (rest, delete): (Vec<Tool>, Vec<Tool>) = tools.into_iter().partition(|t| t.kind != Kind::Act(Act::Delete));
        let mut clicked = None;
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let mut room = ui.available_width();
            if selected {
                let (rect, resp) = ui.allocate_exact_size(vec2(FINGER, 56.0), Sense::click());
                ui.painter().rect_filled(Rect::from_center_size(rect.center(), vec2(32.0, 48.0)), 10, if resp.is_pointer_button_down_on() { RAISED } else { PANEL });
                Icon::Left.paint(ui.painter(), rect.center(), TEXT);
                if resp.clicked() {
                    self.select(Selection::None);
                }
                room -= FINGER;
            }
            if !delete.is_empty() {
                room -= 64.0;
            }
            // Wide enough that a cut off one shows there is more to see.
            let n = rest.len() as f32;
            let fit = (room / 64.0).floor();
            let width = if n <= fit { (room / n.max(1.0)).min(92.0) } else { room / ((room / 60.0 - 0.5).round() + 0.5) };
            // Stays where it is from one clip to the next, to do the same on
            // each; starts at the left after nothing was selected.
            let id = ("tools", format!("{:?}", std::mem::discriminant(&self.selection)));
            let fresh = std::mem::replace(&mut self.tools_for, selected) != selected;
            let area = egui::ScrollArea::horizontal();
            let area = if fresh { area.horizontal_scroll_offset(0.0) } else { area };
            let row = area.id_salt(id).max_width(room).auto_shrink([false, true]).scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    if n <= fit {
                        ui.add_space(((room - width * n) / 2.0).max(0.0));
                    }
                    for tool in &rest {
                        if tool_button(ui, tool.icon, tool.label, false, width).clicked() {
                            clicked = Some(tool.kind);
                        }
                    }
                });
            });
            widgets::fade_ends(ui, row.inner_rect, row.state.unclamped_offset().x, row.content_size.x, widgets::BG);
            for tool in &delete {
                if tool_button(ui, tool.icon, tool.label, false, 64.0).clicked() {
                    clicked = Some(tool.kind);
                }
            }
        });
        match clicked {
            Some(Kind::Sheet(s)) => {
                self.sheet = s;
                self.focus_text = s == Sheet::Text && !self.is_sticker_selected();
            }
            Some(Kind::Act(a)) => self.run_act(&ctx, shared, a),
            None => {}
        }
    }

    pub(super) fn is_sticker_selected(&self) -> bool {
        matches!(self.selection, Selection::Text(id) if self.project.texts.iter().any(|t| t.id == id && super::stickers::is_sticker(&t.text)))
    }

    /// The settings of a tool, in place of the tools.
    fn sheet_panel(&mut self, ui: &mut Ui) {
        // As tall as the settings, but the picture keeps almost a third of
        // the screen; taller settings scroll.
        let room = ui.available_height();
        let picture = (room * 0.3).min(300.0);
        let max = (room - TRANSPORT_H - self.timeline_height() - HEADER_H - gap::L - picture).clamp(150.0, 340.0);
        let side = (ui.available_width() - READABLE_W).max(2.0 * gap::L) / 2.0;
        let frame = egui::Frame::new().fill(PANEL).corner_radius(egui::CornerRadius { nw: 20, ne: 20, sw: 0, se: 0 }).inner_margin(egui::Margin { left: side as i8, right: side as i8, top: 0, bottom: 12 });
        let shown = Panel::bottom("sheet").frame(frame).show_separator_line(false).show(ui, |ui| self.sheet_content(ui, max));
        // A panel takes the height its content had the frame before; when
        // that changes (another sheet), lay out again at once.
        let height = shown.response.rect.height();
        let key = egui::Id::unique("sheet-height");
        if ui.ctx().data(|d| d.get_temp::<f32>(key)).is_none_or(|h| (h - height).abs() > 0.5) {
            ui.ctx().data_mut(|d| d.insert_temp(key, height));
            ui.ctx().request_discard("sheet height");
        }
    }

    /// The same beside the picture, as tall as it.
    fn sheet_pane(&mut self, ui: &mut Ui) {
        let frame = egui::Frame::new().fill(PANEL).corner_radius(egui::CornerRadius { nw: 20, ne: 0, sw: 20, se: 0 }).inner_margin(egui::Margin { left: 16, right: 16, top: 0, bottom: 12 });
        Panel::right("sheet-pane").frame(frame).resizable(false).show_separator_line(false).exact_size(PANE_W).show(ui, |ui| {
            let height = ui.available_height() - HEADER_H;
            self.sheet_content(ui, height);
        });
    }

    /// The name of the settings, a tick to finish, and the settings.
    fn sheet_content(&mut self, ui: &mut Ui, max: f32) {
        ui.spacing_mut().item_spacing.y = 0.0;
        let (header, _) = ui.allocate_exact_size(vec2(ui.available_width(), HEADER_H), Sense::hover());
        ui.painter().text(header.left_center(), Align2::LEFT_CENTER, t(self.sheet.title()), strong(16.0), TEXT);
        let c = header.right_center() - vec2(16.0, 0.0);
        let resp = ui.interact(Rect::from_center_size(c, Vec2::splat(FINGER)), ui.scope_id().with("sheet-done"), Sense::click());
        ui.painter().circle_filled(c, 16.0, if resp.is_pointer_button_down_on() { ACCENT.gamma_multiply(0.8) } else { ACCENT });
        ui.painter().add(egui::Shape::line(vec![c + vec2(-6.0, 0.5), c + vec2(-1.8, 5.0), c + vec2(6.5, -4.5)], Stroke::new(2.4, ON_ACCENT)));
        let beside = Rect::from_min_max(pos2(header.center().x, header.top()), pos2(header.right() - 32.0 - gap::S, header.bottom()));
        let mut corner = ui.new_child(egui::UiBuilder::new().max_rect(beside).layout(egui::Layout::right_to_left(egui::Align::Center)));
        self.compare_button(&mut corner);
        self.to_all_button(&mut corner);
        widgets::scroll_down(ui).max_height(max).min_scrolled_height(max).id_salt(("sheet-scroll", self.sheet.title())).show(ui, |ui| {
            let room = ui.max_rect().width();
            ui.set_width(room);
            // Controls bring room for a finger around them already.
            ui.spacing_mut().item_spacing.y = gap::XS;
            self.sheet_ui(ui);
            self.overflow = (ui.min_rect().width() - room).max(0.0);
        });
        if resp.clicked() {
            self.sheet = self.sheet.before();
            self.picking_key = false;
        }
    }

    /// Nothing but the video, with a bar to go to any moment of it.
    fn fullscreen_ui(&mut self, ui: &mut Ui) {
        let full = ui.available_rect_before_wrap();
        ui.painter().rect_filled(full.expand(40.0), 0, Color32::BLACK);
        let room = Rect::from_min_max(full.min, pos2(full.right(), full.bottom() - 64.0));
        let resp = ui.interact(room, ui.scope_id().with("fullscreen"), Sense::click());
        let aspect = self.project.settings.aspect();
        let size = if room.width() / room.height().max(1.0) > aspect { vec2(room.height() * aspect, room.height()) } else { vec2(room.width(), room.width() / aspect) };
        let rect = Rect::from_center_size(room.center(), size);
        if let Some(tex) = &self.preview {
            ui.painter().image(tex.id(), rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        }
        if resp.clicked() {
            self.toggle_play();
        }
        if !self.playing {
            ui.painter().circle_filled(room.center(), 34.0, Color32::from_black_alpha(130));
            Icon::Play.paint_sized(ui.painter(), room.center(), Color32::WHITE, 1.9);
        }
        // Time, bar, and the way back.
        let bottom = Rect::from_min_max(pos2(full.left(), full.bottom() - 60.0), full.max);
        let exit = Rect::from_center_size(bottom.right_center() - vec2(28.0, 0.0), Vec2::splat(48.0));
        let duration = self.project.duration().max(0.01);
        ui.painter().text(bottom.left_center() + vec2(16.0, 0.0), Align2::LEFT_CENTER, fmt_time(self.time), strong(13.0), TEXT);
        let track = Rect::from_min_max(pos2(bottom.left() + 84.0, bottom.center().y - 24.0), pos2(exit.left() - 8.0, bottom.center().y + 24.0));
        let slide = ui.interact(track, ui.scope_id().with("scrub"), Sense::click_and_drag());
        if let Some(p) = slide.interact_pointer_pos().filter(|_| slide.dragged() || slide.clicked()) {
            self.playing = false;
            self.time = ((p.x - track.left()) / track.width()).clamp(0.0, 1.0) as f64 * duration;
        }
        let x = track.left() + track.width() * (self.time / duration).clamp(0.0, 1.0) as f32;
        let y = track.center().y;
        ui.painter().line_segment([pos2(track.left(), y), pos2(track.right(), y)], Stroke::new(4.0, Color32::from_white_alpha(60)));
        ui.painter().line_segment([pos2(track.left(), y), pos2(x, y)], Stroke::new(4.0, ACCENT));
        ui.painter().circle_filled(pos2(x, y), 9.0, Color32::WHITE);
        let resp = ui.interact(exit, ui.scope_id().with("exit-full"), Sense::click());
        Icon::Close.paint(ui.painter(), exit.center(), TEXT);
        if resp.clicked() {
            self.fullscreen = false;
            self.playing = false;
        }
    }
}
