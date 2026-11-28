//! The settings each tool opens: a sheet above the tool row on phones, a
//! tab of the inspector on computers.

use super::{graphs, Editor, Selection};
use crate::looks::{SavedLook, Swatch};
use crate::widgets::{self, chip, ACCENT, DIM, RAISED, TEXT};
use editor_core::compose::clip_quad;
use editor_core::{
    Adjust, Clip, ClipKind, Filter, FilterGroup, Fit, Mask, MaskShape, Orientation, Resolution, ShapeKind, SoundFx, TextOverlay, Transform,
    TransitionKind, Voice, MIN_CLIP,
};
use egui::{Color32, Sense, Stroke, Ui, Vec2};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Sheet {
    None,
    Transform,
    Adjust,
    Speed,
    Volume,
    Fit,
    Filter,
    Transition,
    Text,
    Fade,
    Opacity,
    Cutout,
    Settings,
    Mask,
    Sound,
    Shape,
    AddShape,
}

impl Sheet {
    pub(crate) fn title(self) -> &'static str {
        match self {
            Sheet::None => "",
            Sheet::Transform => "Position",
            Sheet::Adjust => "Adjust",
            Sheet::Speed => "Speed",
            Sheet::Volume => "Volume",
            Sheet::Fit => "Fit",
            Sheet::Filter => "Filters",
            Sheet::Transition => "Transition",
            Sheet::Text => "Text",
            Sheet::Fade => "Fade",
            Sheet::Opacity => "Opacity",
            Sheet::Cutout => "Remove background",
            Sheet::Settings => "Video format",
            Sheet::Mask => "Mask",
            Sheet::Sound => "Sound effects",
            Sheet::Shape => "Shape",
            Sheet::AddShape => "Add a shape",
        }
    }
}

/// Gap kept between an aligned item and the frame edge, as a fraction of
/// the frame.
pub(crate) const ALIGN_MARGIN: f32 = 0.04;

pub(crate) const COLORS: [[u8; 3]; 10] = [
    [255, 255, 255],
    [0, 0, 0],
    [250, 204, 21],
    [251, 146, 60],
    [248, 113, 113],
    [244, 63, 94],
    [232, 121, 249],
    [96, 165, 250],
    [45, 212, 191],
    [74, 222, 128],
];

/// Ready-made text styles.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum TextStyle {
    Plain,
    Title,
    Subtitle,
    Caption,
    Label,
    Headline,
}

impl TextStyle {
    pub(crate) const ALL: [TextStyle; 6] = [TextStyle::Plain, TextStyle::Title, TextStyle::Subtitle, TextStyle::Caption, TextStyle::Label, TextStyle::Headline];

    pub(crate) fn label(self) -> &'static str {
        match self {
            TextStyle::Plain => "Plain",
            TextStyle::Title => "Title",
            TextStyle::Subtitle => "Subtitle",
            TextStyle::Caption => "Caption",
            TextStyle::Label => "Label",
            TextStyle::Headline => "Headline",
        }
    }

    pub(crate) fn sample(self) -> &'static str {
        match self {
            TextStyle::Plain => "Your text",
            TextStyle::Title => "Big title",
            TextStyle::Subtitle => "A line of subtitles",
            TextStyle::Caption => "Caption",
            TextStyle::Label => "NEW",
            TextStyle::Headline => "BREAKING",
        }
    }

    /// Size, colour, box and place of the style (the words stay).
    pub(crate) fn apply(self, t: &mut TextOverlay) {
        let (size, color, background, x, y) = match self {
            TextStyle::Plain => (0.06, [255, 255, 255], false, 0.5, 0.5),
            TextStyle::Title => (0.11, [255, 255, 255], false, 0.5, 0.42),
            TextStyle::Subtitle => (0.045, [255, 255, 255], true, 0.5, 0.86),
            TextStyle::Caption => (0.04, [250, 204, 21], false, 0.5, 0.92),
            TextStyle::Label => (0.05, [0, 0, 0], false, 0.2, 0.12),
            TextStyle::Headline => (0.07, [248, 113, 113], true, 0.5, 0.18),
        };
        (t.size, t.color, t.background, t.x, t.y) = (size, color, background, x, y);
    }
}

/// Equaliser settings with a name.
const EQ_PRESETS: [(&str, [f32; 5]); 6] = [
    ("Flat", [0.0; 5]),
    ("Bass boost", [8.0, 4.0, 0.0, 0.0, 0.0]),
    ("Clear voice", [-6.0, -2.0, 2.0, 5.0, 2.0]),
    ("Bright", [0.0, 0.0, 0.0, 3.0, 7.0]),
    ("Warm", [3.0, 2.0, 0.0, -2.0, -4.0]),
    ("Lo-fi", [-10.0, 0.0, 4.0, -4.0, -12.0]),
];

/// A row of colour swatches; returns the colour picked.
fn swatches(ui: &mut Ui, current: [u8; 3]) -> Option<[u8; 3]> {
    let mut picked = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        for color in COLORS {
            let (rect, resp) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::click());
            let c = Color32::from_rgb(color[0], color[1], color[2]);
            ui.painter().circle_filled(rect.center(), 11.0, c);
            let ring = if current == color { Stroke::new(2.5, ACCENT) } else { Stroke::new(1.0, DIM) };
            ui.painter().circle_stroke(rect.center(), 13.0, ring);
            if resp.clicked() {
                picked = Some(color);
            }
        }
    });
    picked
}

/// Chips in a row that scrolls sideways (phones) or wraps onto more lines
/// (the side panel), so it never gets wider than its panel.
pub(crate) fn chip_rows(ui: &mut Ui, wrap: bool, id: &str, add: impl FnOnce(&mut Ui)) {
    if wrap {
        ui.horizontal_wrapped(add);
    } else {
        egui::ScrollArea::horizontal().id_salt(id).show(ui, |ui| ui.horizontal(add));
    }
}

/// A slider with a label in front of it.
fn labelled(ui: &mut Ui, label: &str, slider: egui::Slider<'_>) -> egui::Response {
    ui.horizontal(|ui| {
        ui.add_sized([78.0, 20.0], egui::Label::new(egui::RichText::new(label).color(DIM)));
        fit_rail(ui, true, 420.0);
        ui.add(slider)
    })
    .inner
}

/// Room kept for a slider's number box (wide enough for "-180°" or "100%").
const NUMBER_W: f32 = 76.0;

