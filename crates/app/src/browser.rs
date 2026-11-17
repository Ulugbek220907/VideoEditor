//! In-app file browser for picking videos, photos and music.

use crate::thumbs::Thumbs;
use crate::widgets::{self, Icon};
use crate::Shared;
use editor_core::media::{is_audio, is_image, is_video};
use egui::{Color32, Sense, Ui, Vec2};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq)]
pub enum Pick {
    /// Videos and photos for the main track.
    Media,
    /// Music (or a video, for its sound).
    Audio,
    /// A picture or video layered on top of the main track.
    Overlay,
}

struct Entry {
    path: PathBuf,
    name: String,
    is_dir: bool,
}

pub struct Browser {
    pub pick: Pick,
    dir: PathBuf,
    entries: Vec<Entry>,
    error: Option<String>,
    /// Number of files added so far, shown in the header.
    pub added: usize,
}

pub enum BrowserEvent {
    None,
    Close,
    Picked(PathBuf),
}

impl Browser {
    pub fn new(pick: Pick, shared: &Shared) -> Self {
        let dir = shared.dirs.roots.first().map_or_else(|| PathBuf::from("/"), |r| r.1.clone());
        let mut b = Browser { pick, dir: PathBuf::new(), entries: Vec::new(), error: None, added: 0 };
        b.go(&dir);
        b
    }

    fn wanted(&self, path: &Path) -> bool {
        match self.pick {
            Pick::Media | Pick::Overlay => is_video(path) || is_image(path),
            Pick::Audio => is_audio(path) || is_video(path),
        }
    }

    fn go(&mut self, dir: &Path) {
        self.dir = dir.to_owned();
        self.entries.clear();
        self.error = None;
        let read = match std::fs::read_dir(dir) {
            Ok(r) => r,
            Err(e) => {
                self.error = Some(format!("Can't open this folder: {e}"));
                return;
            }
        };
        let mut items: Vec<(Entry, std::time::SystemTime)> = Vec::new();
        for e in read.flatten() {
            let path = e.path();
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let Ok(meta) = std::fs::metadata(&path) else { continue };
            let is_dir = meta.is_dir();
            if is_dir || self.wanted(&path) {
                let modified = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
                items.push((Entry { path, name, is_dir }, modified));
            }
        }
        // Folders by name, then files newest first (like a camera roll).
        items.sort_by(|(a, am), (b, bm)| {
            b.is_dir.cmp(&a.is_dir).then_with(|| {
                if a.is_dir {
                    a.name.to_lowercase().cmp(&b.name.to_lowercase())
                } else {
                    bm.cmp(am)
                }
            })
        });
        self.entries = items.into_iter().map(|(e, _)| e).collect();
    }

    pub fn ui(&mut self, ui: &mut Ui, shared: &Shared, thumbs: &mut Thumbs) -> BrowserEvent {
        let mut event = BrowserEvent::None;
        let mut go: Option<PathBuf> = None;

        ui.horizontal(|ui| {
            if widgets::icon_button(ui, Icon::Back, 40.0).clicked() {
                event = BrowserEvent::Close;
            }
            let title = match self.pick {
                Pick::Media => "Add videos & photos",
                Pick::Audio => "Add audio",
                Pick::Overlay => "Add an overlay",
            };
            ui.heading(title);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let label = if self.added > 0 { format!("Done ({})", self.added) } else { "Done".to_owned() };
                if widgets::primary_button(ui, &label).clicked() {
                    event = BrowserEvent::Close;
                }
            });
        });

        egui::ScrollArea::horizontal().id_salt("roots").show(ui, |ui| {
            ui.horizontal(|ui| {
                for (name, path) in &shared.dirs.roots {
                    if widgets::chip(ui, self.dir == *path, name).clicked() {
                        go = Some(path.clone());
                    }
                }
            });
        });

        ui.horizontal(|ui| {
            if let Some(parent) = self.dir.parent() {
                if ui.button("Up").clicked() {
                    go = Some(parent.to_owned());
                }
            }
            ui.add(egui::Label::new(egui::RichText::new(self.dir.to_string_lossy()).color(widgets::DIM).small()).truncate());
        });
        ui.separator();

        if let Some(e) = &self.error {
            ui.colored_label(widgets::DANGER, e);
        } else if self.entries.is_empty() {
            ui.add_space(24.0);
            ui.vertical_centered(|ui| ui.colored_label(widgets::DIM, "Nothing to add in this folder"));
        }

        let row_h = 64.0;
        let count = self.entries.len();
        egui::ScrollArea::vertical().auto_shrink(false).show_rows(ui, row_h, count, |ui, rows| {
            for i in rows {
                let e = &self.entries[i];
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), row_h), Sense::click());
                if resp.hovered() {
                    ui.painter().rect_filled(rect, 8, widgets::PANEL);
                }
                let thumb = egui::Rect::from_min_size(rect.min + Vec2::new(4.0, 4.0), Vec2::splat(row_h - 8.0));
                ui.painter().rect_filled(thumb, 8, widgets::RAISED);
                if e.is_dir {
                    let c = thumb.center();
                    let folder = egui::Rect::from_center_size(c + Vec2::new(0.0, 2.0), Vec2::new(28.0, 20.0));
                    ui.painter().rect_filled(folder, 3, widgets::ACCENT.gamma_multiply(0.8));
                    ui.painter().rect_filled(egui::Rect::from_min_size(folder.min - Vec2::new(0.0, 5.0), Vec2::new(12.0, 6.0)), 2, widgets::ACCENT.gamma_multiply(0.8));
                } else if is_audio(&e.path) {
                    Icon::Music.paint(ui.painter(), thumb.center(), widgets::TEXT);
                } else if let Some(tex) = thumbs.get(ui.ctx(), &e.path, 0.0) {
                    // Centre-crop the thumbnail into the square.
                    let [w, h] = tex.size();
                    let (w, h) = (w as f32, h as f32);
                    let uv = if w > h {
                        let m = (1.0 - h / w) / 2.0;
                        egui::Rect::from_min_max(egui::pos2(m, 0.0), egui::pos2(1.0 - m, 1.0))
                    } else {
                        let m = (1.0 - w / h) / 2.0;
                        egui::Rect::from_min_max(egui::pos2(0.0, m), egui::pos2(1.0, 1.0 - m))
                    };
                    egui::Image::new((tex.id(), thumb.size())).uv(uv).corner_radius(8).paint_at(ui, thumb);
                }
                let text_pos = egui::pos2(thumb.right() + 12.0, rect.center().y);
                let clip = ui.painter().with_clip_rect(rect.shrink2(Vec2::new(8.0, 0.0)));
                clip.text(text_pos, egui::Align2::LEFT_CENTER, &e.name, egui::FontId::proportional(15.0), Color32::from_rgb(236, 238, 242));
                if resp.clicked() {
                    if e.is_dir {
                        go = Some(e.path.clone());
                    } else {
                        event = BrowserEvent::Picked(e.path.clone());
                    }
                }
            }
        });

        if let Some(dir) = go {
            self.go(&dir);
        }
        event
    }
}
