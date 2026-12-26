//! The settings each tool opens: a sheet above the tool row on phones, a
//! tab of the inspector on computers.

use super::{graphs, Editor, Selection};
use crate::lang::{decimal, t, tf};
use crate::looks::{SavedLook, Swatch};
use crate::widgets::{Hint, self, chip, degrees, pct, picture_button, seconds, signed, strong, switch, Slide, ACCENT, DIM, RAISED, TEXT};
use editor_core::compose::clip_quad;
use editor_core::{
    Adjust, Clip, ClipKind, Crop, Filter, FilterGroup, Fit, Mask, MaskShape, Orientation, Resolution, ShapeKind, SoundFx, Transform, Voice, MIN_CLIP,
};
use egui::ecolor::Hsva;
use egui::{pos2, vec2, Color32, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};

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
    /// A layer's opacity, and how it mixes with what is under it.
    Blend,
    Cutout,
    Settings,
    Mask,
    Sound,
    Shape,
    AddShape,
    Animate,
    Keys,
    Beats,
    Effect,
    /// The app's own sound effects.
    AddSound,
    /// What is said, line by line.
    Captions,
    /// What was copied gives its settings to the selection.
    PasteLook,
    /// Captions from speech, and the language that is spoken.
    Listen,
    /// Moments in which nobody speaks.
    Pauses,
    /// Going along with something in the video.
    Follow,
    /// A text read aloud.
    Read,
    /// A video made of all clips.
    Montage,
    /// All clips side by side.
    Arrange,
    Split,
    /// Shaky videos made calm.
    Steady,
    Language,
    Crop,
    Stickers,
    /// Speaking over the video.
    Record,
}

impl Sheet {
    /// The page this one was opened from.
    pub(crate) fn before(self) -> Sheet {
        match self {
            Sheet::Language => Sheet::Listen,
            Sheet::Listen => Sheet::Captions,
            _ => Sheet::None,
        }
    }

    pub(crate) fn title(self) -> &'static str {
        match self {
            Sheet::None => "",
            Sheet::Transform => "Size & position",
            Sheet::Adjust => "Adjust",
            Sheet::Speed => "Speed",
            Sheet::Volume => "Volume",
            Sheet::Fit => "Fill the frame",
            Sheet::Filter => "Filters",
            Sheet::Transition => "Transition",
            Sheet::Text => "Text",
            Sheet::Fade => "Fade",
            Sheet::Opacity => "Opacity",
            Sheet::Blend => "Blend",
            Sheet::Cutout => "Background",
            Sheet::Settings => "Format",
            Sheet::Mask => "Mask",
            Sheet::Sound => "Sound FX",
            Sheet::Shape => "Shape",
            Sheet::AddShape => "Add a shape",
            Sheet::Animate => "Animate",
            Sheet::Keys => "Keyframes",
            Sheet::Beats => "Beats",
            Sheet::Effect => "Effects",
            Sheet::AddSound => "Sounds",
            Sheet::Captions => "Captions",
            Sheet::PasteLook => "Paste look",
            Sheet::Listen => "Captions from speech",
            Sheet::Language => "Spoken language",
            Sheet::Crop => "Crop",
            Sheet::Stickers => "Stickers",
            Sheet::Pauses => "Cut out pauses",
            Sheet::Follow => "Follow",
            Sheet::Read => "Read aloud",
            Sheet::Montage => "Auto edit",
            Sheet::Arrange => "Arrange",
            Sheet::Split => "Split screen",
            Sheet::Steady => "Stabilise",
            Sheet::Record => "Voice-over",
        }
    }
}

/// Gap kept between an aligned item and the frame edge, as a fraction of
/// the frame.
pub(crate) const ALIGN_MARGIN: f32 = 0.04;

const COLORS: [[u8; 3]; 14] = [
    [255, 255, 255],
    [0, 0, 0],
    [120, 126, 138],
    [250, 204, 21],
    [251, 146, 60],
    [239, 68, 68],
    [244, 63, 94],
    [236, 72, 153],
    [168, 85, 247],
    [99, 102, 241],
    [59, 130, 246],
    [45, 212, 191],
    [34, 197, 94],
    [161, 98, 7],
];

/// Equaliser settings with a name.
const EQ_PRESETS: [(&str, [f32; 5]); 6] = [
    ("Flat", [0.0; 5]),
    ("Bass boost", [8.0, 4.0, 0.0, 0.0, 0.0]),
    ("Clear voice", [-6.0, -2.0, 2.0, 5.0, 2.0]),
    ("Bright", [0.0, 0.0, 0.0, 3.0, 7.0]),
    ("Warm", [3.0, 2.0, 0.0, -2.0, -4.0]),
    ("Lo-fi", [-10.0, 0.0, 4.0, -4.0, -12.0]),
];

/// How much quieter music gets under a voice: about 12 dB.
const DUCKED: f32 = 0.75;

/// The name of a group of settings.
pub(super) fn section(ui: &mut Ui, name: &str) {
    ui.label(egui::RichText::new(t(name)).font(strong(13.0)).color(TEXT));
}

/// Where something goes along one axis when it is lined up with a side
/// (-1, 0 or 1), given half its size, in shares of the frame.
pub(super) fn place_at(side: i8, half: f32) -> f32 {
    0.5 + side as f32 * (0.5 - ALIGN_MARGIN - half).max(0.0)
}

