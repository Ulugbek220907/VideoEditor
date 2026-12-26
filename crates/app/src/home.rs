//! Start screen: begin a new video, or reopen, rename, duplicate or delete a
//! saved one. Phones have one big button that goes straight to picking
//! videos (the shape follows the first one); computers a desktop layout
//! with the shape and quality on the left and a grid of projects on the
//! right.

use crate::lang::{t, tf, tn};
use crate::prefs::Prefs;
use crate::thumbs::{self, Thumbs};
use crate::transfer::{Outcome, Transfer};
use crate::widgets::{Hint, self, gap, icon_button, strong, Icon, ACCENT, DIM, ON_ACCENT, PANEL, RAISED, TEXT};
use crate::Shared;
use editor_core::media::is_image;
use editor_core::{Orientation, Project, Resolution, Settings};
use egui::{pos2, vec2, Align2, Color32, FontId, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

struct Saved {
    path: PathBuf,
    name: String,
    settings: Settings,
    duration: f64,
    clips: usize,
    modified: SystemTime,
    /// A picture for the card: the first clip's file and in point.
    picture: Option<(PathBuf, f64)>,
}

/// A change to a saved project waiting for confirmation or a name.
enum Pending {
    Rename(PathBuf, String),
    Delete(PathBuf, String),
}

/// Written by tools/licences.py.
pub(crate) const LICENCES: &str = include_str!("../assets/licences.txt");

pub struct Home {
    orientation: Orientation,
    resolution: Resolution,
    saved: Vec<Saved>,
    pending: Option<Pending>,
    pub error: Option<String>,
    logo: Option<egui::TextureHandle>,
    thumbs: Option<Thumbs>,
    search: String,
    /// Files chosen with "Start with media" to begin a new video with.
    pub files: Vec<PathBuf>,
    needs_reload: bool,
    /// The file being opened is a project just created.
    pub created: bool,
    /// The shape of the new video was chosen, not left as it was.
    pub shape_chosen: bool,
    /// What the new video is made for.
    pub goal: Option<Goal>,
    about: bool,
    /// The window for a new name just opened.
    pending_fresh: bool,
    transfer: Option<Transfer>,
    prefs_path: PathBuf,
    /// Something to tell, and until when.
    toast: Option<(String, f64)>,
}

/// "just now", "5 minutes ago", ... or a date.
fn ago(when: SystemTime) -> String {
    let secs = SystemTime::now().duration_since(when).map_or(0, |d| d.as_secs());
    match secs {
        0..=59 => t("just now").into(),
        60..=3599 => tf!("{n} min ago", n = secs / 60),
        3600..=86_399 => tf!("{n} h ago", n = secs / 3600),
        86_400..=172_799 => t("yesterday").into(),
        _ if secs < 7 * 86_400 => tn!((secs / 86_400) as usize, "{n} day ago|{n} days ago"),
        _ => {
            let days = when.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() / 86_400) as i64;
            let (y, m, d) = civil(days);
            const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
            format!("{d} {} {y}", t(MONTHS[(m - 1) as usize]))
        }
    }
}

/// Year, month and day of a count of days since 1970-01-01.
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

