//! Start screen: choose orientation and resolution for a new project, or
//! reopen a saved one.

use crate::widgets::{self, ACCENT, DIM, PANEL, RAISED, TEXT};
use crate::Shared;
use editor_core::{Orientation, Project, Resolution, Settings};
use egui::{Sense, Stroke, StrokeKind, Ui, Vec2};
use std::path::PathBuf;

struct Saved {
    path: PathBuf,
    name: String,
    summary: String,
}

pub struct Home {
    orientation: Orientation,
    resolution: Resolution,
    saved: Vec<Saved>,
    confirm_delete: Option<PathBuf>,
    pub error: Option<String>,
    logo: Option<egui::TextureHandle>,
}

impl Home {
    pub fn new(shared: &Shared) -> Self {
        let mut home = Home {
            orientation: Orientation::Portrait,
            resolution: Resolution::K1,
            saved: Vec::new(),
            confirm_delete: None,
            error: shared.backend.as_ref().err().cloned(),
            logo: None,
        };
        home.reload(shared);
        home
    }

    fn reload(&mut self, shared: &Shared) {
        let mut found = Vec::new();
        for e in std::fs::read_dir(&shared.dirs.projects).into_iter().flatten().flatten() {
            let path = e.path();
            if path.extension().is_none_or(|x| x != "json") {
                continue;
            }
            let Ok(project) = std::fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|s| Project::from_json(&s)) else {
                continue;
            };
            let modified = e.metadata().and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH);
            let s = project.settings;
            let summary = format!("{} · {} · {}", s.orientation.label(), s.resolution.label(), widgets::fmt_time(project.duration()));
            found.push((modified, Saved { path, name: project.name, summary }));
        }
        found.sort_by(|a, b| b.0.cmp(&a.0));
        self.saved = found.into_iter().map(|(_, s)| s).collect();
    }

    /// Saves a new, empty project with the chosen shape and quality and
    /// returns its file.
    pub fn create(&mut self, shared: &Shared) -> Option<PathBuf> {
        let name = format!("Video {}", self.saved.len() + 1);
        let project = Project::new(name, Settings::new(self.resolution, self.orientation));
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
        let path = shared.dirs.projects.join(format!("{stamp}.json"));
        match std::fs::write(&path, project.to_json()) {
            Ok(()) => Some(path),
            Err(e) => {
                self.error = Some(format!("Could not save the project: {e}"));
                None
            }
        }
    }

    /// Returns the project file to open, if the user chose one.
    pub fn ui(&mut self, ui: &mut Ui, shared: &Shared) -> Option<PathBuf> {
        let mut open = None;
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            // A centred column on wide screens.
            let column = 520.0f32.min(ui.available_width() - 32.0);
            let side = ((ui.available_width() - column) / 2.0).max(16.0);
            egui::Frame::new().inner_margin(egui::Margin { left: 0, right: 0, top: 16, bottom: 16 }).show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    ui.add_space(side - ui.spacing().item_spacing.x);
                    ui.vertical(|ui| {
                        ui.set_width(column);
                        ui.add_space(4.0);
                        let logo = self.logo.get_or_insert_with(|| {
                            let (w, h, rgba) = crate::logo_rgba();
                            let image = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba);
                            ui.ctx().load_texture("logo", image, egui::TextureOptions::LINEAR)
                        });
                        ui.horizontal(|ui| {
                            ui.add(egui::Image::new((logo.id(), Vec2::splat(40.0))));
                            ui.label(egui::RichText::new(crate::APP_NAME).size(20.0).color(TEXT).strong());
                        });
                        ui.add_space(10.0);
                        ui.heading("New video");
                        if let Some(e) = &self.error {
                            ui.colored_label(widgets::DANGER, e);
                        }
                        ui.add_space(4.0);

                        ui.colored_label(DIM, "Orientation");
                        let half = ((ui.available_width() - 8.0) / 2.0).min(256.0);
                        let third = ((ui.available_width() - 16.0) / 3.0).min(168.0);
                        ui.horizontal(|ui| {
                            for o in Orientation::ALL {
                                let caption = if o == Orientation::Portrait { "Vertical" } else { "Horizontal" };
                                if orientation_tile(ui, half, o, caption, self.orientation == o).clicked() {
                                    self.orientation = o;
                                }
                            }
                        });

                        ui.add_space(4.0);
                        ui.colored_label(DIM, "Resolution");
                        ui.horizontal(|ui| {
                            for r in Resolution::ALL {
                                let (w, h) = Settings::new(r, self.orientation).size();
                                if resolution_tile(ui, third, r.label(), &format!("{w} × {h}"), self.resolution == r).clicked() {
                                    self.resolution = r;
                                }
                            }
                        });

                        ui.add_space(8.0);
                        if ui.add_enabled_ui(shared.backend.is_ok(), |ui| widgets::wide_button(ui, "Create")).inner.clicked() {
                            open = self.create(shared);
                        }
                        if !cfg!(target_os = "android") {
                            ui.add_space(2.0);
                            ui.vertical_centered(|ui| ui.colored_label(DIM, egui::RichText::new("or drop videos and photos here to start").small()));
                        }

                        if !self.saved.is_empty() {
                            ui.add_space(20.0);
                            ui.heading("Your videos");
                        }
                        let mut deleted = false;
                        for s in &self.saved {
                            let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 60.0), Sense::click());
                            ui.painter().rect_filled(rect, 12, if resp.hovered() { RAISED } else { PANEL });
                            ui.painter().text(rect.left_center() + Vec2::new(16.0, -9.0), egui::Align2::LEFT_CENTER, &s.name, egui::FontId::proportional(16.0), TEXT);
                            ui.painter().text(rect.left_center() + Vec2::new(16.0, 11.0), egui::Align2::LEFT_CENTER, &s.summary, egui::FontId::proportional(12.5), DIM);
                            // The delete button sits on top of the row.
                            let confirming = self.confirm_delete.as_ref() == Some(&s.path);
                            let label = if confirming { "Really delete?" } else { "Delete" };
                            let size = Vec2::new(if confirming { 128.0 } else { 76.0 }, 36.0);
                            let del_rect = egui::Rect::from_center_size(rect.right_center() - Vec2::new(size.x / 2.0 + 12.0, 0.0), size);
                            let color = if confirming { widgets::DANGER } else { DIM };
                            let del = ui.put(del_rect, egui::Button::new(egui::RichText::new(label).color(color).size(13.0)).fill(RAISED));
                            if del.clicked() {
                                if confirming {
                                    let _ = std::fs::remove_file(&s.path);
                                    self.confirm_delete = None;
                                    deleted = true;
                                } else {
                                    self.confirm_delete = Some(s.path.clone());
                                }
                            } else if resp.clicked() {
                                open = Some(s.path.clone());
                            }
                        }
                        if deleted {
                            self.reload(shared);
                        }
                    });
                });
            });
        });
        open
    }
}

