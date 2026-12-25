//! Every settings panel, for every kind of item, has to fit the space it is
//! given: the sheet under the timeline on phones and the inspector on the
//! right on computers, at the window sizes people actually use. A panel that
//! is too wide pushes the inspector partly off screen.

use super::tools::Kind;
use super::{Editor, Selection, Sheet};
use crate::platform::Dirs;
use crate::{widgets, Shared};
use editor_core::media::{AudioReader, EncodeParams, Result, VideoEncoder, VideoReader};
use editor_core::{ClipKind, MediaBackend, MediaInfo, Orientation, Project, Resolution, Settings, ShapeKind};
use egui::{pos2, vec2, Rect};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// A backend without any media: pictures and sounds simply fail to load.
struct NoMedia;

impl MediaBackend for NoMedia {
    fn probe(&self, path: &Path) -> Result<MediaInfo> {
        Err(format!("{}: no media in tests", path.display()))
    }

    fn open_video(&self, path: &Path, _: f64, _: f64, _: u32, _: u32) -> Result<Box<dyn VideoReader>> {
        Err(format!("{}: no media in tests", path.display()))
    }

    fn open_audio(&self, path: &Path, _: f64) -> Result<Box<dyn AudioReader>> {
        Err(format!("{}: no media in tests", path.display()))
    }

    fn create_encoder(&self, _: &EncodeParams) -> Result<Box<dyn VideoEncoder>> {
        Err("no encoding in tests".into())
    }
}

/// One of everything, with long names where names are shown.
fn project(orientation: Orientation) -> Project {
    let mut p = Project::new("A project with a fairly long name", Settings::new(Resolution::K1, orientation));
    let video = MediaInfo { duration: 8.0, width: 1920, height: 1080, has_video: true, has_audio: true };
    let photo = MediaInfo { duration: 0.0, width: 1200, height: 900, has_video: true, has_audio: false };
    p.add_clip(PathBuf::from("Man_shows_laptop_to_mother_94cf36d8_1080p.mp4"), ClipKind::Video, &video, None);
    p.add_clip(PathBuf::from("holiday photo.jpg"), ClipKind::Image, &photo, None);
    p.add_overlay(PathBuf::from("logo.png"), ClipKind::Image, &photo, 1.0);
    p.add_overlay(PathBuf::from("picture in picture.mp4"), ClipKind::Video, &video, 2.0);
    p.add_text("A title that is a little long", 0.5);
    p.add_shape(ShapeKind::Star, 1.0);
    p.add_audio(PathBuf::from("Background music with a long file name.mp3"), 30.0, 0.0);
    p.add_filter(editor_core::Filter::Cinematic, 1.0);
    p
}

fn selections(p: &Project) -> Vec<Selection> {
    let mut all = vec![Selection::None];
    all.extend(p.clips.iter().map(|c| Selection::Clip(c.id)));
    all.extend(p.overlays.iter().map(|o| Selection::Overlay(o.clip.id)));
    all.extend(p.texts.iter().map(|t| Selection::Text(t.id)));
    all.extend(p.shapes.iter().map(|s| Selection::Shape(s.id)));
    all.extend(p.audio.iter().map(|a| Selection::Audio(a.id)));
    all.extend(p.filters.iter().map(|f| Selection::Filter(f.id)));
    all
}

fn frame(ctx: &egui::Context, editor: &mut Editor, shared: &Shared, size: (f32, f32)) {
    let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(size.0, size.1))), ..Default::default() };
    let mut shown = ctx.run_ui(input, |ui| {
        egui::CentralPanel::default().frame(egui::Frame::new()).show(ui, |ui| {
            editor.ui(ui, shared);
        });
    });
    // Nothing draws here, and egui insists on that being meant.
    shown.textures_delta.clear();
}

#[test]
fn every_panel_fits_its_space() {
    let tmp = std::env::temp_dir().join(format!("layout-test-{}", std::process::id()));
    let dirs = Dirs {
        data: tmp.join("data"),
        projects: tmp.join("projects"),
        tmp: tmp.join("tmp"),
        exports: tmp.join("exports"),
        roots: Vec::new(),
        media_roots: Vec::new(),
        audio_roots: Vec::new(),
    };
    for d in [&dirs.data, &dirs.projects, &dirs.tmp, &dirs.exports] {
        std::fs::create_dir_all(d).unwrap();
    }
    let backend: Arc<dyn MediaBackend> = Arc::new(NoMedia);
    let shared = Shared { backend: Ok(backend.clone()), dirs };

    // Window sizes in points: laptops and monitors (also at 125% and 150%
    // scaling), phones, and a tablet held upright.
    let sizes = [(1024.0, 640.0), (1280.0, 720.0), (1536.0, 864.0), (1920.0, 1080.0), (2560.0, 1440.0), (360.0, 740.0), (412.0, 915.0), (800.0, 1280.0)];
    let mut problems = Vec::new();
    let mut checked = 0;
    for orientation in [Orientation::Portrait, Orientation::Landscape] {
        let path = shared.dirs.projects.join("layout.json");
        std::fs::write(&path, project(orientation).to_json()).unwrap();
        for size in sizes {
            let ctx = egui::Context::default();
            widgets::apply_theme(&ctx);
            let mut editor = Editor::open(&path, backend.clone(), &ctx, &shared.dirs).unwrap();
            frame(&ctx, &mut editor, &shared, size);
            for selection in selections(&editor.project) {
                editor.select(selection);
                let sheets: Vec<Sheet> = editor
                    .tool_list()
                    .iter()
                    .filter_map(|t| match t.kind {
                        Kind::Sheet(s) if t.enabled => Some(s),
                        _ => None,
                    })
                    .collect();
                for sheet in sheets {
                    editor.sheet = sheet;
                    editor.overflow = 0.0;
                    // Panels take their size from the frame before.
                    for _ in 0..3 {
                        frame(&ctx, &mut editor, &shared, size);
                    }
                    checked += 1;
                    if editor.overflow > 0.5 {
                        let what = editor.selection_title().0;
                        problems.push(format!("{}x{} ({orientation:?} video): {what} / {sheet:?} sticks out {:.0} pt", size.0, size.1, editor.overflow));
                    }
                }
            }
        }
    }
    let _ = std::fs::remove_dir_all(&tmp);
    assert!(checked > 100, "only {checked} panels were checked");
    assert!(problems.is_empty(), "{} of {checked} panels are wider than their space:\n{}", problems.len(), problems.join("\n"));
}
