//! The export dialog: name, format, resolution, frame rate, quality and
//! where the file goes, then progress and the finished file.

use super::Editor;
use crate::platform::{self, Saved};
use crate::prefs::{ExportKind, SaveTo};
use crate::widgets::{self, chip, fmt_time, primary_button, Icon, ACCENT, DIM, TEXT};
use crate::Shared;
use editor_core::export::{export_audio, export_video, AudioFormat, Quality, VideoSettings, CANCELLED};
use egui::{Align, Color32, Layout, Sense, Ui, Vec2};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::Arc;

pub(crate) enum ExportState {
    Idle,
    Form(Box<Form>),
    Running { progress: Arc<AtomicU32>, cancel: Arc<AtomicBool>, done: Receiver<Result<Saved, String>>, sound: bool },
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
}

/// The sizes offered, by their short side.
const SIZES: [(u32, &str); 4] = [(720, "720p"), (1080, "1080p"), (1440, "2K"), (2160, "4K")];
const RATES: [u32; 5] = [24, 25, 30, 50, 60];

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
        format!("{:.1} GB", mb / 1000.0)
    } else if mb >= 10.0 {
        format!("{mb:.0} MB")
    } else {
        format!("{mb:.1} MB")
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
        }));
    }

    fn start_export(&mut self, ctx: &egui::Context, shared: &Shared, form: Form) {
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
                self.export = ExportState::Finished(Err(format!("Can't write to {}: {e}", dir.display())));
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
        std::thread::spawn(move || {
            let report = |p: f32| progress2.store(p.to_bits(), Ordering::Relaxed);
            let result = match kind {
                ExportKind::Video => export_video(&project, &backend, &output, &tmp, &settings, &report, &cancel2),
                ExportKind::Sound(format) => export_audio(&project, &backend, &output, &tmp, format, &report, &cancel2),
            };
            let mime = match kind {
                ExportKind::Video => "video/mp4",
                ExportKind::Sound(AudioFormat::M4a) => "audio/mp4",
                ExportKind::Sound(AudioFormat::Wav) => "audio/wav",
            };
            let result = result.and_then(|()| platform::publish(&output, save_to, mime));
            let _ = tx.send(result);
            ctx.request_repaint();
        });
        self.export = ExportState::Running { progress, cancel, done, sound: matches!(kind, ExportKind::Sound(_)) };
    }

    pub(crate) fn export_ui(&mut self, ctx: &egui::Context, shared: &Shared) {
        if matches!(self.export, ExportState::Idle) {
            return;
        }
        let duration = self.project.duration();
        let mut next: Option<ExportState> = None;
        let mut start = false;
        let mut failed = None;
        let mut save_to = self.prefs.save_to;
        let width = 420.0f32.min(ctx.content_rect().width() - 48.0);
        egui::Modal::new(egui::Id::unique("export")).frame(egui::Frame::popup(&ctx.global_style()).inner_margin(18)).show(ctx, |ui| {
            ui.set_width(width);
            match &mut self.export {
                ExportState::Idle => {}
                ExportState::Form(form) => {
                    let height = (ctx.content_rect().height() - 140.0).max(200.0);
                    egui::ScrollArea::vertical().max_height(height).id_salt("export-form").show(ui, |ui| {
                        form_ui(ui, form, &self.project, duration, &mut save_to);
                    });
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button("Cancel").clicked() {
                            next = Some(ExportState::Idle);
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| start = primary_button(ui, "Export").clicked());
                    });
                }
                ExportState::Running { progress, cancel, done, sound } => {
                    let p = f32::from_bits(progress.load(Ordering::Relaxed));
                    let what = if *sound { "sound" } else { "video" };
                    ui.heading(if p >= 1.0 && platform::CAN_SHARE { "Saving…".to_owned() } else { format!("Exporting the {what}…") });
                    ui.add(egui::ProgressBar::new(p).show_percentage());
                    ui.colored_label(DIM, "Keep the app open until this finishes.");
                    ui.add_space(8.0);
                    if ui.add_enabled(!cancel.load(Ordering::Relaxed), egui::Button::new("Cancel")).clicked() {
                        cancel.store(true, Ordering::Relaxed);
                    }
                    if let Ok(result) = done.try_recv() {
                        next = Some(match result {
                            Err(e) if e == CANCELLED => ExportState::Idle,
                            other => ExportState::Finished(other),
                        });
                    }
                    ctx.request_repaint_after(std::time::Duration::from_millis(100));
                }
                ExportState::Finished(result) => {
                    match result {
                        Ok(saved) => {
                            ui.horizontal(|ui| {
                                let (r, _) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::hover());
                                ui.painter().circle_filled(r.center(), 13.0, ACCENT);
                                Icon::Check.paint(ui.painter(), r.center(), Color32::BLACK);
                                ui.heading(if platform::CAN_SHARE { "Saved to your phone" } else { "Saved" });
                            });
                            ui.add(egui::Label::new(egui::RichText::new(&saved.name).color(TEXT).size(15.0)).wrap());
                            ui.colored_label(DIM, &saved.place);
                            ui.add_space(8.0);
                            ui.horizontal_wrapped(|ui| {
                                if (saved.shareable || !platform::CAN_SHARE) && ui.button("Open").clicked() {
                                    failed = platform::open(&saved.target).err();
                                }
                                if saved.shareable && ui.button("Share").clicked() {
                                    failed = platform::share(&saved.target).err();
                                }
                                if !platform::CAN_SHARE && ui.button("Show folder").clicked() {
                                    failed = platform::reveal(&saved.target).err();
                                }
                            });
                        }
                        Err(e) => {
                            ui.heading("Export failed");
                            ui.colored_label(widgets::DANGER, e.as_str());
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
}

fn form_ui(ui: &mut Ui, form: &mut Form, project: &editor_core::Project, duration: f64, save_to: &mut SaveTo) {
    ui.heading("Export");
    ui.add_space(4.0);
    ui.colored_label(DIM, "Name");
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
        ui.add(egui::TextEdit::singleline(&mut form.name).desired_width(ui.available_width() - 50.0).hint_text("Video name"));
        ui.colored_label(DIM, ext);
    });
    ui.add_space(4.0);
    ui.colored_label(DIM, "Format");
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
            ui.colored_label(DIM, "Resolution");
            ui.horizontal_wrapped(|ui| {
                for (short, label) in SIZES {
                    let (w, h) = VideoSettings::sized(project, short);
                    let text = format!("{label}  {w}×{h}");
                    if chip(ui, form.short == short, &text).clicked() {
                        form.short = short;
                    }
                }
            });
            ui.colored_label(DIM, "Frame rate");
            ui.horizontal_wrapped(|ui| {
                for fps in RATES {
                    if chip(ui, form.fps == fps, &format!("{fps} fps")).clicked() {
                        form.fps = fps;
                    }
                }
            });
            ui.colored_label(DIM, "Quality");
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
                ui.colored_label(DIM, "Big and smooth videos take a while to make and need free space.");
            }
            s.estimated_bytes(duration)
        }
        ExportKind::Sound(format) => {
            ui.colored_label(DIM, if format == AudioFormat::M4a { "Small file that plays everywhere" } else { "Uncompressed, for editing in other apps" });
            format.estimated_bytes(duration)
        }
    };
    ui.add_space(4.0);
    ui.colored_label(DIM, "Save to");
    if platform::CAN_SHARE {
        let sound = matches!(form.kind, ExportKind::Sound(_));
        if sound {
            ui.label(format!("Music / {}", crate::APP_NAME));
        } else {
            ui.horizontal_wrapped(|ui| {
                for (to, label) in [(SaveTo::CameraRoll, "Camera roll".to_owned()), (SaveTo::Album, format!("{} album", crate::APP_NAME))] {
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
        if ui.button("Change folder…").clicked() {
            if let Some(dir) = rfd::FileDialog::new().set_directory(&form.folder).pick_folder() {
                form.folder = dir;
            }
        }
    }
    ui.add_space(6.0);
    ui.colored_label(DIM, format!("Length {} · about {}", fmt_time(duration), megabytes(estimate)));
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
