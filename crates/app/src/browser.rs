//! Gallery style picker for videos, photos and music.
//!
//! Media shows as a grid of thumbnails, music as a list. Tapping selects:
//! every selected item gets a numbered tick (the order it will be added in)
//! and a place in the tray at the bottom, where it can be removed again.
//! "Add" then adds them all at once. "Recent" gathers media from the usual
//! folders, newest first; the other chips browse folders.

use crate::lang::{t, tf};
use crate::thumbs::{self, Thumbs};
use crate::widgets::{Hint, self, chip, icon_button, primary_button, rounded_image, strong, Icon, ACCENT, DIM, ON_ACCENT, PANEL, RAISED, TEXT};
use crate::Shared;
use editor_core::animated::is_gif;
use editor_core::media::{is_audio, is_image, is_video};
use egui::{pos2, vec2, Align2, Color32, FontId, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy, PartialEq)]
pub enum Pick {
    /// Videos and photos for the main track.
    Media,
    /// Music (or a video, for its sound).
    Audio,
    /// Videos and photos for a layer above the main track.
    Overlay,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Folder,
    Video,
    Photo,
    Audio,
}

#[derive(Clone, Debug)]
struct Entry {
    path: PathBuf,
    name: String,
    kind: Kind,
    modified: SystemTime,
}

#[derive(Clone, Copy, PartialEq)]
enum Show {
    All,
    Videos,
    Photos,
}

#[derive(Clone, PartialEq)]
enum Source {
    Recent,
    Folder(PathBuf),
    /// The drives of a Windows PC.
    Drives,
}

pub struct Browser {
    pub pick: Pick,
    /// One file is wanted, to go in another's place: a tap picks it.
    pub single: bool,
    /// The sound that is being listened to.
    pub heard: Option<PathBuf>,
    source: Source,
    entries: Vec<Entry>,
    error: Option<String>,
    show: Show,
    /// Selected files, in the order they were selected.
    picked: Vec<PathBuf>,
    /// The "Recent" list being gathered in the background: partial lists,
    /// then the full one (`true`).
    scan: Option<Receiver<(Vec<Entry>, bool)>>,
}

pub enum BrowserEvent {
    None,
    Close,
    /// Add these, in this order.
    Add(Vec<PathBuf>),
    /// Play this sound (or stop it), so many seconds long.
    Hear(PathBuf, f64),
}

/// Most files the "Recent" view lists.
const RECENT_MAX: usize = 6000;
/// How deep "Recent" looks into folders.
const RECENT_DEPTH: usize = 6;

/// The last "Recent" lists (media, music), shown at once next time while a
/// fresh one is gathered.
fn recent_cache() -> &'static Mutex<[Option<Vec<Entry>>; 2]> {
    static CACHE: OnceLock<Mutex<[Option<Vec<Entry>>; 2]>> = OnceLock::new();
    CACHE.get_or_init(Mutex::default)
}

fn kind_of(path: &Path, pick: Pick) -> Option<Kind> {
    match pick {
        Pick::Media | Pick::Overlay if is_video(path) => Some(Kind::Video),
        Pick::Media | Pick::Overlay if is_image(path) => Some(Kind::Photo),
        Pick::Audio if is_audio(path) => Some(Kind::Audio),
        Pick::Audio if is_video(path) && !is_gif(path) => Some(Kind::Video),
        _ => None,
    }
}