/// Makes the next slider's rail fill what is left of the row (at most
/// `max`), keeping room for its number box when it shows one, so the row
/// never sticks out of its panel.
pub(crate) fn fit_rail(ui: &mut Ui, number: bool, max: f32) {
    let keep = if number { ui.spacing().item_spacing.x + NUMBER_W } else { 0.0 };
    ui.spacing_mut().slider_width = (ui.available_width() - keep).clamp(40.0, max);
}

/// A filter's strength, 0..100%.
fn strength_ui(ui: &mut Ui, strength: &mut f32) {
    ui.horizontal(|ui| {
        ui.add_sized([78.0, 20.0], egui::Label::new(egui::RichText::new("Strength").color(DIM)));
        let pct = |v: f64, _: std::ops::RangeInclusive<usize>| format!("{:.0}%", v * 100.0);
        fit_rail(ui, true, 420.0);
        ui.add(egui::Slider::new(strength, 0.0..=1.0).custom_formatter(pct));
    });
}

/// Brightness, contrast and the other colour sliders, with a reset.
fn adjust_ui(ui: &mut Ui, a: &mut Adjust, wide: bool) {
    let signed = |v: f64, _: std::ops::RangeInclusive<usize>| format!("{:+.0}", v * 100.0);
    // The side panel scrolls as a whole; the bottom sheet keeps it short.
    let height = if wide { f32::INFINITY } else { 150.0 };
    egui::ScrollArea::vertical().max_height(height).id_salt("adjust").show(ui, |ui| {
        for (label, value) in [
            ("Brightness", &mut a.brightness),
            ("Contrast", &mut a.contrast),
            ("Saturation", &mut a.saturation),
            ("Warmth", &mut a.warmth),
            ("Tint", &mut a.tint),
            ("Highlights", &mut a.highlights),
            ("Shadows", &mut a.shadows),
        ] {
            ui.horizontal(|ui| {
                ui.add_sized([78.0, 20.0], egui::Label::new(egui::RichText::new(label).color(DIM)));
                fit_rail(ui, true, 420.0);
                let r = ui.add(egui::Slider::new(value, -1.0..=1.0).custom_formatter(signed));
                // Double tap puts a slider back to neutral.
                if r.double_clicked() {
                    *value = 0.0;
                }
            });
        }
    });
    ui.horizontal_wrapped(|ui| {
        if ui.add_enabled(!a.is_identity(), |ui: &mut Ui| chip(ui, false, "Reset all")).clicked() {
            *a = Adjust::default();
        }
    });
}

/// Draws a shape kind as a small filled icon.
pub(crate) fn paint_shape_icon(p: &egui::Painter, rect: egui::Rect, kind: ShapeKind, color: Color32) {
    let c = rect.center();
    let (hw, hh) = (rect.width() * 0.36, rect.height() * 0.3);
    let stroke = Stroke::new(2.0, color);
    let poly = |pts: Vec<egui::Pos2>| egui::Shape::convex_polygon(pts, color, Stroke::NONE);
    match kind {
        ShapeKind::Rectangle => {
            p.rect_filled(egui::Rect::from_center_size(c, Vec2::new(hw * 2.0, hh * 1.6)), 1, color);
        }
        ShapeKind::Rounded => {
            p.rect_filled(egui::Rect::from_center_size(c, Vec2::new(hw * 2.0, hh * 1.6)), (hh * 0.6) as u8, color);
        }
        ShapeKind::Ellipse => {
            p.circle_stroke(c, hh * 1.1, Stroke::new(2.5, color));
        }
        ShapeKind::Triangle => {
            p.add(poly(vec![c + Vec2::new(0.0, -hh * 1.1), c + Vec2::new(hw, hh), c + Vec2::new(-hw, hh)]));
        }
        ShapeKind::Star => {
            let pts: Vec<egui::Pos2> = (0..10)
                .map(|k| {
                    let r = if k % 2 == 0 { hh * 1.2 } else { hh * 0.5 };
                    let a = (k as f32 * 36.0 - 90.0).to_radians();
                    c + Vec2::new(a.cos(), a.sin()) * r
                })
                .collect();
            // Not convex: draw as a fan of triangles around the centre.
            for k in 0..10 {
                p.add(poly(vec![c, pts[k], pts[(k + 1) % 10]]));
            }
        }
        ShapeKind::Heart => {
            let r = hh * 0.55;
            p.circle_filled(c + Vec2::new(-r * 0.9, -r * 0.4), r, color);
            p.circle_filled(c + Vec2::new(r * 0.9, -r * 0.4), r, color);
            p.add(poly(vec![c + Vec2::new(-r * 1.85, -r * 0.1), c + Vec2::new(r * 1.85, -r * 0.1), c + Vec2::new(0.0, hh * 1.15)]));
        }
        ShapeKind::Arrow => {
            p.line_segment([c + Vec2::new(-hw, 0.0), c + Vec2::new(hw * 0.4, 0.0)], Stroke::new(hh * 0.5, color));
            p.add(poly(vec![c + Vec2::new(hw * 0.2, -hh), c + Vec2::new(hw, 0.0), c + Vec2::new(hw * 0.2, hh)]));
        }
        ShapeKind::Line => {
            p.line_segment([c + Vec2::new(-hw, hh * 0.6), c + Vec2::new(hw, -hh * 0.6)], stroke);
        }
    }
}

fn mask_icon(p: &egui::Painter, rect: egui::Rect, shape: Option<MaskShape>, color: Color32) {
    let c = rect.center();
    let s = Stroke::new(2.0, color);
    match shape {
        None => {
            p.circle_stroke(c, 9.0, s);
            p.line_segment([c + Vec2::new(-6.0, 6.0), c + Vec2::new(6.0, -6.0)], s);
        }
        Some(MaskShape::Circle) => {
            p.circle_stroke(c, 9.0, s);
        }
        Some(MaskShape::Rectangle) => {
            p.rect_stroke(egui::Rect::from_center_size(c, Vec2::new(20.0, 14.0)), 0, s, egui::StrokeKind::Middle);
        }
        Some(MaskShape::Rounded) => {
            p.rect_stroke(egui::Rect::from_center_size(c, Vec2::new(20.0, 14.0)), 5, s, egui::StrokeKind::Middle);
        }
        Some(MaskShape::Heart) => paint_shape_icon(p, rect.shrink(4.0), ShapeKind::Heart, color),
        Some(MaskShape::Star) => paint_shape_icon(p, rect.shrink(4.0), ShapeKind::Star, color),
        Some(MaskShape::Linear) => {
            p.rect_stroke(egui::Rect::from_center_size(c, Vec2::new(20.0, 16.0)), 2, s, egui::StrokeKind::Middle);
            p.rect_filled(egui::Rect::from_min_max(c + Vec2::new(-10.0, -8.0), c + Vec2::new(10.0, 0.0)), 2, color);
        }
        Some(MaskShape::Band) => {
            p.rect_stroke(egui::Rect::from_center_size(c, Vec2::new(20.0, 16.0)), 2, s, egui::StrokeKind::Middle);
            p.rect_filled(egui::Rect::from_center_size(c, Vec2::new(20.0, 6.0)), 0, color);
        }
    }
}

