//! The tools for the selection. Phones show them as a row of buttons (see
//! `phone`); computers show an inspector on the right: the selection's
//! actions as small buttons, its settings as tabs.

use super::{Editor, Selection, Sheet};
use crate::lang::{t, tf};
use crate::browser::Pick;
use crate::widgets::{Hint, self, icon_button, seconds, tool_button, Icon, ACCENT, DIM, PANEL, RAISED, TEXT};
use crate::Shared;
use editor_core::{ClipKind, FILTER_DURATION};
use egui::{Align, Layout, Sense, Stroke, Ui, Vec2};

/// Something a tool button does right away.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Act {
    AddMedia,
    AddFilter,
    AddEffect,
    AddLayer,
    AddText,
    AddAudio,
    Split,
    Duplicate,
    Copy,
    Paste,
    Delete,
    Earlier,
    Later,
    ToLayer,
    ToMain,
    LayerUp,
    LayerDown,
    /// Puts a text or a shape behind the people, or in front of them again.
    Behind,
    ExtractAudio,
    /// Selects the clip under the playhead.
    Edit,
    TrimLeft,
    TrimRight,
    Freeze,
    Reverse,
    Replace,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Kind {
    Sheet(Sheet),
    Act(Act),
}

pub(crate) struct Tool {
    pub icon: Icon,
    pub label: &'static str,
    pub kind: Kind,
    pub enabled: bool,
    /// Shown when the pointer rests on it (computers).
    pub hint: &'static str,
}

fn sheet(icon: Icon, label: &'static str, s: Sheet, enabled: bool) -> Tool {
    Tool { icon, label, kind: Kind::Sheet(s), enabled, hint: "" }
}

fn act(icon: Icon, label: &'static str, a: Act, enabled: bool, hint: &'static str) -> Tool {
    Tool { icon, label, kind: Kind::Act(a), enabled, hint }
}