/// Colours to pick from, and a wheel for any other; returns the one picked.
/// `key` tells the rows of one panel apart.
pub(super) fn color_row(ui: &mut Ui, key: &str, current: [u8; 3]) -> Option<[u8; 3]> {
    let mut picked = None;
    let open_id = egui::Id::NULL.with(("own-colour", key));
    let mut own = ui.data(|d| d.get_temp::<bool>(open_id)).unwrap_or(false);
    let wide = !widgets::touch(ui.ctx());
    let size = if wide { 32.0 } else { widgets::FINGER };
    chip_rows(ui, wide, key, |ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        // Any colour: a ring of all of them.
        let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
        let r = size * 0.34;
        for k in 0..24 {
            let a = k as f32 * std::f32::consts::TAU / 24.0;
            let (d, e) = (Vec2::angled(a), Vec2::angled(a + 0.29));
            let quad = vec![rect.center() + d * r * 0.45, rect.center() + d * r, rect.center() + e * r, rect.center() + e * r * 0.45];
            ui.painter().add(egui::Shape::convex_polygon(quad, Hsva::new(k as f32 / 24.0, 0.85, 1.0, 1.0), Stroke::NONE));
        }
        if own {
            ui.painter().circle_stroke(rect.center(), size * 0.41, Stroke::new(2.5, ACCENT));
        }
        if resp.hint("Any colour").clicked() {
            own = !own;
        }
        for color in COLORS {
            let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
            let on = current == color;
            ui.painter().circle_filled(rect.center(), size * 0.34, Color32::from_rgb(color[0], color[1], color[2]));
            let ring = if on { Stroke::new(2.5, ACCENT) } else { Stroke::new(1.0, Color32::from_white_alpha(50)) };
            ui.painter().circle_stroke(rect.center(), size * if on { 0.41 } else { 0.34 }, ring);
            if resp.clicked() {
                picked = Some(color);
            }
        }
    });
    ui.data_mut(|d| d.insert_temp(open_id, own));
    if own {
        // Grey has no hue: remember the one last chosen.
        let hue_id = egui::Id::NULL.with(("own-colour-hsv", key));
        let [r, g, b] = picked.unwrap_or(current);
        let of = |h: Hsva| {
            let [r, g, b, _] = h.to_srgba_unmultiplied();
            [r, g, b]
        };
        let mut hsv = ui.data(|d| d.get_temp::<Hsva>(hue_id)).filter(|h| of(*h) == [r, g, b]).unwrap_or_else(|| Hsva::from_srgb([r, g, b]));
        let before = hsv;
        let strips: [(&str, &dyn Fn(Hsva, f32) -> Hsva); 3] = [
            ("Colour", &|_, v| Hsva::new(v, 1.0, 1.0, 1.0)),
            ("Strength", &|h, v| Hsva::new(h.h, v, h.v.max(0.4), 1.0)),
            ("Light", &|h, v| Hsva::new(h.h, h.s, v, 1.0)),
        ];
        for (k, (name, at)) in strips.into_iter().enumerate() {
            let value = [hsv.h, hsv.s, hsv.v][k];
            if let Some(v) = strip(ui, name, value, |v| at(before, v)) {
                match k {
                    0 => (hsv.h, hsv.s, hsv.v) = (v, if hsv.s < 0.05 { 1.0 } else { hsv.s }, if hsv.v < 0.05 { 1.0 } else { hsv.v }),
                    1 => hsv.s = v,
                    _ => hsv.v = v,
                }
            }
        }
        if hsv != before {
            picked = Some(of(hsv));
            ui.data_mut(|d| d.insert_temp(hue_id, hsv));
        }
    }
    picked
}

/// A bar of colours to slide along; returns the new place (0 to 1).
fn strip(ui: &mut Ui, name: &str, value: f32, color: impl Fn(f32) -> Hsva) -> Option<f32> {
    let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width().min(560.0), widgets::hit(ui)), Sense::click_and_drag());
    ui.painter().text(row.left_center(), egui::Align2::LEFT_CENTER, t(name), egui::FontId::proportional(13.0), DIM);
    let bar = Rect::from_min_max(pos2(row.left() + 82.0, row.center().y - 11.0), pos2(row.right() - 8.0, row.center().y + 11.0));
    let mut mesh = egui::Mesh::default();
    const N: u32 = 24;
    for k in 0..=N {
        let v = k as f32 / N as f32;
        let c: Color32 = color(v).into();
        let x = bar.left() + bar.width() * v;
        mesh.colored_vertex(pos2(x, bar.top()), c);
        mesh.colored_vertex(pos2(x, bar.bottom()), c);
        if k > 0 {
            let i = k * 2;
            mesh.add_triangle(i - 2, i - 1, i);
            mesh.add_triangle(i - 1, i, i + 1);
        }
    }
    ui.painter().add(egui::Shape::mesh(mesh));
    let knob = pos2(bar.left() + bar.width() * value.clamp(0.0, 1.0), bar.center().y);
    ui.painter().circle_filled(knob, 14.0, Color32::WHITE);
    ui.painter().circle_filled(knob, 11.0, color(value));
    let p = resp.interact_pointer_pos().filter(|_| resp.clicked() || resp.dragged())?;
    Some(((p.x - bar.left()) / bar.width()).clamp(0.0, 1.0))
}

/// Chips in a row that scrolls sideways (phones) or wraps onto more lines
/// (the side panel), so it never gets wider than its panel.
pub(crate) fn chip_rows(ui: &mut Ui, wrap: bool, id: &str, add: impl FnOnce(&mut Ui)) {
    if wrap {
        ui.horizontal_wrapped(add);
    } else {
        widgets::swipe_row(ui, id, widgets::PANEL, add);
    }
}

/// How much of a filter is applied.
fn strength_ui(ui: &mut Ui, strength: &mut f32) {
    Slide::new("Strength", 0.0..=1.0, &pct).neutral(1.0).ui(ui, strength);
}