/// A square button with a drawn picture and a caption under it.
fn picture_button(ui: &mut Ui, selected: bool, label: &str, draw: impl FnOnce(&egui::Painter, egui::Rect, Color32)) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(64.0, 62.0), Sense::click());
    let fill = if selected { ACCENT.gamma_multiply(0.22) } else if resp.hovered() { RAISED.gamma_multiply(1.3) } else { RAISED };
    ui.painter().rect_filled(rect, 10, fill);
    if selected {
        ui.painter().rect_stroke(rect, 10, Stroke::new(1.5, ACCENT), egui::StrokeKind::Inside);
    }
    let icon = egui::Rect::from_min_size(rect.min + Vec2::new(12.0, 6.0), Vec2::new(40.0, 34.0));
    draw(ui.painter(), icon, if selected { ACCENT } else { TEXT });
    ui.painter().text(rect.center_bottom() - Vec2::new(0.0, 6.0), egui::Align2::CENTER_BOTTOM, label, egui::FontId::proportional(11.0), TEXT);
    resp
}

/// Source time of `clip` at timeline time `t`, given where it starts.
fn source_at(clip: &Clip, start: f64, t: f64) -> f64 {
    (clip.start + (t - start) * clip.speed).clamp(clip.start, (clip.end - 0.05).max(clip.start))
}

impl Editor {
    /// Timeline start of the selected clip (main track or layer).
    fn clip_start(&self, id: u64) -> f64 {
        match self.project.clip_index(id) {
            Some(i) => self.project.layout()[i].start,
            None => self.project.overlay(id).map_or(0.0, |o| o.start),
        }
    }

