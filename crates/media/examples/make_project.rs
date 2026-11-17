//! Builds a project file from media files without the UI, and optionally
//! exports it:
//!
//! ```text
//! cargo run --example make_project -- project.json [--portrait|--landscape] [--1k|--2k|--4k] \
//!     [--export out.mp4] clip1.mp4 photo.jpg music.mp3 ...
//! ```
//!
//! Videos and photos are placed one after another with cross-fades; audio
//! files become background music.

use editor_core::export::export;
use editor_core::media::{is_audio, is_image};
use editor_core::*;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

fn main() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let project_path = PathBuf::from(args.next().ok_or("usage: make_project <project.json> [options] <files...>")?);
    let backend = editor_media::default_backend()?;
    let mut settings = Settings::new(Resolution::K1, Orientation::Portrait);
    let mut output = None;
    let mut files = Vec::new();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--portrait" => settings.orientation = Orientation::Portrait,
            "--landscape" => settings.orientation = Orientation::Landscape,
            "--1k" => settings.resolution = Resolution::K1,
            "--2k" => settings.resolution = Resolution::K2,
            "--4k" => settings.resolution = Resolution::K4,
            "--export" => output = Some(PathBuf::from(args.next().ok_or("--export needs a file name")?)),
            _ => files.push(std::fs::canonicalize(&arg).map_err(|e| format!("{arg}: {e}"))?),
        }
    }

    let mut project = Project::new("Demo", settings);
    for path in files {
        let info = backend.probe(&path)?;
        if is_audio(&path) {
            project.add_audio(path, info.duration, 0.0);
        } else {
            let kind = if is_image(&path) { ClipKind::Image } else { ClipKind::Video };
            let id = project.add_clip(path, kind, &info, None);
            let clip = project.clip_mut(id).unwrap();
            clip.fit = Fit::Blur;
            clip.transition.kind = TransitionKind::CrossFade;
        }
    }
    let title = project.add_text("Demo", 0.0);
    project.text_mut(title).unwrap().y = 0.2;
    std::fs::write(&project_path, project.to_json()).map_err(|e| e.to_string())?;
    println!("wrote {} ({:.1} s)", project_path.display(), project.duration());

    if let Some(output) = output {
        let progress = |p: f32| eprint!("\rexporting {:3.0}%", p * 100.0);
        export(&project, &backend, &output, &std::env::temp_dir(), &progress, &AtomicBool::new(false))?;
        eprintln!();
        println!("exported {}", output.display());
    }
    Ok(())
}