/// Brightness, contrast and the other colour settings: all of them as
/// sliders on computers; on phones one at a time, chosen from a row.
/// The settings of light and colour. `auto` is whether they were set by
/// themselves, if that can be done here. Returns whether that was tapped.
fn adjust_ui(ui: &mut Ui, a: &mut Adjust, wide: bool, open: &mut AdjustOpen, auto: Option<bool>) -> bool {
    let colors = &mut a.colors;
    let mut all = [
        ("Brightness", &mut a.brightness),
        ("Contrast", &mut a.contrast),
        ("Saturation", &mut a.saturation),
        ("Warmth", &mut a.warmth),
        ("Tint", &mut a.tint),
        ("Highlights", &mut a.highlights),
        ("Shadows", &mut a.shadows),
        ("Sharpness", &mut a.sharpness),
        ("Matte", &mut a.fade),
        ("Vignette", &mut a.vignette),
        ("Grain", &mut a.grain),
    ];
    /// From here on they go from nothing to all.
    const ONE_WAY: usize = 7;
    let mut tapped = false;
    if wide {
        for (i, (label, value)) in all.into_iter().enumerate() {
            Slide::new(label, if i < ONE_WAY { -1.0 } else { 0.0 }..=1.0, &signed).neutral(0.0).ui(ui, value);
        }
        section(ui, "Single colours");
        single_colors(ui, colors, &mut open.color);
    } else {
        chip_rows(ui, false, "adjust", |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.add_space(-8.0);
            if let Some(on) = auto {
                let (rect, resp) = ui.allocate_exact_size(vec2(64.0, 74.0), Sense::click());
                let c = rect.center_top() + vec2(0.0, 28.0);
                let (fill, ink) = if on { (ACCENT, widgets::ON_ACCENT) } else { (RAISED, TEXT) };
                ui.painter().circle_filled(c, 22.0, fill);
                widgets::Icon::Magic.paint(ui.painter(), c, ink);
                widgets::caption(ui.painter(), rect.center_bottom() - vec2(0.0, 4.0), "Auto", 11.5, if on { ACCENT } else { TEXT }, rect.width() - 4.0);
                tapped = resp.clicked();
            }
            let (rect, resp) = ui.allocate_exact_size(vec2(76.0, 74.0), Sense::click());
            color_wheel(ui.painter(), rect.center_top() + vec2(0.0, 28.0), open.colors || colors.iter().any(|c| *c != Default::default()));
            widgets::caption(ui.painter(), rect.center_bottom() - vec2(0.0, 4.0), "Colours", 11.5, if open.colors { ACCENT } else { TEXT }, rect.width() - 4.0);
            widgets::named(&resp, ui, open.colors, t("Colours"));
            if resp.clicked() {
                open.colors = true;
            }
            for (i, (label, value)) in all.iter().enumerate() {
                let (rect, resp) = ui.allocate_exact_size(vec2(76.0, 74.0), Sense::click());
                let on = open.setting == i && !open.colors;
                let c = rect.center_top() + vec2(0.0, 28.0);
                let ink = if on { ACCENT } else { TEXT };
                let p = ui.painter();
                p.circle_filled(c, 22.0, if on { ACCENT.gamma_multiply(0.18) } else { RAISED });
                // How far it is turned, around the circle.
                let v = **value;
                if v != 0.0 {
                    let arc: Vec<egui::Pos2> = (0..=20).map(|k| -90f32 + 180.0 * v * k as f32 / 20.0).map(|a| c + Vec2::angled(a.to_radians()) * 22.0).collect();
                    p.add(egui::Shape::line(arc, Stroke::new(2.5, ACCENT)));
                    p.text(c, egui::Align2::CENTER_CENTER, signed(v as f64), strong(13.0), ink);
                } else {
                    adjust_icon(p, c, i, ink);
                }
                widgets::caption(p, rect.center_bottom() - vec2(0.0, 4.0), label, 11.5, ink, rect.width() - 4.0);
                widgets::named(&resp, ui, on, t(label));
                if resp.clicked() {
                    (open.setting, open.colors) = (i, false);
                    resp.scroll_to_me(None);
                }
            }
        });
        if open.colors {
            single_colors(ui, colors, &mut open.color);
        } else {
            let (label, value) = &mut all[open.setting];
            Slide::new(label, if open.setting < ONE_WAY { -1.0 } else { 0.0 }..=1.0, &signed).neutral(0.0).ui(ui, *value);
        }
    }
    tapped
}

/// What the page for colours shows: one setting on phones, and one of the
/// single colours.
#[derive(Default)]
pub(crate) struct AdjustOpen {
    setting: usize,
    colors: bool,
    color: usize,
}

/// A colour of the wheel, `hue` in degrees.
fn wheel(hue: f32) -> Color32 {
    let [r, g, b] = egui::ecolor::rgb_from_hsv((hue / 360.0, 0.72, 0.95)).map(|v| (v * 255.0) as u8);
    Color32::from_rgb(r, g, b)
}

/// The button for single colours: all of them in a ring.
fn color_wheel(p: &egui::Painter, c: egui::Pos2, on: bool) {
    p.circle_filled(c, 22.0, if on { ACCENT.gamma_multiply(0.18) } else { RAISED });
    for k in 0..8 {
        let at = c + Vec2::angled((k as f32 * 45.0 - 90.0).to_radians()) * 9.0;
        p.circle_filled(at, 3.4, wheel(Adjust::COLORS[k].1));
    }
}

/// One colour of the picture on its own: which one, and what becomes of it.
fn single_colors(ui: &mut Ui, all: &mut [editor_core::Shift; 8], open: &mut usize) {
    let size = widgets::hit(ui);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        let width = (ui.available_width() / 8.0).min(size + 8.0);
        for (k, (name, hue)) in Adjust::COLORS.into_iter().enumerate() {
            let (rect, resp) = ui.allocate_exact_size(vec2(width, size), Sense::click());
            let (p, c, r) = (ui.painter(), rect.center(), (width / 2.0 - 5.0).min(13.0));
            p.circle_filled(c, r, wheel(hue));
            if *open == k {
                p.circle_stroke(c, r + 3.5, Stroke::new(2.0, TEXT));
            }
            // A point in those that were changed.
            if all[k] != Default::default() {
                p.circle_filled(c, 3.5, Color32::from_black_alpha(190));
            }
            if resp.hint(name).clicked() {
                *open = k;
            }
        }
    });
    let s = &mut all[(*open).min(7)];
    for (label, value) in [("Hue", &mut s.hue), ("Saturation", &mut s.saturation), ("Lightness", &mut s.light)] {
        Slide::new(label, -1.0..=1.0, &signed).neutral(0.0).ui(ui, value);
    }
}