impl Home {
    pub fn new(shared: &Shared) -> Self {
        let mut home = Home {
            orientation: Orientation::Portrait,
            resolution: Resolution::K1,
            saved: Vec::new(),
            pending: None,
            error: shared.backend.as_ref().err().cloned(),
            logo: None,
            thumbs: None,
            search: String::new(),
            files: Vec::new(),
            needs_reload: false,
            created: false,
            shape_chosen: false,
            goal: None,
            about: false,
            pending_fresh: false,
            transfer: None,
            prefs_path: shared.dirs.data.join("prefs.json"),
            toast: None,
        };
        home.reload(shared);
        // Phones have only the projects listed here; on computers a project
        // file can be anywhere.
        if cfg!(target_os = "android") {
            tidy_files(&shared.dirs.data, &shared.dirs.projects, std::time::Duration::from_secs(24 * 3600));
        }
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
            let picture = project
                .clips
                .first()
                .map(|c| (c.path.clone(), c.start))
                .or_else(|| project.overlays.first().map(|o| (o.clip.path.clone(), o.clip.start)));
            found.push(Saved {
                path,
                name: project.name.clone(),
                settings: project.settings,
                duration: project.duration(),
                clips: project.clips.len() + project.overlays.len(),
                modified,
                picture,
            });
        }
        found.sort_by_key(|s| std::cmp::Reverse(s.modified));
        self.saved = found;
    }

    /// Saves a new, empty project with the chosen shape and quality and
    /// returns its file.
    pub fn create(&mut self, shared: &Shared) -> Option<PathBuf> {
        let taken = |n: &str| self.saved.iter().any(|s| s.name == n);
        let name = (1..).map(|n| tf!("Video {n}", n = n)).find(|n| !taken(n)).unwrap_or_default();
        let project = Project::new(name, Settings::new(self.resolution, self.orientation));
        let path = new_file(&shared.dirs.projects);
        match std::fs::write(&path, project.to_json()) {
            Ok(()) => {
                self.created = true;
                Some(path)
            }
            Err(e) => {
                self.error = Some(tf!("Could not save the project: {e}", e = e));
                None
            }
        }
    }

    fn rename(&mut self, shared: &Shared, path: &Path, name: &str) {
        let name = name.trim();
        if name.is_empty() {
            return;
        }
        let result = std::fs::read_to_string(path).map_err(|e| e.to_string()).and_then(|s| Project::from_json(&s)).and_then(|mut p| {
            p.name = name.to_owned();
            std::fs::write(path, p.to_json()).map_err(|e| e.to_string())
        });
        if let Err(e) = result {
            self.error = Some(tf!("Could not rename it: {e}", e = e));
        }
        self.reload(shared);
    }

    /// Returns the project file to open, if the user chose one.
    pub fn ui(&mut self, ui: &mut Ui, shared: &Shared) -> Option<PathBuf> {
        if self.thumbs.is_none() {
            if let Ok(backend) = &shared.backend {
                self.thumbs = Some(Thumbs::new(backend.clone(), ui.ctx().clone()));
            }
        }
        if self.logo.is_none() {
            let (w, h, rgba) = crate::logo_rgba();
            let image = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba);
            self.logo = Some(ui.ctx().load_texture("logo", image, egui::TextureOptions::LINEAR));
        }
        let wide = !crate::platform::touch_screen(ui.ctx()) && ui.available_width() >= 820.0 && ui.available_width() > ui.available_height() && ui.available_height() >= 480.0;
        widgets::set_touch(ui.ctx(), !wide);
        // The phone's back button closes what is open, then leaves.
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::BrowserBack)) {
            if self.transfer.as_ref().is_some_and(Transfer::stop) {
            } else if self.about {
                self.about = false;
            } else if self.pending.take().is_none() {
                if egui::Popup::is_any_open(ui.ctx()) {
                    egui::Popup::close_all(ui.ctx());
                } else {
                    crate::platform::leave();
                }
            }
        }
        let mut open = if wide { self.wide_ui(ui, shared) } else { self.narrow_ui(ui, shared) };
        if let Some(t) = self.transfer.take() {
            let (next, outcome) = t.step(ui.ctx(), &shared.dirs);
            self.transfer = next;
            match outcome {
                Some(Outcome::Said(text)) => self.toast = Some((text, ui.input(|i| i.time) + 4.0)),
                Some(Outcome::Failed(problem)) => self.error = Some(problem),
                Some(Outcome::Open(file)) => open = Some(file),
                None => {}
            }
        }
        if let Some((text, until)) = &self.toast {
            if ui.input(|i| i.time) > *until {
                self.toast = None;
            } else {
                widgets::toast(ui.ctx(), Align2::CENTER_BOTTOM, -gap::XL - crate::platform::safe_insets(ui.ctx()).bottom, text);
            }
        }
        self.pending_ui(ui.ctx(), shared);
        self.about_ui(ui.ctx());
        open
    }

    #[cfg(test)]
    pub fn show_about(&mut self) {
        self.about = true;
    }

    /// Opens a project somebody saved as a file.
    pub fn open_file(&mut self, ctx: &egui::Context, shared: &Shared, file: PathBuf) {
        if self.transfer.is_none() {
            self.error = None;
            self.transfer = Some(Transfer::unpack(ctx, file, &shared.dirs));
        }
    }

    /// The button that asks for such a file.
    fn open_button(&mut self, ui: &mut Ui) {
        if widgets::chip(ui, false, "Open a file").hint("Open a project that was saved as a file, with all its videos").clicked() && self.transfer.is_none() {
            self.error = None;
            self.transfer = Some(Transfer::open());
        }
    }

    fn save_as_file(&mut self, path: &Path, name: &str) {
        if self.transfer.is_none() {
            self.error = None;
            self.transfer = Some(Transfer::save(path, name));
        }
    }

    fn header(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            if let Some(logo) = &self.logo {
                ui.add(egui::Image::new((logo.id(), Vec2::splat(40.0))));
            }
            ui.label(egui::RichText::new(crate::APP_NAME).font(strong(20.0)).color(TEXT));
            // The icon itself is on the margin, not the room around it, which
            // must not make the page wider.
            let size = widgets::hit(ui);
            let at = pos2(ui.max_rect().right() - 11.0, ui.min_rect().center().y);
            let about = ui.place(Rect::from_center_size(at, Vec2::splat(size)), |ui: &mut Ui| icon_button(ui, Icon::Info, size));
            if about.hint("Language, and about this app").clicked() {
                self.about = true;
            }
        });
    }

    /// The languages the app speaks, each by its own name, so that they can
    /// be found from any of the others.
    fn language_ui(&mut self, ui: &mut Ui) {
        let mut prefs = Prefs::load(&self.prefs_path);
        ui.label(egui::RichText::new(t("Language")).font(strong(15.0)));
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(gap::S, if widgets::touch(ui.ctx()) { 0.0 } else { gap::S });
            let own = [(None, t("As on this device"))].into_iter().chain(crate::lang::LANGUAGES.iter().map(|l| (Some(l.code), l.name)));
            for (code, name) in own {
                if widgets::chip(ui, prefs.language.as_deref() == code, name).clicked() {
                    prefs.language = code.map(str::to_owned);
                    prefs.save(&self.prefs_path);
                    crate::lang::choose(code, crate::platform::languages());
                }
            }
        });
    }

    /// The version, what happens to people's data, and the licences of what
    /// the app is made with.
    fn about_ui(&mut self, ctx: &egui::Context) {
        if !self.about {
            return;
        }
        let back = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::BrowserBack) | i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        let shown = widgets::dialog(ctx, "about", 420.0, |ui| {
            let screen = ctx.content_rect().size();
            ui.heading(crate::APP_NAME);
            ui.colored_label(DIM, tf!("Version {number}", number = env!("CARGO_PKG_VERSION")));
            ui.add_space(8.0);
            widgets::scroll_down(ui).max_height(screen.y * 0.55).show(ui, |ui| {
                self.language_ui(ui);
                ui.add_space(gap::L);
                ui.label(egui::RichText::new(t("Your videos stay with you")).font(strong(15.0)));
                ui.label(t("Everything happens on this device. No account, no ads, no watermark, and nothing is uploaded or collected."));
                ui.add_space(10.0);
                ui.label(egui::RichText::new(t("Made with open source")).font(strong(15.0)));
                let small = |ui: &mut Ui, text: &str| ui.label(egui::RichText::new(text).size(11.0).color(DIM));
                egui::CollapsingHeader::new(t("Fonts and stickers")).show(ui, |ui| {
                    small(ui, editor_core::text::FONT_LICENCE);
                    small(ui, editor_core::text::DEJAVU_LICENCE);
                });
                for part in LICENCES.split("== ").filter(|p| !p.is_empty()) {
                    let (title, text) = part.split_once('\n').unwrap_or((part, ""));
                    egui::CollapsingHeader::new(title).show(ui, |ui| small(ui, text.trim_end()));
                }
            });
            ui.add_space(12.0);
            widgets::wide_button(ui, "Close").clicked()
        });
        if shown.inner || shown.should_close() || back {
            self.about = false;
        }
    }

    /// Shape, quality and the Create button of the desktop layout. Returns
    /// the new project's file when created.
    fn new_project(&mut self, ui: &mut Ui, shared: &Shared) -> Option<PathBuf> {
        let mut open = None;
        ui.heading(t("New video"));
        if let Some(e) = &self.error {
            ui.colored_label(widgets::DANGER, t(e));
        }
        ui.add_space(4.0);
        ui.colored_label(DIM, t("Shape"));
        let third = ((ui.available_width() - 16.0) / 3.0).min(168.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(gap::S);
            let width = widgets::cell(ui, 72.0, gap::S);
            for o in Orientation::ALL {
                if crate::editor::format_tile(ui, self.orientation == o, o, width).clicked() {
                    self.orientation = o;
                    self.shape_chosen = true;
                }
            }
        });
        ui.add_space(4.0);
        ui.colored_label(DIM, t("Quality"));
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
        open
    }

    fn wide_ui(&mut self, ui: &mut Ui, shared: &Shared) -> Option<PathBuf> {
        let mut open = None;
        let full = ui.max_rect();
        let side_w = 360.0f32.min(full.width() * 0.34);
        let side = Rect::from_min_max(full.min, pos2(full.left() + side_w, full.bottom()));
        let main = Rect::from_min_max(pos2(side.right(), full.top()), full.max);
        ui.painter().rect_filled(side, 0, PANEL);
        ui.painter().line_segment([side.right_top(), side.right_bottom()], Stroke::new(1.0, Color32::from_black_alpha(140)));

        // The new project panel on the left.
        ui.scope_builder(egui::UiBuilder::new().max_rect(side.shrink2(vec2(gap::XL, 20.0))), |ui| {
            egui::ScrollArea::vertical().id_salt("home-side").auto_shrink(false).show(ui, |ui| {
                self.header(ui);
                ui.add_space(gap::L);
                open = self.new_project(ui, shared);
                ui.add_space(6.0);
                #[cfg(not(target_os = "android"))]
                if ui.add_enabled_ui(shared.backend.is_ok(), |ui| widgets::wide_icon_button(ui, None, "Start with media…", false)).inner.hint("Pick videos and photos to begin a new video with").clicked() {
                    use editor_core::media::{AUDIO_EXT, IMAGE_EXT, VIDEO_EXT};
                    let media = [&VIDEO_EXT[..], &IMAGE_EXT, &AUDIO_EXT].concat();
                    if let Some(files) = rfd::FileDialog::new().set_title(t("Start a video with")).add_filter(t("Videos, photos and sounds"), &media).pick_files() {
                        self.files = files;
                    }
                }
                ui.add_space(6.0);
                ui.vertical_centered(|ui| ui.colored_label(DIM, egui::RichText::new(t("or drop videos and photos anywhere on this window")).small()));
                ui.add_space(gap::L);
                let total: f64 = self.saved.iter().map(|s| s.duration).sum();
                if !self.saved.is_empty() {
                    let n = self.saved.len();
                    ui.colored_label(DIM, tn!(n, "{n} project · {time} of video|{n} projects · {time} of video", time = widgets::fmt_time(total)));
                }
            });
        });

        // The projects on the right.
        ui.scope_builder(egui::UiBuilder::new().max_rect(main.shrink2(vec2(gap::XL, 20.0))), |ui| {
            ui.horizontal(|ui| {
                ui.heading(t("Your projects"));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.allocate_ui(vec2(240.0, 40.0), |ui| widgets::text_input(ui, "search", &mut self.search, "Search", false, false));
                    ui.add_space(gap::S);
                    self.open_button(ui);
                });
            });
            ui.add_space(10.0);
            let needle = self.search.trim().to_lowercase();
            let shown: Vec<usize> = (0..self.saved.len()).filter(|&i| needle.is_empty() || self.saved[i].name.to_lowercase().contains(&needle)).collect();
            if self.saved.is_empty() {
                ui.add_space(60.0);
                ui.vertical_centered(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(80.0, 60.0), Sense::hover());
                    ui.painter().rect_stroke(r, 10, Stroke::new(2.0, DIM), StrokeKind::Middle);
                    Icon::Film.paint(ui.painter(), r.center(), DIM);
                    ui.add_space(10.0);
                    ui.label(egui::RichText::new(t("No projects yet")).size(18.0));
                    ui.colored_label(DIM, t("Choose a shape and quality on the left and press Create, or drop videos onto this window."));
                });
                return;
            }
            if shown.is_empty() {
                ui.colored_label(DIM, t("No project matches your search."));
                return;
            }
            egui::ScrollArea::vertical().id_salt("home-grid").auto_shrink(false).show(ui, |ui| {
                if let Some(path) = self.cards(ui, shown) {
                    open = Some(path);
                }
            });
        });
        open
    }

    /// One project in the grid: its picture, name and details. Returns its
    /// file when it should open.
    fn card(&mut self, ui: &mut Ui, i: usize, width: f32) -> Option<PathBuf> {
        let ctx = ui.ctx().clone();
        let pic_h = width * 9.0 / 16.0;
        let (rect, resp) = ui.allocate_exact_size(vec2(width, pic_h + 64.0), Sense::click());
        let s = &self.saved[i];
        let hovered = resp.hovered();
        ui.painter().rect_filled(rect, 12, if hovered { RAISED } else { PANEL });
        let pic = Rect::from_min_size(rect.min, vec2(width, pic_h));
        let top = egui::CornerRadius { nw: 12, ne: 12, sw: 0, se: 0 };
        ui.painter().rect_filled(pic, top, RAISED);
        // The video's frame shape inside the picture area, with its first picture.
        let aspect = s.settings.aspect();
        let frame_size = if aspect > width / pic_h { vec2(width, width / aspect) } else { vec2(pic_h * aspect, pic_h) };
        let frame = Rect::from_center_size(pic.center(), frame_size * 0.92);
        if let (Some((path, at)), Some(thumbs)) = (&s.picture, self.thumbs.as_mut()) {
            let at = if is_image(path) { 0.0 } else { *at + 0.5 };
            if let Some(tex) = thumbs.get(&ctx, path, at, thumbs::LARGE) {
                // The same picture, darkened, fills what the frame leaves.
                widgets::rounded_image(ui.painter(), tex, pic, top);
                ui.painter().rect_filled(pic, top, Color32::from_black_alpha(170));
                widgets::rounded_image(ui.painter(), tex, frame, 4);
            }
        } else {
            Icon::Film.paint(ui.painter(), frame.center(), DIM);
        }
        // Length badge.
        let badge_text = widgets::fmt_clock(s.duration);
        let galley = ui.painter().layout_no_wrap(badge_text, FontId::proportional(11.0), Color32::WHITE);
        let badge = Rect::from_min_size(pic.right_bottom() - galley.size() - vec2(16.0, 12.0), galley.size() + vec2(8.0, 4.0));
        ui.painter().rect_filled(badge, 5, Color32::from_black_alpha(180));
        ui.painter().galley(badge.min + vec2(4.0, 2.0), galley, Color32::WHITE);
        // Name and details.
        let more_size = widgets::hit(ui);
        let line = |text: String, y: f32, font: FontId, color: Color32| {
            let mut job = egui::text::LayoutJob::simple_singleline(text, font, color);
            job.wrap = egui::text::TextWrapping::truncate_at_width(width - gap::M - more_size - gap::XS);
            let galley = ui.painter().layout_job(job);
            ui.painter().galley(pos2(rect.left() + gap::M, pic.bottom() + y - galley.size().y / 2.0), galley, color);
        };
        line(s.name.clone(), 23.0, strong(15.0), TEXT);
        let detail = format!("{} · {} · {}", s.settings.orientation.label(), tn!(s.clips, "{n} clip|{n} clips"), ago(s.modified));
        line(detail, 43.0, FontId::proportional(12.5), DIM);
        if hovered {
            ui.painter().rect_stroke(rect, 12, Stroke::new(1.5, ACCENT), StrokeKind::Inside);
        }
        // The "more" button with the project's actions.
        let more = Rect::from_center_size(pos2(rect.right() - more_size / 2.0 - gap::XS, pic.bottom() + 32.0), Vec2::splat(more_size));
        let path = s.path.clone();
        let name = s.name.clone();
        let more_resp = ui.place(more, |ui: &mut Ui| icon_button(ui, Icon::More, more_size)).hint("Rename, duplicate, save or delete");
        let mut action = widgets::menu(&more_resp, &["Open", "Rename…", "Duplicate", "Save as a file…", "Delete…"]);
        resp.context_menu(|ui| {
            if ui.button(t("Open")).clicked() {
                action = Some(0);
                ui.close();
            }
            if ui.button(t("Rename…")).clicked() {
                action = Some(1);
                ui.close();
            }
            if ui.button(t("Duplicate")).clicked() {
                action = Some(2);
                ui.close();
            }
            if ui.button(t("Save as a file…")).clicked() {
                action = Some(3);
                ui.close();
            }
            ui.separator();
            if ui.button(t("Delete…")).clicked() {
                action = Some(4);
                ui.close();
            }
        });
        let open_now = (resp.clicked() && !more_resp.hovered()) || action == Some(0);
        match action {
            Some(1) => {
                self.pending = Some(Pending::Rename(path.clone(), name));
                self.pending_fresh = true;
            }
            Some(2) => self.duplicate_at(&path),
            Some(3) => self.save_as_file(&path, &name),
            Some(4) => self.pending = Some(Pending::Delete(path.clone(), name)),
            _ => {}
        }
        open_now.then_some(path)
    }

    /// Duplicates a project next to it.
    fn duplicate_at(&mut self, path: &Path) {
        let Some(dir) = path.parent() else { return };
        let stamp = SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
        let result = std::fs::read_to_string(path).map_err(|e| e.to_string()).and_then(|s| Project::from_json(&s)).and_then(|mut p| {
            p.name = tf!("{name} copy", name = p.name);
            std::fs::write(dir.join(format!("{stamp}.json")), p.to_json()).map_err(|e| e.to_string())
        });
        if let Err(e) = result {
            self.error = Some(tf!("Could not duplicate it: {e}", e = e));
        }
        self.needs_reload = true;
    }

    /// Phones get a list; from 600 points on there is room for a grid.
    fn narrow_ui(&mut self, ui: &mut Ui, shared: &Shared) -> Option<PathBuf> {
        let mut open = None;
        let grid = ui.available_width() >= 600.0;
        widgets::scroll_down(ui).auto_shrink(false).show(ui, |ui| {
            let margin = if grid { gap::XL } else { gap::L };
            egui::Frame::new().inner_margin(egui::Margin::symmetric(margin as i8, gap::S as i8)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                self.header(ui);
                ui.add_space(gap::S);
                if let Some(e) = &self.error {
                    ui.colored_label(widgets::DANGER, t(e));
                    ui.add_space(gap::S);
                }
                let begin = ui.add_enabled_ui(shared.backend.is_ok(), |ui| {
                    // Side by side where there is room, or little height.
                    if grid {
                        let width = ((ui.available_width() - gap::M) / 2.0).min(400.0);
                        return ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = gap::M;
                            let begin = begin_button(ui, width);
                            (begin, goal_tiles(ui, width, BEGIN_HEIGHT))
                        }).inner;
                    }
                    let width = ui.available_width();
                    let begin = begin_button(ui, width);
                    ui.add_space(gap::M);
                    (begin, goal_tiles(ui, width, 80.0))
                });
                let (begin, goal) = begin.inner;
                if begin.clicked() || goal.is_some() {
                    self.goal = goal;
                    open = self.create(shared);
                }
                ui.add_space(gap::L);
                if self.saved.is_empty() {
                    ui.add_space(gap::XXL);
                    ui.vertical_centered(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(72.0, 72.0), Sense::hover());
                        ui.painter().circle_filled(r.center(), 36.0, PANEL);
                        Icon::Film.paint_sized(ui.painter(), r.center(), DIM, 1.4);
                        ui.add_space(gap::S);
                        ui.label(egui::RichText::new(t("Your videos will be here")).font(strong(16.0)));
                        ui.colored_label(DIM, t("They are saved by themselves while you edit."));
                        ui.add_space(gap::S);
                        self.open_button(ui);
                    });
                    return;
                }
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(t("Your videos")).font(strong(17.0)));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| self.open_button(ui));
                });
                if grid {
                    let all = (0..self.saved.len()).collect();
                    if let Some(p) = self.cards(ui, all) {
                        open = Some(p);
                    }
                } else {
                    for i in 0..self.saved.len() {
                        if let Some(p) = self.row(ui, i) {
                            open = Some(p);
                        }
                    }
                }
                ui.add_space(gap::L);
            });
        });
        open
    }

    /// Projects as a grid of cards, as many in a row as fit.
    fn cards(&mut self, ui: &mut Ui, which: Vec<usize>) -> Option<PathBuf> {
        let mut open = None;
        let cols = ((ui.available_width() + gap::L) / (232.0 + gap::L)).floor().max(1.0);
        let width = ((ui.available_width() - gap::L * (cols - 1.0)) / cols).floor();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(gap::L);
            for i in which {
                if let Some(path) = self.card(ui, i, width) {
                    open = Some(path);
                }
            }
        });
        open
    }

    /// One project in the phone list: picture, name, details and a menu.
    fn row(&mut self, ui: &mut Ui, i: usize) -> Option<PathBuf> {
        let ctx = ui.ctx().clone();
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 84.0), Sense::click());
        let s = &self.saved[i];
        ui.painter().rect_filled(rect, 14, if resp.hovered() || resp.is_pointer_button_down_on() { RAISED } else { PANEL });
        let pic = Rect::from_min_size(rect.min + vec2(8.0, 8.0), vec2(68.0, 68.0));
        ui.painter().rect_filled(pic, 10, Color32::BLACK);
        if let (Some((path, at)), Some(thumbs)) = (&s.picture, self.thumbs.as_mut()) {
            let at = if is_image(path) { 0.0 } else { *at + 0.5 };
            if let Some(tex) = thumbs.get(&ctx, path, at, thumbs::LARGE) {
                widgets::rounded_image(ui.painter(), tex, pic, 10);
            }
        } else {
            Icon::Film.paint(ui.painter(), pic.center(), DIM);
        }
        // Its length on the picture.
        let galley = ui.painter().layout_no_wrap(widgets::fmt_clock(s.duration), strong(11.0), Color32::WHITE);
        let badge = Rect::from_min_size(pic.right_bottom() - galley.size() - vec2(12.0, 8.0), galley.size() + vec2(8.0, 4.0));
        ui.painter().rect_filled(badge, 5, Color32::from_black_alpha(170));
        ui.painter().galley(badge.min + vec2(4.0, 2.0), galley, Color32::WHITE);
        let text = ui.painter().with_clip_rect(Rect::from_min_max(pos2(pic.right() + 8.0, rect.top()), pos2(rect.right() - 48.0, rect.bottom())));
        text.text(pos2(pic.right() + gap::L, rect.center().y - 11.0), Align2::LEFT_CENTER, &s.name, strong(16.0), TEXT);
        let detail = format!("{} · {}", s.settings.orientation.label(), ago(s.modified));
        text.text(pos2(pic.right() + gap::L, rect.center().y + 12.0), Align2::LEFT_CENTER, detail, FontId::proportional(13.0), DIM);
        let more = Rect::from_center_size(rect.right_center() - vec2(26.0, 0.0), vec2(48.0, 48.0));
        let (path, name) = (s.path.clone(), s.name.clone());
        let more_resp = ui.place(more, |ui: &mut Ui| icon_button(ui, Icon::More, 48.0));
        match widgets::menu(&more_resp, &["Rename…", "Duplicate", "Save as a file…", "Delete…"]) {
            Some(0) => {
                self.pending = Some(Pending::Rename(path.clone(), name));
                self.pending_fresh = true;
            }
            Some(1) => self.duplicate_at(&path),
            Some(2) => self.save_as_file(&path, &name),
            Some(3) => self.pending = Some(Pending::Delete(path.clone(), name)),
            _ => {}
        }
        (resp.clicked() && !more_resp.hovered()).then_some(path)
    }

    /// The rename and delete windows.
    fn pending_ui(&mut self, ctx: &egui::Context, shared: &Shared) {
        if std::mem::take(&mut self.needs_reload) {
            self.reload(shared);
        }
        let Some(pending) = &mut self.pending else { return };
        let mut done = None;
        widgets::dialog(ctx, "home-pending", 340.0, |ui| {
            match pending {
                Pending::Rename(_, name) => {
                    ui.heading(t("Rename"));
                    let edit = widgets::text_input(ui, "home-name", name, "Name", false, std::mem::take(&mut self.pending_fresh));
                    if edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        done = Some(true);
                    }
                }
                Pending::Delete(_, name) => {
                    ui.heading(t("Delete this project?"));
                    ui.label(tf!("“{name}” will be gone. Your video files stay where they are.", name = name));
                }
            }
            let danger = matches!(pending, Pending::Delete(..));
            done = widgets::dialog_buttons(ui, if danger { "Delete" } else { "Rename" }, danger).or(done);
        });
        match done {
            Some(true) => match self.pending.take() {
                Some(Pending::Rename(path, name)) => self.rename(shared, &path, &name),
                Some(Pending::Delete(path, _)) => {
                    let _ = std::fs::remove_file(&path);
                    self.reload(shared);
                }
                None => {}
            },
            Some(false) => self.pending = None,
            None => {}
        }
    }
}

