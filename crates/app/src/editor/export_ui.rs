//! Exporting: a dialog on computers, a page of its own on phones. First the
//! resolution, frame rate, quality and where the file goes, then progress
//! and the finished file.

use super::Editor;
use crate::lang::{decimal, t, tf};
use crate::platform::{self, Saved};
use crate::prefs::{ExportKind, SaveTo};
use crate::widgets::{self, chip, fmt_clock, fmt_time, icon_button, primary_button, segments, strong, wide_button, Icon, ACCENT, BG, DIM, ON_ACCENT, PANEL, RAISED, TEXT};
use crate::Shared;
use editor_core::export::{export_audio, export_video, AudioFormat, Quality, VideoSettings, CANCELLED};
use egui::{pos2, vec2, Align, Align2, Color32, FontId, Layout, Rect, Sense, Stroke, Ui, Vec2};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::Arc;
use std::time::Instant;

pub(crate) enum ExportState {
    Idle,
    Form(Box<Form>),
    Running { progress: Arc<AtomicU32>, cancel: Arc<AtomicBool>, done: Receiver<Result<Saved, String>>, sound: bool, since: Instant },
    Finished(Result<Saved, String>),
}

pub(crate) struct Form {
    name: String,
    kind: ExportKind,
    /// Short side of the video in pixels.
    short: u32,
    fps: u32,
    quality: Quality,
    audio: bool,
    folder: PathBuf,
    /// The less used choices of the phone's page are open.
    more: bool,
}

/// The sizes offered, by their short side.
const SIZES: [(u32, &str); 4] = [(720, "720p"), (1080, "1080p"), (1440, "2K"), (2160, "4K")];
const RATES: [u32; 5] = [24, 25, 30, 50, 60];
/// What people can do while an export runs.
const MEANWHILE: &str = if platform::CAN_SHARE { "You can use other apps meanwhile.\nClosing this one stops it." } else { "Keep the app open until it is done" };

/// A file name without the characters some systems refuse.
pub(crate) fn clean_name(name: &str) -> String {
    let cleaned: String = name.chars().map(|c| if "<>:\"/\\|?*".contains(c) || c.is_control() { '-' } else { c }).collect();
    let cleaned = cleaned.trim().trim_end_matches('.').trim().to_owned();
    if cleaned.is_empty() {
        "Video".into()
    } else {
        cleaned
    }
}

/// `dir/stem.ext`, or `dir/stem (2).ext` and so on when that is taken.
pub(crate) fn free_path(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let first = dir.join(format!("{stem}.{ext}"));
    if !first.exists() {
        return first;
    }
    (2..).map(|n| dir.join(format!("{stem} ({n}).{ext}"))).find(|p| !p.exists()).unwrap_or(first)
}

fn megabytes(bytes: u64) -> String {
    let mb = bytes as f64 / 1e6;
    if mb >= 1000.0 {
        tf!("{n} GB", n = decimal(mb / 1000.0, 1))
    } else if mb >= 10.0 {
        tf!("{n} MB", n = decimal(mb, 0))
    } else {
        tf!("{n} MB", n = decimal(mb, 1))
    }
}

impl Editor {
    /// Opens the export dialog with the settings used last time.
    pub(crate) fn open_export(&mut self, shared: &Shared) {
        self.playing = false;
        let e = &self.prefs.export;
        let short = e.short.unwrap_or(self.project.settings.resolution.short_side());
        let folder = e.folder.clone().filter(|f| f.is_dir()).unwrap_or_else(|| shared.dirs.exports.clone());
        self.export = ExportState::Form(Box::new(Form {
            name: clean_name(&self.project.name),
            kind: e.kind,
            short,
            fps: if RATES.contains(&e.fps) { e.fps } else { self.project.settings.fps },
            quality: e.quality,
            audio: e.audio,
            folder,
            more: false,
        }));
    }