/// Small drawings for the colour settings, in their order.
fn adjust_icon(p: &egui::Painter, c: egui::Pos2, which: usize, color: Color32) {
    let s = Stroke::new(1.8, color);
    let half = |right: bool| {
        let pts: Vec<egui::Pos2> = (0..=12).map(|k| (-90.0 + k as f32 * 15.0f32).to_radians()).map(|a| c + vec2(a.cos() * if right { 8.0 } else { -8.0 }, a.sin() * 8.0)).collect();
        p.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
    };
    match which {
        0 => {
            p.circle_stroke(c, 4.5, s);
            for k in 0..8 {
                let d = Vec2::angled(k as f32 * std::f32::consts::FRAC_PI_4);
                p.line_segment([c + d * 7.5, c + d * 10.0], s);
            }
        }
        1 => {
            p.circle_stroke(c, 8.0, s);
            half(true);
        }
        2 | 3 => {
            // A drop of paint; a thermometer.
            if which == 2 {
                p.add(egui::Shape::convex_polygon(vec![c + vec2(0.0, -10.0), c + vec2(6.0, 0.5), c + vec2(-6.0, 0.5)], color, Stroke::NONE));
                p.circle_filled(c + vec2(0.0, 3.0), 6.5, color);
            } else {
                p.line_segment([c + vec2(0.0, -9.0), c + vec2(0.0, 5.0)], Stroke::new(4.0, color));
                p.circle_filled(c + vec2(0.0, 6.0), 4.5, color);
                for y in [-8.0, -4.0, 0.0] {
                    p.line_segment([c + vec2(4.5, y), c + vec2(8.0, y)], s);
                }
            }
        }
        4 => {
            p.circle_stroke(c + vec2(-3.5, 0.0), 6.0, s);
            p.circle_stroke(c + vec2(3.5, 0.0), 6.0, s);
        }
        7 => {
            // An edge.
            p.add(egui::Shape::closed_line(vec![c + vec2(0.0, -9.0), c + vec2(9.0, 7.0), c + vec2(-9.0, 7.0)], s));
            p.add(egui::Shape::convex_polygon(vec![c + vec2(0.0, -9.0), c + vec2(9.0, 7.0), c + vec2(0.0, 7.0)], color, Stroke::NONE));
        }
        8 => {
            // Something that gets lighter downwards.
            for (k, y) in [-7.5, -2.5, 2.5, 7.5].into_iter().enumerate() {
                p.line_segment([c + vec2(-8.0, y), c + vec2(8.0, y)], Stroke::new(3.6 - k as f32, color));
            }
        }
        9 => {
            // A light middle in a frame.
            p.rect_stroke(egui::Rect::from_center_size(c, vec2(20.0, 16.0)), 3, s, StrokeKind::Middle);
            p.circle_filled(c, 4.5, color);
        }
        10 => {
            for (x, y) in [(-7.0, -6.0), (0.0, -7.5), (6.5, -5.0), (-3.5, -1.0), (3.5, 0.0), (-7.5, 4.0), (0.0, 5.0), (7.0, 5.5), (-2.5, 9.0)] {
                p.circle_filled(c + vec2(x, y), 1.5, color);
            }
        }
        _ => {
            // Light parts, dark parts.
            p.circle_stroke(c, 8.0, s);
            half(which == 6);
            for y in [-4.0, 0.0, 4.0] {
                let x = if which == 5 { 1.0 } else { -1.0 };
                p.line_segment([c + vec2(2.0 * x, y), c + vec2(6.0 * x, y)], Stroke::new(1.2, color));
            }
        }
    }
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

impl Editor {
    /// Timeline start of the selected clip (main track or layer).
    pub(super) fn clip_start(&self, id: u64) -> f64 {
        match self.project.clip_index(id) {
            Some(i) => self.project.layout()[i].start,
            None => self.project.overlay(id).map_or(0.0, |o| o.start),
        }
    }

    pub(crate) fn sheet_ui(&mut self, ui: &mut Ui) {
        let wide = self.wide;
        match (self.sheet, self.selection) {
            (Sheet::Settings, _) => self.settings_ui(ui),
            (Sheet::Stickers, _) => self.stickers_ui(ui),
            (Sheet::AddSound, _) => self.sounds_ui(ui),
            (Sheet::Captions, _) => self.captions_ui(ui),
            (Sheet::Listen, _) => self.listen_ui(ui),
            (Sheet::PasteLook, _) if self.can_paste_look() => self.paste_look_ui(ui),
            (Sheet::Language, _) => self.language_ui(ui),
            (Sheet::Record, _) => self.voice_ui(ui),
            (Sheet::Pauses, selection) => self.pauses_ui(ui, selection),
            (Sheet::Steady, Selection::Clip(id) | Selection::Overlay(id)) => self.steady_ui(ui, id),
            (Sheet::Montage, _) => self.montage_ui(ui),
            (Sheet::Arrange, _) => self.arrange_ui(ui),
            (Sheet::Split, _) => self.split_ui(ui),
            (Sheet::Read, Selection::Text(_)) => self.read_ui(ui),
            (Sheet::Follow, Selection::Clip(_) | Selection::Overlay(_) | Selection::Text(_) | Selection::Shape(_)) => self.follow_ui(ui),
            (Sheet::AddShape, _) => {
                if wide {
                    widgets::note(ui, "Boxes, circles and arrows to point things out, or banners behind text");
                }
                ui.horizontal_wrapped(|ui| {
                    for kind in ShapeKind::ALL {
                        if picture_button(ui, false, kind.label(), |p, r, c| paint_shape_icon(p, r, kind, c)).clicked() {
                            self.add_shape(kind);
                        }
                    }
                });
            }
            (Sheet::Transform, Selection::Clip(id) | Selection::Overlay(id)) => self.transform_ui(ui, id),
            (Sheet::Crop, Selection::Clip(id) | Selection::Overlay(id)) => self.crop_ui(ui, id),
            (Sheet::Animate, Selection::Clip(_) | Selection::Overlay(_) | Selection::Text(_) | Selection::Shape(_)) => self.animate_ui(ui),
            (Sheet::Keys, Selection::Clip(_) | Selection::Overlay(_) | Selection::Text(_) | Selection::Shape(_)) => self.keyframes_ui(ui),
            (Sheet::Adjust, Selection::Clip(id) | Selection::Overlay(id)) => {
                let Some(on) = self.project.any_clip(id).map(|c| self.is_auto(c)) else { return };
                let mut tapped = false;
                if wide {
                    tapped = ui.add_enabled_ui(!self.auto_busy(), |ui| widgets::wide_icon_button(ui, Some(widgets::Icon::Magic), if on { "Without auto" } else { "Auto" }, false).clicked()).inner;
                    ui.add_space(widgets::gap::S);
                }
                let open = &mut self.adjust_open;
                let Some(c) = self.project.any_clip_mut(id) else { return };
                tapped |= adjust_ui(ui, &mut c.adjust, wide, open, Some(on));
                let look = SavedLook { name: String::new(), filter: c.filter, strength: c.filter_strength, adjust: c.adjust };
                if tapped && !self.auto_busy() {
                    self.auto_one(ui.ctx(), id);
                }
                self.look_actions(ui, look);
            }
            (Sheet::Adjust, Selection::Filter(id)) => {
                let open = &mut self.adjust_open;
                let Some(f) = self.project.filter_item_mut(id) else { return };
                if wide {
                    widgets::note(ui, "Changes the colours of everything under this filter");
                }
                adjust_ui(ui, &mut f.adjust, wide, open, None);
                let look = SavedLook { name: String::new(), filter: f.filter, strength: f.strength, adjust: f.adjust };
                self.look_actions(ui, look);
            }
            (Sheet::Filter, Selection::Clip(id) | Selection::Overlay(id)) => self.filter_ui(ui, id),
            (Sheet::Filter, Selection::Filter(id)) => self.filter_item_ui(ui, id),
            (Sheet::Effect, Selection::Filter(id)) => self.effect_ui(ui, id),
            (Sheet::Speed, Selection::Clip(id) | Selection::Overlay(id)) => self.clip_speed_ui(ui, id),
            (Sheet::Speed, Selection::Audio(id)) => self.sound_speed_ui(ui, id),
            (Sheet::Beats, Selection::Audio(id)) => self.beats_ui(ui, id),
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
                let mut all = None;
                ui.horizontal(|ui| {
                    for (f, name) in [(Fit::Fit, "Whole"), (Fit::Fill, "Fill"), (Fit::Blur, "Blur")] {
                        if picture_button(ui, c.fit == f, name, |p, r, ink| fit_icon(p, r, f, ink)).clicked() {
                            c.fit = f;
                        }
                    }
                });
                widgets::note(ui, match c.fit {
                    Fit::Fit => "The whole picture, with black around it",
                    Fit::Fill => "Fills the frame; the edges are cut off",
                    Fit::Blur => "The whole picture over a blurred copy of itself",
                });
                if chip(ui, false, "Use for all clips").clicked() {
                    all = Some(c.fit);
                }
                if let Some(fit) = all {
                    self.project.clips.iter_mut().for_each(|c| c.fit = fit);
                    let ctx = ui.ctx().clone();
                    self.say(&ctx, "Every clip fills the frame the same way now");
                }
            }
            (Sheet::Transition, Selection::Clip(id)) => self.transition_ui(ui, id),
            (Sheet::Text, Selection::Text(id)) => self.text_ui(ui, id),
            (Sheet::Shape, Selection::Shape(id)) => self.shape_ui(ui, id),
            (Sheet::Fade, Selection::Audio(id)) => {
                let Some(a) = self.project.audio_mut(id) else { return };
                Slide::new("Fade in", 0.0..=5.0, &seconds).ui(ui, &mut a.fade_in);
                Slide::new("Fade out", 0.0..=5.0, &seconds).ui(ui, &mut a.fade_out);
            }
            (Sheet::Blend, Selection::Overlay(id)) => self.blend_ui(ui, id),
            (Sheet::Opacity, Selection::Clip(id) | Selection::Overlay(id)) => {
                if let Some(c) = self.project.any_clip_mut(id) {
                    Slide::new("Opacity", 0.0..=1.0, &pct).neutral(1.0).ui(ui, &mut c.opacity);
                }
            }
            (Sheet::Cutout, Selection::Clip(id) | Selection::Overlay(id)) => self.background_ui(ui, id),
            (Sheet::Mask, Selection::Clip(id) | Selection::Overlay(id)) => {
                let Some(c) = self.project.any_clip_mut(id) else { return };
                mask_ui(ui, &mut c.mask, wide);
            }
            _ => self.sheet = Sheet::None,
        }
    }

    fn transform_ui(&mut self, ui: &mut Ui, id: u64) {
        let (out_w, out_h) = self.project.settings.size();
        let (out_w, out_h) = (out_w as f32, out_h as f32);
        let Some(c) = self.project.any_clip_mut(id) else { return };
        ui.horizontal(|ui| {
            // Tap a target to snap the picture to that corner, edge or the
            // centre, keeping a small margin.
            if let Some((col, row)) = widgets::align_pad(ui) {
                let centred = Clip { xform: Transform { x: 0.0, y: 0.0, ..c.xform }, ..c.clone() };
                let q = clip_quad(&centred, out_w, out_h);
                let half = |k: usize, span: f32| {
                    let (lo, hi) = q.iter().fold((f32::MAX, f32::MIN), |(lo, hi), p| (lo.min(p[k]), hi.max(p[k])));
                    (hi - lo) / span / 2.0
                };
                c.xform.x = place_at(col, half(0, out_w)) - 0.5;
                c.xform.y = place_at(row, half(1, out_h)) - 0.5;
            }
            ui.vertical(|ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(8.0, if widgets::touch(ui.ctx()) { 0.0 } else { 8.0 });
                    if chip(ui, false, "Turn 90°").clicked() {
                        c.xform.rotation = ((c.xform.rotation / 90.0).round() * 90.0 + 90.0 + 180.0).rem_euclid(360.0) - 180.0;
                    }
                    if chip(ui, c.xform.mirror, "Mirror").clicked() {
                        c.xform.mirror = !c.xform.mirror;
                    }
                    if chip(ui, false, "Fill").hint("Just big enough to cover the frame").clicked() {
                        let scale = editor_core::compose::cover_scale(c, out_w, out_h);
                        c.xform = Transform { x: 0.0, y: 0.0, scale, ..c.xform };
                    }
                    if ui.add_enabled(!c.xform.is_identity(), |ui: &mut Ui| chip(ui, false, "Reset")).clicked() {
                        c.xform = Transform::default();
                    }
                });
            });
        });
        Slide::new("Size", 0.1..=5.0, &pct).log().neutral(1.0).ui(ui, &mut c.xform.scale);
        Slide::new("Rotate", -180.0..=180.0, &degrees).neutral(0.0).ui(ui, &mut c.xform.rotation);
        if !self.wide {
            // Fingers move it on the picture.
            return;
        }
        // Shown as the centre's position in output pixels.
        let (at_x, at_y) = (|v: f64| format!("{:.0}", (0.5 + v) * out_w as f64), |v: f64| format!("{:.0}", (0.5 + v) * out_h as f64));
        Slide::new("Across", -1.0..=1.0, &at_x).neutral(0.0).ui(ui, &mut c.xform.x);
        Slide::new("Down", -1.0..=1.0, &at_y).neutral(0.0).ui(ui, &mut c.xform.y);
    }

    /// Shapes for the crop; its edges are dragged on the picture itself.
    fn crop_ui(&mut self, ui: &mut Ui, id: u64) {
        let wide = self.wide;
        let frame = self.project.settings.aspect();
        let Some(c) = self.project.any_clip_mut(id) else { return };
        let now = c.crop.unwrap_or(Crop::FULL);
        let (w, h) = (c.src_width, c.src_height);
        let shape = now.w * w as f32 / (now.h * h.max(1) as f32);
        chip_rows(ui, wide, "crops", |ui| {
            if chip(ui, now.is_full(), "Whole").clicked() {
                c.crop = None;
            }
            for (name, aspect) in [("Same as video", frame), ("1:1", 1.0), ("9:16", 9.0 / 16.0), ("4:5", 0.8), ("3:4", 0.75), ("4:3", 4.0 / 3.0), ("16:9", 16.0 / 9.0)] {
                if chip(ui, !now.is_full() && (shape / aspect - 1.0).abs() < 0.01, name).clicked() {
                    c.crop = Some(now.shaped(w, h, aspect)).filter(|k| !k.is_full());
                }
            }
        });
        widgets::note(ui, "Drag the edges on the picture, or drag inside to move the part that stays");
    }

    /// The project's shape, quality and frame rate, and how editing behaves.
    pub(crate) fn settings_ui(&mut self, ui: &mut Ui) {
        let wide = self.wide;
        let p = &mut self.project;
        // Each setting's name on its own line, so nothing breaks oddly in a
        // narrow panel.
        let heading = |ui: &mut Ui, text: String| {
            ui.add_space(2.0);
            ui.label(egui::RichText::new(t(&text)).size(12.5).color(DIM));
        };
        if wide {
            heading(ui, "Shape".into());
        }
        let width = if wide { widgets::cell(ui, 72.0, 8.0) } else { 72.0 };
        chip_rows(ui, wide, "shapes-of-video", |ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
            for o in Orientation::ALL {
                if format_tile(ui, p.settings.orientation == o, o, width).clicked() {
                    p.settings.orientation = o;
                }
            }
        });
        let (w, h) = p.settings.size();
        if !wide {
            // The size and frame rate are chosen when exporting.
            let mut snap = self.prefs.snap;
            switch(ui, "Snapping", "Things lock onto the playhead and each other", &mut snap);
            switch(ui, "Grid", "Lines over the picture for lining things up", &mut self.grid);
            let mut zones = self.prefs.safe_zones;
            if self.has_safe_zones() {
                switch(ui, "Safe zones", "About what the buttons of TikTok, Reels and Shorts cover", &mut zones);
            }
            if (snap, zones) != (self.prefs.snap, self.prefs.safe_zones) {
                (self.prefs.snap, self.prefs.safe_zones) = (snap, zones);
                self.save_prefs();
            }
            return;
        }
        heading(ui, tf!("Quality · {w} × {h} pixels", w = w, h = h));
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
        let start = self.clip_start(id);
        let t = self.time;
        let Some(c) = self.project.any_clip(id) else { return };
        if !c.has_audio || c.kind != ClipKind::Video {
            widgets::note(ui, "This clip has no sound");
            return;
        }
        if c.detached {
            widgets::note(ui, "This clip's sound was moved to the audio track: select it there to change it.");
            return;
        }
        if self.project.clips_muted && self.project.clip(id).is_some() {
            widgets::note(ui, "All clips are silent.");
            if widgets::wide_button(ui, "Hear the clips again").clicked() {
                self.project.clips_muted = false;
            }
            return;
        }
        let (path, range, playhead) = (c.path.clone(), (c.start, c.end), c.picture_at(t - start));
        let peaks = self.waveforms.get(&path);
        let mut extract = false;
        let mut all = None;
        let curve_drag = &mut self.curve_drag;
        let Some(c) = self.project.any_clip_mut(id) else { return };
        Slide::new("Volume", 0.0..=2.0, &pct).neutral(1.0).ui(ui, &mut c.volume);
        chip_rows(ui, self.wide, "volume-actions", |ui| {
            if chip(ui, c.volume == 0.0, "Mute").clicked() {
                c.volume = if c.volume == 0.0 { 1.0 } else { 0.0 };
            }
            if chip(ui, false, "Use for all clips").hint("Give every clip this volume").clicked() {
                all = Some(c.volume);
            }
            extract = chip(ui, false, "Extract audio").hint("Move the sound to the audio track").clicked();
        });
        curve_ui(ui, self.wide, &mut c.sound, range, peaks.as_deref(), c.volume, Some(playhead), curve_drag);
        let ctx = ui.ctx().clone();
        if let Some(v) = all {
            self.project.clips.iter_mut().for_each(|c| c.volume = v);
            self.say(&ctx, if v == 0.0 { "Every clip is muted now".to_owned() } else { tf!("Every clip is at {n}% now", n = format!("{:.0}", v * 100.0)) });
        }
        if extract {
            self.extract_audio(&ctx);
        }
    }

    fn audio_volume_ui(&mut self, ui: &mut Ui, id: u64) {
        let t = self.time;
        let Some(a) = self.project.audio.iter().find(|a| a.id == id) else { return };
        let (path, range, playhead) = (a.path.clone(), (a.src_in, a.src_out), a.source_time(t).clamp(a.src_in, a.src_out));
        let peaks = self.waveforms.get(&path);
        let curve_drag = &mut self.curve_drag;
        let Some(a) = self.project.audio_mut(id) else { return };
        Slide::new("Volume", 0.0..=2.0, &pct).neutral(1.0).ui(ui, &mut a.volume);
        chip_rows(ui, self.wide, "volume-actions", |ui| {
            if chip(ui, a.volume == 0.0, "Mute").clicked() {
                a.volume = if a.volume == 0.0 { 1.0 } else { 0.0 };
            }
            if chip(ui, false, "Background").hint("Quiet, for under a voice").clicked() {
                a.volume = 0.25;
            }
            // As loud as it can be without clipping (its loudest moment at
            // about 90%).
            let peak = peaks.as_ref().map(|p| p.max(range.0, range.1)).filter(|p| *p > 0.01);
            if ui.add_enabled(peak.is_some(), |ui: &mut Ui| chip(ui, false, "As loud as possible")).hint("Without distortion").clicked() {
                if let Some(peak) = peak {
                    a.volume = (0.9 / peak).clamp(0.0, 2.0);
                }
            }
        });
        let mut duck = a.duck > 0.0;
        if widgets::switch(ui, "Quieter while someone speaks", "Music makes room for voices and comes back after", &mut duck).changed() {
            a.duck = if duck { DUCKED } else { 0.0 };
        }
        curve_ui(ui, self.wide, &mut a.sound, range, peaks.as_deref(), a.volume, Some(playhead), curve_drag);
    }

    fn filter_ui(&mut self, ui: &mut Ui, id: u64) {
        let start = self.clip_start(id);
        let t = self.time;
        let Some(c) = self.project.any_clip(id) else { return };
        let source = (c.path.clone(), c.picture_at(t - start));
        let (current, strength, adjust) = (c.filter, c.filter_strength, c.adjust);
        let choice = self.filter_grid(ui, Some(source), current, strength, adjust);
        let Some(c) = self.project.any_clip_mut(id) else { return };
        if let Some((f, s, a)) = choice {
            c.filter = f;
            c.filter_strength = s;
            if let Some(a) = a {
                c.adjust = a;
            }
        }
        ui.add_enabled_ui(c.filter != Filter::None, |ui| strength_ui(ui, &mut c.filter_strength));
        let look = SavedLook { name: String::new(), filter: c.filter, strength: c.filter_strength, adjust: c.adjust };
        self.look_actions(ui, look);
    }

    /// The settings of a filter on its own row of the timeline: which
    /// filter, how strong, and how long.
    fn filter_item_ui(&mut self, ui: &mut Ui, id: u64) {
        // The previews show the main track's picture under the playhead.
        let t = self.time;
        let p = &self.project;
        let source = p.clip_at(t).map(|i| {
            let c = &p.clips[i];
            (c.path.clone(), c.picture_at(t - p.layout()[i].start))
        });
        let Some(f) = self.project.filter_item(id) else { return };
        let (current, strength, adjust) = (f.filter, f.strength, f.adjust);
        if self.wide {
            widgets::note(ui, "Colours everything under it on the timeline; drag its ends there to change when");
        }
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
        Slide::new("Length", MIN_CLIP..=60.0, &seconds).log().ui(ui, &mut f.duration);
        let look = SavedLook { name: String::new(), filter: f.filter, strength: f.strength, adjust: f.adjust };
        self.look_actions(ui, look);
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
        let tile = if self.wide { 64.0 } else { 70.0 };
        let wide = self.wide;
        let sense = if drag { Sense::click_and_drag() } else { Sense::click() };
        let show = |ui: &mut Ui, swatch: &Swatch, selected: bool, label: &str| -> egui::Response {
            widgets::picture_tile(ui, tile, self.previews.tile(swatch), selected, label, sense)
        };
        if !wide {
            // One row to swipe, a tab for every group.
            let mut names: Vec<&str> = vec!["All"];
            names.extend(FilterGroup::ALL.iter().map(|g| g.label()));
            if !self.looks.items.is_empty() {
                names.push("My looks");
            }
            self.filter_tab = self.filter_tab.min(names.len() - 1);
            if let Some(i) = widgets::tabs(ui, "filters", widgets::PANEL, &names, self.filter_tab) {
                self.filter_tab = i;
            }
            let tab = self.filter_tab;
            let mine = tab == FilterGroup::ALL.len() + 1;
            chip_rows(ui, false, "filter-row", |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if tab == 0 || mine {
                    for look in self.looks.items.iter().filter(|_| mine) {
                        let selected = current == look.filter && (strength - look.strength).abs() < 1e-3 && adjust == look.adjust;
                        let resp = show(ui, &Swatch::Saved(look.clone()), selected, &look.name);
                        if resp.clicked() {
                            choice = Some((look.filter, look.strength, Some(look.adjust)));
                        }
                    }
                }
                if !mine {
                    for f in Filter::ALL.into_iter().filter(|f| tab == 0 || *f == Filter::None || f.group() == FilterGroup::ALL[tab - 1]) {
                        if show(ui, &Swatch::Filter(f), current == f, f.label()).clicked() {
                            choice = Some((f, if f == current { strength } else { 1.0 }, None));
                        }
                    }
                }
            });
            return choice;
        }
        egui::ScrollArea::vertical().max_height(f32::INFINITY).id_salt("filters").show(ui, |ui| {
            for group in FilterGroup::ALL {
                ui.label(egui::RichText::new(t(group.label())).size(12.5).color(DIM));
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
                ui.label(egui::RichText::new(t("My looks")).size(12.5).color(DIM));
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
                            if ui.button(t("Delete this look")).clicked() {
                                remove = Some(i);
                                ui.close();
                            }
                        });
                    }
                });
                widgets::note(ui, "Right click or long press a look to delete it");
            }
        });
        if let Some(i) = remove {
            self.looks.remove(i);
        }
        choice
    }

    /// What can be done with a filter and adjustments: put them back, or keep
    /// them to use again.
    fn look_actions(&mut self, ui: &mut Ui, look: SavedLook) {
        let ctx = ui.ctx().clone();
        let plain = look.filter == Filter::None && look.adjust.is_identity();
        if let Some(name) = &mut self.naming_look {
            let mut done = None;
            ui.horizontal(|ui| {
                let room = ui.available_width() - 178.0;
                ui.allocate_ui(vec2(room.max(80.0), 44.0), |ui| widgets::text_input(ui, "look-name", name, "Name", false, false));
                if widgets::primary_button(ui, "Save").clicked() || ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    done = Some(true);
                }
                if ui.button(t("Cancel")).clicked() {
                    done = Some(false);
                }
            });
            match done {
                Some(true) => {
                    let name = name.trim().to_owned();
                    let name = if name.is_empty() { self.looks.next_name() } else { name };
                    self.looks.add(SavedLook { name: name.clone(), ..look });
                    self.naming_look = None;
                    self.say(&ctx, tf!("Saved “{name}”. It is in Filters, under My looks", name = name));
                }
                Some(false) => self.naming_look = None,
                None => {}
            }
            return;
        }
        chip_rows(ui, self.wide, "look-actions", |ui| {
            let reset = match self.sheet {
                Sheet::Adjust => !look.adjust.is_identity(),
                _ => false,
            };
            let several = self.project.clips.len() > 1 && matches!(self.selection, Selection::Clip(_));
            if self.sheet == Sheet::Adjust && several && ui.add_enabled(!self.auto_busy(), |ui: &mut Ui| chip(ui, false, "Auto for all clips")).clicked() {
                self.auto_all(&ctx);
            }
            if self.sheet == Sheet::Adjust && ui.add_enabled(reset, |ui: &mut Ui| chip(ui, false, "Reset")).clicked() {
                match self.selection {
                    Selection::Clip(id) | Selection::Overlay(id) => {
                        if let Some(c) = self.project.any_clip_mut(id) {
                            c.adjust = Adjust::default();
                        }
                    }
                    Selection::Filter(id) => {
                        if let Some(f) = self.project.filter_item_mut(id) {
                            f.adjust = Adjust::default();
                        }
                    }
                    _ => {}
                }
            }
            // A look that is saved already can be taken off the list again.
            let saved = |l: &SavedLook| l.filter == look.filter && (l.strength - look.strength).abs() < 1e-3 && l.adjust == look.adjust;
            if let Some(i) = self.looks.items.iter().position(saved).filter(|_| !self.wide) {
                if chip(ui, false, "Delete look").clicked() {
                    self.looks.remove(i);
                    self.say(&ctx, "Removed from My looks");
                }
                return;
            }
            let resp = ui.add_enabled(!plain, |ui: &mut Ui| chip(ui, false, "Save look"));
            if resp.hint("Keep this filter and these adjustments to use on other clips and projects").clicked() {
                self.naming_look = Some(self.looks.next_name());
            }
        });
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
        let line = s.kind == ShapeKind::Line;
        if !line {
            switch(ui, "Filled", "", &mut s.filled);
            if s.filled {
                if let Some(c) = color_row(ui, "shape-fill", s.fill) {
                    s.fill = c;
                }
            }
            let mut outline = s.stroke > 0.0;
            if switch(ui, "Outline", "", &mut outline).changed() {
                s.stroke = if outline { 0.012 } else { 0.0 };
            }
        }
        if s.stroke > 0.0 || line {
            if let Some(c) = color_row(ui, "shape-line", s.stroke_color) {
                s.stroke_color = c;
            }
            Slide::new("Thickness", 0.002..=0.06, &|v| format!("{}%", decimal(v * 100.0, 1))).ui(ui, &mut s.stroke);
        }
        Slide::new("Width", 0.02..=2.0, &pct).log().ui(ui, &mut s.w);
        if !line {
            Slide::new("Height", 0.02..=2.0, &pct).log().ui(ui, &mut s.h);
        }
        Slide::new("Rotate", -180.0..=180.0, &degrees).neutral(0.0).ui(ui, &mut s.rotation);
        Slide::new("Opacity", 0.0..=1.0, &pct).neutral(1.0).ui(ui, &mut s.opacity);
        ui.horizontal_wrapped(|ui| {
            if let Some((col, row)) = widgets::align_pad(ui) {
                let q = editor_core::compose::shape_quad(&editor_core::ShapeItem { x: 0.5, y: 0.5, ..s.clone() }, out_w as f32, out_h as f32);
                let span = |k: usize, size: f32| {
                    let (lo, hi) = q.iter().fold((f32::MAX, f32::MIN), |(lo, hi), p| (lo.min(p[k]), hi.max(p[k])));
                    (hi - lo) / size / 2.0
                };
                s.x = place_at(col, span(0, out_w as f32));
                s.y = place_at(row, span(1, out_h as f32));
            }
            if !line && chip(ui, false, "Equal sides").clicked() {
                s.h = s.w;
            }
        });
    }
}

