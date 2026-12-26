//! Projects as files: a project with all its media in one file, to keep it
//! somewhere safe or to go on with it on another device.

use crate::lang::{tf, tn};
use crate::jobs::{Job, CANCELLED};
use crate::platform::{self, Dirs, Files};
use editor_core::bundle::{self, ENDING};
use editor_core::Project;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::Duration;

/// Saving or opening such a file, step by step.
pub(crate) enum Transfer {
    /// Being asked where a project's file should go.
    Placing(PathBuf),
    /// Being asked which file to open.
    Picking,
    Saving(Job<String>),
    /// Ends with the project's own file in the app.
    Opening(Job<PathBuf>),
}

/// What came of it.
pub(crate) enum Outcome {
    /// Something to tell.
    Said(String),
    Failed(String),
    /// A project to go on with.
    Open(PathBuf),
}

pub(crate) fn is_project(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case(ENDING))
}

impl Transfer {
    /// Asks where a copy of a project should go.
    pub fn save(project_file: &Path, name: &str) -> Self {
        let name = name.replace(['/', '\\', ':'], "-");
        platform::choose_place(&format!("{name}.{ENDING}"), "application/octet-stream");
        Transfer::Placing(project_file.to_owned())
    }

    /// Asks for a file to open.
    pub fn open() -> Self {
        platform::pick(Files::Projects, false);
        Transfer::Picking
    }

    /// Stops the work, if there is any going on. Returns whether there is.
    pub fn stop(&self) -> bool {
        match self {
            Transfer::Saving(job) => job.stop(),
            Transfer::Opening(job) => job.stop(),
            _ => return false,
        }
        true
    }

    /// Goes on with it; `None` in the end, with what came of it.
    pub fn step(self, ctx: &egui::Context, dirs: &Dirs) -> (Option<Self>, Option<Outcome>) {
        let wait = |t: Transfer| {
            ctx.request_repaint_after(Duration::from_millis(100));
            (Some(t), None)
        };
        match self {
            Transfer::Placing(file) => match platform::chosen_place() {
                None => wait(Transfer::Placing(file)),
                Some(Ok(Some(place))) => (Some(Transfer::Saving(save(ctx, file, place))), None),
                Some(Ok(None)) => (None, None),
                Some(Err(e)) => (None, Some(Outcome::Failed(e))),
            },
            Transfer::Picking => match platform::picked() {
                None => wait(Transfer::Picking),
                Some(Ok(files)) => (files.into_iter().next().map(|f| Transfer::unpack(ctx, f, dirs)), None),
                Some(Err(e)) => (None, Some(Outcome::Failed(e))),
            },
            Transfer::Saving(job) => match job.ui(ctx) {
                None => (Some(Transfer::Saving(job)), None),
                Some(Ok(said)) => (None, said.map(Outcome::Said)),
                Some(Err(e)) => (None, Some(Outcome::Failed(e))),
            },
            Transfer::Opening(job) => match job.ui(ctx) {
                None => (Some(Transfer::Opening(job)), None),
                Some(Ok(file)) => (None, file.map(Outcome::Open)),
                Some(Err(e)) => (None, Some(Outcome::Failed(e))),
            },
        }
    }

    /// Opens a saved project: its media go into a new folder, on computers
    /// among the videos, where they can be found and deleted.
    pub fn unpack(ctx: &egui::Context, file: PathBuf, dirs: &Dirs) -> Self {
        let own = crate::home::new_file(&dirs.projects);
        let stamp = own.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let folder = if cfg!(target_os = "android") {
            dirs.data.join("imported").join(stamp)
        } else {
            let name = file.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or(stamp);
            (1..).map(|n| dirs.exports.join(if n == 1 { tf!("{name} files", name = name) } else { tf!("{name} files {n}", name = name, n = n) })).find(|f| !f.exists()).unwrap_or_default()
        };
        Transfer::Opening(Job::start(ctx, "Opening the project", move |tell, stop| {
            let input = editor_core::media::open_file(&file).map_err(|e| tf!("The file cannot be opened: {e}", e = e))?;
            let size = input.metadata().map_err(|e| e.to_string())?.len();
            let mut input = std::io::BufReader::with_capacity(1 << 20, input);
            let result = bundle::unpack(&mut input, size, &folder, &mut |p| {
                tell(p);
                !stop.load(Ordering::Relaxed)
            });
            let done = result.and_then(|p| p.ok_or_else(|| CANCELLED.to_owned())).and_then(|p| {
                let found = p.library.iter().filter(|f| f.exists()).count();
                log::info!("project opened: {found} files, {} missing", p.library.len() - found);
                std::fs::write(&own, p.to_json()).map_err(|e| e.to_string())
            });
            if done.is_err() {
                // It was made just now, for this project alone.
                let _ = std::fs::remove_dir_all(&folder);
                let _ = std::fs::remove_file(&own);
            }
            done.map(|_| own)
        }))
    }
}