impl Editor {
    /// The tools for the current selection, in order.
    pub(crate) fn tool_list(&self) -> Vec<Tool> {
        let p = &self.project;
        let mut t = Vec::new();
        let wide = self.wide;
        let some = !p.clips.is_empty();
        match self.selection {
            Selection::None if !wide => {
                t.push(act(Icon::Edit, "Edit", Act::Edit, some, ""));
                t.push(act(Icon::Music, "Audio", Act::AddAudio, true, ""));
                t.push(act(Icon::Text, "Text", Act::AddText, true, ""));
                t.push(sheet(Icon::Mic, "Voice", Sheet::Record, some));
                t.push(sheet(Icon::Captions, "Captions", Sheet::Captions, some));
                t.push(sheet(Icon::Magic, "Auto edit", Sheet::Montage, p.clips.len() > 1));
                t.push(sheet(Icon::Arrange, "Arrange", Sheet::Arrange, p.clips.len() > 1));
                t.push(sheet(Icon::Bell, "Sounds", Sheet::AddSound, true));
                t.push(sheet(Icon::Smile, "Stickers", Sheet::Stickers, true));
                t.push(act(Icon::Paste, "Paste", Act::Paste, self.has_clipboard(), ""));
                t.push(act(Icon::Layers, "Overlay", Act::AddLayer, true, ""));
                t.push(sheet(Icon::SplitScreen, "Split screen", Sheet::Split, some));
                t.push(act(Icon::Effects, "Effects", Act::AddEffect, some, ""));
                t.push(act(Icon::Filter, "Filters", Act::AddFilter, some, ""));
                t.push(sheet(Icon::Shape, "Shapes", Sheet::AddShape, true));
                t.push(sheet(Icon::Format, "Format", Sheet::Settings, true));
            }
            Selection::None => {
                t.push(act(Icon::Plus, "Media", Act::AddMedia, true, "Add videos and photos"));
                t.push(act(Icon::Layers, "Layer", Act::AddLayer, true, "Add a picture or video over the main track"));
                t.push(act(Icon::Text, "Text", Act::AddText, true, "Add text at the playhead"));
                t.push(sheet(Icon::Smile, "Stickers", Sheet::Stickers, true));
                t.push(sheet(Icon::Shape, "Shape", Sheet::AddShape, true));
                t.push(act(Icon::Filter, "Filter", Act::AddFilter, true, "Put a filter on the timeline at the playhead"));
                t.push(act(Icon::Effects, "Effect", Act::AddEffect, true, "Put an effect on the timeline at the playhead"));
                t.push(act(Icon::Music, "Audio", Act::AddAudio, true, "Add music or sounds"));
                t.push(sheet(Icon::Mic, "Voice", Sheet::Record, some));
                t.push(act(Icon::Split, "Split", Act::Split, some, "Split the clip under the playhead (Ctrl+B)"));
                t.push(sheet(Icon::Magic, "Auto edit", Sheet::Montage, p.clips.len() > 1));
                t.push(sheet(Icon::Arrange, "Arrange", Sheet::Arrange, p.clips.len() > 1));
                t.push(sheet(Icon::SplitScreen, "Split screen", Sheet::Split, some));
                if self.has_clipboard() {
                    t.push(act(Icon::Paste, "Paste", Act::Paste, true, "Paste at the playhead (Ctrl+V)"));
                }
            }
            Selection::Clip(id) | Selection::Overlay(id) => {
                let main = matches!(self.selection, Selection::Clip(_));
                let c = p.any_clip(id);
                let video = c.is_some_and(|c| c.kind == ClipKind::Video);
                let sound = c.is_some_and(|c| c.kind == ClipKind::Video && c.has_audio);
                let detached = c.is_some_and(|c| c.detached);
                let index = p.clip_index(id).unwrap_or(0);
                // The most used first.
                t.push(act(Icon::Split, "Split", Act::Split, true, "Split at the playhead (Ctrl+B)"));
                t.push(act(Icon::TrimLeft, "Trim start", Act::TrimLeft, true, "Cut away everything before the playhead"));
                t.push(act(Icon::TrimRight, "Trim end", Act::TrimRight, true, "Cut away everything after the playhead"));
                if self.can_paste_look() {
                    t.push(sheet(Icon::Brush, "Paste look", Sheet::PasteLook, true));
                }
                t.push(sheet(Icon::Speed, "Speed", Sheet::Speed, video));
                t.push(sheet(Icon::Volume, "Volume", Sheet::Volume, sound));
                if main {
                    t.push(sheet(Icon::Pauses, "Pauses", Sheet::Pauses, sound && !detached));
                }
                if !main {
                    t.push(sheet(Icon::Blend, "Blend", Sheet::Blend, true));
                }
                t.push(sheet(Icon::Animate, "Animate", Sheet::Animate, true));
                t.push(sheet(Icon::Key, "Keyframes", Sheet::Keys, true));
                t.push(sheet(Icon::Follow, "Follow", Sheet::Follow, video || !main));
                t.push(sheet(Icon::Filter, "Filters", Sheet::Filter, true));
                t.push(sheet(Icon::Adjust, "Adjust", Sheet::Adjust, true));
                t.push(sheet(Icon::Cutout, "Background", Sheet::Cutout, true));
                t.push(sheet(Icon::Crop, "Crop", Sheet::Crop, true));
                t.push(sheet(Icon::Transform, "Position", Sheet::Transform, true));
                t.push(sheet(Icon::SplitScreen, "Split screen", Sheet::Split, true));
                if main {
                    t.push(sheet(Icon::Fit, "Fit", Sheet::Fit, true));
                    t.push(sheet(Icon::Transition, "Transition", Sheet::Transition, index > 0));
                }
                t.push(sheet(Icon::Mask, "Mask", Sheet::Mask, true));
                if main {
                    t.push(sheet(Icon::Opacity, "Opacity", Sheet::Opacity, true));
                    t.push(act(Icon::Freeze, "Freeze", Act::Freeze, video, "Hold the picture under the playhead for 2 seconds"));
                }
                t.push(sheet(Icon::Steady, "Stabilise", Sheet::Steady, video));
                let back = c.is_some_and(|c| c.forward.is_some());
                t.push(act(Icon::Reverse, "Reverse", Act::Reverse, video, if back { "Play it forwards again" } else { "Play it backwards" }));
                t.push(act(Icon::Replace, "Replace", Act::Replace, true, "Put another video or photo in its place"));
                t.push(sheet(Icon::Equaliser, "Sound FX", Sheet::Sound, sound && !detached));
                t.push(act(Icon::Extract, "Extract audio", Act::ExtractAudio, sound && !detached, "Move the clip's sound to the audio track"));
                t.push(act(Icon::Copy, "Duplicate", Act::Duplicate, true, "A copy right after it (Ctrl+D)"));
                t.push(act(Icon::Clipboard, "Copy", Act::Copy, true, "Copy (Ctrl+C)"));
                if main {
                    t.push(act(Icon::Layers, "To overlay", Act::ToLayer, true, "Lift onto a layer above the main track"));
                    t.push(act(Icon::Left, "Earlier", Act::Earlier, index > 0, "Swap with the clip before"));
                    t.push(act(Icon::Right, "Later", Act::Later, index + 1 < p.clips.len(), "Swap with the clip after"));
                } else {
                    t.push(act(Icon::Front, "Layer up", Act::LayerUp, p.layer_count() > 1, "Move in front of the layer above"));
                    t.push(act(Icon::Backward, "Layer down", Act::LayerDown, p.layer_count() > 1, "Move behind the layer below"));
                    t.push(act(Icon::Film, "To main track", Act::ToMain, true, "Put it into the main track"));
                }
                t.push(act(Icon::Trash, "Delete", Act::Delete, true, "Delete (Del)"));
            }
            Selection::Text(id) => {
                let sticker = p.texts.iter().any(|t| t.id == id && super::stickers::is_sticker(&t.text));
                if sticker && !wide {
                    t.push(sheet(Icon::Animate, "Animate", Sheet::Animate, true));
                    t.push(sheet(Icon::Key, "Keyframes", Sheet::Keys, true));
                } else {
                    t.push(sheet(Icon::Edit, "Edit", Sheet::Text, true));
                    if !wide && p.texts.iter().any(|t| t.id == id && t.caption) {
                        t.push(sheet(Icon::Captions, "All lines", Sheet::Captions, true));
                    }
                    t.push(sheet(Icon::Animate, "Animate", Sheet::Animate, true));
                    t.push(sheet(Icon::Read, "Read aloud", Sheet::Read, true));
                    t.push(sheet(Icon::Key, "Keyframes", Sheet::Keys, true));
                }
                t.push(sheet(Icon::Follow, "Follow", Sheet::Follow, !p.clips.is_empty()));
                self.common_tools(&mut t);
            }
            Selection::Shape(_) => {
                t.push(sheet(Icon::Edit, "Edit", Sheet::Shape, true));
                t.push(sheet(Icon::Animate, "Animate", Sheet::Animate, true));
                t.push(sheet(Icon::Key, "Keyframes", Sheet::Keys, true));
                t.push(sheet(Icon::Follow, "Follow", Sheet::Follow, !p.clips.is_empty()));
                self.common_tools(&mut t);
            }
            Selection::Filter(id) if p.filter_item(id).is_some_and(|f| f.effect.is_some()) => {
                t.push(sheet(Icon::Effects, "Effects", Sheet::Effect, true));
                self.common_tools(&mut t);
            }
            Selection::Filter(_) => {
                t.push(sheet(Icon::Filter, "Filter", Sheet::Filter, true));
                t.push(sheet(Icon::Adjust, "Adjust", Sheet::Adjust, true));
                self.common_tools(&mut t);
            }
            Selection::Audio(_) => {
                t.push(sheet(Icon::Volume, "Volume", Sheet::Volume, true));
                t.push(sheet(Icon::Fade, "Fade", Sheet::Fade, true));
                t.push(sheet(Icon::Beats, "Beats", Sheet::Beats, true));
                t.push(sheet(Icon::Pauses, "Pauses", Sheet::Pauses, true));
                t.push(sheet(Icon::Speed, "Speed", Sheet::Speed, true));
                t.push(sheet(Icon::Equaliser, "Sound FX", Sheet::Sound, true));
                self.common_tools(&mut t);
            }
        }
        t
    }