/// A shape of video, drawn to scale.
pub(crate) fn format_tile(ui: &mut Ui, on: bool, o: Orientation, width: f32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 84.0), Sense::click());
    let p = ui.painter();
    p.rect_filled(rect, 12, if on { ACCENT.gamma_multiply(0.2) } else if resp.hovered() { RAISED.gamma_multiply(1.25) } else { RAISED });
    let ink = if on { ACCENT } else { TEXT };
    let (w, h) = o.ratio();
    let k = 32.0 / w.max(h) as f32;
    let shape = Rect::from_center_size(rect.center_top() + vec2(0.0, 26.0), vec2(w as f32, h as f32) * k);
    p.rect_stroke(shape, 3, Stroke::new(1.8, ink), StrokeKind::Middle);
    p.text(rect.center_bottom() - vec2(0.0, 21.0), egui::Align2::CENTER_BOTTOM, t(o.label()), strong(13.0), ink);
    widgets::caption(p, rect.center_bottom() - vec2(0.0, 7.0), o.caption(), 10.0, DIM, rect.width() - 6.0);
    if on {
        p.rect_stroke(rect, 12, Stroke::new(1.5, ACCENT), StrokeKind::Inside);
    }
    resp
}

/// How a wide picture sits in a tall frame.
fn fit_icon(p: &egui::Painter, rect: Rect, fit: Fit, ink: Color32) {
    let frame = Rect::from_center_size(rect.center(), vec2(20.0, 32.0));
    let picture = Rect::from_center_size(rect.center(), if fit == Fit::Fill { frame.size() } else { vec2(20.0, 12.0) });
    if fit == Fit::Blur {
        p.rect_filled(frame, 3, ink.gamma_multiply(0.3));
    }
    p.rect_filled(picture, if fit == Fit::Fill { 3 } else { 0 }, ink.gamma_multiply(0.85));
    p.rect_stroke(frame, 3, Stroke::new(1.6, ink), StrokeKind::Middle);
}

