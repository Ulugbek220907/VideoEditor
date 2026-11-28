//! The media library on the left of the desktop layout: the project's
//! videos, photos and sounds, ready-made texts, shapes and filters. Items
//! drag onto the timeline, or go in at the playhead with a click on "+".

use super::sheets::{paint_shape_icon, TextStyle};
use super::{Editor, Selection, Sheet};
use crate::browser::Pick;
use crate::thumbs;
use crate::widgets::{self, fmt_time, Icon, ACCENT, DIM, PANEL, RAISED, TEXT};
use crate::Shared;
use editor_core::media::{is_audio, is_image, is_video};
use editor_core::ShapeKind;
use egui::{pos2, vec2, Align2, Color32, FontId, Rect, Sense, Stroke, StrokeKind, Ui};
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Tab {
    Media,
    Audio,
    Text,
    Shapes,
    Filters,
}

impl Tab {
    const ALL: [Tab; 5] = [Tab::Media, Tab::Audio, Tab::Text, Tab::Shapes, Tab::Filters];

    fn label(self) -> &'static str {
        match self {
            Tab::Media => "Media",
            Tab::Audio => "Audio",
            Tab::Text => "Text",
            Tab::Shapes => "Shapes",
            Tab::Filters => "Filters",
        }
    }

    fn icon(self) -> Icon {
        match self {
            Tab::Media => Icon::Film,
            Tab::Audio => Icon::Music,
            Tab::Text => Icon::Text,
            Tab::Shapes => Icon::Shape,
            Tab::Filters => Icon::Filter,
        }
    }
}

/// Something dragged from the library onto the timeline.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum LibraryDrag {
    File(PathBuf),
    Shape(ShapeKind),
    Text(TextStyle),
    /// A filter (or a saved look: filter, strength and adjustments).
    Filter(editor_core::Filter, f32, Option<editor_core::Adjust>),
}

/// Where on the timeline a library item was dropped.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum LibraryDrop {
    /// Into the main track before clip `n`.
    Main(usize),
    /// Onto a layer (`None`: a new layer on top) at a time.
    Layer(Option<u32>, f64),
    /// Onto the sound rows at a time.
    Audio(f64),
    /// Onto the text and shape rows at a time.
    Graphics(f64),
    /// A filter onto this clip (main track or layer).
    OnClip(u64),
    /// A filter onto the timeline at a time: a filter item of its own.
    FilterRow(f64),
}

/// Width of the library panel for `width` points of room.
pub(crate) fn library_width(width: f32) -> f32 {
    (width * 0.24).clamp(250.0, 330.0)
}