    fn start_export(&mut self, ctx: &egui::Context, shared: &Shared, form: Form) {
        if !platform::may_save() {
            self.export = ExportState::Form(Box::new(form));
            self.say(ctx, "Allow saving to the gallery, then tap Export again");
            return;
        }
        // Remember the choices for next time.
        let e = &mut self.prefs.export;
        e.kind = form.kind;
        e.short = (form.short != self.project.settings.resolution.short_side()).then_some(form.short);
        (e.fps, e.quality, e.audio) = (form.fps, form.quality, form.audio);
        if !platform::CAN_SHARE {
            e.folder = Some(form.folder.clone());
        }
        self.save_prefs();

        let ext = match form.kind {
            ExportKind::Video => "mp4",
            ExportKind::Sound(f) => f.extension(),
        };
        let stem = clean_name(&form.name);
        let output = if platform::CAN_SHARE { shared.dirs.tmp.join(format!("{stem}.{ext}")) } else { free_path(&form.folder, &stem, ext) };
        if let Some(dir) = output.parent() {
            if let Err(e) = std::fs::create_dir_all(dir) {
                self.export = ExportState::Finished(Err(tf!("Can't write to {folder}: {e}", folder = dir.display(), e = e)));
                return;
            }
        }
        let (width, height) = VideoSettings::sized(&self.project, form.short);
        let settings = VideoSettings { width, height, fps: form.fps, quality: form.quality, audio: form.audio };
        let progress = Arc::new(AtomicU32::new(0));
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, done) = std::sync::mpsc::channel();
        let (project, backend, tmp, save_to) = (self.project.clone(), self.backend.clone(), shared.dirs.tmp.clone(), self.prefs.save_to);
        let (progress2, cancel2, ctx) = (progress.clone(), cancel.clone(), ctx.clone());
        let kind = form.kind;
        platform::export_begins();
        std::thread::spawn(move || {
            // Outside the app a few updates a second are plenty, and Android
            // drops more than that.
            let told = std::sync::Mutex::new(Instant::now());
            let report = |p: f32| {
                progress2.store(p.to_bits(), Ordering::Relaxed);
                let Ok(mut told) = told.try_lock() else { return };
                if told.elapsed().as_millis() >= 400 {
                    *told = Instant::now();
                    if platform::export_goes_on((p * 100.0) as i32) {
                        cancel2.store(true, Ordering::Relaxed);
                    }
                }
            };
            // Should this ever panic, people get told instead of waiting for
            // good.
            let made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match kind {
                ExportKind::Video => export_video(&project, &backend, &output, &tmp, &settings, &report, &cancel2),
                ExportKind::Sound(format) => export_audio(&project, &backend, &output, &tmp, format, &report, &cancel2),
            }));
            let result = made.unwrap_or_else(|_| Err("Something went wrong inside the app".to_owned()));
            let mime = match kind {
                ExportKind::Video => "video/mp4",
                ExportKind::Sound(AudioFormat::M4a) => "audio/mp4",
                ExportKind::Sound(AudioFormat::Wav) => "audio/wav",
            };
            let result = result.and_then(|()| platform::publish(&output, save_to, mime));
            platform::export_ends(match (&result, kind) {
                (Ok(_), ExportKind::Video) => Some("Your video is ready"),
                (Ok(_), ExportKind::Sound(_)) => Some("Your sound is ready"),
                (Err(e), _) if e == CANCELLED => None,
                (Err(_), _) => Some("The export didn't work"),
            });
            let _ = tx.send(result);
            ctx.request_repaint();
        });
        self.export = ExportState::Running { progress, cancel, done, sound: matches!(kind, ExportKind::Sound(_)), since: Instant::now() };
    }

    /// Whether the phone's export page covers the editor.
    pub(crate) fn exporting(&self) -> bool {
        !matches!(self.export, ExportState::Idle)
    }

    /// Notices when a running export is done.
    fn poll_export(&mut self, ctx: &egui::Context) {
        let ExportState::Running { done, .. } = &self.export else { return };
        if let Ok(result) = done.try_recv() {
            platform::haptic();
            self.export = match result {
                Err(e) if e == CANCELLED => ExportState::Idle,
                other => ExportState::Finished(other),
            };
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(100));
    }

    /// The export page of the phone layout.
    pub(crate) fn export_page(&mut self, ui: &mut Ui, shared: &Shared) {
        let ctx = ui.ctx().clone();
        self.poll_export(&ctx);
        let duration = self.project.duration();
        let aspect = self.project.settings.aspect();
        let picture = self.preview.as_ref().map(|t| t.id());
        // What was exported last, for the page shown afterwards.
        let sound_only = matches!(self.prefs.export.kind, ExportKind::Sound(_));
        let mut save_to = self.prefs.save_to;
        let (mut next, mut start, mut failed) = (None, false, None);
        // A column that stays easy to read on tablets.
        let side = (ui.available_width() - super::phone::READABLE_W).max(32.0) / 2.0;
        let page = egui::Frame::new().inner_margin(egui::Margin { left: side as i8, right: side as i8, top: 4, bottom: 12 });
        page.show(ui, |ui| {
            let running = matches!(self.export, ExportState::Running { .. });
            let (header, _) = ui.allocate_exact_size(vec2(ui.available_width(), 48.0), Sense::hover());
            if !running {
                let back = Rect::from_center_size(header.left_center() + vec2(12.0, 0.0), Vec2::splat(48.0));
                if ui.place(back, |ui: &mut Ui| icon_button(ui, Icon::Back, 48.0)).clicked() {
                    next = Some(ExportState::Idle);
                }
            }
            let title = match &self.export {
                ExportState::Running { sound: true, .. } => "Making your sound",
                ExportState::Running { .. } => "Making your video",
                ExportState::Finished(Ok(_)) => if sound_only { "Your sound is ready" } else { "Your video is ready" },
                ExportState::Finished(Err(_)) => "It didn't work",
                _ => "Export",
            };
            ui.painter().text(header.center(), Align2::CENTER_CENTER, t(title), strong(17.0), TEXT);

            match &mut self.export {
                ExportState::Idle => {}
                ExportState::Form(form) => {
                    let button = 56.0;
                    let room = (ui.available_height() - button - 16.0).max(80.0);
                    let mut bytes = 0;
                    widgets::scroll_down(ui).max_height(room).auto_shrink(false).id_salt("export-page").show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 8.0;
                        still(ui, picture, aspect, (room * 0.34).clamp(90.0, 300.0));
                        bytes = page_form(ui, form, &self.project, duration, &mut save_to);
                    });
                    ui.add_space(8.0);
                    start = wide_button(ui, &tf!("Export · about {size}", size = megabytes(bytes))).clicked();
                }
                ExportState::Running { progress, cancel, since, .. } => {
                    let p = f32::from_bits(progress.load(Ordering::Relaxed)).clamp(0.0, 1.0);
                    ui.add_space(ui.available_height() * 0.05);
                    let frame = still(ui, picture, aspect, ui.available_height() * 0.5);
                    ui.painter().rect_filled(frame, 14, Color32::from_black_alpha(140));
                    ring(ui, frame.center(), p);
                    ui.add_space(18.0);
                    let passed = since.elapsed().as_secs_f64();
                    let left = if p >= 1.0 {
                        "Saving…".to_owned()
                    } else if p > 0.02 && passed > 1.5 {
                        let left = passed * (1.0 - p as f64) / p as f64;
                        if left < 60.0 { "Less than a minute left".to_owned() } else { tf!("About {n} min left", n = (left / 60.0).round().max(1.0)) }
                    } else {
                        "Starting…".to_owned()
                    };
                    ui.vertical_centered(|ui| {
                        ui.label(egui::RichText::new(left).font(strong(16.0)));
                        ui.colored_label(DIM, t(MEANWHILE));
                        ui.add_space(14.0);
                        let stopping = cancel.load(Ordering::Relaxed);
                        if ui.add_enabled(!stopping, egui::Button::new(t(if stopping { "Stopping…" } else { "Cancel" })).min_size(vec2(120.0, 48.0)).corner_radius(24)).clicked() {
                            cancel.store(true, Ordering::Relaxed);
                        }
                    });
                }
                ExportState::Finished(Ok(saved)) => {
                    ui.add_space(ui.available_height() * 0.04);
                    let frame = still(ui, picture, aspect, ui.available_height() * 0.46);
                    let c = pos2(frame.center().x, frame.bottom());
                    ui.painter().circle_filled(c, 26.0, BG);
                    ui.painter().circle_filled(c, 22.0, ACCENT);
                    ui.painter().add(egui::Shape::line(vec![c + vec2(-8.5, 0.5), c + vec2(-2.5, 7.0), c + vec2(9.0, -6.5)], Stroke::new(3.2, ON_ACCENT)));
                    ui.add_space(34.0);
                    ui.vertical_centered(|ui| {
                        ui.label(egui::RichText::new(t(if platform::CAN_SHARE { "Saved to your phone" } else { "Saved" })).font(strong(18.0)));
                        ui.add(egui::Label::new(egui::RichText::new(t(&saved.place)).color(DIM)).wrap());
                    });
                    ui.add_space(16.0);
                    if saved.shareable {
                        if widgets::wide_icon_button(ui, Some(Icon::Share), "Share", true).clicked() {
                            failed = platform::share(&saved.target).err();
                        }
                        ui.add_space(4.0);
                    }
                    let half = vec2((ui.available_width() - 8.0) / 2.0, 52.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let quiet = |text: &str| egui::Button::new(egui::RichText::new(t(text)).font(strong(15.0))).min_size(half).corner_radius(14);
                        if ui.add(quiet(if sound_only { "Listen" } else { "Watch it" })).clicked() {
                            failed = platform::open(&saved.target).err();
                        }
                        if ui.add(quiet("Keep editing")).clicked() {
                            next = Some(ExportState::Idle);
                        }
                    });
                }
                ExportState::Finished(Err(e)) => {
                    ui.add_space(ui.available_height() * 0.2);
                    ui.vertical_centered(|ui| {
                        ui.label(egui::RichText::new(t("The video could not be made")).font(strong(18.0)));
                        ui.add_space(6.0);
                        ui.add(egui::Label::new(egui::RichText::new(t(e)).color(widgets::DANGER)).wrap());
                        ui.colored_label(DIM, t("Your project is safe. A lower resolution needs less memory and space."));
                    });
                    ui.add_space(20.0);
                    if wide_button(ui, "Back to the project").clicked() {
                        next = Some(ExportState::Idle);
                    }
                }
            }
        });
        self.after_export_ui(&ctx, shared, save_to, start, next, failed);
    }

    /// Acts on what was tapped in the export dialog or page.
    fn after_export_ui(&mut self, ctx: &egui::Context, shared: &Shared, save_to: SaveTo, start: bool, next: Option<ExportState>, failed: Option<String>) {
        if save_to != self.prefs.save_to {
            self.prefs.save_to = save_to;
            self.save_prefs();
        }
        if let Some(e) = failed {
            self.say(ctx, e);
        }
        if start {
            if let ExportState::Form(form) = std::mem::replace(&mut self.export, ExportState::Idle) {
                self.start_export(ctx, shared, *form);
            }
        } else if let Some(state) = next {
            self.export = state;
        }
    }

    /// The export dialog of the desktop layout.
    pub(crate) fn export_ui(&mut self, ctx: &egui::Context, shared: &Shared) {
        if !self.exporting() {
            return;
        }
        self.poll_export(ctx);
        let duration = self.project.duration();
        let mut next: Option<ExportState> = None;
        let mut start = false;
        let mut failed = None;
        let mut save_to = self.prefs.save_to;
        widgets::dialog(ctx, "export", 420.0, |ui| {
            match &mut self.export {
                ExportState::Idle => {}
                ExportState::Form(form) => {
                    let height = (ctx.content_rect().height() - 160.0).max(200.0);
                    egui::ScrollArea::vertical().max_height(height).id_salt("export-form").show(ui, |ui| {
                        form_ui(ui, form, &self.project, duration, &mut save_to);
                    });
                    match widgets::dialog_buttons(ui, "Export", false) {
                        Some(true) => start = true,
                        Some(false) => next = Some(ExportState::Idle),
                        None => {}
                    }
                }
                ExportState::Running { progress, cancel, sound, .. } => {
                    let p = f32::from_bits(progress.load(Ordering::Relaxed));
                    let what = t(if *sound { "Exporting the sound…" } else { "Exporting the video…" });
                    ui.heading(if p >= 1.0 && platform::CAN_SHARE { t("Saving…") } else { what });
                    ui.add(egui::ProgressBar::new(p).show_percentage());
                    ui.colored_label(DIM, t(MEANWHILE));
                    ui.add_space(8.0);
                    if ui.add_enabled(!cancel.load(Ordering::Relaxed), egui::Button::new(t("Cancel"))).clicked() {
                        cancel.store(true, Ordering::Relaxed);
                    }
                }
                ExportState::Finished(result) => {
                    match result {
                        Ok(saved) => {
                            ui.horizontal(|ui| {
                                let (r, _) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::hover());
                                ui.painter().circle_filled(r.center(), 13.0, ACCENT);
                                Icon::Check.paint(ui.painter(), r.center(), Color32::BLACK);
                                ui.heading(t(if platform::CAN_SHARE { "Saved to your phone" } else { "Saved" }));
                            });
                            ui.add(egui::Label::new(egui::RichText::new(&saved.name).color(TEXT).size(15.0)).wrap());
                            ui.colored_label(DIM, t(&saved.place));
                            ui.add_space(8.0);
                            ui.horizontal_wrapped(|ui| {
                                if (saved.shareable || !platform::CAN_SHARE) && ui.button(t("Open")).clicked() {
                                    failed = platform::open(&saved.target).err();
                                }
                                if saved.shareable && ui.button(t("Share")).clicked() {
                                    failed = platform::share(&saved.target).err();
                                }
                                if !platform::CAN_SHARE && ui.button(t("Show folder")).clicked() {
                                    failed = platform::reveal(&saved.target).err();
                                }
                            });
                        }
                        Err(e) => {
                            ui.heading(t("Export failed"));
                            ui.colored_label(widgets::DANGER, t(e));
                        }
                    }
                    ui.add_space(8.0);
                    ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                        if primary_button(ui, "Done").clicked() {
                            next = Some(ExportState::Idle);
                        }
                    });
                }
            }
        });
        self.after_export_ui(ctx, shared, save_to, start, next, failed);
    }
}

