//! The menu bar of the desktop layout, and the keyboard shortcuts window.

use super::{Editor, Selection, Sheet};
use crate::lang::{shortcut, t};
use crate::browser::Pick;
use crate::tracks::{MAX_ZOOM, MIN_ZOOM};
use crate::widgets::{DIM, TEXT};
use crate::Shared;
use editor_core::{ClipKind, ShapeKind, FILTER_DURATION};
use egui::Ui;

/// Shortcut keys and what they do, for the shortcuts window.
const KEYS: [(&str, &str); 23] = [
    ("Space", "Play / pause"),
    ("Left / Right", "One frame back / forward"),
    ("Shift + Left / Right", "One second back / forward"),
    ("Up / Down", "Previous / next cut"),
    ("Home / End", "Start / end"),
    ("Ctrl + Z", "Undo"),
    ("Ctrl + Shift + Z, Ctrl + Y", "Redo"),
    ("Ctrl + C / X / V", "Copy / cut / paste at the playhead"),
    ("Ctrl + D", "Duplicate"),
    ("Ctrl + B, S", "Split at the playhead"),
    ("K", "Add or remove a keyframe"),
    ("Del, Backspace", "Delete"),
    ("Esc", "Close the panel, deselect, back"),
    ("Ctrl + I", "Import media"),
    ("Ctrl + E", "Export"),
    ("Ctrl + T", "Add text"),
    ("Ctrl + =  /  Ctrl + -", "Zoom the timeline in / out"),
    ("Ctrl + 0", "Fit the timeline to the window"),
    ("Ctrl + wheel", "Zoom the timeline at the pointer"),
    ("Wheel", "Scroll the timeline"),
    ("Right click", "The item's menu"),
    ("G", "Grid on / off"),
    ("M", "Snapping on / off"),
];