    /// Whether the selected text or shape is behind the people.
    fn is_behind(&self) -> Option<bool> {
        match self.selection {
            Selection::Text(id) => self.project.texts.iter().find(|t| t.id == id).map(|t| t.behind),
            Selection::Shape(id) => self.project.shapes.iter().find(|s| s.id == id).map(|s| s.behind),
            _ => None,
        }
    }

    /// What can be done with anything that has a place in time.
    fn common_tools(&self, t: &mut Vec<Tool>) {
        if self.can_paste_look() {
            t.push(sheet(Icon::Brush, "Paste look", Sheet::PasteLook, true));
        }
        if let Some(behind) = self.is_behind() {
            let (name, hint) = if behind { ("In front", "Put it in front of the people again") } else { ("Behind people", "The people in the main video are in front of it") };
            t.push(act(Icon::Behind, name, Act::Behind, !self.project.clips.is_empty(), hint));
        }
        t.push(act(Icon::Split, "Split", Act::Split, true, "Split at the playhead (Ctrl+B)"));
        t.push(act(Icon::TrimLeft, "Trim start", Act::TrimLeft, true, "Cut away everything before the playhead"));
        t.push(act(Icon::TrimRight, "Trim end", Act::TrimRight, true, "Cut away everything after the playhead"));
        t.push(act(Icon::Copy, "Duplicate", Act::Duplicate, true, "A copy right after it (Ctrl+D)"));
        t.push(act(Icon::Clipboard, "Copy", Act::Copy, true, "Copy (Ctrl+C)"));
        t.push(act(Icon::Trash, "Delete", Act::Delete, true, "Delete (Del)"));
    }