/// The video's picture, centred, at most `height` tall. Returns where.
fn still(ui: &mut Ui, picture: Option<egui::TextureId>, aspect: f32, height: f32) -> Rect {
    let room = vec2(ui.available_width(), height);
    let size = if aspect > room.x / room.y { vec2(room.x, room.x / aspect) } else { vec2(room.y * aspect, room.y) };
    let (rect, _) = ui.allocate_exact_size(vec2(room.x, size.y), Sense::hover());
    let frame = Rect::from_center_size(rect.center(), size);
    match picture {
        Some(id) => {
            let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            ui.painter().add(egui::epaint::RectShape::filled(frame, 14, Color32::WHITE).with_texture(id, whole));
        }
        None => {
            ui.painter().rect_filled(frame, 14, PANEL);
        }
    }
    frame
}

/// Progress as a ring with the percentage inside.
fn ring(ui: &Ui, center: egui::Pos2, p: f32) {
    let painter = ui.painter();
    let radius = 46.0;
    painter.circle_stroke(center, radius, Stroke::new(7.0, Color32::from_white_alpha(50)));
    let steps = (p * 72.0).ceil() as usize;
    let points: Vec<egui::Pos2> = (0..=steps)
        .map(|i| {
            let a = std::f32::consts::TAU * (p * i as f32 / steps.max(1) as f32) - std::f32::consts::FRAC_PI_2;
            center + radius * vec2(a.cos(), a.sin())
        })
        .collect();
    if points.len() > 1 {
        painter.circle_filled(points[0], 3.5, ACCENT);
        painter.circle_filled(points[points.len() - 1], 3.5, ACCENT);
        painter.add(egui::Shape::line(points, Stroke::new(7.0, ACCENT)));
    }
    painter.text(center, Align2::CENTER_CENTER, format!("{:.0}%", (p * 100.0).floor()), strong(22.0), Color32::WHITE);
}