impl Editor {
    /// File, Edit, Insert, View, Help.
    pub(crate) fn menu_bar(&mut self, ui: &mut Ui, shared: &Shared, back: &mut bool) {
        let ctx = ui.ctx().clone();
        let selected = self.selection != Selection::None;
        let item = |ui: &mut Ui, enabled: bool, text: &str, keys: &str| ui.add_enabled(enabled, egui::Button::new(t(text)).shortcut_text(shortcut(keys))).clicked();
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button(t("File"), |ui| {
                if item(ui, true, "Import media…", "Ctrl+I") {
                    self.import(&ctx, shared, false);
                    ui.close();
                }
                if item(ui, true, "Import sounds…", "") {
                    self.import(&ctx, shared, true);
                    ui.close();
                }
                if item(ui, true, "Pick from recent media…", "") {
                    self.open_browser(Pick::Media, shared);
                    ui.close();
                }
                ui.separator();
                if item(ui, self.project.duration() > 0.0, "Export…", "Ctrl+E") {
                    self.open_export(shared);
                    ui.close();
                }
                if item(ui, self.transfer.is_none(), "Save project as a file…", "") {
                    self.save();
                    self.transfer = Some(crate::transfer::Transfer::save(&self.path, &self.project.name));
                    ui.close();
                }
                ui.separator();
                if item(ui, true, "Back to projects", "") {
                    self.save();
                    *back = true;
                    ui.close();
                }
            });
            ui.menu_button(t("Edit"), |ui| {
                if item(ui, !self.undo.is_empty(), "Undo", "Ctrl+Z") {
                    self.step_history(true);
                    ui.close();
                }
                if item(ui, !self.redo.is_empty(), "Redo", "Ctrl+Shift+Z") {
                    self.step_history(false);
                    ui.close();
                }
                ui.separator();
                if item(ui, selected, "Cut", "Ctrl+X") {
                    self.copy_selection(&ctx, true);
                    ui.close();
                }
                if item(ui, selected, "Copy", "Ctrl+C") {
                    self.copy_selection(&ctx, false);
                    ui.close();
                }
                if item(ui, self.has_clipboard(), "Paste at playhead", "Ctrl+V") {
                    self.paste(&ctx);
                    ui.close();
                }
                if item(ui, selected, "Duplicate", "Ctrl+D") {
                    self.duplicate_selection(&ctx);
                    ui.close();
                }
                if item(ui, true, "Split at playhead", "Ctrl+B") {
                    self.split(&ctx);
                    ui.close();
                }
                if item(ui, selected, "Delete", "Del") {
                    self.delete_selection();
                    ui.close();
                }
                ui.separator();
                if item(ui, selected, "Select none", "Esc") {
                    self.select(Selection::None);
                    ui.close();
                }
            });
            ui.menu_button(t("Insert"), |ui| {
                if item(ui, true, "Videos and photos…", "") {
                    self.open_browser(Pick::Media, shared);
                    ui.close();
                }
                if item(ui, true, "Picture or video on a layer…", "") {
                    self.open_browser(Pick::Overlay, shared);
                    ui.close();
                }
                if item(ui, true, "Text", "Ctrl+T") {
                    self.add_text();
                    ui.close();
                }
                ui.menu_button(t("Shape"), |ui| {
                    for kind in ShapeKind::ALL {
                        if ui.button(t(kind.label())).clicked() {
                            self.add_shape(kind);
                            ui.close();
                        }
                    }
                });
                if item(ui, true, "Filter on the timeline", "") {
                    let at = self.start_new(FILTER_DURATION);
                    self.add_filter_item(editor_core::Filter::Film, at);
                    ui.close();
                }
                if item(ui, true, "Effect on the timeline", "") {
                    let at = self.start_new(FILTER_DURATION);
                    self.add_effect(editor_core::Effect::Glitch, at);
                    ui.close();
                }
                if item(ui, true, "Music or sound…", "") {
                    self.open_browser(Pick::Audio, shared);
                    ui.close();
                }
                ui.separator();
                let sound = match self.selection {
                    Selection::Clip(id) | Selection::Overlay(id) => self.project.any_clip(id).is_some_and(|c| c.kind == ClipKind::Video && c.has_audio && !c.detached),
                    _ => false,
                };
                if item(ui, sound, "Extract audio from the clip", "") {
                    self.extract_audio(&ctx);
                    ui.close();
                }
            });
            ui.menu_button(t("View"), |ui| {
                let mut library = self.prefs.show_library;
                if ui.checkbox(&mut library, t("Media library")).clicked() {
                    self.prefs.show_library = library;
                    self.save_prefs();
                    ui.close();
                }
                let mut grid = self.grid;
                if ui.checkbox(&mut grid, t("Grid and coordinates  (G)")).clicked() {
                    self.grid = grid;
                    ui.close();
                }
                let mut zones = self.prefs.safe_zones;
                if self.has_safe_zones() && ui.checkbox(&mut zones, t("Safe zones")).clicked() {
                    self.prefs.safe_zones = zones;
                    self.save_prefs();
                    ui.close();
                }
                let mut snap = self.prefs.snap;
                if ui.checkbox(&mut snap, t("Snapping  (M)")).clicked() {
                    self.prefs.snap = snap;
                    self.save_prefs();
                    ui.close();
                }
                ui.separator();
                if item(ui, true, "Zoom in", "Ctrl+=") {
                    self.zoom = (self.zoom * 1.4).clamp(MIN_ZOOM, MAX_ZOOM);
                    ui.close();
                }
                if item(ui, true, "Zoom out", "Ctrl+-") {
                    self.zoom = (self.zoom / 1.4).clamp(MIN_ZOOM, MAX_ZOOM);
                    ui.close();
                }
                if item(ui, true, "Fit timeline to window", "Ctrl+0") {
                    self.desk.fit = true;
                    ui.close();
                }
                ui.separator();
                if item(ui, true, "Video format…", "") {
                    self.select(Selection::None);
                    self.sheet = Sheet::Settings;
                    ui.close();
                }
            });
            ui.menu_button(t("Help"), |ui| {
                if item(ui, true, "Keyboard shortcuts", "") {
                    self.show_keys = true;
                    ui.close();
                }
            });
        });
    }

    /// The window listing the keyboard shortcuts.
    pub(crate) fn keys_ui(&mut self, ctx: &egui::Context) {
        if !self.show_keys {
            return;
        }
        let mut open = true;
        egui::Window::new(t("Keyboard shortcuts")).id(egui::Id::NULL.with("keyboard shortcuts")).open(&mut open).collapsible(false).resizable(false).default_width(420.0).show(ctx, |ui| {
            egui::Grid::new("keys").num_columns(2).spacing([24.0, 6.0]).striped(true).show(ui, |ui| {
                for (keys, what) in KEYS {
                    ui.label(egui::RichText::new(shortcut(t(keys))).monospace().color(TEXT));
                    ui.label(egui::RichText::new(t(what)).color(DIM));
                    ui.end_row();
                }
            });
        });
        self.show_keys = open;
    }
}