    pub(crate) fn sheet_ui(&mut self, ui: &mut Ui) {
        ui.spacing_mut().slider_width = (ui.available_width() - 170.0).clamp(110.0, 420.0);
        let percent = |v: f64, _: std::ops::RangeInclusive<usize>| format!("{:.0}%", v * 100.0);
        let wide = self.wide;
        let (out_w, out_h) = self.project.settings.size();
        match (self.sheet, self.selection) {
            (Sheet::Settings, _) => self.settings_ui(ui),
            (Sheet::AddShape, _) => {
                ui.colored_label(DIM, "Boxes, circles and arrows to point things out, or banners behind text");
                ui.horizontal_wrapped(|ui| {
                    for kind in ShapeKind::ALL {
                        if picture_button(ui, false, kind.label(), |p, r, c| paint_shape_icon(p, r, kind, c)).clicked() {
                            self.add_shape(kind);
                        }
                    }
                });
            }
            (Sheet::Transform, Selection::Clip(id) | Selection::Overlay(id)) => {
                let Some(c) = self.project.any_clip_mut(id) else { return };
                let (out_w, out_h) = (out_w as f32, out_h as f32);
                ui.horizontal(|ui| {
                    // Tap a target to snap the picture to that corner, edge or
                    // the centre, keeping a small margin.
                    if let Some((col, row)) = widgets::align_pad(ui) {
                        let centred = Clip { xform: Transform { x: 0.0, y: 0.0, ..c.xform }, ..c.clone() };
                        let q = clip_quad(&centred, out_w, out_h);
                        let half = |k: usize, span: f32| {
                            let (lo, hi) = q.iter().fold((f32::MAX, f32::MIN), |(lo, hi), p| (lo.min(p[k]), hi.max(p[k])));
                            (hi - lo) / span / 2.0
                        };
                        let place = |side: i8, half: f32| (side as f32 * (0.5 - ALIGN_MARGIN - half)).clamp(-0.5, 0.5) * (half < 0.5 - ALIGN_MARGIN) as i32 as f32;
                        c.xform.x = place(col, half(0, out_w));
                        c.xform.y = place(row, half(1, out_h));
                    }
                    ui.vertical(|ui| {
                        for (label, value, span) in [("X", &mut c.xform.x, out_w), ("Y", &mut c.xform.y, out_h)] {
                            ui.horizontal(|ui| {
                                ui.add_sized([22.0, 20.0], egui::Label::new(egui::RichText::new(label).color(DIM)));
                                // Shown as the centre's position in output pixels.
                                let pixels = move |v: f64, _: std::ops::RangeInclusive<usize>| format!("{:.0}", (0.5 + v) * span as f64);
                                fit_rail(ui, true, 330.0);
                                ui.add(egui::Slider::new(value, -1.0..=1.0).custom_formatter(pixels));
                            });
                        }
                    });
                });
                ui.horizontal(|ui| {
                    ui.add_sized([58.0, 20.0], egui::Label::new(egui::RichText::new("Size").color(DIM)));
                    fit_rail(ui, true, 420.0);
                    ui.add(egui::Slider::new(&mut c.xform.scale, 0.1..=5.0).logarithmic(true).custom_formatter(percent));
                });
                ui.horizontal(|ui| {
                    ui.add_sized([58.0, 20.0], egui::Label::new(egui::RichText::new("Rotate").color(DIM)));
                    fit_rail(ui, true, 420.0);
                    ui.add(egui::Slider::new(&mut c.xform.rotation, -180.0..=180.0).fixed_decimals(0).suffix("°"));
                });
                ui.horizontal_wrapped(|ui| {
                    if chip(ui, c.xform.mirror, "Mirror").clicked() {
                        c.xform.mirror = !c.xform.mirror;
                    }
                    if chip(ui, false, "Rotate 90°").clicked() {
                        c.xform.rotation = ((c.xform.rotation / 90.0).round() * 90.0 + 90.0 + 180.0).rem_euclid(360.0) - 180.0;
                    }
                    if chip(ui, false, "Centre").clicked() {
                        (c.xform.x, c.xform.y) = (0.0, 0.0);
                    }
                    if chip(ui, false, "Reset").clicked() {
                        c.xform = Transform::default();
                    }
                });
            }
            (Sheet::Adjust, Selection::Clip(id) | Selection::Overlay(id)) => {
                let Some(c) = self.project.any_clip_mut(id) else { return };
                adjust_ui(ui, &mut c.adjust, wide);
                let look = SavedLook { name: String::new(), filter: c.filter, strength: c.filter_strength, adjust: c.adjust };
                self.save_look_ui(ui, look);
            }
            (Sheet::Adjust, Selection::Filter(id)) => {
                let Some(f) = self.project.filter_item_mut(id) else { return };
                ui.colored_label(DIM, "Changes the colours of everything under this filter");
                adjust_ui(ui, &mut f.adjust, wide);
                let look = SavedLook { name: String::new(), filter: f.filter, strength: f.strength, adjust: f.adjust };
                self.save_look_ui(ui, look);
            }
            (Sheet::Filter, Selection::Clip(id) | Selection::Overlay(id)) => self.filter_ui(ui, id),
            (Sheet::Filter, Selection::Filter(id)) => self.filter_item_ui(ui, id),
            (Sheet::Speed, Selection::Clip(id) | Selection::Overlay(id)) => {
                let mut speed = self.project.any_clip(id).map_or(1.0, |c| c.speed);
                if speed_ui(ui, &mut speed) {
                    self.project.set_speed(id, speed);
                }
            }
            (Sheet::Speed, Selection::Audio(id)) => {
                let mut speed = self.project.audio.iter().find(|a| a.id == id).map_or(1.0, |a| a.speed);
                if speed_ui(ui, &mut speed) {
                    self.project.set_audio_speed(id, speed);
                }
                ui.colored_label(DIM, "Faster sounds higher, slower sounds deeper");
            }
            (Sheet::Volume, Selection::Clip(id) | Selection::Overlay(id)) => self.clip_volume_ui(ui, id),
            (Sheet::Volume, Selection::Audio(id)) => self.audio_volume_ui(ui, id),
            (Sheet::Sound, Selection::Clip(id) | Selection::Overlay(id)) => {
                let eq_drag = &mut self.eq_drag;
                if let Some(c) = self.project.any_clip_mut(id) {
                    sound_ui(ui, &mut c.sound, eq_drag, wide);
                }
            }
            (Sheet::Sound, Selection::Audio(id)) => {
                let eq_drag = &mut self.eq_drag;
                if let Some(a) = self.project.audio_mut(id) {
                    sound_ui(ui, &mut a.sound, eq_drag, wide);
                }
            }
            (Sheet::Fit, Selection::Clip(id)) => {
                let Some(c) = self.project.any_clip_mut(id) else { return };
                ui.horizontal_wrapped(|ui| {
                    for f in Fit::ALL {
                        if chip(ui, c.fit == f, f.label()).clicked() {
                            c.fit = f;
                        }
                    }
                });
                ui.colored_label(DIM, match c.fit {
                    Fit::Fit => "Whole picture, black bars",
                    Fit::Fill => "Fills the frame, edges cropped",
                    Fit::Blur => "Whole picture over a blurred background",
                });
            }
            (Sheet::Transition, Selection::Clip(id)) => {
                let p = &mut self.project;
                let index = p.clip_index(id).unwrap_or(0);
                let overlap = p.layout().get(index).map_or(0.0, |s| s.overlap);
                let mut apply_all = None;
                if let Some(c) = p.any_clip_mut(id) {
                    ui.colored_label(DIM, format!("From clip {} into clip {}", index, index + 1));
                    chip_rows(ui, wide, "transitions", |ui| {
                        for k in TransitionKind::ALL {
                            if chip(ui, c.transition.kind == k, k.label()).clicked() {
                                c.transition.kind = k;
                            }
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        fit_rail(ui, true, 220.0);
                        ui.add_enabled(c.transition.kind != TransitionKind::None, egui::Slider::new(&mut c.transition.duration, 0.1..=2.0).fixed_decimals(1).suffix(" s"));
                        if chip(ui, false, "Apply to all").clicked() {
                            apply_all = Some(c.transition);
                        }
                    });
                    // Both clips must stay at least twice as long as the overlap.
                    if c.transition.kind != TransitionKind::None && overlap + 0.05 < c.transition.duration {
                        ui.colored_label(DIM, format!("Shortened to {overlap:.1} s to fit these clips"));
                    }
                }
                if let Some(t) = apply_all {
                    for clip in p.clips.iter_mut().skip(1) {
                        clip.transition = t;
                    }
                }
            }
            (Sheet::Text, Selection::Text(id)) => {
                let compositor = &self.compositor;
                let Some(t) = self.project.text_mut(id) else { return };
                ui.add(egui::TextEdit::multiline(&mut t.text).desired_rows(2).desired_width(f32::INFINITY).hint_text("Type here"));
                chip_rows(ui, wide, "text-styles", |ui| {
                    for style in TextStyle::ALL {
                        if chip(ui, false, style.label()).clicked() {
                            style.apply(t);
                        }
                    }
                });
                ui.horizontal(|ui| {
                    if let Some((col, row)) = widgets::align_pad(ui) {
                        let b = compositor.text_bounds(t, out_w, out_h);
                        let (hw, hh) = ((b[2] - b[0]) / out_w as f32 / 2.0, (b[3] - b[1]) / out_h as f32 / 2.0);
                        let place = |side: i8, half: f32| 0.5 + side as f32 * (0.5 - ALIGN_MARGIN - half).max(0.0);
                        t.x = place(col, hw);
                        t.y = place(row, hh);
                    }
                    ui.vertical(|ui| {
                        ui.colored_label(DIM, "Position");
                        ui.label(egui::RichText::new(format!("X {:.0}\nY {:.0}", t.x * out_w as f32, t.y * out_h as f32)).monospace());
                    });
                });
                ui.horizontal(|ui| {
                    ui.colored_label(DIM, "Size");
                    fit_rail(ui, false, 420.0);
                    ui.add(egui::Slider::new(&mut t.size, 0.02..=0.25).show_value(false));
                });
                if let Some(color) = swatches(ui, t.color) {
                    t.color = color;
                }
                if chip(ui, t.background, "Background box").clicked() {
                    t.background = !t.background;
                }
            }
            (Sheet::Shape, Selection::Shape(id)) => self.shape_ui(ui, id),
            (Sheet::Fade, Selection::Audio(id)) => {
                let Some(a) = self.project.audio_mut(id) else { return };
                ui.horizontal(|ui| {
                    ui.colored_label(DIM, "In  ");
                    fit_rail(ui, true, 420.0);
                    ui.add(egui::Slider::new(&mut a.fade_in, 0.0..=5.0).fixed_decimals(1).suffix(" s"));
                });
                ui.horizontal(|ui| {
                    ui.colored_label(DIM, "Out");
                    fit_rail(ui, true, 420.0);
                    ui.add(egui::Slider::new(&mut a.fade_out, 0.0..=5.0).fixed_decimals(1).suffix(" s"));
                });
            }
            (Sheet::Opacity, Selection::Clip(id) | Selection::Overlay(id)) => {
                if let Some(c) = self.project.any_clip_mut(id) {
                    fit_rail(ui, true, 420.0);
                    ui.add(egui::Slider::new(&mut c.opacity, 0.0..=1.0).custom_formatter(percent));
                }
            }
            (Sheet::Cutout, Selection::Clip(id) | Selection::Overlay(id)) => {
                let picking = &mut self.picking_key;
                let Some(c) = self.project.any_clip_mut(id) else { return };
                ui.colored_label(DIM, "Makes one colour see-through (green screen, plain backgrounds)");
                let tolerance = c.key.map_or(0.2, |k| k.tolerance);
                chip_rows(ui, wide, "keys", |ui| {
                    if chip(ui, c.key.is_none(), "Off").clicked() {
                        c.key = None;
                    }
                    if chip(ui, *picking, "Pick colour").clicked() {
                        *picking = !*picking;
                    }
                    for (name, color) in [("Green", [0, 200, 0]), ("Blue", [0, 60, 220]), ("White", [255, 255, 255]), ("Black", [0, 0, 0])] {
                        if chip(ui, c.key.is_some_and(|k| k.color == color), name).clicked() {
                            c.key = Some(editor_core::ChromaKey { color, tolerance });
                        }
                    }
                });
                if let Some(key) = &mut c.key {
                    ui.horizontal(|ui| {
                        let (swatch, _) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::hover());
                        let col = Color32::from_rgb(key.color[0], key.color[1], key.color[2]);
                        ui.painter().circle_filled(swatch.center(), 11.0, col);
                        ui.painter().circle_stroke(swatch.center(), 12.0, Stroke::new(1.0, DIM));
                        ui.colored_label(DIM, "Strength");
                        fit_rail(ui, false, 420.0);
                        ui.add(egui::Slider::new(&mut key.tolerance, 0.02..=0.7).show_value(false));
                    });
                }
            }
            (Sheet::Mask, Selection::Clip(id) | Selection::Overlay(id)) => {
                let Some(c) = self.project.any_clip_mut(id) else { return };
                mask_ui(ui, &mut c.mask, wide);
            }
            _ => self.sheet = Sheet::None,
        }
    }