/// A free file name for a new project.
pub(crate) fn new_file(projects: &Path) -> PathBuf {
    let stamp = SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
    let mut path = projects.join(format!("{stamp}.json"));
    let mut n = 1;
    while path.exists() {
        path = projects.join(format!("{stamp}-{n}.json"));
        n += 1;
    }
    path
}

fn tile(ui: &mut Ui, size: Vec2, selected: bool) -> (egui::Rect, egui::Response) {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let fill = if selected { ACCENT.gamma_multiply(0.18) } else if resp.hovered() { RAISED } else { PANEL.gamma_multiply(1.25) };
    ui.painter().rect(rect, 14, fill, Stroke::new(2.0, if selected { ACCENT } else { RAISED }), StrokeKind::Inside);
    (rect, resp)
}

/// Height of the button for a new video.
const BEGIN_HEIGHT: f32 = 96.0;

/// The big button of the phone layout.
fn begin_button(ui: &mut Ui, width: f32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, BEGIN_HEIGHT), Sense::click());
    let fill = if resp.is_pointer_button_down_on() || resp.hovered() { ACCENT.gamma_multiply(0.88) } else { ACCENT };
    let p = ui.painter();
    p.rect_filled(rect, 20, fill);
    let c = rect.left_center() + vec2(48.0, 0.0);
    p.circle_filled(c, 24.0, Color32::from_black_alpha(36));
    Icon::Plus.paint_sized(p, c, ON_ACCENT, 1.3);
    p.text(pos2(c.x + 40.0, rect.center().y - 11.0), Align2::LEFT_CENTER, t("New video"), strong(20.0), ON_ACCENT);
    let more = widgets::fitting(p, t("Pick videos or photos to start"), FontId::proportional(13.5), ON_ACCENT, rect.right() - c.x - 40.0 - gap::M);
    p.galley(pos2(c.x + 40.0, rect.center().y + 14.0 - more.size().y / 2.0), more, ON_ACCENT);
    resp
}