    pub(crate) fn run_act(&mut self, ctx: &egui::Context, shared: &Shared, a: Act) {
        match a {
            Act::AddMedia => self.open_browser(Pick::Media, shared),
            Act::AddFilter => {
                let at = self.start_new(FILTER_DURATION);
                self.add_filter_item(editor_core::Filter::Film, at);
            }
            Act::AddEffect => {
                let at = self.start_new(FILTER_DURATION);
                self.add_effect(editor_core::Effect::Glitch, at);
            }
            Act::AddLayer => self.open_browser(Pick::Overlay, shared),
            Act::AddAudio => self.open_browser(Pick::Audio, shared),
            Act::AddText => self.add_text(),
            Act::Split => self.split(ctx),
            Act::Duplicate => self.duplicate_selection(ctx),
            Act::Copy => self.copy_selection(ctx, false),
            Act::Paste => self.paste(ctx),
            Act::Edit => match self.project.clip_at(self.time).or_else(|| self.project.clips.len().checked_sub(1)) {
                Some(i) => self.select(Selection::Clip(self.project.clips[i].id)),
                None => self.open_browser(Pick::Media, shared),
            },
            Act::TrimLeft => self.trim_at_playhead(ctx, true),
            Act::TrimRight => self.trim_at_playhead(ctx, false),
            Act::Freeze => self.freeze(ctx),
            Act::Reverse => self.reverse_selection(ctx, shared),
            Act::Replace => {
                if let Selection::Clip(id) | Selection::Overlay(id) = self.selection {
                    self.replacing = Some(id);
                    self.open_browser(Pick::Media, shared);
                }
            }
            Act::Delete => self.delete_selection(),
            Act::ExtractAudio => self.extract_audio(ctx),
            Act::Earlier | Act::Later => {
                if let Selection::Clip(id) = self.selection {
                    if let Some(i) = self.project.clip_index(id) {
                        let to = if a == Act::Earlier { i.saturating_sub(1) } else { i + 1 };
                        self.project.move_clip(id, to);
                    }
                }
            }
            Act::ToLayer => {
                if let Selection::Clip(id) = self.selection {
                    self.clip_to_new_layer(ctx, id);
                }
            }
            Act::ToMain => {
                if let Selection::Overlay(id) = self.selection {
                    self.layer_to_main_track(ctx, id);
                }
            }
            Act::Behind => {
                let behind = match self.selection {
                    Selection::Text(id) => self.project.text_mut(id).map(|t| &mut t.behind),
                    Selection::Shape(id) => self.project.shape_mut(id).map(|s| &mut s.behind),
                    _ => None,
                };
                if let Some(behind) = behind {
                    *behind = !*behind;
                    let now = *behind;
                    self.say(ctx, if now { "People in the main video are in front of it now" } else { "It is in front of everything again" });
                }
            }
            Act::LayerUp | Act::LayerDown => {
                if let Selection::Overlay(id) = self.selection {
                    let up = a == Act::LayerUp;
                    if !self.project.raise_overlay(id, up) {
                        self.say(ctx, if up { "Already on the top layer" } else { "Already on the lowest layer" });
                    }
                }
            }
        }
    }