fn tile(ui: &mut Ui, size: Vec2, selected: bool) -> (egui::Rect, egui::Response) {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    ui.painter().rect(rect, 14, if selected { ACCENT.gamma_multiply(0.18) } else { PANEL }, Stroke::new(2.0, if selected { ACCENT } else { RAISED }), StrokeKind::Inside);
    (rect, resp)
}

fn orientation_tile(ui: &mut Ui, width: f32, o: Orientation, caption: &str, selected: bool) -> egui::Response {
    let (rect, resp) = tile(ui, Vec2::new(width, 132.0), selected);
    let shape = if o == Orientation::Portrait { Vec2::new(31.5, 56.0) } else { Vec2::new(72.0, 40.5) };
    let color = if selected { ACCENT } else { DIM };
    ui.painter().rect_stroke(egui::Rect::from_center_size(rect.center() - Vec2::new(0.0, 20.0), shape), 5, Stroke::new(2.5, color), StrokeKind::Middle);
    ui.painter().text(rect.center_bottom() - Vec2::new(0.0, 30.0), egui::Align2::CENTER_CENTER, o.label(), egui::FontId::proportional(18.0), TEXT);
    ui.painter().text(rect.center_bottom() - Vec2::new(0.0, 12.0), egui::Align2::CENTER_CENTER, caption, egui::FontId::proportional(12.0), DIM);
    resp
}

fn resolution_tile(ui: &mut Ui, width: f32, label: &str, pixels: &str, selected: bool) -> egui::Response {
    let (rect, resp) = tile(ui, Vec2::new(width, 66.0), selected);
    ui.painter().text(rect.center() - Vec2::new(0.0, 9.0), egui::Align2::CENTER_CENTER, label, egui::FontId::proportional(20.0), TEXT);
    ui.painter().text(rect.center() + Vec2::new(0.0, 14.0), egui::Align2::CENTER_CENTER, pixels, egui::FontId::proportional(11.5), DIM);
    resp
}
