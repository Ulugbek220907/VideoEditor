//! Renders preview frames on a background thread so the UI never waits for
//! a decoder.

use editor_core::compose::Compositor;
use editor_core::frames::ClipFrames;
use editor_core::{Frame, MediaBackend, Project};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

/// Short side of the preview picture in pixels.
const PREVIEW_SHORT: u32 = 480;

/// A project snapshot, the time to show and whether playback is running.
type Request = (Arc<Project>, f64, bool);

pub struct Rendered {
    pub frame: Frame,
    pub error: Option<String>,
}

pub struct Player {
    tx: Sender<Request>,
    rx: Receiver<Rendered>,
}

impl Player {
    pub fn new(backend: Arc<dyn MediaBackend>, ctx: egui::Context) -> Self {
        let (tx, requests) = channel::<Request>();
        let (results, rx) = channel();
        std::thread::spawn(move || {
            // Leave cores free for the interface, so scrolling the timeline
            // stays smooth while the preview keeps up with it.
            let cores = std::thread::available_parallelism().map_or(2, |n| n.get());
            let pool = rayon::ThreadPoolBuilder::new().num_threads((cores / 2).max(1)).thread_name(|i| format!("preview-{i}")).build();
            let mut compositor = Compositor::new();
            let mut frames: Option<((u32, u32), ClipFrames)> = None;
            while let Ok(mut request) = requests.recv() {
                // Only the newest request matters.
                while let Ok(newer) = requests.try_recv() {
                    request = newer;
                }
                let (project, t, playing) = request;
                let size = project.settings.scaled_size(PREVIEW_SHORT);
                if frames.as_ref().is_none_or(|(s, _)| *s != size) {
                    let long = size.0.max(size.1);
                    frames = Some((size, ClipFrames::new(backend.clone(), long, long, project.settings.fps)));
                }
                let provider = &mut frames.as_mut().unwrap().1;
                let mut frame = Frame::new(size.0, size.1);
                match &pool {
                    Ok(pool) => pool.install(|| compositor.render(&project, t, provider, &mut frame)),
                    Err(_) => compositor.render(&project, t, provider, &mut frame),
                }
                provider.end_frame();
                let error = provider.error.take();
                if results.send(Rendered { frame, error }).is_err() {
                    break;
                }
                ctx.request_repaint();
                // Open the next clips' decoders before playback reaches them,
                // so cuts and transitions play without a pause.
                if playing {
                    provider.prefetch_upcoming(&project, t, 1.5);
                }
            }
        });
        Player { tx, rx }
    }

    pub fn request(&self, project: Arc<Project>, t: f64, playing: bool) {
        let _ = self.tx.send((project, t, playing));
    }

    /// The most recent finished frame, if a new one arrived.
    pub fn poll(&self) -> Option<Rendered> {
        self.rx.try_iter().last()
    }
}