    /// The inspector on the right of the desktop layout.
    pub(crate) fn inspector(&mut self, ui: &mut Ui, shared: &Shared) {
        egui::ScrollArea::vertical().id_salt("inspector").auto_shrink(false).show(ui, |ui| {
            let room = ui.max_rect().width();
            self.inspector_body(ui, shared);
            self.overflow = (ui.min_rect().width() - room).max(0.0);
        });
    }

    fn inspector_body(&mut self, ui: &mut Ui, shared: &Shared) {
        let ctx = ui.ctx().clone();
        let tools = self.tool_list();
        {
            let (title, detail) = self.selection_title();
            ui.horizontal_top(|ui| {
                // The close button gets its room first; long names are cut
                // short in what is left.
                let selected = self.selection != Selection::None;
                let room = ui.available_width() - if selected { 30.0 + ui.spacing().item_spacing.x } else { 0.0 };
                ui.allocate_ui_with_layout(Vec2::new(room.max(40.0), 0.0), Layout::top_down(Align::Min), |ui| {
                    ui.set_width(room.max(40.0));
                    ui.add(egui::Label::new(egui::RichText::new(title).size(17.0).color(TEXT)).truncate());
                    if !detail.is_empty() {
                        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 16.0), Sense::hover());
                        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &detail));
                        widgets::words(ui.painter(), rect, &detail, 12.0, DIM);
                    }
                });
                if selected && icon_button(ui, Icon::Close, 30.0).hint("Deselect (Esc)").clicked() {
                    self.select(Selection::None);
                }
            });
            ui.add_space(4.0);
            if self.selection == Selection::None {
                // Things to add, then the project's settings.
                let width = widgets::cell(ui, 62.0, 0.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    for tool in &tools {
                        let active = tool.kind == Kind::Sheet(self.sheet);
                        let resp = ui.add_enabled(tool.enabled, |ui: &mut Ui| tool_button(ui, tool.icon, tool.label, active, width));
                        let resp = if tool.hint.is_empty() { resp } else { resp.hint(tool.hint) };
                        if resp.clicked() {
                            match tool.kind {
                                Kind::Sheet(s) => self.sheet = if active { Sheet::None } else { s },
                                Kind::Act(a) => self.run_act(&ctx, shared, a),
                            }
                        }
                    }
                });
                ui.separator();
                if matches!(self.sheet, Sheet::AddShape | Sheet::Stickers | Sheet::Record | Sheet::Montage | Sheet::Arrange | Sheet::Split) {
                    ui.label(egui::RichText::new(t(self.sheet.title())).size(15.0));
                    self.sheet_ui(ui);
                    ui.separator();
                }
                ui.label(egui::RichText::new(t("Format")).size(15.0));
                self.settings_ui(ui);
                ui.add_space(6.0);
                let tip = "Drag media from the library onto the timeline, or drop files from your computer onto the window.\n\nClick an item on the timeline or the picture to edit it here. Drag it to move it, drag its edges to trim it.\n\nSpace plays · Ctrl+C / Ctrl+V copy and paste · Ctrl+D duplicates · Ctrl+B splits · Delete removes · Ctrl+Z undoes";
                ui.label(egui::RichText::new(t(tip)).color(DIM).size(12.5));
                return;
            }
            // Actions as small buttons, sized to fill the rows they need.
            let acts: Vec<&Tool> = tools.iter().filter(|t| matches!(t.kind, Kind::Act(_))).collect();
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                let size = widgets::cell(ui, 36.0, 4.0);
                for tool in acts {
                    let Kind::Act(a) = tool.kind else { continue };
                    let resp = ui.add_enabled(tool.enabled, |ui: &mut Ui| small_action(ui, tool.icon, size));
                    let hint = if tool.hint.is_empty() { tool.label } else { tool.hint };
                    if resp.hint(format!("{}\n{}", t(tool.label), t(hint))).clicked() {
                        self.run_act(&ctx, shared, a);
                    }
                }
            });
            ui.add_space(4.0);
            // Settings as tabs; one is always open.
            let tabs: Vec<&Tool> = tools.iter().filter(|t| matches!(t.kind, Kind::Sheet(_)) && t.enabled).collect();
            let open = tabs.iter().any(|t| t.kind == Kind::Sheet(self.sheet));
            if !open {
                if let Some(Kind::Sheet(s)) = tabs.first().map(|t| t.kind) {
                    self.sheet = s;
                }
            }
            // Named tabs when they fit on one row; otherwise tiles with
            // their names under the icons.
            let gap = 4.0;
            let named_w: f32 = tabs.iter().map(|t| tab_width(ui, t.label) + gap).sum::<f32>() - gap;
            let named = named_w <= ui.available_width();
            let mut chosen = false;
            ui.horizontal_wrapped(|ui| {
                // Close together, so that long names have room.
                let gap = if named { gap } else { 2.0 };
                ui.spacing_mut().item_spacing = Vec2::new(gap, 4.0);
                let size = widgets::cell(ui, 54.0, gap);
                for tool in &tabs {
                    let Kind::Sheet(s) = tool.kind else { continue };
                    let resp = if named { tab(ui, self.sheet == s, tool.icon, tool.label) } else { icon_tab(ui, self.sheet == s, tool.icon, tool.label, size) };
                    if resp.clicked() {
                        self.sheet = s;
                        chosen = true;
                    }
                }
            });
            // In a low window its settings would be out of sight.
            if chosen {
                ui.scroll_to_rect(egui::Rect::from_min_size(ui.cursor().min, Vec2::new(1.0, 240.0)), None);
            }
            if let Some(tool) = tabs.iter().find(|x| x.kind == Kind::Sheet(self.sheet)) {
                ui.add_space(2.0);
                let label = if named { "" } else { tool.label };
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(t(label)).size(15.0).color(TEXT));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        self.compare_button(ui);
                        self.to_all_button(ui);
                    });
                });
            }
            if self.sheet != Sheet::None {
                self.sheet_ui(ui);
            }
        }
    }

    /// What the inspector calls the selection, and a detail line.
    pub(crate) fn selection_title(&self) -> (String, String) {
        let p = &self.project;
        let name = |path: &std::path::Path| crate::timeline::file_name(path);
        match self.selection {
            Selection::None => (t("Project").into(), format!("{} · {}", p.name, crate::widgets::fmt_time(p.duration()))),
            Selection::Clip(id) => {
                let detail = p.clip(id).map(|c| format!("{} · {}", c.name(), seconds(c.duration()))).unwrap_or_default();
                (t("Clip · main track").into(), detail)
            }
            Selection::Overlay(id) => {
                let layer = p.overlay(id).map_or(1, |o| o.layer + 1);
                let detail = p.overlay(id).map(|o| format!("{} · {}", o.clip.name(), seconds(o.clip.duration()))).unwrap_or_default();
                (tf!("Clip · layer {n}", n = layer), detail)
            }
            Selection::Text(id) => (t("Text").into(), p.texts.iter().find(|x| x.id == id).map(|x| x.text.replace('\n', " ")).unwrap_or_default()),
            Selection::Shape(id) => (t("Shape").into(), p.shape(id).map(|s| format!("{} · {}", t(s.kind.label()), seconds(s.duration))).unwrap_or_default()),
            Selection::Filter(id) => {
                let f = p.filter_item(id);
                let kind = if f.is_some_and(|f| f.effect.is_some()) { "Effect" } else { "Filter" };
                (t(kind).into(), f.map(|f| format!("{} · {}", t(f.label()), seconds(f.duration))).unwrap_or_default())
            }
            Selection::Audio(id) => {
                let detail = p.audio.iter().find(|a| a.id == id).map(|a| format!("{} · {}", name(&a.path), seconds(a.duration()))).unwrap_or_default();
                (t("Sound").into(), detail)
            }
        }
    }
}