/// Every wanted file under `roots`, newest first. Music only lists sound
/// files here; videos can still be picked for their sound from a folder.
/// `partial` sees what was found so far every now and then.
fn gather(roots: Vec<PathBuf>, pick: Pick, partial: &mut dyn FnMut(&[Entry])) -> Vec<Entry> {
    let mut found = Vec::new();
    let mut seen = HashSet::new();
    let mut stack: Vec<(PathBuf, usize)> = roots.into_iter().map(|r| (r, 0)).collect();
    'dirs: while let Some((dir, depth)) = stack.pop() {
        let Ok(read) = std::fs::read_dir(&dir) else { continue };
        for e in read.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let path = e.path();
            let Ok(file_type) = e.file_type() else { continue };
            if file_type.is_dir() {
                if depth < RECENT_DEPTH && name != "Android" {
                    stack.push((path, depth + 1));
                }
                continue;
            }
            let kind = match kind_of(&path, pick) {
                Some(Kind::Video) if pick == Pick::Audio => continue,
                Some(k) => k,
                None => continue,
            };
            if !seen.insert(path.clone()) {
                continue;
            }
            let modified = e.metadata().and_then(|m| m.modified()).unwrap_or(UNIX_EPOCH);
            found.push(Entry { path, name, kind, modified });
            if found.len() % 400 == 0 {
                found.sort_by_key(|e| std::cmp::Reverse(e.modified));
                partial(&found);
            }
            if found.len() >= RECENT_MAX {
                break 'dirs;
            }
        }
    }
    found.sort_by_key(|e| std::cmp::Reverse(e.modified));
    found
}