/// The volume curve editor with its buttons.
#[allow(clippy::too_many_arguments)]
fn curve_ui(ui: &mut Ui, wide: bool, sound: &mut SoundFx, range: (f64, f64), peaks: Option<&crate::waveform::Peaks>, volume: f32, playhead: Option<f64>, drag: &mut Option<usize>) {
    section(ui, "Volume over time");
    ui.add(egui::Label::new(egui::RichText::new(t("Tap to add a point, drag to shape it, double tap to remove")).small().color(DIM)).wrap());
    graphs::curve_editor(ui, sound, range, peaks, volume, playhead, drag);
    chip_rows(ui, wide, "curve-actions", |ui| {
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
        if chip(ui, false, "Dip in the middle").hint("Quieter in the middle, for a voice over").clicked() {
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
    let mut clean = sound.clean > 0.0;
    if widgets::switch(ui, "Remove noise", "Wind, hiss, traffic. Keeps speech only: music goes too", &mut clean).changed() {
        sound.clean = if clean { 1.0 } else { 0.0 };
    }
    section(ui, "Equaliser");
    graphs::eq_editor(ui, &mut sound.eq, eq_drag);
    chip_rows(ui, wide, "eq-presets", |ui| {
        for (name, gains) in EQ_PRESETS {
            if chip(ui, sound.eq == gains, name).clicked() {
                sound.eq = gains;
            }
        }
    });
    ui.add_space(4.0);
    section(ui, "Voice");
    chip_rows(ui, wide, "voices", |ui| {
        for v in Voice::ALL {
            if chip(ui, sound.voice == v, v.label()).clicked() {
                sound.voice = v;
            }
        }
    });
    Slide::new("Echo", 0.0..=1.0, &pct).ui(ui, &mut sound.echo);
    Slide::new("Reverb", 0.0..=1.0, &pct).ui(ui, &mut sound.reverb);
    let plain = sound.eq == [0.0; 5] && sound.voice == Voice::None && sound.echo == 0.0 && sound.reverb == 0.0 && sound.clean == 0.0;
    if ui.add_enabled(!plain, |ui: &mut Ui| chip(ui, false, "Reset effects")).clicked() {
        sound.eq = [0.0; 5];
        sound.voice = Voice::None;
        (sound.echo, sound.reverb, sound.clean) = (0.0, 0.0, 0.0);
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
        widgets::note(ui, "Shows only part of the picture: a circle for a face, a split for two clips side by side");
        return;
    };
    widgets::note(ui, "Drag on the picture to move the mask while this is open");
    let band = m.shape == MaskShape::Band;
    if m.shape != MaskShape::Linear {
        if !band {
            Slide::new("Width", 0.05..=3.0, &pct).log().ui(ui, &mut m.w);
        }
        Slide::new(if band { "Band" } else { "Height" }, 0.05..=3.0, &pct).log().ui(ui, &mut m.h);
    }
    Slide::new("Soft edge", 0.0..=1.0, &pct).ui(ui, &mut m.feather);
    Slide::new("Rotate", -180.0..=180.0, &degrees).neutral(0.0).ui(ui, &mut m.rotation);
    Slide::new("Across", -0.5..=0.5, &signed).neutral(0.0).ui(ui, &mut m.x);
    Slide::new("Down", -0.5..=0.5, &signed).neutral(0.0).ui(ui, &mut m.y);
    ui.horizontal_wrapped(|ui| {
        if chip(ui, m.invert, "Invert").clicked() {
            m.invert = !m.invert;
        }
        if chip(ui, false, "Reset").clicked() {
            *m = Mask::new(m.shape);
        }
    });
}