    /// The project's shape, quality and frame rate.
    pub(crate) fn settings_ui(&mut self, ui: &mut Ui) {
        let p = &mut self.project;
        // Each setting's name on its own line, so nothing breaks oddly in a
        // narrow panel.
        let heading = |ui: &mut Ui, text: String| {
            ui.add_space(2.0);
            ui.label(egui::RichText::new(text).size(12.5).color(DIM));
        };
        heading(ui, "Shape".into());
        ui.horizontal_wrapped(|ui| {
            for o in Orientation::ALL {
                if chip(ui, p.settings.orientation == o, o.label()).clicked() {
                    p.settings.orientation = o;
                }
            }
        });
        let (w, h) = p.settings.size();
        heading(ui, format!("Quality · {w} × {h} pixels"));
        ui.horizontal_wrapped(|ui| {
            for r in Resolution::ALL {
                if chip(ui, p.settings.resolution == r, r.label()).clicked() {
                    p.settings.resolution = r;
                }
            }
        });
        heading(ui, "Frame rate (per second)".into());
        ui.horizontal_wrapped(|ui| {
            for fps in [24, 25, 30, 50, 60] {
                if chip(ui, p.settings.fps == fps, &fps.to_string()).clicked() {
                    p.settings.fps = fps;
                }
            }
        });
    }

    fn clip_volume_ui(&mut self, ui: &mut Ui, id: u64) {
        let percent = |v: f64, _: std::ops::RangeInclusive<usize>| format!("{:.0}%", v * 100.0);
        let start = self.clip_start(id);
        let t = self.time;
        let Some(c) = self.project.any_clip(id) else { return };
        if !c.has_audio || c.kind != ClipKind::Video {
            ui.colored_label(DIM, "This clip has no sound");
            return;
        }
        if c.detached {
            ui.colored_label(DIM, "This clip's sound was moved to the audio track: select it there to change it.");
            return;
        }
        let (path, range, playhead) = (c.path.clone(), (c.start, c.end), source_at(c, start, t));
        let peaks = self.waveforms.get(&path);
        let mut extract = false;
        let curve_drag = &mut self.curve_drag;
        let Some(c) = self.project.any_clip_mut(id) else { return };
        ui.horizontal_wrapped(|ui| {
            fit_rail(ui, true, 220.0);
            ui.add(egui::Slider::new(&mut c.volume, 0.0..=2.0).custom_formatter(percent));
            if chip(ui, c.volume == 0.0, "Mute").clicked() {
                c.volume = if c.volume == 0.0 { 1.0 } else { 0.0 };
            }
            extract = chip(ui, false, "Extract audio").on_hover_text("Move the sound to the audio track").clicked();
        });
        curve_ui(ui, &mut c.sound, range, peaks.as_deref(), c.volume, Some(playhead), curve_drag);
        if extract {
            let ctx = ui.ctx().clone();
            self.extract_audio(&ctx);
        }
    }

    fn audio_volume_ui(&mut self, ui: &mut Ui, id: u64) {
        let percent = |v: f64, _: std::ops::RangeInclusive<usize>| format!("{:.0}%", v * 100.0);
        let t = self.time;
        let Some(a) = self.project.audio.iter().find(|a| a.id == id) else { return };
        let (path, range, playhead) = (a.path.clone(), (a.src_in, a.src_out), a.source_time(t).clamp(a.src_in, a.src_out));
        let peaks = self.waveforms.get(&path);
        let curve_drag = &mut self.curve_drag;
        let Some(a) = self.project.audio_mut(id) else { return };
        ui.horizontal_wrapped(|ui| {
            fit_rail(ui, true, 220.0);
            ui.add(egui::Slider::new(&mut a.volume, 0.0..=2.0).custom_formatter(percent));
            if chip(ui, a.volume == 0.0, "Mute").clicked() {
                a.volume = if a.volume == 0.0 { 1.0 } else { 0.0 };
            }
            // As loud as it can be without clipping (its loudest moment at
            // about 90%).
            let peak = peaks.as_ref().map(|p| p.max(range.0, range.1)).filter(|p| *p > 0.01);
            if ui.add_enabled(peak.is_some(), |ui: &mut Ui| chip(ui, false, "Normalize")).on_hover_text("Make it as loud as it can be without distortion").clicked() {
                if let Some(peak) = peak {
                    a.volume = (0.9 / peak).clamp(0.0, 2.0);
                }
            }
        });
        curve_ui(ui, &mut a.sound, range, peaks.as_deref(), a.volume, Some(playhead), curve_drag);
    }

