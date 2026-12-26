//! The media library on the left of the desktop layout: the project's
//! videos, photos and sounds, ready-made texts, shapes and filters. Items
//! drag onto the timeline, or go in at the playhead with a click on "+".

use super::sheets::paint_shape_icon;
use super::text_ui::{paint_words, TextStyle};
use super::{Editor, Selection, Sheet};
use crate::lang::{t, tf, tn};
use crate::browser::Pick;
use crate::thumbs;
use crate::widgets::{Hint, self, fmt_time, Icon, ACCENT, DIM, PANEL, RAISED, TEXT};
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
    Captions,
    Shapes,
    Filters,
    Effects,
}

impl Tab {
    pub(crate) const ALL: [Tab; 7] = [Tab::Media, Tab::Audio, Tab::Text, Tab::Captions, Tab::Shapes, Tab::Filters, Tab::Effects];

    fn label(self) -> &'static str {
        match self {
            Tab::Media => "Media",
            Tab::Audio => "Audio",
            Tab::Text => "Text",
            Tab::Captions => "Captions",
            Tab::Shapes => "Shapes",
            Tab::Filters => "Filters",
            Tab::Effects => "Effects",
        }
    }

    fn icon(self) -> Icon {
        match self {
            Tab::Media => Icon::Film,
            Tab::Audio => Icon::Music,
            Tab::Text => Icon::Text,
            Tab::Captions => Icon::Captions,
            Tab::Shapes => Icon::Shape,
            Tab::Filters => Icon::Filter,
            Tab::Effects => Icon::Effects,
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
    Effect(editor_core::Effect),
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
    /// A filter or effect onto the timeline at a time: an item of its own.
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
            // Each as wide as its name needs, and an equal share of the rest.
            let names = Tab::ALL.map(|tab| ui.painter().layout_no_wrap(t(tab.label()).to_owned(), FontId::proportional(10.5), TEXT).size().x);
            let more = (ui.available_width() - 2.0 * Tab::ALL.len() as f32 - names.iter().sum::<f32>()) / Tab::ALL.len() as f32;
            for (tab, name) in Tab::ALL.into_iter().zip(names) {
                let (rect, resp) = ui.allocate_exact_size(vec2((name + more).floor(), 46.0), Sense::click());
                let on = self.library_tab == tab;
                if on || resp.hovered() {
                    ui.painter().rect_filled(rect, 8, if on { ACCENT.gamma_multiply(0.18) } else { RAISED });
                }
                let color = if on { ACCENT } else { TEXT };
                tab.icon().paint(ui.painter(), rect.center_top() + vec2(0.0, 16.0), color);
                widgets::caption(ui.painter(), rect.center_bottom() - vec2(0.0, 4.0), tab.label(), 10.5, color, rect.width());
                if resp.clicked() {
                    self.library_tab = tab;
                }
            }
        });
        ui.separator();
        egui::ScrollArea::vertical().id_salt("library").auto_shrink(false).show(ui, |ui| match self.library_tab {
            Tab::Media => self.media_tab(ui, shared),
            Tab::Audio => self.audio_tab(ui, shared),
            Tab::Text => self.texts_tab(ui),
            Tab::Captions => self.captions_tab(ui),
            Tab::Shapes => self.shapes_tab(ui),
            Tab::Filters => self.filters_tab(ui),
            Tab::Effects => self.effects_tab(ui),
        });
    }

    /// Asks the system's file dialog for media to bring into the library
    /// (the in-app picker where there is none).
    pub(crate) fn import(&mut self, ctx: &egui::Context, shared: &Shared, sound: bool) {
        #[cfg(not(target_os = "android"))]
        {
            let _ = shared;
            use editor_core::media::{AUDIO_EXT, IMAGE_EXT, VIDEO_EXT};
            let media = [&VIDEO_EXT[..], &IMAGE_EXT].concat();
            let audio = AUDIO_EXT;
            let dialog = rfd::FileDialog::new().set_title(t(if sound { "Import sounds" } else { "Import videos, photos and sounds" }));
            let dialog = if sound {
                dialog.add_filter(t("Sounds"), &audio)
            } else {
                let all: Vec<&str> = media.iter().chain(audio.iter()).copied().collect();
                dialog.add_filter(t("Videos, photos and sounds"), &all).add_filter(t("Videos and photos"), &media).add_filter(t("Sounds"), &audio)
            };
            let Some(files) = dialog.pick_files() else { return };
            let n = files.len();
            for f in files {
                self.project.library_add(f);
            }
            self.library_tab = if sound { Tab::Audio } else { Tab::Media };
            self.say(ctx, tn!(n, "Imported {n} file · drag it onto the timeline, or press +|Imported {n} files · drag them onto the timeline, or press +"));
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
            if widgets::primary_button(ui, "Import…").hint("Bring videos and photos from your computer (Ctrl+I)").clicked() {
                self.import(&ctx, shared, false);
            }
            if widgets::chip(ui, false, "Browse…").hint("The built-in picker with your recent videos and photos").clicked() {
                self.open_browser(Pick::Media, shared);
            }
        });
        let files: Vec<PathBuf> = self.project.library.iter().filter(|p| is_video(p) || is_image(p)).cloned().collect();
        if files.is_empty() {
            ui.add_space(12.0);
            ui.label(egui::RichText::new(t("Import videos and photos, or drop them on the window. They wait here until you drag them onto the timeline.")).color(DIM).size(12.5));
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
                let hovered = resp.hovered() || resp.clicked();
                if hovered {
                    ui.painter().rect_stroke(pic, 6, Stroke::new(1.5, ACCENT), StrokeKind::Inside);
                    // "+" adds it at the playhead.
                    let plus = Rect::from_center_size(pic.right_top() + vec2(-14.0, 14.0), vec2(22.0, 22.0));
                    ui.painter().circle_filled(plus.center(), 11.0, ACCENT);
                    Icon::Plus.paint(&ui.painter().with_clip_rect(plus), plus.center(), Color32::BLACK);
                    let over_plus = widgets::pointer(&ctx).is_some_and(|p| plus.contains(p));
                    if resp.clicked() && over_plus {
                        action = Some((path.clone(), Pick::Media));
                    }
                    if remove_button(ui, plus.center() - vec2(28.0, 0.0), &resp) {
                        remove = Some(path.clone());
                    }
                }
                if resp.double_clicked() && remove.is_none() {
                    action = Some((path.clone(), Pick::Media));
                }
                resp.dnd_set_drag_payload(LibraryDrag::File(path.clone()));
                if resp.dragged() {
                    drag_preview(&ctx, &name);
                }
                let resp = resp.hint("Drag onto the timeline · double click or + adds it at the playhead");
                resp.context_menu(|ui| {
                    if ui.button(t("Add to the main track")).clicked() {
                        action = Some((path.clone(), Pick::Media));
                        ui.close();
                    }
                    if ui.button(t("Add on a layer")).clicked() {
                        action = Some((path.clone(), Pick::Overlay));
                        ui.close();
                    }
                    if is_video(path) && !editor_core::animated::is_gif(path) && ui.button(t("Add its sound only")).clicked() {
                        action = Some((path.clone(), Pick::Audio));
                        ui.close();
                    }
                    ui.separator();
                    if ui.button(t("Remove from this project")).clicked() {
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
            self.remove_media(&ctx, &path);
        }
    }

    /// Takes a file out of the project, with everything made from it.
    fn remove_media(&mut self, ctx: &egui::Context, path: &std::path::Path) {
        self.playing = false;
        let name = crate::timeline::file_name(path);
        let said = match self.project.remove_media(path) {
            0 => tf!("Removed {name} · Ctrl+Z brings it back", name = name),
            n => tn!(n, "Removed {name} and its clip on the timeline · Ctrl+Z brings it back|Removed {name} and its {n} clips on the timeline · Ctrl+Z brings it back", name = name),
        };
        self.say(ctx, said);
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
            if widgets::primary_button(ui, "Import…").hint("Bring music and sounds from your computer").clicked() {
                self.import(&ctx, shared, true);
            }
            if widgets::chip(ui, false, "Browse…").clicked() {
                self.open_browser(Pick::Audio, shared);
            }
        });
        // The app's own sounds have their place below.
        let own = self.sounds_folder();
        let files: Vec<PathBuf> = self.project.library.iter().filter(|p| is_audio(p) && !p.starts_with(&own)).cloned().collect();
        let videos: Vec<PathBuf> = self.project.library.iter().filter(|p| is_video(p)).cloned().collect();
        if files.is_empty() && videos.is_empty() {
            ui.add_space(12.0);
            ui.label(egui::RichText::new(t("Import music and sounds. Drag them onto the audio rows of the timeline.")).color(DIM).size(12.5));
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
            let over_plus = widgets::pointer(ui.ctx()).is_some_and(|p| plus.contains(p));
            if (resp.hovered() || resp.clicked()) && remove_button(ui, plus.center() - vec2(28.0, 0.0), &resp) {
                remove = Some(path.clone());
            } else if (resp.clicked() && over_plus) || resp.double_clicked() {
                add = Some(path.clone());
            }
            resp.dnd_set_drag_payload(LibraryDrag::File(path.clone()));
            if resp.dragged() {
                drag_preview(ui.ctx(), &name);
            }
            resp.hint(if video { "The sound of this video · drag onto the audio rows" } else { "Drag onto the audio rows · + adds it at the playhead" })
                .context_menu(|ui| {
                    if ui.button(t("Add at the playhead")).clicked() {
                        add = Some(path.clone());
                        ui.close();
                    }
                    if ui.button(t("Remove from this project")).clicked() {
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
            ui.label(egui::RichText::new(t("Sounds of your videos")).size(12.0).color(DIM));
            for path in &videos {
                row(ui, path, true, &mut self.waveforms);
            }
        }
        if let Some(path) = add {
            self.add_library_item(&ctx, path, Pick::Audio);
        }
        if let Some(path) = remove {
            self.remove_media(&ctx, &path);
        }
        self.sounds_list(ui);
    }

    fn texts_tab(&mut self, ui: &mut Ui) {
        ui.label(egui::RichText::new(t("Click to add at the playhead, or drag onto the timeline")).color(DIM).size(12.0));
        for style in TextStyle::ALL {
            let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::click_and_drag());
            ui.painter().rect_filled(rect, 8, if resp.hovered() { RAISED.gamma_multiply(1.3) } else { RAISED });
            let mut look = editor_core::TextOverlay::default();
            style.dress(&mut look);
            let room = Rect::from_min_max(rect.min + vec2(16.0, 0.0), pos2(rect.right() - 60.0, rect.bottom()));
            paint_words(&ui.painter().with_clip_rect(rect), room, &look, t(style.sample()), 18.0, true);
            ui.painter().text(rect.right_center() - vec2(10.0, 0.0), Align2::RIGHT_CENTER, t(style.label()), FontId::proportional(11.0), DIM);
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
        ui.label(egui::RichText::new(t("Click to add at the playhead, or drag onto the timeline")).color(DIM).size(12.0));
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
                widgets::caption(ui.painter(), rect.center_bottom() - vec2(0.0, 5.0), kind.label(), 11.0, TEXT, rect.width() - 6.0);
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
        ui.label(egui::RichText::new(t("Drag onto a clip to colour it, or onto the timeline for a filter over everything under it")).color(DIM).size(12.0));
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
                Some((c.path.clone(), c.picture_at(t - start)))
            }
            None => p.clip_at(t).map(|i| {
                let c = &p.clips[i];
                let start = p.layout()[i].start;
                (c.path.clone(), c.picture_at(t - start))
            }),
        };
        let current = match self.selection {
            Selection::Clip(id) | Selection::Overlay(id) => p.any_clip(id).map(|c| (c.filter, c.filter_strength, c.adjust)),
            Selection::Filter(id) => p.filter_item(id).filter(|f| f.effect.is_none()).map(|f| (f.filter, f.strength, f.adjust)),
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
            Selection::Filter(id) if self.project.filter_item(id).is_some_and(|f| f.effect.is_none()) => {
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
                    self.say(ctx, tf!("{filter} on this clip", filter = t(filter.label())));
                }
            }
            (LibraryDrag::Filter(filter, strength, adjust), drop) => {
                let t = self.drop_time(drop);
                let id = self.add_filter_item(*filter, t);
                if let Some(item) = self.project.filter_item_mut(id) {
                    item.strength = *strength;
                    if let Some(a) = adjust {
                        item.adjust = *a;
                    }
                }
            }
            (LibraryDrag::Effect(effect), drop) => {
                let t = self.drop_time(drop);
                self.add_effect(*effect, t);
            }
            (LibraryDrag::Shape(kind), drop) => {
                let t = self.drop_time(drop);
                let id = self.project.add_shape(*kind, t);
                self.selection = Selection::Shape(id);
                self.sheet = Sheet::Shape;
            }
            (LibraryDrag::Text(style), drop) => {
                let t = self.drop_time(drop);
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

    /// The timeline time a drop happened at. What is dropped into the main
    /// track or onto a clip goes to the playhead.
    fn drop_time(&mut self, drop: LibraryDrop) -> f64 {
        match drop {
            LibraryDrop::Graphics(t) | LibraryDrop::Audio(t) | LibraryDrop::Layer(_, t) | LibraryDrop::FilterRow(t) => t,
            LibraryDrop::Main(_) | LibraryDrop::OnClip(_) => self.start_new(3.0),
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

/// The bin on a file under the mouse. Returns whether it was clicked.
fn remove_button(ui: &Ui, at: egui::Pos2, item: &egui::Response) -> bool {
    let rect = Rect::from_center_size(at, vec2(22.0, 22.0));
    let over = widgets::pointer(ui.ctx()).is_some_and(|p| rect.contains(p));
    ui.painter().circle_filled(at, 11.0, if over { widgets::DANGER } else { Color32::from_black_alpha(190) });
    Icon::Trash.paint_sized(&ui.painter().with_clip_rect(rect), at, if over { Color32::BLACK } else { TEXT }, 0.62);
    over && item.clicked()
}

/// The name of what is being dragged, following the pointer.
pub(crate) fn drag_preview(ctx: &egui::Context, name: &str) {
    let Some(pos) = ctx.pointer_hover_pos() else { return };
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::NULL.with("library-drag")));
    let galley = painter.layout_no_wrap(t(name).to_owned(), FontId::proportional(12.0), Color32::BLACK);
    let rect = Rect::from_min_size(pos + vec2(12.0, 8.0), galley.size() + vec2(14.0, 8.0));
    painter.rect_filled(rect, 6, ACCENT);
    painter.galley(rect.min + vec2(7.0, 4.0), galley, Color32::BLACK);
    ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
}