/// The choices on the phone's export page. Returns about how big the file
/// will be.
fn page_form(ui: &mut Ui, form: &mut Form, project: &editor_core::Project, duration: f64, save_to: &mut SaveTo) -> u64 {
    let caption = |ui: &mut Ui, name: &str, what: String| {
        ui.add_space(4.0);
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::hover());
        ui.painter().text(r.left_center(), Align2::LEFT_CENTER, t(name), strong(14.0), TEXT);
        ui.painter().text(r.right_center(), Align2::RIGHT_CENTER, t(&what), FontId::proportional(13.0), DIM);
    };
    let bytes = match form.kind {
        ExportKind::Video => {
            let (width, height) = VideoSettings::sized(project, form.short);
            caption(ui, "Resolution", format!("{width} × {height}"));
            segments(ui, &SIZES.map(|(v, label)| (label.to_owned(), v)), &mut form.short);
            caption(ui, "Frames per second", if form.fps >= 50 { "Smooth motion".into() } else if form.fps == 24 { "Like cinema".into() } else { "Normal".into() });
            segments(ui, &RATES.map(|v| (v.to_string(), v)), &mut form.fps);
            caption(ui, "Quality", match form.quality {
                Quality::Low => "Good for sending".into(),
                Quality::Standard => "Good for most uses".into(),
                Quality::High => "Good for posting".into(),
                Quality::Best => "Biggest file".into(),
            });
            segments(ui, &[("Small".to_owned(), Quality::Low), ("Medium".to_owned(), Quality::Standard), ("High".to_owned(), Quality::High), ("Best".to_owned(), Quality::Best)], &mut form.quality);
            let (width, height) = VideoSettings::sized(project, form.short);
            VideoSettings { width, height, fps: form.fps, quality: form.quality, audio: form.audio }.estimated_bytes(duration)
        }
        ExportKind::Sound(format) => {
            ui.vertical_centered(|ui| ui.colored_label(DIM, t("Only the sound will be saved")));
            format.estimated_bytes(duration)
        }
    };
    ui.add_space(6.0);
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 48.0), Sense::click());
    ui.painter().rect_filled(r, 12, if resp.is_pointer_button_down_on() { RAISED } else { PANEL });
    ui.painter().text(r.left_center() + vec2(14.0, 0.0), Align2::LEFT_CENTER, t("More options"), FontId::proportional(14.5), TEXT);
    ui.painter().text(r.right_center() - vec2(40.0, 0.0), Align2::RIGHT_CENTER, fmt_clock(duration), FontId::proportional(13.0), DIM);
    let c = r.right_center() - vec2(20.0, 0.0);
    let d = if form.more { -1.0 } else { 1.0 };
    ui.painter().add(egui::Shape::line(vec![c + vec2(-5.0, -2.5 * d), c + vec2(0.0, 2.5 * d), c + vec2(5.0, -2.5 * d)], Stroke::new(2.0, DIM)));
    if resp.clicked() {
        form.more = !form.more;
    }
    if form.more {
        caption(ui, "Name", String::new());
        widgets::text_input(ui, "export-name", &mut form.name, "Name", false, false);
        caption(ui, "Save as", String::new());
        segments(ui, &[("Video".to_owned(), ExportKind::Video), ("Sound (M4A)".to_owned(), ExportKind::Sound(AudioFormat::M4a)), ("Sound (WAV)".to_owned(), ExportKind::Sound(AudioFormat::Wav))], &mut form.kind);
        if form.kind == ExportKind::Video {
            widgets::switch(ui, "Sound", "Turn off for a silent video", &mut form.audio);
            if platform::CAN_SHARE {
                caption(ui, "Save to", String::new());
                segments(ui, &[("Camera roll".to_owned(), SaveTo::CameraRoll), ("App album".to_owned(), SaveTo::Album)], save_to);
            }
        }
    }
    bytes
}