/// What a new video can be started for: a video is picked, and then the
/// editor opens at the right tool.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Goal {
    Montage,
    Captions,
    Background,
    Steady,
}

/// The goals side by side. Returns the one that was tapped.
fn goal_tiles(ui: &mut Ui, width: f32, height: f32) -> Option<Goal> {
    let all = [
        (Goal::Montage, Icon::Magic, "Auto edit"),
        (Goal::Captions, Icon::Captions, "Captions"),
        (Goal::Background, Icon::Cutout, "Background"),
        (Goal::Steady, Icon::Steady, "Stabilise"),
    ];
    let mut tapped = None;
    let width = (width - gap::S * 3.0) / 4.0;
    // One size for all names, which the longest one fits in.
    let room = width - gap::XS;
    let longest = all.iter().map(|a| ui.painter().layout_no_wrap(t(a.2).to_owned(), FontId::proportional(12.5), TEXT).size().x).fold(1.0, f32::max);
    let size = (12.5 * room / longest).clamp(10.0, 12.5);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = gap::S;
        for (goal, icon, label) in all {
            let (rect, resp) = ui.allocate_exact_size(vec2(width, height), Sense::click());
            let p = ui.painter();
            p.rect_filled(rect, 16, if resp.is_pointer_button_down_on() || resp.hovered() { RAISED } else { PANEL });
            icon.paint_sized(p, rect.center() - vec2(0.0, 10.0), ACCENT, 1.15);
            widgets::caption(p, rect.center() + vec2(0.0, 22.0), label, size, TEXT, room);
            if resp.clicked() {
                tapped = Some(goal);
            }
        }
    });
    tapped
}

