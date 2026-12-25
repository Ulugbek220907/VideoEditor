//! Filters in the app: looks people save to use again (in any project), and
//! small previews of every filter on the selected clip.

use crate::lang::tf;
use editor_core::look::graded;
use editor_core::media::{is_image, load_thumbnail};
use editor_core::{Adjust, Filter, Frame, MediaBackend};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

/// A filter at a strength plus colour adjustments, saved under a name.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct SavedLook {
    pub name: String,
    pub filter: Filter,
    pub strength: f32,
    pub adjust: Adjust,
}

/// The saved looks, kept in a file of the app's own.
pub struct Looks {
    path: PathBuf,
    pub items: Vec<SavedLook>,
}

impl Looks {
    pub fn load(path: PathBuf) -> Self {
        let items = std::fs::read_to_string(&path).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        Looks { path, items }
    }

    fn save(&self) {
        let json = serde_json::to_string_pretty(&self.items).expect("looks serialize");
        if let Err(e) = std::fs::write(&self.path, json) {
            log::error!("saving {}: {e}", self.path.display());
        }
    }

    /// A name not used yet: "My look 1", "My look 2", ...
    pub fn next_name(&self) -> String {
        (1..).map(|n| tf!("My look {n}", n = n)).find(|n| !self.items.iter().any(|l| &l.name == n)).unwrap_or_default()
    }

    pub fn add(&mut self, look: SavedLook) {
        // Saving under an existing name replaces that look.
        self.items.retain(|l| l.name != look.name);
        self.items.push(look);
        self.save();
    }

    pub fn remove(&mut self, index: usize) {
        if index < self.items.len() {
            self.items.remove(index);
            self.save();
        }
    }
}

/// What a preview shows: a built-in filter or a saved look.
#[derive(Clone, PartialEq, Debug)]
pub enum Swatch {
    Filter(Filter),
    Saved(SavedLook),
}

type Job = (PathBuf, i64, Vec<(Swatch, Frame)>);

/// Small pictures of the selected clip under every filter and saved look,
/// made in the background whenever the clip, the moment or the saved looks
/// change.
pub struct Previews {
    key: Option<(PathBuf, i64, usize)>,
    rx: Option<Receiver<Job>>,
    pub tiles: Vec<(Swatch, egui::TextureHandle)>,
}

impl Previews {
    pub fn new() -> Self {
        Previews { key: None, rx: None, tiles: Vec::new() }
    }

    /// Asks for previews of `path` around source time `time`.
    pub fn want(&mut self, ctx: &egui::Context, backend: &Arc<dyn MediaBackend>, path: &Path, time: f64, saved: &[SavedLook]) {
        if let Some(rx) = &self.rx {
            if let Ok((p, ms, frames)) = rx.try_recv() {
                self.tiles = frames
                    .into_iter()
                    .map(|(s, f)| {
                        let image = egui::ColorImage::from_rgba_unmultiplied([f.width as usize, f.height as usize], &f.data);
                        (s, ctx.load_texture(format!("look-{}-{ms}", p.display()), image, egui::TextureOptions::LINEAR))
                    })
                    .collect();
                self.rx = None;
            }
        }
        // Half a second apart is close enough for a preview.
        let ms = (time * 2.0).round() as i64 * 500;
        let key = (path.to_owned(), ms, saved.len());
        if self.key.as_ref() == Some(&key) {
            return;
        }
        self.key = Some(key);
        let (tx, rx) = channel();
        self.rx = Some(rx);
        let (backend, path, saved, ctx) = (backend.clone(), path.to_owned(), saved.to_vec(), ctx.clone());
        std::thread::spawn(move || {
            let frame = if is_image(&path) { load_thumbnail(&path, 120).ok() } else { backend.thumbnail(&path, ms as f64 / 1000.0, 120, 120).ok() };
            let Some(frame) = frame else { return };
            let mut out: Vec<(Swatch, Frame)> =
                Filter::ALL.iter().map(|f| (Swatch::Filter(*f), graded(&frame, *f, 1.0, &Adjust::default()))).collect();
            out.extend(saved.into_iter().map(|l| {
                let g = graded(&frame, l.filter, l.strength, &l.adjust);
                (Swatch::Saved(l), g)
            }));
            let _ = tx.send((path, ms, out));
            ctx.request_repaint();
        });
    }

    pub fn tile(&self, swatch: &Swatch) -> Option<&egui::TextureHandle> {
        self.tiles.iter().find(|(s, _)| s == swatch).map(|(_, t)| t)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_looks_persist() {
        let path = std::env::temp_dir().join(format!("looks-{}.json", std::process::id()));
        let mut looks = Looks::load(path.clone());
        assert!(looks.items.is_empty());
        assert_eq!(looks.next_name(), "My look 1");
        let warm = SavedLook { name: looks.next_name(), filter: Filter::Golden, strength: 0.6, adjust: Adjust { contrast: 0.2, ..Adjust::default() } };
        looks.add(warm.clone());
        assert_eq!(looks.next_name(), "My look 2");
        // Same name: replaced, not doubled.
        looks.add(SavedLook { strength: 0.8, ..warm.clone() });
        let again = Looks::load(path.clone());
        assert_eq!(again.items.len(), 1);
        assert_eq!(again.items[0].strength, 0.8);
        let mut again = again;
        again.remove(0);
        assert!(Looks::load(path.clone()).items.is_empty());
        std::fs::remove_file(path).unwrap();
    }
}
