//! Renders preview frames on a background thread so the UI never waits for
//! a decoder.

use editor_core::compose::Compositor;
use editor_core::frames::ClipFrames;
use editor_core::{Frame, MediaBackend, Project};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

/// Short side of the preview picture in pixels.
const PREVIEW_SHORT: u32 = 480;

pub struct Rendered {
    pub frame: Frame,
    pub error: Option<String>,
}

pub struct Player {
    tx: Sender<(Arc<Project>, f64)>,
    rx: Receiver<Rendered>,
}

impl Player {
    pub fn new(backend: Arc<dyn MediaBackend>, ctx: egui::Context) -> Self {
        let (tx, requests) = channel::<(Arc<Project>, f64)>();
        let (results, rx) = channel();
        std::thread::spawn(move || {
            let mut compositor = Compositor::new();
            let mut frames: Option<((u32, u32), ClipFrames)> = None;
            while let Ok(mut request) = requests.recv() {
                // Only the newest request matters.
                while let Ok(newer) = requests.try_recv() {
                    request = newer;
                }
                let (project, t) = request;
                let size = project.settings.scaled_size(PREVIEW_SHORT);
                if frames.as_ref().is_none_or(|(s, _)| *s != size) {
                    let long = size.0.max(size.1);
                    frames = Some((size, ClipFrames::new(backend.clone(), long, long, project.settings.fps)));
                }
                let provider = &mut frames.as_mut().unwrap().1;
                let mut frame = Frame::new(size.0, size.1);
                compositor.render(&project, t, provider, &mut frame);
                provider.end_frame();
                let error = provider.error.take();
                if results.send(Rendered { frame, error }).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
        });
        Player { tx, rx }
    }

    pub fn request(&self, project: Arc<Project>, t: f64) {
        let _ = self.tx.send((project, t));
    }

    /// The most recent finished frame, if a new one arrived.
    pub fn poll(&self) -> Option<Rendered> {
        self.rx.try_iter().last()
    }
}