fn resolution_tile(ui: &mut Ui, width: f32, label: &str, pixels: &str, selected: bool) -> egui::Response {
    let (rect, resp) = tile(ui, Vec2::new(width, 66.0), selected);
    ui.painter().text(rect.center() - Vec2::new(0.0, 9.0), egui::Align2::CENTER_CENTER, label, egui::FontId::proportional(20.0), TEXT);
    ui.painter().text(rect.center() + Vec2::new(0.0, 14.0), egui::Align2::CENTER_CENTER, pixels, egui::FontId::proportional(11.5), DIM);
    resp
}

/// Deletes stills, recordings and reversed videos made in the editor, and the
/// media that came with opened projects, that no project uses any more. Files younger than `age` stay: they may be on the clipboard.
fn tidy_files(data: &std::path::Path, projects: &std::path::Path, age: std::time::Duration) {
    let Ok(entries) = std::fs::read_dir(projects) else { return };
    let mut used = String::new();
    for e in entries {
        match e.and_then(|e| std::fs::read_to_string(e.path())) {
            Ok(text) => used += &text,
            // Never guess about a project that cannot be read.
            Err(_) => return,
        }
    }
    for folder in ["stills", "recordings", "reversed"] {
        for e in std::fs::read_dir(data.join(folder)).into_iter().flatten().flatten() {
            let old = e.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|a| a >= age));
            if old && !used.contains(&*e.file_name().to_string_lossy()) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    // Each opened project has a folder of its own.
    for e in std::fs::read_dir(data.join("imported")).into_iter().flatten().flatten() {
        let old = e.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|a| a >= age));
        if old && !used.contains(&format!("imported/{}/", e.file_name().to_string_lossy())) {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        assert_eq!(civil(0), (1970, 1, 1));
        assert_eq!(civil(20_419), (2025, 11, 27));
        assert_eq!(civil(11_016), (2000, 2, 29));
        assert_eq!(ago(SystemTime::now()), "just now");
        let week = SystemTime::now() - std::time::Duration::from_secs(3 * 86_400);
        assert_eq!(ago(week), "3 days ago");
    }

    #[test]
    fn only_unused_files_are_tidied_away() {
        let data = std::env::temp_dir().join(format!("tidy-{}", std::process::id()));
        for d in ["projects", "recordings", "stills", "reversed"] {
            std::fs::create_dir_all(data.join(d)).unwrap();
        }
        std::fs::write(data.join("projects/1.json"), r#"{"path":"/x/recordings/Voice 11.wav","b":"/x/imported/17/1/a.mp4"}"#).unwrap();
        for n in ["1", "17"] {
            std::fs::create_dir_all(data.join("imported").join(n)).unwrap();
        }
        let (kept, gone, still, turned) = (data.join("recordings/Voice 11.wav"), data.join("recordings/Voice 1.wav"), data.join("stills/5.png"), data.join("reversed/7.mp4"));
        for f in [&kept, &gone, &still, &turned] {
            std::fs::write(f, "x").unwrap();
        }
        tidy_files(&data, &data.join("projects"), std::time::Duration::from_secs(3600));
        assert!(kept.exists() && gone.exists() && still.exists(), "young files stay");
        tidy_files(&data, &data.join("projects"), std::time::Duration::ZERO);
        assert!(kept.exists() && !gone.exists() && !still.exists() && !turned.exists());
        assert!(data.join("imported/17").exists() && !data.join("imported/1").exists());
        std::fs::remove_dir_all(data).unwrap();
    }
}