fn save(ctx: &egui::Context, project_file: PathBuf, place: PathBuf) -> Job<String> {
    Job::start(ctx, "Saving the project", move |tell, stop| {
        let write = || -> Result<String, String> {
            let project = std::fs::read_to_string(&project_file).map_err(|e| e.to_string()).and_then(|s| Project::from_json(&s))?;
            let out = platform::create_file(&place).map_err(|e| tf!("It cannot be saved there: {e}", e = e))?;
            let mut out = std::io::BufWriter::with_capacity(1 << 20, out);
            let done = bundle::pack(&project, &mut out, &mut |p| {
                tell(p);
                !stop.load(Ordering::Relaxed)
            })?;
            let done = done.ok_or_else(|| CANCELLED.to_owned())?;
            let whole = out.into_inner().map_err(|e| e.into_error()).and_then(|f| f.sync_all().or(Ok(())));
            whole.and_then(|()| platform::finish_file()).map_err(|e| tf!("It cannot be saved there: {e}", e = e))?;
            log::info!("project saved: {} files, {} missing", done.files, done.missing);
            let name = &project.name;
            Ok(match done.missing {
                0 => tf!("Saved “{name}” with everything in it", name = name),
                n => tn!(n, "Saved “{name}”, but {n} of its files was not found and is missing in it|Saved “{name}”, but {n} of its files were not found and are missing in it", name = name),
            })
        };
        let result = write();
        if result.is_err() {
            // Half a project is of no use to anybody.
            platform::discard_file(&place);
        }
        result
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use editor_core::{ClipKind, MediaInfo, Orientation, Resolution, Settings};

    fn finish(mut t: Transfer, ctx: &egui::Context, dirs: &Dirs) -> Option<Outcome> {
        loop {
            let mut next = (None, None);
            let mut now = Some(t);
            let mut shown = ctx.run_ui(Default::default(), |ui| {
                if let Some(t) = now.take() {
                    next = t.step(ui.ctx(), dirs);
                }
            });
            shown.textures_delta.clear();
            match next {
                (Some(again), _) => t = again,
                (None, outcome) => return outcome,
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_project_goes_out_and_comes_back() {
        let tmp = std::env::temp_dir().join(format!("transfer-{}", std::process::id()));
        let dirs = Dirs { data: tmp.join("data"), projects: tmp.join("projects"), tmp: tmp.join("tmp"), exports: tmp.join("videos"), roots: vec![], media_roots: vec![], audio_roots: vec![] };
        for d in [&dirs.data, &dirs.projects, &dirs.exports] {
            std::fs::create_dir_all(d).unwrap();
        }
        let clip = tmp.join("clip.mp4");
        std::fs::write(&clip, vec![5; 100_000]).unwrap();
        let mut p = Project::new("My trip", Settings::new(Resolution::K1, Orientation::Portrait));
        let info = MediaInfo { duration: 8.0, width: 100, height: 100, has_video: true, has_audio: true };
        p.add_clip(clip.clone(), ClipKind::Video, &info, None);
        let own = dirs.projects.join("1.json");
        std::fs::write(&own, p.to_json()).unwrap();

        let ctx = egui::Context::default();
        let place = tmp.join("My trip.videoproject");
        assert!(is_project(&place) && !is_project(&clip));
        let said = finish(Transfer::Saving(save(&ctx, own.clone(), place.clone())), &ctx, &dirs);
        assert!(matches!(said, Some(Outcome::Said(s)) if s.contains("everything")));
        std::fs::remove_file(&clip).unwrap();
        let Some(Outcome::Open(file)) = finish(Transfer::unpack(&ctx, place.clone(), &dirs), &ctx, &dirs) else { panic!("not opened") };
        assert_ne!(file, own);
        let q = Project::from_json(&std::fs::read_to_string(file).unwrap()).unwrap();
        assert_eq!(q.clips[0].path, dirs.exports.join("My trip files/1/clip.mp4"));
        assert_eq!(std::fs::read(&q.clips[0].path).unwrap().len(), 100_000);

        // Something else is refused, and leaves nothing behind.
        std::fs::write(&place, "hello").unwrap();
        assert!(matches!(finish(Transfer::unpack(&ctx, place, &dirs), &ctx, &dirs), Some(Outcome::Failed(_))));
        assert_eq!((std::fs::read_dir(&dirs.projects).unwrap().count(), std::fs::read_dir(&dirs.exports).unwrap().count()), (2, 1));
        std::fs::remove_dir_all(tmp).unwrap();
    }
}
