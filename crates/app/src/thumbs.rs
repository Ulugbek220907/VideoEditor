//! Small still pictures of media files, loaded in the background.

use editor_core::media::{is_image, load_image};
use editor_core::{Frame, MediaBackend};
use egui::TextureHandle;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

type Key = (PathBuf, i64);

pub struct Thumbs {
    tx: Sender<Key>,
    rx: Receiver<(Key, Option<Frame>)>,
    /// `None` while loading or when the file has no picture.
    map: HashMap<Key, Option<TextureHandle>>,
}

impl Thumbs {
    pub fn new(backend: Arc<dyn MediaBackend>, ctx: egui::Context) -> Self {
        let (tx, requests) = channel::<Key>();
        let (results, rx) = channel();
        std::thread::spawn(move || {
            while let Ok(key) = requests.recv() {
                let (path, tenths) = &key;
                let frame = if is_image(path) {
                    load_image(path, 160, 160).ok().map(|f| (*f).clone())
                } else {
                    backend
                        .open_video(path, *tenths as f64 / 10.0, 1.0, 160, 160)
                        .ok()
                        .and_then(|mut r| r.next_frame())
                };
                if results.send((key, frame)).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
        });
        Thumbs { tx, rx, map: HashMap::new() }
    }

    /// The thumbnail of `path` at `time` seconds, once it is ready.
    pub fn get(&mut self, ctx: &egui::Context, path: &Path, time: f64) -> Option<&TextureHandle> {
        for (key, frame) in self.rx.try_iter() {
            let texture = frame.map(|f| {
                let image = egui::ColorImage::from_rgba_unmultiplied([f.width as usize, f.height as usize], &f.data);
                ctx.load_texture("thumb", image, egui::TextureOptions::LINEAR)
            });
            self.map.insert(key, texture);
        }
        let key = (path.to_owned(), (time * 10.0).round() as i64);
        if !self.map.contains_key(&key) {
            self.map.insert(key.clone(), None);
            let _ = self.tx.send(key.clone());
        }
        self.map.get(&key)?.as_ref()
    }
}