fn form_ui(ui: &mut Ui, form: &mut Form, project: &editor_core::Project, duration: f64, save_to: &mut SaveTo) {
    ui.heading(t("Export"));
    ui.add_space(4.0);
    ui.colored_label(DIM, t("Name"));
    ui.horizontal(|ui| {
        let ext = match form.kind {
            ExportKind::Video => ".mp4",
            ExportKind::Sound(f) => {
                if f == AudioFormat::M4a {
                    ".m4a"
                } else {
                    ".wav"
                }
            }
        };
        let width = ui.available_width() - 50.0;
        ui.scope(|ui| {
            ui.set_max_width(width);
            widgets::text_input(ui, "export-name", &mut form.name, "Video name", false, false);
        });
        ui.colored_label(DIM, ext);
    });
    ui.add_space(4.0);
    ui.colored_label(DIM, t("Format"));
    ui.horizontal_wrapped(|ui| {
        for (kind, label) in [
            (ExportKind::Video, "Video (MP4)"),
            (ExportKind::Sound(AudioFormat::M4a), "Sound only (M4A)"),
            (ExportKind::Sound(AudioFormat::Wav), "Sound only (WAV)"),
        ] {
            if chip(ui, form.kind == kind, label).clicked() {
                form.kind = kind;
            }
        }
    });
    let estimate = match form.kind {
        ExportKind::Video => {
            ui.add_space(4.0);
            ui.colored_label(DIM, t("Resolution"));
            ui.horizontal_wrapped(|ui| {
                for (short, label) in SIZES {
                    let (w, h) = VideoSettings::sized(project, short);
                    let text = format!("{}  {w}×{h}", t(label));
                    if chip(ui, form.short == short, &text).clicked() {
                        form.short = short;
                    }
                }
            });
            ui.colored_label(DIM, t("Frame rate"));
            ui.horizontal_wrapped(|ui| {
                for fps in RATES {
                    if chip(ui, form.fps == fps, &format!("{fps} fps")).clicked() {
                        form.fps = fps;
                    }
                }
            });
            ui.colored_label(DIM, t("Quality"));
            ui.horizontal_wrapped(|ui| {
                for q in Quality::ALL {
                    if chip(ui, form.quality == q, q.label()).clicked() {
                        form.quality = q;
                    }
                }
            });
            ui.horizontal(|ui| {
                ui.checkbox(&mut form.audio, "Include sound");
            });
            let (width, height) = VideoSettings::sized(project, form.short);
            let s = VideoSettings { width, height, fps: form.fps, quality: form.quality, audio: form.audio };
            if form.short >= 2160 || form.fps >= 50 {
                ui.colored_label(DIM, t("Big and smooth videos take a while to make and need free space."));
            }
            s.estimated_bytes(duration)
        }
        ExportKind::Sound(format) => {
            ui.colored_label(DIM, t(if format == AudioFormat::M4a { "Small file that plays everywhere" } else { "Uncompressed, for editing in other apps" }));
            format.estimated_bytes(duration)
        }
    };
    ui.add_space(4.0);
    ui.colored_label(DIM, t("Save to"));
    if platform::CAN_SHARE {
        let sound = matches!(form.kind, ExportKind::Sound(_));
        if sound {
            ui.label(format!("{} / {}", t("Music"), crate::APP_NAME));
        } else {
            ui.horizontal_wrapped(|ui| {
                for (to, label) in [(SaveTo::CameraRoll, "Camera roll".to_owned()), (SaveTo::Album, tf!("{app} album", app = crate::APP_NAME))] {
                    if chip(ui, *save_to == to, &label).clicked() {
                        *save_to = to;
                    }
                }
            });
        }
    } else {
        ui.horizontal(|ui| {
            ui.add(egui::Label::new(egui::RichText::new(form.folder.display().to_string()).color(TEXT)).truncate());
        });
        #[cfg(not(target_os = "android"))]
        if ui.button(t("Change folder…")).clicked() {
            if let Some(dir) = rfd::FileDialog::new().set_directory(&form.folder).pick_folder() {
                form.folder = dir;
            }
        }
    }
    ui.add_space(6.0);
    ui.colored_label(DIM, tf!("Length {time} · about {size}", time = fmt_time(duration), size = megabytes(estimate)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_free_paths() {
        assert_eq!(clean_name("My trip: day 1/2?"), "My trip- day 1-2-");
        assert_eq!(clean_name("  ...  "), "Video");
        assert_eq!(clean_name("Holiday."), "Holiday");
        let dir = std::env::temp_dir().join(format!("free-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(free_path(&dir, "a", "mp4"), dir.join("a.mp4"));
        std::fs::write(dir.join("a.mp4"), b"").unwrap();
        assert_eq!(free_path(&dir, "a", "mp4"), dir.join("a (2).mp4"));
        std::fs::write(dir.join("a (2).mp4"), b"").unwrap();
        assert_eq!(free_path(&dir, "a", "mp4"), dir.join("a (3).mp4"));
        std::fs::remove_dir_all(dir).unwrap();
        assert_eq!(megabytes(2_500_000), "2.5 MB");
        assert_eq!(megabytes(1_500_000_000), "1.5 GB");
    }
}