/// `m:ss` (or `h:mm:ss`).
fn short_time(t: f64) -> String {
    let s = t.max(0.0).round() as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

impl Browser {
    pub fn new(pick: Pick, shared: &Shared) -> Self {
        let mut b = Browser {
            pick,
            single: false,
            heard: None,
            source: Source::Recent,
            entries: Vec::new(),
            error: None,
            show: Show::All,
            picked: Vec::new(),
            scan: None,
        };
        b.open(Source::Recent, shared);
        b
    }

    fn audio(&self) -> bool {
        self.pick == Pick::Audio
    }

    fn open(&mut self, source: Source, shared: &Shared) {
        self.error = None;
        self.scan = None;
        match &source {
            Source::Recent => {
                let slot = self.audio() as usize;
                let cached = recent_cache().lock().unwrap()[slot].clone();
                // With nothing to show yet, show what is found as it comes.
                let progressive = cached.is_none();
                self.entries = cached.unwrap_or_default();
                let roots = if self.audio() { shared.dirs.audio_roots.clone() } else { shared.dirs.media_roots.clone() };
                let (tx, rx) = std::sync::mpsc::channel();
                let pick = self.pick;
                std::thread::spawn(move || {
                    let partial_tx = tx.clone();
                    let mut partial = |found: &[Entry]| {
                        if progressive {
                            let _ = partial_tx.send((found.to_vec(), false));
                        }
                    };
                    let list = gather(roots, pick, &mut partial);
                    recent_cache().lock().unwrap()[slot] = Some(list.clone());
                    let _ = tx.send((list, true));
                });
                self.scan = Some(rx);
            }
            Source::Folder(dir) => self.list(dir),
            Source::Drives => {
                #[cfg(windows)]
                let drives = crate::platform::drives();
                #[cfg(not(windows))]
                let drives: Vec<PathBuf> = Vec::new();
                self.entries = drives
                    .into_iter()
                    .map(|path| Entry { name: path.display().to_string().trim_end_matches('\\').to_owned(), path, kind: Kind::Folder, modified: UNIX_EPOCH })
                    .collect();
            }
        }
        self.source = source;
    }

    /// Lists a folder: sub-folders by name, then files newest first.
    fn list(&mut self, dir: &Path) {
        self.entries.clear();
        let read = match std::fs::read_dir(dir) {
            Ok(r) => r,
            Err(e) => {
                self.error = Some(if e.kind() == std::io::ErrorKind::PermissionDenied {
                    "No access to this folder. Allow access to photos, videos and music for this app in the phone's settings.".into()
                } else {
                    tf!("Can't open this folder: {e}", e = e)
                });
                return;
            }
        };
        let mut items = Vec::new();
        for e in read.flatten() {
            let path = e.path();
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let Ok(meta) = std::fs::metadata(&path) else { continue };
            let kind = if meta.is_dir() { Some(Kind::Folder) } else { kind_of(&path, self.pick) };
            if let Some(kind) = kind {
                items.push(Entry { path, name, kind, modified: meta.modified().unwrap_or(UNIX_EPOCH) });
            }
        }
        items.sort_by(|a, b| {
            let (fa, fb) = (a.kind == Kind::Folder, b.kind == Kind::Folder);
            fb.cmp(&fa).then_with(|| if fa { a.name.to_lowercase().cmp(&b.name.to_lowercase()) } else { b.modified.cmp(&a.modified) })
        });
        self.entries = items;
    }

    fn toggle(&mut self, path: &Path) {
        match self.picked.iter().position(|p| p == path) {
            Some(i) => {
                self.picked.remove(i);
            }
            None => self.picked.push(path.to_owned()),
        }
    }

    fn visible(&self) -> Vec<&Entry> {
        self.entries
            .iter()
            .filter(|e| match (self.show, e.kind) {
                (_, Kind::Folder) | (Show::All, _) => true,
                (Show::Videos, k) => k == Kind::Video,
                (Show::Photos, k) => k == Kind::Photo,
            })
            .collect()
    }

    pub fn ui(&mut self, ui: &mut Ui, shared: &Shared, thumbs: &mut Thumbs) -> BrowserEvent {
        let ctx = ui.ctx().clone();
        let touch = widgets::touch(&ctx);
        let mut event = BrowserEvent::None;
        let mut go: Option<Source> = None;
        if let Some(rx) = &self.scan {
            let mut finished = false;
            while let Ok((list, done)) = rx.try_recv() {
                self.entries = list;
                finished |= done;
            }
            if finished {
                self.scan = None;
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(150));
            }
        }

        ui.horizontal(|ui| {
            if icon_button(ui, Icon::Close, widgets::hit(ui)).clicked() {
                event = BrowserEvent::Close;
            }
            let pictures = self.pick != Pick::Audio;
            let title = match self.pick {
                _ if self.single => "Replace with",
                Pick::Audio => "Add music or sounds",
                Pick::Overlay if touch => "Add an overlay",
                _ => "Add videos and photos",
            };
            ui.heading(t(title));
            // Phones have a button of its own for each.
            if pictures && !self.single && !touch {
                // Where the pictures go: into the main track, or on a layer
                // above it (picture in picture, logos, stickers).
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if chip(ui, self.pick == Pick::Overlay, "New layer").hint("On a layer above the main track, at the playhead").clicked() {
                        self.pick = Pick::Overlay;
                    }
                    if chip(ui, self.pick == Pick::Media, "Main track").hint("Into the main track, after the clip at the playhead").clicked() {
                        self.pick = Pick::Media;
                    }
                });
            }
        });

        // Where to look: a row to swipe on phones, all of them in view on
        // computers.
        let mut sources = |ui: &mut Ui| {
            if widgets::chip(ui, self.source == Source::Recent, "Recent").clicked() {
                go = Some(Source::Recent);
            }
            for (name, path) in &shared.dirs.roots {
                let here = matches!(&self.source, Source::Folder(d) if d == path);
                if widgets::chip(ui, here, name).clicked() {
                    go = Some(Source::Folder(path.clone()));
                }
            }
            // Other drives (memory cards, a second disk) on Windows.
            if cfg!(windows) && widgets::chip(ui, self.source == Source::Drives, "This PC").clicked() {
                go = Some(Source::Drives);
            }
        };
        if touch {
            widgets::swipe_row(ui, "sources", widgets::BG, &mut sources);
        } else {
            ui.horizontal_wrapped(&mut sources);
        }

        // Sounds from everywhere have nothing to choose here.
        let choices = !self.audio() || self.source != Source::Recent;
        let show = |ui: &mut Ui| {
            if !self.audio() {
                const SHOW: [(Show, &str); 3] = [(Show::All, "All"), (Show::Videos, "Videos"), (Show::Photos, "Photos")];
                let open = SHOW.iter().position(|(s, _)| *s == self.show).unwrap_or(0);
                ui.scope(|ui| {
                    ui.set_max_width(200.0);
                    if let Some(i) = widgets::tabs(ui, "show", widgets::BG, &SHOW.map(|(_, name)| name), open) {
                        self.show = SHOW[i].0;
                    }
                });
            }
            if let Source::Folder(dir) = &self.source {
                let is_root = shared.dirs.roots.iter().any(|(_, r)| r == dir);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if let Some(parent) = dir.parent().filter(|_| !is_root) {
                        if ui.button(t("Up")).clicked() {
                            go = Some(Source::Folder(parent.to_owned()));
                        }
                    }
                    let name = dir.file_name().map_or_else(|| dir.display().to_string(), |n| n.to_string_lossy().into_owned());
                    ui.add(egui::Label::new(egui::RichText::new(name).color(DIM).small()).truncate());
                });
            }
        };
        if choices {
            ui.horizontal(show);
            ui.add_space(2.0);
        }

        let tray_h = if self.single {
            0.0
        } else if self.picked.is_empty() { 56.0 } else { 78.0 };
        let list_h = (ui.available_height() - tray_h - 8.0).max(60.0);
        let visible = self.visible().into_iter().cloned().collect::<Vec<_>>();
        if let Some(e) = &self.error {
            ui.add_space(16.0);
            ui.colored_label(widgets::DANGER, t(e));
        } else if visible.is_empty() {
            ui.add_space(32.0);
            ui.vertical_centered(|ui| {
                if self.scan.is_some() {
                    ui.spinner();
                    ui.colored_label(DIM, t(if self.audio() { "Looking for music…" } else { "Looking for videos and photos…" }));
                } else if self.source == Source::Recent {
                    ui.colored_label(DIM, t(if self.audio() { "No music found." } else { "No videos or photos found." }));
                    ui.add_space(4.0);
                    let hint = if cfg!(target_os = "android") {
                        "If you have some, allow this app to access them in your phone's settings, or open a folder above."
                    } else {
                        "Recent looks in your Videos, Pictures, Downloads and Desktop folders. Open another folder above, or drop files onto the window."
                    };
                    ui.label(egui::RichText::new(t(hint)).color(DIM).small());
                } else {
                    ui.colored_label(DIM, t("Nothing to add here. Try another folder above."));
                }
            });
        }
        let used = if visible.is_empty() { 0.0 } else { list_h };
        if !visible.is_empty() {
            let clicked = if self.audio() { self.rows(ui, &ctx, thumbs, &visible, list_h, &mut event) } else { self.grid(ui, &ctx, thumbs, &visible, list_h) };
            if let Some(e) = clicked {
                if e.kind == Kind::Folder {
                    go = Some(Source::Folder(e.path.clone()));
                } else if self.single {
                    return BrowserEvent::Add(vec![e.path]);
                } else {
                    self.toggle(&e.path);
                }
            }
        }
        // Keep the tray at the bottom.
        let gap = (ui.available_height() - tray_h).max(0.0);
        if used == 0.0 {
            ui.add_space(gap);
        }
        if self.single {
            // Nothing to gather: the tap was all.
        } else if let Some(e) = self.tray(ui, &ctx, thumbs, tray_h) {
            event = e;
        }

        if let Some(source) = go {
            self.open(source, shared);
        }
        event
    }

    /// The thumbnail grid. Returns the entry tapped, if any.
    fn grid(&mut self, ui: &mut Ui, ctx: &egui::Context, thumbs: &mut Thumbs, entries: &[Entry], height: f32) -> Option<Entry> {
        let gap = 4.0;
        let width = ui.available_width();
        let cols = (((width + gap) / (104.0 + gap)).floor() as usize).clamp(3, 8);
        let tile = (width - gap * (cols - 1) as f32) / cols as f32;
        let rows = entries.len().div_ceil(cols);
        let mut tapped = None;
        ui.spacing_mut().item_spacing = vec2(gap, gap);
        widgets::scroll_down(ui).id_salt(("grid", self.pick == Pick::Audio)).max_height(height).auto_shrink(false).show_rows(
            ui,
            tile,
            rows,
            |ui, range| {
                for row in range {
                    ui.horizontal(|ui| {
                        for e in entries.iter().skip(row * cols).take(cols) {
                            let (rect, resp) = ui.allocate_exact_size(Vec2::splat(tile), Sense::click());
                            if ui.is_rect_visible(rect) {
                                self.paint_tile(ui, ctx, thumbs, e, rect, resp.hovered());
                            }
                            if resp.clicked() {
                                tapped = Some(e.clone());
                            }
                        }
                    });
                }
            },
        );
        tapped
    }

    fn paint_tile(&self, ui: &Ui, ctx: &egui::Context, thumbs: &mut Thumbs, e: &Entry, rect: Rect, hovered: bool) {
        let painter = ui.painter().with_clip_rect(ui.clip_rect());
        painter.rect_filled(rect, 6, if hovered { RAISED.gamma_multiply(1.3) } else { RAISED });
        match e.kind {
            Kind::Folder => {
                Icon::Folder.paint(&painter, rect.center() - vec2(0.0, 12.0), ACCENT.gamma_multiply(0.85));
                let text = painter.layout(e.name.clone(), FontId::proportional(12.0), TEXT, rect.width() - 10.0);
                let clip = painter.with_clip_rect(rect.shrink(4.0));
                clip.galley(pos2(rect.center().x - text.size().x / 2.0, rect.center().y + 8.0), text, TEXT);
                return;
            }
            Kind::Audio => Icon::Music.paint(&painter, rect.center(), TEXT),
            Kind::Video | Kind::Photo => {
                if let Some(tex) = thumbs.get(ctx, &e.path, 0.0, thumbs::LARGE) {
                    rounded_image(&painter, tex, rect, 6);
                } else if thumbs.failed(&e.path, 0.0, thumbs::LARGE) {
                    painter.text(rect.center(), Align2::CENTER_CENTER, t("Can't read"), FontId::proportional(11.0), DIM);
                }
            }
        }
        if e.kind == Kind::Video {
            // Length in the corner, readable on any picture.
            let band = Rect::from_min_max(pos2(rect.left(), rect.bottom() - 22.0), rect.max);
            painter.rect_filled(band, egui::CornerRadius { sw: 6, se: 6, nw: 0, ne: 0 }, Color32::from_black_alpha(110));
            Icon::Play.paint(&painter, band.left_center() + vec2(10.0, 0.0), Color32::WHITE.gamma_multiply(0.9));
            if let Some(d) = thumbs.duration(&e.path) {
                painter.text(band.right_center() - vec2(6.0, 0.0), Align2::RIGHT_CENTER, short_time(d), FontId::proportional(11.5), Color32::WHITE);
            }
        }
        let badge = pos2(rect.right() - 15.0, rect.top() + 15.0);
        match self.picked.iter().position(|p| *p == e.path) {
            Some(i) => {
                painter.rect_filled(rect, 6, Color32::from_black_alpha(80));
                painter.rect_stroke(rect, 6, Stroke::new(3.0, ACCENT), StrokeKind::Inside);
                painter.circle_filled(badge, 12.0, ACCENT);
                painter.circle_stroke(badge, 12.0, Stroke::new(1.5, Color32::WHITE));
                painter.text(badge, Align2::CENTER_CENTER, (i + 1).to_string(), strong(13.0), ON_ACCENT);
            }
            None => {
                painter.circle_filled(badge, 11.0, Color32::from_black_alpha(70));
                painter.circle_stroke(badge, 11.0, Stroke::new(1.5, Color32::WHITE));
            }
        }
    }

    /// Music as a list. Returns the entry tapped, if any.
    fn rows(&mut self, ui: &mut Ui, ctx: &egui::Context, thumbs: &mut Thumbs, entries: &[Entry], height: f32, event: &mut BrowserEvent) -> Option<Entry> {
        let row_h = 58.0;
        let mut tapped = None;
        widgets::scroll_down(ui).id_salt("rows").max_height(height).auto_shrink(false).show_rows(ui, row_h, entries.len(), |ui, range| {
            for e in &entries[range] {
                let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), row_h), Sense::click());
                let painter = ui.painter();
                let picked = self.picked.iter().position(|p| *p == e.path);
                if resp.hovered() || picked.is_some() {
                    painter.rect_filled(rect, 8, PANEL);
                }
                let icon = egui::Rect::from_min_size(rect.min + vec2(4.0, 5.0), Vec2::splat(row_h - 10.0));
                painter.rect_filled(icon, 8, RAISED);
                let heard = self.heard.as_deref() == Some(e.path.as_path());
                let glyph = match e.kind {
                    Kind::Folder => Icon::Folder,
                    Kind::Video => Icon::Open,
                    _ if heard => Icon::Pause,
                    _ => Icon::Play,
                };
                glyph.paint(painter, icon.center(), if heard || e.kind == Kind::Folder { ACCENT } else { TEXT });
                let clip = painter.with_clip_rect(rect.shrink2(vec2(8.0, 0.0)));
                let text_x = icon.right() + 12.0;
                clip.text(pos2(text_x, rect.center().y - 8.0), Align2::LEFT_CENTER, &e.name, FontId::proportional(15.0), TEXT);
                if e.kind != Kind::Folder {
                    // Asking for a picture also reads the length.
                    let _ = thumbs.get(ctx, &e.path, 0.0, thumbs::SMALL);
                    let info = thumbs.duration(&e.path).map_or_else(String::new, short_time);
                    clip.text(pos2(text_x, rect.center().y + 11.0), Align2::LEFT_CENTER, info, FontId::proportional(12.0), DIM);
                    let badge = pos2(rect.right() - 22.0, rect.center().y);
                    match picked {
                        Some(i) => {
                            painter.circle_filled(badge, 12.0, ACCENT);
                            painter.text(badge, Align2::CENTER_CENTER, (i + 1).to_string(), strong(13.0), ON_ACCENT);
                        }
                        None => {
                            painter.circle_stroke(badge, 11.0, Stroke::new(1.5, DIM));
                        }
                    }
                }
                if resp.clicked() {
                    // The picture on the left plays it, the rest selects it.
                    let on_icon = resp.interact_pointer_pos().is_some_and(|p| p.x < icon.right() + 4.0);
                    match (e.kind, thumbs.duration(&e.path)) {
                        (Kind::Audio, Some(d)) if on_icon => *event = BrowserEvent::Hear(e.path.clone(), d),
                        _ => tapped = Some(e.clone()),
                    }
                }
            }
        });
        tapped
    }

    /// The bottom tray: what is selected, in order, and the Add button.
    fn tray(&mut self, ui: &mut Ui, ctx: &egui::Context, thumbs: &mut Thumbs, height: f32) -> Option<BrowserEvent> {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
        ui.painter().rect_filled(rect, 14, PANEL);
        let n = self.picked.len();
        let add = Rect::from_center_size(pos2(rect.right() - 60.0, rect.center().y), vec2(96.0, widgets::hit(ui)));
        let label = if n > 0 { tf!("Add ({n})", n = n) } else { "Add".to_owned() };
        let resp = ui
            .scope_builder(egui::UiBuilder::new().max_rect(add).layout(egui::Layout::right_to_left(egui::Align::Center)), |ui| {
                ui.add_enabled_ui(n > 0, |ui| primary_button(ui, &label)).inner
            })
            .inner;
        if resp.clicked() && n > 0 {
            return Some(BrowserEvent::Add(self.picked.clone()));
        }
        let strip = Rect::from_min_max(rect.min + vec2(12.0, 0.0), pos2(add.left() - 8.0, rect.bottom()));
        if n == 0 {
            let hint = match self.pick {
                Pick::Audio => "Tap sounds to select them",
                _ => "Tap to select · they're added in the order you pick",
            };
            let p = ui.painter().with_clip_rect(strip);
            let galley = p.layout(t(hint).to_owned(), FontId::proportional(13.0), DIM, strip.width());
            p.galley(pos2(strip.left(), strip.center().y - galley.size().y / 2.0), galley, DIM);
            return None;
        }
        // Small pictures of what is selected; tap one to unselect it.
        let mut remove = None;
        ui.scope_builder(egui::UiBuilder::new().max_rect(strip).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| {
            widgets::scroll_across(ui).id_salt("tray").stick_to_right(true).show(ui, |ui| {
                ui.horizontal(|ui| {
                    for (i, path) in self.picked.iter().enumerate() {
                        let (r, resp) = ui.allocate_exact_size(Vec2::splat(52.0), Sense::click());
                        let painter = ui.painter().with_clip_rect(ui.clip_rect());
                        painter.rect_filled(r, 6, RAISED);
                        if is_audio(path) {
                            Icon::Music.paint(&painter, r.center(), TEXT);
                        } else if let Some(tex) = thumbs.get(ctx, path, 0.0, thumbs::LARGE) {
                            rounded_image(&painter, tex, r, 6);
                        }
                        painter.text(r.left_top() + vec2(5.0, 3.0), Align2::LEFT_TOP, (i + 1).to_string(), FontId::proportional(12.0), Color32::WHITE);
                        let x = pos2(r.right() - 9.0, r.top() + 9.0);
                        painter.circle_filled(x, 8.0, Color32::from_black_alpha(190));
                        painter.line_segment([x + vec2(-3.0, -3.0), x + vec2(3.0, 3.0)], Stroke::new(1.5, Color32::WHITE));
                        painter.line_segment([x + vec2(3.0, -3.0), x + vec2(-3.0, 3.0)], Stroke::new(1.5, Color32::WHITE));
                        if resp.clicked() {
                            remove = Some(i);
                        }
                    }
                });
            });
        });
        if let Some(i) = remove {
            self.picked.remove(i);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_lists_media_newest_first_and_skips_hidden() {
        let dir = std::env::temp_dir().join(format!("recent-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Camera/Deep")).unwrap();
        std::fs::create_dir_all(dir.join(".thumbnails")).unwrap();
        std::fs::create_dir_all(dir.join("Android/data")).unwrap();
        for (i, name) in ["Camera/a.mp4", "Camera/Deep/b.jpg", "c.png", ".thumbnails/d.jpg", "Android/data/e.mp4", "notes.txt", "song.mp3"]
            .into_iter()
            .enumerate()
        {
            let path = dir.join(name);
            std::fs::write(&path, b"x").unwrap();
            let t = UNIX_EPOCH + std::time::Duration::from_secs(1_000_000 + i as u64 * 100);
            std::fs::File::options().write(true).open(&path).unwrap().set_modified(t).unwrap();
        }
        let names: Vec<String> = gather(vec![dir.clone()], Pick::Media, &mut |_| {}).into_iter().map(|e| e.name).collect();
        assert_eq!(names, vec!["c.png", "b.jpg", "a.mp4"]);
        let music: Vec<String> = gather(vec![dir.clone()], Pick::Audio, &mut |_| {}).into_iter().map(|e| e.name).collect();
        assert_eq!(music, vec!["song.mp3"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn durations_read_like_a_gallery() {
        assert_eq!(short_time(0.4), "0:00");
        assert_eq!(short_time(12.6), "0:13");
        assert_eq!(short_time(65.0), "1:05");
        assert_eq!(short_time(3725.0), "1:02:05");
    }
}