impl Editor {
    pub(crate) fn library_ui(&mut self, ui: &mut Ui, shared: &Shared) {
        // Tabs along the top, as icons with names.
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let w = (ui.available_width() - 8.0) / Tab::ALL.len() as f32;
            for tab in Tab::ALL {
                let (rect, resp) = ui.allocate_exact_size(vec2(w, 46.0), Sense::click());
                let on = self.library_tab == tab;
                if on || resp.hovered() {
                    ui.painter().rect_filled(rect, 8, if on { ACCENT.gamma_multiply(0.18) } else { RAISED });
                }
                let color = if on { ACCENT } else { TEXT };
                tab.icon().paint(ui.painter(), rect.center_top() + vec2(0.0, 16.0), color);
                ui.painter().text(rect.center_bottom() - vec2(0.0, 4.0), Align2::CENTER_BOTTOM, tab.label(), FontId::proportional(10.5), color);
                if resp.clicked() {
                    self.library_tab = tab;
                }
            }
        });
        ui.separator();
        egui::ScrollArea::vertical().id_salt("library").auto_shrink(false).show(ui, |ui| match self.library_tab {
            Tab::Media => self.media_tab(ui, shared),
            Tab::Audio => self.audio_tab(ui, shared),
            Tab::Text => self.text_tab(ui),
            Tab::Shapes => self.shapes_tab(ui),
            Tab::Filters => self.filters_tab(ui),
        });
    }

    /// Asks the system's file dialog for media to bring into the library
    /// (the in-app picker where there is none).
    pub(crate) fn import(&mut self, ctx: &egui::Context, shared: &Shared, sound: bool) {
        #[cfg(not(target_os = "android"))]
        {
            let _ = shared;
            let media = ["mp4", "mov", "m4v", "mkv", "webm", "avi", "3gp", "jpg", "jpeg", "png", "webp"];
            let audio = ["mp3", "m4a", "aac", "wav", "ogg", "flac", "opus"];
            let dialog = rfd::FileDialog::new().set_title(if sound { "Import sounds" } else { "Import videos, photos and sounds" });
            let dialog = if sound {
                dialog.add_filter("Sounds", &audio)
            } else {
                let all: Vec<&str> = media.iter().chain(audio.iter()).copied().collect();
                dialog.add_filter("Videos, photos and sounds", &all).add_filter("Videos and photos", &media).add_filter("Sounds", &audio)
            };
            let Some(files) = dialog.pick_files() else { return };
            let n = files.len();
            for f in files {
                self.project.library_add(f);
            }
            self.library_tab = if sound { Tab::Audio } else { Tab::Media };
            self.say(ctx, format!("Imported {n} file{} · drag onto the timeline, or press +", if n == 1 { "" } else { "s" }));
        }
        #[cfg(target_os = "android")]
        {
            let _ = ctx;
            self.open_browser(if sound { Pick::Audio } else { Pick::Media }, shared);
        }
    }

    fn media_tab(&mut self, ui: &mut Ui, shared: &Shared) {
        let ctx = ui.ctx().clone();
        ui.horizontal(|ui| {
            if widgets::primary_button(ui, "Import…").on_hover_text("Bring videos and photos from your computer (Ctrl+I)").clicked() {
                self.import(&ctx, shared, false);
            }
            if ui.button("Browse…").on_hover_text("The built-in picker with your recent videos and photos").clicked() {
                self.open_browser(Pick::Media, shared);
            }
        });
        let files: Vec<PathBuf> = self.project.library.iter().filter(|p| is_video(p) || is_image(p)).cloned().collect();
        if files.is_empty() {
            ui.add_space(12.0);
            ui.label(egui::RichText::new("Import videos and photos, or drop them on the window. They wait here until you drag them onto the timeline.").color(DIM).size(12.5));
            return;
        }
        ui.add_space(4.0);
        let gap = 6.0;
        let cols = ((ui.available_width() + gap) / (110.0 + gap)).floor().max(2.0);
        let w = (ui.available_width() - gap * (cols - 1.0)) / cols;
        let mut action: Option<(PathBuf, Pick)> = None;
        let mut remove = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(gap, gap);
            for path in &files {
                let (rect, resp) = ui.allocate_exact_size(vec2(w, w * 0.62 + 18.0), Sense::click_and_drag());
                let pic = Rect::from_min_size(rect.min, vec2(w, w * 0.62));
                let used = self.project.media_paths().contains(path);
                ui.painter().rect_filled(pic, 6, RAISED);
                let at = if is_video(path) { 0.5 } else { 0.0 };
                if let Some(tex) = self.thumbs.get(&ctx, path, at, thumbs::SMALL) {
                    widgets::rounded_image(ui.painter(), tex, pic, 6);
                }
                if let Some(d) = self.thumbs.duration(path).filter(|_| is_video(path)) {
                    let label = fmt_time(d);
                    let galley = ui.painter().layout_no_wrap(label, FontId::proportional(10.0), Color32::WHITE);
                    let badge = Rect::from_min_size(pic.right_bottom() - galley.size() - vec2(8.0, 6.0), galley.size() + vec2(6.0, 2.0));
                    ui.painter().rect_filled(badge, 4, Color32::from_black_alpha(170));
                    ui.painter().galley(badge.min + vec2(3.0, 1.0), galley, Color32::WHITE);
                }
                if used {
                    // A tick for media already on the timeline.
                    let c = pic.left_top() + vec2(11.0, 11.0);
                    ui.painter().circle_filled(c, 8.0, ACCENT);
                    Icon::Check.paint(&ui.painter().with_clip_rect(Rect::from_center_size(c, vec2(16.0, 16.0))), c, Color32::BLACK);
                }
                let name = crate::timeline::file_name(path);
                let clip = ui.painter().with_clip_rect(Rect::from_min_max(pos2(rect.left(), pic.bottom()), rect.max));
                clip.text(pos2(rect.left() + 2.0, pic.bottom() + 3.0), Align2::LEFT_TOP, &name, FontId::proportional(11.0), TEXT);
                let hovered = resp.hovered();
                if hovered {
                    ui.painter().rect_stroke(pic, 6, Stroke::new(1.5, ACCENT), StrokeKind::Inside);
                    // "+" adds it at the playhead.
                    let plus = Rect::from_center_size(pic.right_top() + vec2(-14.0, 14.0), vec2(22.0, 22.0));
                    ui.painter().circle_filled(plus.center(), 11.0, ACCENT);
                    Icon::Plus.paint(&ui.painter().with_clip_rect(plus), plus.center(), Color32::BLACK);
                    let over_plus = ui.input(|i| i.pointer.hover_pos()).is_some_and(|p| plus.contains(p));
                    if resp.clicked() && over_plus {
                        action = Some((path.clone(), Pick::Media));
                    }
                }
                if resp.double_clicked() {
                    action = Some((path.clone(), Pick::Media));
                }
                resp.dnd_set_drag_payload(LibraryDrag::File(path.clone()));
                if resp.dragged() {
                    drag_preview(&ctx, &name);
                }
                let resp = resp.on_hover_text("Drag onto the timeline · double click or + adds it at the playhead");
                resp.context_menu(|ui| {
                    if ui.button("Add to the main track").clicked() {
                        action = Some((path.clone(), Pick::Media));
                        ui.close();
                    }
                    if ui.button("Add on a layer").clicked() {
                        action = Some((path.clone(), Pick::Overlay));
                        ui.close();
                    }
                    if is_video(path) && ui.button("Add its sound only").clicked() {
                        action = Some((path.clone(), Pick::Audio));
                        ui.close();
                    }
                    ui.separator();
                    if ui.button("Remove from the library").clicked() {
                        remove = Some(path.clone());
                        ui.close();
                    }
                });
            }
        });
        if let Some((path, pick)) = action {
            self.add_library_item(&ctx, path, pick);
        }
        if let Some(path) = remove {
            self.project.library.retain(|p| *p != path);
        }
    }

    /// Adds a library file at the playhead.
    fn add_library_item(&mut self, ctx: &egui::Context, path: PathBuf, pick: Pick) {
        self.playing = false;
        if pick == Pick::Media {
            self.insert_at = self.project.clip_at(self.time).map(|i| i + 1);
        }
        self.add_picked(ctx, vec![path], pick);
    }

    fn audio_tab(&mut self, ui: &mut Ui, shared: &Shared) {
        let ctx = ui.ctx().clone();
        ui.horizontal(|ui| {
            if widgets::primary_button(ui, "Import…").on_hover_text("Bring music and sounds from your computer").clicked() {
                self.import(&ctx, shared, true);
            }
            if ui.button("Browse…").clicked() {
                self.open_browser(Pick::Audio, shared);
            }
        });
        let files: Vec<PathBuf> = self.project.library.iter().filter(|p| is_audio(p)).cloned().collect();
        let videos: Vec<PathBuf> = self.project.library.iter().filter(|p| is_video(p)).cloned().collect();
        if files.is_empty() && videos.is_empty() {
            ui.add_space(12.0);
            ui.label(egui::RichText::new("Import music and sounds. Drag them onto the audio rows of the timeline.").color(DIM).size(12.5));
            return;
        }
        let mut add = None;
        let mut remove = None;
        let mut row = |ui: &mut Ui, path: &PathBuf, video: bool, waveforms: &mut crate::waveform::Waveforms| {
            let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::click_and_drag());
            ui.painter().rect_filled(rect, 6, if resp.hovered() { RAISED } else { PANEL.gamma_multiply(1.4) });
            let icon = rect.left_center() + vec2(18.0, 0.0);
            (if video { Icon::Extract } else { Icon::Music }).paint(ui.painter(), icon, crate::timeline::AUDIO_COLOR);
            let name = crate::timeline::file_name(path);
            let text = Rect::from_min_max(rect.min + vec2(36.0, 0.0), rect.max - vec2(34.0, 0.0));
            let clip = ui.painter().with_clip_rect(text);
            clip.text(text.left_center() - vec2(0.0, 7.0), Align2::LEFT_CENTER, &name, FontId::proportional(12.0), TEXT);
            // A strip of its waveform under the name.
            if let Some(peaks) = waveforms.get(path) {
                let len = peaks.bins.len() as f64 / crate::waveform::BINS_PER_SECOND;
                let strip = Rect::from_min_max(pos2(text.left(), text.center().y + 3.0), pos2(text.right(), text.bottom() - 5.0));
                crate::waveform::paint(&clip, strip, strip, &peaks, 0.0, len, DIM, &|_| 1.0);
            }
            let plus = Rect::from_center_size(rect.right_center() - vec2(18.0, 0.0), vec2(26.0, 26.0));
            ui.painter().circle_filled(plus.center(), 12.0, if resp.hovered() { ACCENT } else { RAISED });
            Icon::Plus.paint(&ui.painter().with_clip_rect(plus), plus.center(), if resp.hovered() { Color32::BLACK } else { TEXT });
            let over_plus = ui.input(|i| i.pointer.hover_pos()).is_some_and(|p| plus.contains(p));
            if (resp.clicked() && over_plus) || resp.double_clicked() {
                add = Some(path.clone());
            }
            resp.dnd_set_drag_payload(LibraryDrag::File(path.clone()));
            if resp.dragged() {
                drag_preview(ui.ctx(), &name);
            }
            resp.on_hover_text(if video { "The sound of this video · drag onto the audio rows" } else { "Drag onto the audio rows · + adds it at the playhead" })
                .context_menu(|ui| {
                    if ui.button("Add at the playhead").clicked() {
                        add = Some(path.clone());
                        ui.close();
                    }
                    if ui.button("Remove from the library").clicked() {
                        remove = Some(path.clone());
                        ui.close();
                    }
                });
        };
        for path in &files {
            row(ui, path, false, &mut self.waveforms);
        }
        if !videos.is_empty() {
            ui.add_space(6.0);
            ui.label(egui::RichText::new("Sounds of your videos").size(12.0).color(DIM));
            for path in &videos {
                row(ui, path, true, &mut self.waveforms);
            }
        }
        if let Some(path) = add {
            self.add_library_item(&ctx, path, Pick::Audio);
        }
        if let Some(path) = remove {
            self.project.library.retain(|p| *p != path);
        }
    }

    fn text_tab(&mut self, ui: &mut Ui) {
        ui.label(egui::RichText::new("Click to add at the playhead, or drag onto the timeline").color(DIM).size(12.0));
        for style in TextStyle::ALL {
            let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::click_and_drag());
            ui.painter().rect_filled(rect, 8, if resp.hovered() { RAISED.gamma_multiply(1.3) } else { RAISED });
            let mut sample = editor_core::TextOverlay {
                id: 0,
                text: String::new(),
                start: 0.0,
                duration: 0.0,
                x: 0.5,
                y: 0.5,
                size: 0.0,
                color: [255, 255, 255],
                background: false,
            };
            style.apply(&mut sample);
            let color = Color32::from_rgb(sample.color[0], sample.color[1], sample.color[2]);
            let size = (sample.size * 220.0).clamp(12.0, 24.0);
            let galley = ui.painter().layout_no_wrap(style.sample().to_owned(), FontId::proportional(size), color);
            let at = rect.left_center() + vec2(12.0, -galley.size().y / 2.0);
            if sample.background {
                ui.painter().rect_filled(Rect::from_min_size(at - vec2(4.0, 2.0), galley.size() + vec2(8.0, 4.0)), 3, Color32::from_black_alpha(150));
            } else if sample.color == [0, 0, 0] {
                ui.painter().rect_filled(Rect::from_min_size(at - vec2(4.0, 2.0), galley.size() + vec2(8.0, 4.0)), 3, Color32::from_rgb(250, 204, 21));
            }
            ui.painter().with_clip_rect(rect).galley(at, galley, color);
            ui.painter().text(rect.right_center() - vec2(10.0, 0.0), Align2::RIGHT_CENTER, style.label(), FontId::proportional(11.0), DIM);
            if resp.clicked() {
                self.add_styled_text(style);
            }
            resp.dnd_set_drag_payload(LibraryDrag::Text(style));
            if resp.dragged() {
                drag_preview(ui.ctx(), style.label());
            }
        }
    }

    fn shapes_tab(&mut self, ui: &mut Ui) {
        ui.label(egui::RichText::new("Click to add at the playhead, or drag onto the timeline").color(DIM).size(12.0));
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            let w = ((ui.available_width() - 12.0) / 3.0).floor();
            for kind in ShapeKind::ALL {
                let (rect, resp) = ui.allocate_exact_size(vec2(w, w * 0.8), Sense::click_and_drag());
                ui.painter().rect_filled(rect, 8, if resp.hovered() { RAISED.gamma_multiply(1.3) } else { RAISED });
                let icon = Rect::from_center_size(rect.center() - vec2(0.0, 8.0), vec2(w * 0.55, w * 0.42));
                let fill = editor_core::ShapeItem::new(kind, 0.0);
                let c = if fill.filled { fill.fill } else { fill.stroke_color };
                paint_shape_icon(ui.painter(), icon, kind, Color32::from_rgb(c[0], c[1], c[2]));
                ui.painter().text(rect.center_bottom() - vec2(0.0, 5.0), Align2::CENTER_BOTTOM, kind.label(), FontId::proportional(11.0), TEXT);
                if resp.clicked() {
                    self.add_shape(kind);
                }
                resp.dnd_set_drag_payload(LibraryDrag::Shape(kind));
                if resp.dragged() {
                    drag_preview(ui.ctx(), kind.label());
                }
            }
        });
    }

    /// Every filter and saved look. Drag one onto a clip to colour that
    /// clip, or onto empty timeline for a filter over everything under it.
    /// A click gives it to the selected clip or filter, or puts a filter on
    /// the timeline at the playhead.
    fn filters_tab(&mut self, ui: &mut Ui) {
        ui.label(egui::RichText::new("Drag onto a clip to colour it, or onto the timeline for a filter over everything under it").color(DIM).size(12.0));
        let t = self.time;
        let p = &self.project;
        // Previews from the selected clip, else the main track under the playhead.
        let selected_clip = match self.selection {
            Selection::Clip(id) | Selection::Overlay(id) => Some(id),
            _ => None,
        };
        let source = match selected_clip.and_then(|id| p.any_clip(id).map(|c| (id, c))) {
            Some((id, c)) => {
                let start = match p.clip_index(id) {
                    Some(i) => p.layout()[i].start,
                    None => p.overlay(id).map_or(0.0, |o| o.start),
                };
                Some((c.path.clone(), if c.kind == editor_core::ClipKind::Image { 0.0 } else { (c.start + (t - start) * c.speed).clamp(c.start, (c.end - 0.05).max(c.start)) }))
            }
            None => p.clip_at(t).map(|i| {
                let c = &p.clips[i];
                let start = p.layout()[i].start;
                (c.path.clone(), if c.kind == editor_core::ClipKind::Image { 0.0 } else { (c.start + (t - start) * c.speed).clamp(c.start, (c.end - 0.05).max(c.start)) })
            }),
        };
        let current = match self.selection {
            Selection::Clip(id) | Selection::Overlay(id) => p.any_clip(id).map(|c| (c.filter, c.filter_strength, c.adjust)),
            Selection::Filter(id) => p.filter_item(id).map(|f| (f.filter, f.strength, f.adjust)),
            _ => None,
        };
        let (filter, strength, adjust) = current.unwrap_or((editor_core::Filter::None, 1.0, editor_core::Adjust::default()));
        let Some((f, s, a)) = self.filter_grid_with(ui, source, filter, strength, adjust, true) else { return };
        match self.selection {
            Selection::Clip(id) | Selection::Overlay(id) => {
                if let Some(c) = self.project.any_clip_mut(id) {
                    (c.filter, c.filter_strength) = (f, s);
                    if let Some(a) = a {
                        c.adjust = a;
                    }
                }
            }
            Selection::Filter(id) => {
                if let Some(item) = self.project.filter_item_mut(id) {
                    (item.filter, item.strength) = (f, s);
                    if let Some(a) = a {
                        item.adjust = a;
                    }
                }
            }
            _ if f != editor_core::Filter::None || a.is_some() => {
                let id = self.add_filter_item(f, t);
                if let Some(item) = self.project.filter_item_mut(id) {
                    item.strength = s;
                    if let Some(a) = a {
                        item.adjust = a;
                    }
                }
            }
            _ => {}
        }
    }

    /// Puts a library item where it was dropped on the timeline.
    pub(crate) fn drop_from_library(&mut self, ctx: &egui::Context, drag: &LibraryDrag, at: LibraryDrop) {
        self.playing = false;
        match (drag, at) {
            (LibraryDrag::Filter(filter, strength, adjust), LibraryDrop::OnClip(id)) => {
                if let Some(c) = self.project.any_clip_mut(id) {
                    (c.filter, c.filter_strength) = (*filter, *strength);
                    if let Some(a) = adjust {
                        c.adjust = *a;
                    }
                    let main = self.project.clip_index(id).is_some();
                    self.select(if main { Selection::Clip(id) } else { Selection::Overlay(id) });
                    self.sheet = Sheet::Filter;
                    self.say(ctx, format!("{} on this clip", filter.label()));
                }
            }
            (LibraryDrag::Filter(filter, strength, adjust), drop) => {
                let t = drop_time(drop, self.time);
                let id = self.add_filter_item(*filter, t);
                if let Some(item) = self.project.filter_item_mut(id) {
                    item.strength = *strength;
                    if let Some(a) = adjust {
                        item.adjust = *a;
                    }
                }
            }
            (LibraryDrag::Shape(kind), drop) => {
                let t = drop_time(drop, self.time);
                let id = self.project.add_shape(*kind, t);
                self.selection = Selection::Shape(id);
                self.sheet = Sheet::Shape;
            }
            (LibraryDrag::Text(style), drop) => {
                let t = drop_time(drop, self.time);
                let saved = self.time;
                self.time = t;
                self.add_styled_text(*style);
                self.time = saved;
            }
            (LibraryDrag::File(path), LibraryDrop::Main(slot)) => {
                if is_audio(path) {
                    let t = self.project.layout().get(slot).map_or(self.project.video_duration(), |s| s.start);
                    self.add_at(ctx, path.clone(), Pick::Audio, t);
                } else {
                    self.insert_at = Some(slot);
                    self.add_picked(ctx, vec![path.clone()], Pick::Media);
                }
            }
            (LibraryDrag::File(path), LibraryDrop::Audio(t)) => self.add_at(ctx, path.clone(), Pick::Audio, t),
            (LibraryDrag::File(path), LibraryDrop::Layer(layer, t)) => {
                if is_audio(path) {
                    self.add_at(ctx, path.clone(), Pick::Audio, t);
                    return;
                }
                self.add_at(ctx, path.clone(), Pick::Overlay, t);
                // On the layer it was dropped on, when there is room there.
                if let (Some(l), Selection::Overlay(id)) = (layer, self.selection) {
                    let p = &mut self.project;
                    if let Some((start, end)) = p.overlay(id).map(|o| (o.start, o.end())) {
                        if p.layer_free(l, start, end, Some(id)) {
                            if let Some(o) = p.overlay_mut(id) {
                                o.layer = l;
                            }
                            p.tidy_layers();
                        }
                    }
                }
            }
            (LibraryDrag::File(path), LibraryDrop::Graphics(t) | LibraryDrop::FilterRow(t)) => {
                let pick = if is_audio(path) { Pick::Audio } else { Pick::Overlay };
                self.add_at(ctx, path.clone(), pick, t);
            }
            (LibraryDrag::File(path), LibraryDrop::OnClip(_)) => {
                let pick = if is_audio(path) { Pick::Audio } else { Pick::Overlay };
                self.add_at(ctx, path.clone(), pick, self.time);
            }
        }
    }

    /// Adds a file on a layer or the audio rows at timeline time `t`.
    fn add_at(&mut self, ctx: &egui::Context, path: PathBuf, pick: Pick, t: f64) {
        let saved = self.time;
        self.time = t.max(0.0);
        self.add_picked(ctx, vec![path], pick);
        self.time = saved;
    }
}

/// The name of what is being dragged, following the pointer.
/// The timeline time a drop happened at (the playhead for drops into the
/// main track or onto a clip).
fn drop_time(drop: LibraryDrop, playhead: f64) -> f64 {
    match drop {
        LibraryDrop::Graphics(t) | LibraryDrop::Audio(t) | LibraryDrop::Layer(_, t) | LibraryDrop::FilterRow(t) => t,
        LibraryDrop::Main(_) | LibraryDrop::OnClip(_) => playhead,
    }
}

pub(crate) fn drag_preview(ctx: &egui::Context, name: &str) {
    let Some(pos) = ctx.pointer_hover_pos() else { return };
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::NULL.with("library-drag")));
    let galley = painter.layout_no_wrap(name.to_owned(), FontId::proportional(12.0), Color32::BLACK);
    let rect = Rect::from_min_size(pos + vec2(12.0, 8.0), galley.size() + vec2(14.0, 8.0));
    painter.rect_filled(rect, 6, ACCENT);
    painter.galley(rect.min + vec2(7.0, 4.0), galley, Color32::BLACK);
    ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
}