    fn filter_ui(&mut self, ui: &mut Ui, id: u64) {
        let start = self.clip_start(id);
        let t = self.time;
        let Some(c) = self.project.any_clip(id) else { return };
        let source = (c.path.clone(), if c.kind == ClipKind::Image { 0.0 } else { source_at(c, start, t) });
        let (current, strength, adjust) = (c.filter, c.filter_strength, c.adjust);
        let choice = self.filter_grid(ui, Some(source), current, strength, adjust);
        let mut all = false;
        if let Some(c) = self.project.any_clip_mut(id) {
            if let Some((f, s, a)) = choice {
                c.filter = f;
                c.filter_strength = s;
                if let Some(a) = a {
                    c.adjust = a;
                }
            }
            if c.filter != Filter::None {
                strength_ui(ui, &mut c.filter_strength);
            }
            ui.horizontal_wrapped(|ui| {
                all = chip(ui, false, "Apply to all clips").on_hover_text("Give every clip this filter and these adjustments").clicked();
            });
        }
        if all {
            if let Some(c) = self.project.any_clip(id).cloned() {
                for other in self.project.clips.iter_mut().chain(self.project.overlays.iter_mut().map(|o| &mut o.clip)) {
                    (other.filter, other.filter_strength, other.adjust) = (c.filter, c.filter_strength, c.adjust);
                }
                let ctx = ui.ctx().clone();
                self.say(&ctx, "Every clip has this look now");
            }
        }
        if let Some(c) = self.project.any_clip(id) {
            let look = SavedLook { name: String::new(), filter: c.filter, strength: c.filter_strength, adjust: c.adjust };
            self.save_look_ui(ui, look);
        }
    }

    /// The settings of a filter on its own row of the timeline: which
    /// filter, how strong, and how long.
    fn filter_item_ui(&mut self, ui: &mut Ui, id: u64) {
        // The previews show the main track's picture under the playhead.
        let t = self.time;
        let p = &self.project;
        let source = p.clip_at(t).map(|i| {
            let c = &p.clips[i];
            (c.path.clone(), if c.kind == ClipKind::Image { 0.0 } else { source_at(c, p.layout()[i].start, t) })
        });
        let Some(f) = self.project.filter_item(id) else { return };
        let (current, strength, adjust) = (f.filter, f.strength, f.adjust);
        ui.colored_label(DIM, "Colours everything under it on the timeline; drag its ends there to change when");
        let choice = self.filter_grid(ui, source, current, strength, adjust);
        let Some(f) = self.project.filter_item_mut(id) else { return };
        if let Some((filter, s, a)) = choice {
            f.filter = filter;
            f.strength = s;
            if let Some(a) = a {
                f.adjust = a;
            }
        }
        strength_ui(ui, &mut f.strength);
        ui.horizontal(|ui| {
            ui.add_sized([78.0, 20.0], egui::Label::new(egui::RichText::new("Length").color(DIM)));
            fit_rail(ui, true, 420.0);
            ui.add(egui::Slider::new(&mut f.duration, MIN_CLIP..=60.0).logarithmic(true).fixed_decimals(1).suffix(" s"));
        });
        let look = SavedLook { name: String::new(), filter: f.filter, strength: f.strength, adjust: f.adjust };
        self.save_look_ui(ui, look);
    }

    /// The filter tiles, in groups, then the saved looks. Previews are made
    /// from the picture at `source` (a file and a time in it). Returns the
    /// filter, strength and (for saved looks) adjustments picked.
    fn filter_grid(&mut self, ui: &mut Ui, source: Option<(std::path::PathBuf, f64)>, current: Filter, strength: f32, adjust: Adjust) -> Option<(Filter, f32, Option<Adjust>)> {
        self.filter_grid_with(ui, source, current, strength, adjust, false)
    }