/// A small square action button with an icon (its name is in the tooltip).
fn small_action(ui: &mut Ui, icon: Icon, size: f32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(size, 36.0), Sense::click());
    let color = if ui.is_enabled() { TEXT } else { DIM.gamma_multiply(0.5) };
    ui.painter().rect_filled(rect, 8, if resp.hovered() { RAISED.gamma_multiply(1.4) } else { RAISED });
    icon.paint(ui.painter(), rect.center(), color);
    resp
}

/// Width of a named tab.
fn tab_width(ui: &Ui, label: &str) -> f32 {
    ui.painter().layout_no_wrap(t(label).to_owned(), egui::FontId::proportional(12.5), TEXT).size().x + 40.0
}

/// A compact tab of the inspector: its icon over its name, lit when open.
fn icon_tab(ui: &mut Ui, open: bool, icon: Icon, label: &str, size: f32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(size, 46.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, open, t(label)));
    let fill = if open { ACCENT.gamma_multiply(0.2) } else if resp.hovered() { RAISED } else { PANEL.gamma_multiply(1.3) };
    ui.painter().rect_filled(rect, 10, fill);
    if open {
        ui.painter().rect_stroke(rect, 10, Stroke::new(1.0, ACCENT), egui::StrokeKind::Inside);
    }
    let ink = if open { ACCENT } else { TEXT };
    icon.paint(ui.painter(), rect.center() - Vec2::new(0.0, 7.0), ink);
    widgets::caption(ui.painter(), rect.center_bottom() - Vec2::new(0.0, 4.0), label, 10.5, ink, rect.width() - 1.0);
    resp.hint(label)
}

/// A tab of the inspector: icon and name, lit when open.
fn tab(ui: &mut Ui, open: bool, icon: Icon, label: &str) -> egui::Response {
    let font = egui::FontId::proportional(12.5);
    let galley = ui.painter().layout_no_wrap(t(label).to_owned(), font, TEXT);
    let size = Vec2::new(galley.size().x + 40.0, 30.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let fill = if open { ACCENT.gamma_multiply(0.2) } else if resp.hovered() { RAISED } else { PANEL.gamma_multiply(1.3) };
    ui.painter().rect_filled(rect, 15, fill);
    if open {
        ui.painter().rect_stroke(rect, 15, Stroke::new(1.0, ACCENT), egui::StrokeKind::Inside);
    }
    let color = if open { ACCENT } else { TEXT };
    // Icons are drawn about 20 points wide; scale them into the tab.
    icon.paint(ui.painter(), rect.left_center() + Vec2::new(16.0, 0.0), color);
    ui.painter().galley(rect.left_center() + Vec2::new(30.0, -galley.size().y / 2.0), galley, color);
    resp
}