    /// [`Self::filter_grid`]; with `drag` the tiles can also be dragged onto
    /// the timeline (the library).
    pub(crate) fn filter_grid_with(
        &mut self,
        ui: &mut Ui,
        source: Option<(std::path::PathBuf, f64)>,
        current: Filter,
        strength: f32,
        adjust: Adjust,
        drag: bool,
    ) -> Option<(Filter, f32, Option<Adjust>)> {
        let ctx = ui.ctx().clone();
        if let Some((path, src)) = &source {
            self.previews.want(&ctx, &self.backend, path, *src, &self.looks.items);
        }
        let mut choice: Option<(Filter, f32, Option<Adjust>)> = None;
        let mut remove = None;
        let tile = Vec2::new(64.0, 64.0);
        let wide = self.wide;
        let sense = if drag { Sense::click_and_drag() } else { Sense::click() };
        let show = |ui: &mut Ui, swatch: &Swatch, selected: bool, label: &str| -> egui::Response {
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(tile.x, tile.y + 16.0), sense);
            let pic = egui::Rect::from_min_size(rect.min, tile);
            ui.painter().rect_filled(pic, 8, RAISED);
            if let Some(tex) = self.previews.tile(swatch) {
                widgets::rounded_image(ui.painter(), tex, pic, 8);
            }
            if selected {
                ui.painter().rect_stroke(pic, 8, Stroke::new(2.5, ACCENT), egui::StrokeKind::Inside);
            } else if resp.hovered() {
                ui.painter().rect_stroke(pic, 8, Stroke::new(1.5, Color32::from_white_alpha(160)), egui::StrokeKind::Inside);
            }
            let color = if selected { ACCENT } else { TEXT };
            let font = egui::FontId::proportional(11.0);
            let galley = ui.painter().layout_no_wrap(label.to_owned(), font, color);
            let clip = ui.painter().with_clip_rect(rect);
            clip.galley(egui::pos2(rect.center().x - galley.size().x.min(tile.x) / 2.0, pic.bottom() + 2.0), galley, color);
            resp
        };
        let height = if wide { f32::INFINITY } else { 200.0 };
        egui::ScrollArea::vertical().max_height(height).id_salt("filters").show(ui, |ui| {
            for group in FilterGroup::ALL {
                ui.label(egui::RichText::new(group.label()).size(12.5).color(DIM));
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                    for f in Filter::ALL.into_iter().filter(|f| f.group() == group) {
                        let resp = show(ui, &Swatch::Filter(f), current == f, f.label());
                        if resp.clicked() {
                            choice = Some((f, if f == current { strength } else { 1.0 }, None));
                        }
                        if drag {
                            resp.dnd_set_drag_payload(super::LibraryDrag::Filter(f, 1.0, None));
                            if resp.dragged() {
                                super::library::drag_preview(&ctx, f.label());
                            }
                        }
                    }
                });
            }
            if !self.looks.items.is_empty() {
                ui.label(egui::RichText::new("My looks").size(12.5).color(DIM));
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                    for (i, look) in self.looks.items.iter().enumerate() {
                        let selected = current == look.filter && (strength - look.strength).abs() < 1e-3 && adjust == look.adjust;
                        let resp = show(ui, &Swatch::Saved(look.clone()), selected, &look.name);
                        if resp.clicked() {
                            choice = Some((look.filter, look.strength, Some(look.adjust)));
                        }
                        if drag {
                            resp.dnd_set_drag_payload(super::LibraryDrag::Filter(look.filter, look.strength, Some(look.adjust)));
                            if resp.dragged() {
                                super::library::drag_preview(&ctx, &look.name);
                            }
                        }
                        resp.context_menu(|ui| {
                            if ui.button("Delete this look").clicked() {
                                remove = Some(i);
                                ui.close();
                            }
                        });
                    }
                });
                ui.colored_label(DIM, egui::RichText::new("Right click or long press a look to delete it").small());
            }
        });
        if let Some(i) = remove {
            self.looks.remove(i);
        }
        choice
    }

    /// "Save look": keeps a filter and adjustments to use again.
    fn save_look_ui(&mut self, ui: &mut Ui, look: SavedLook) {
        let plain = look.filter == Filter::None && look.adjust.is_identity();
        match &mut self.naming_look {
            None => {
                ui.horizontal_wrapped(|ui| {
                    let resp = ui.add_enabled(!plain, |ui: &mut Ui| chip(ui, false, "Save look"));
                    if resp.on_hover_text("Keep this filter and these adjustments to use on other clips and projects").clicked() {
                        self.naming_look = Some(self.looks.next_name());
                    }
                });
            }
            Some(name) => {
                let mut done = None;
                ui.horizontal_wrapped(|ui| {
                    let edit = ui.add(egui::TextEdit::singleline(name).desired_width(150.0).hint_text("Name"));
                    if !edit.has_focus() && !edit.lost_focus() {
                        edit.request_focus();
                    }
                    let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if widgets::primary_button(ui, "Save").clicked() || enter {
                        done = Some(true);
                    }
                    if ui.button("Cancel").clicked() {
                        done = Some(false);
                    }
                });
                match done {
                    Some(true) => {
                        let name = name.trim().to_owned();
                        let name = if name.is_empty() { self.looks.next_name() } else { name };
                        self.looks.add(SavedLook { name: name.clone(), ..look });
                        self.naming_look = None;
                        let ctx = ui.ctx().clone();
                        self.say(&ctx, format!("Saved \"{name}\" · find it under Filters → My looks"));
                    }
                    Some(false) => self.naming_look = None,
                    None => {}
                }
            }
        }
    }

    fn shape_ui(&mut self, ui: &mut Ui, id: u64) {
        let wide = self.wide;
        let (out_w, out_h) = self.project.settings.size();
        let Some(s) = self.project.shape_mut(id) else { return };
        chip_rows(ui, wide, "shape-kinds", |ui| {
            for kind in ShapeKind::ALL {
                if picture_button(ui, s.kind == kind, kind.label(), |p, r, c| paint_shape_icon(p, r, kind, c)).clicked() {
                    s.kind = kind;
                    if kind == ShapeKind::Line && s.stroke == 0.0 {
                        s.stroke = 0.012;
                    }
                }
            }
        });
        if s.kind != ShapeKind::Line {
            ui.horizontal_wrapped(|ui| {
                if chip(ui, s.filled, "Fill").clicked() {
                    s.filled = !s.filled;
                }
                if chip(ui, s.stroke > 0.0, "Outline").clicked() {
                    s.stroke = if s.stroke > 0.0 { 0.0 } else { 0.012 };
                }
            });
            if s.filled {
                ui.colored_label(DIM, "Fill colour");
                if let Some(c) = swatches(ui, s.fill) {
                    s.fill = c;
                }
            }
        }
        if s.stroke > 0.0 || s.kind == ShapeKind::Line {
            ui.colored_label(DIM, if s.kind == ShapeKind::Line { "Line colour" } else { "Outline colour" });
            if let Some(c) = swatches(ui, s.stroke_color) {
                s.stroke_color = c;
            }
            let pct = |v: f64, _: std::ops::RangeInclusive<usize>| format!("{:.1}%", v * 100.0);
            labelled(ui, "Thickness", egui::Slider::new(&mut s.stroke, 0.002..=0.06).custom_formatter(pct));
        }
        let pct = |v: f64, _: std::ops::RangeInclusive<usize>| format!("{:.0}%", v * 100.0);
        labelled(ui, "Width", egui::Slider::new(&mut s.w, 0.02..=2.0).logarithmic(true).custom_formatter(pct));
        if s.kind != ShapeKind::Line {
            labelled(ui, "Height", egui::Slider::new(&mut s.h, 0.02..=2.0).logarithmic(true).custom_formatter(pct));
        }
        labelled(ui, "Rotate", egui::Slider::new(&mut s.rotation, -180.0..=180.0).fixed_decimals(0).suffix("°"));
        labelled(ui, "Opacity", egui::Slider::new(&mut s.opacity, 0.0..=1.0).custom_formatter(pct));
        ui.horizontal(|ui| {
            if let Some((col, row)) = widgets::align_pad(ui) {
                let q = editor_core::compose::shape_quad(&editor_core::ShapeItem { x: 0.5, y: 0.5, ..s.clone() }, out_w as f32, out_h as f32);
                let span = |k: usize, size: f32| {
                    let (lo, hi) = q.iter().fold((f32::MAX, f32::MIN), |(lo, hi), p| (lo.min(p[k]), hi.max(p[k])));
                    (hi - lo) / size / 2.0
                };
                let place = |side: i8, half: f32| 0.5 + side as f32 * (0.5 - ALIGN_MARGIN - half).max(0.0);
                s.x = place(col, span(0, out_w as f32));
                s.y = place(row, span(1, out_h as f32));
            }
            ui.vertical(|ui| {
                ui.colored_label(DIM, "Position");
                ui.label(egui::RichText::new(format!("X {:.0}\nY {:.0}", s.x * out_w as f32, s.y * out_h as f32)).monospace());
                if chip(ui, false, "Make square").on_hover_text("Same width and height").clicked() {
                    s.h = s.w;
                }
            });
        });
    }
}

/// Speed chips and slider; true when changed.
fn speed_ui(ui: &mut Ui, speed: &mut f64) -> bool {
    let before = *speed;
    ui.horizontal_wrapped(|ui| {
        for s in [0.25, 0.5, 1.0, 1.5, 2.0, 4.0] {
            if chip(ui, *speed == s, &format!("{s}x")).clicked() {
                *speed = s;
            }
        }
    });
    fit_rail(ui, true, 420.0);
    ui.add(egui::Slider::new(speed, 0.25..=4.0).logarithmic(true).fixed_decimals(2).suffix("x"));
    *speed != before
}

/// The volume curve editor with its buttons.
fn curve_ui(ui: &mut Ui, sound: &mut SoundFx, range: (f64, f64), peaks: Option<&crate::waveform::Peaks>, volume: f32, playhead: Option<f64>, drag: &mut Option<usize>) {
    ui.label(egui::RichText::new("Volume curve").size(13.0).color(TEXT));
    ui.add(egui::Label::new(egui::RichText::new("Tap to add a point, drag to shape it, double tap to remove").small().color(DIM)).wrap());
    graphs::curve_editor(ui, sound, range, peaks, volume, playhead, drag);
    ui.horizontal_wrapped(|ui| {
        let len = range.1 - range.0;
        let edge = (len * 0.15).min(2.0);
        if chip(ui, false, "Fade in").clicked() {
            sound.envelope.retain(|p| p.t > range.0 + edge + 1e-3);
            sound.set_point(range.0, 0.0);
            sound.set_point(range.0 + edge, 1.0);
        }
        if chip(ui, false, "Fade out").clicked() {
            sound.envelope.retain(|p| p.t < range.1 - edge - 1e-3);
            sound.set_point(range.1 - edge, 1.0);
            sound.set_point(range.1, 0.0);
        }
        if chip(ui, false, "Dip in the middle").on_hover_text("Quieter in the middle, for a voice over").clicked() {
            sound.envelope.clear();
            let q = len / 4.0;
            for (t, g) in [(0.0, 1.0), (q * 0.8, 1.0), (q, 0.3), (3.0 * q, 0.3), (3.0 * q + q * 0.2, 1.0)] {
                sound.set_point(range.0 + t, g);
            }
        }
        if ui.add_enabled(!sound.envelope.is_empty(), |ui: &mut Ui| chip(ui, false, "Flat")).clicked() {
            sound.envelope.clear();
        }
    });
}

/// Equaliser, voice effects, echo and reverb.
fn sound_ui(ui: &mut Ui, sound: &mut SoundFx, eq_drag: &mut Option<usize>, wide: bool) {
    ui.label(egui::RichText::new("Equaliser").size(13.0).color(TEXT));
    graphs::eq_editor(ui, &mut sound.eq, eq_drag);
    chip_rows(ui, wide, "eq-presets", |ui| {
        for (name, gains) in EQ_PRESETS {
            if chip(ui, sound.eq == gains, name).clicked() {
                sound.eq = gains;
            }
        }
    });
    ui.add_space(4.0);
    ui.label(egui::RichText::new("Voice").size(13.0).color(TEXT));
    chip_rows(ui, wide, "voices", |ui| {
        for v in Voice::ALL {
            if chip(ui, sound.voice == v, v.label()).clicked() {
                sound.voice = v;
            }
        }
    });
    let pct = |v: f64, _: std::ops::RangeInclusive<usize>| format!("{:.0}%", v * 100.0);
    labelled(ui, "Echo", egui::Slider::new(&mut sound.echo, 0.0..=1.0).custom_formatter(pct));
    labelled(ui, "Reverb", egui::Slider::new(&mut sound.reverb, 0.0..=1.0).custom_formatter(pct));
    let plain = sound.eq == [0.0; 5] && sound.voice == Voice::None && sound.echo == 0.0 && sound.reverb == 0.0;
    if ui.add_enabled(!plain, |ui: &mut Ui| chip(ui, false, "Reset effects")).clicked() {
        sound.eq = [0.0; 5];
        sound.voice = Voice::None;
        (sound.echo, sound.reverb) = (0.0, 0.0);
    }
}

/// The mask: which shape, where, how big and how soft.
fn mask_ui(ui: &mut Ui, mask: &mut Option<Mask>, wide: bool) {
    chip_rows(ui, wide, "mask-shapes", |ui| {
        if picture_button(ui, mask.is_none(), "None", |p, r, c| mask_icon(p, r, None, c)).clicked() {
            *mask = None;
        }
        for shape in MaskShape::ALL {
            let selected = mask.is_some_and(|m| m.shape == shape);
            if picture_button(ui, selected, shape.label(), |p, r, c| mask_icon(p, r, Some(shape), c)).clicked() {
                // Keep where it was when only the shape changes.
                *mask = Some(match mask {
                    Some(m) => Mask { shape, ..*m },
                    None => Mask::new(shape),
                });
            }
        }
    });
    let Some(m) = mask else {
        ui.colored_label(DIM, "Shows only part of the picture: a circle for a face, a split for two clips side by side");
        return;
    };
    ui.colored_label(DIM, egui::RichText::new("Drag on the picture to move the mask while this is open").small());
    let pct = |v: f64, _: std::ops::RangeInclusive<usize>| format!("{:.0}%", v * 100.0);
    let signed = |v: f64, _: std::ops::RangeInclusive<usize>| format!("{:+.0}%", v * 100.0);
    if !matches!(m.shape, MaskShape::Linear) {
        let size_label = if m.shape == MaskShape::Band { "Band" } else { "Width" };
        if m.shape != MaskShape::Band {
            labelled(ui, size_label, egui::Slider::new(&mut m.w, 0.05..=3.0).logarithmic(true).custom_formatter(pct));
        }
        labelled(ui, if m.shape == MaskShape::Band { "Band" } else { "Height" }, egui::Slider::new(&mut m.h, 0.05..=3.0).logarithmic(true).custom_formatter(pct));
    }
    labelled(ui, "Left / right", egui::Slider::new(&mut m.x, -0.5..=0.5).custom_formatter(signed));
    labelled(ui, "Up / down", egui::Slider::new(&mut m.y, -0.5..=0.5).custom_formatter(signed));
    labelled(ui, "Rotate", egui::Slider::new(&mut m.rotation, -180.0..=180.0).fixed_decimals(0).suffix("°"));
    labelled(ui, "Feather", egui::Slider::new(&mut m.feather, 0.0..=1.0).custom_formatter(pct));
    ui.horizontal_wrapped(|ui| {
        if chip(ui, m.invert, "Invert").clicked() {
            m.invert = !m.invert;
        }
        if chip(ui, false, "Reset").clicked() {
            *m = Mask::new(m.shape);
        }
    });
}
