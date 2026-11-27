//! Theme and small shared widgets.

use egui::{pos2, Color32, CornerRadius, FontId, Rect, Response, RichText, Sense, Stroke, StrokeKind, Ui, Vec2};

pub const BG: Color32 = Color32::from_rgb(16, 17, 20);
pub const PANEL: Color32 = Color32::from_rgb(27, 29, 34);
pub const RAISED: Color32 = Color32::from_rgb(42, 45, 52);
pub const ACCENT: Color32 = Color32::from_rgb(45, 212, 191);
pub const TEXT: Color32 = Color32::from_rgb(236, 238, 242);
pub const DIM: Color32 = Color32::from_rgb(150, 155, 165);
pub const DANGER: Color32 = Color32::from_rgb(248, 113, 113);

pub fn apply_theme(ctx: &egui::Context) {
    ctx.set_visuals(egui::Visuals::dark());
    ctx.all_styles_mut(|style| {
        use egui::TextStyle::*;
        style.text_styles.insert(Body, FontId::proportional(15.0));
        style.text_styles.insert(Button, FontId::proportional(15.0));
        style.text_styles.insert(Heading, FontId::proportional(24.0));
        style.text_styles.insert(Small, FontId::proportional(12.0));
        style.spacing.item_spacing = Vec2::new(8.0, 8.0);
        style.spacing.button_padding = Vec2::new(14.0, 10.0);
        style.spacing.interact_size = Vec2::new(44.0, 40.0);
        style.spacing.slider_width = 200.0;
        style.spacing.slider_rail_height = 6.0;
        // A plain mouse wheel scrolls rows that only scroll sideways (the
        // tool bar, the picker's folders).
        style.always_scroll_the_only_direction = true;
        let v = &mut style.visuals;
        v.handle_shape = egui::style::HandleShape::Circle;
        v.panel_fill = BG;
        v.window_fill = PANEL;
        v.override_text_color = Some(TEXT);
        v.selection.bg_fill = ACCENT.gamma_multiply(0.6);
        v.widgets.inactive.weak_bg_fill = RAISED;
        v.widgets.inactive.bg_fill = RAISED;
        v.widgets.hovered.weak_bg_fill = RAISED.gamma_multiply(1.2);
        v.widgets.active.weak_bg_fill = ACCENT.gamma_multiply(0.5);
        for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.noninteractive] {
            w.corner_radius = CornerRadius::same(10);
            w.bg_stroke = Stroke::NONE;
        }
    });
}

/// `m:ss.d`
pub fn fmt_time(t: f64) -> String {
    let t = t.max(0.0);
    format!("{}:{:04.1}", (t / 60.0) as u32, t % 60.0)
}

/// Texture coordinates that centre-crop a `tex` sized picture to the shape
/// of `target`.
pub fn crop_uv(tex: [usize; 2], target: Vec2) -> Rect {
    let image = tex[0] as f32 / tex[1].max(1) as f32;
    let wanted = target.x / target.y.max(1.0);
    if image > wanted {
        let m = (1.0 - wanted / image) / 2.0;
        Rect::from_min_max(pos2(m, 0.0), pos2(1.0 - m, 1.0))
    } else {
        let m = (1.0 - image / wanted) / 2.0;
        Rect::from_min_max(pos2(0.0, m), pos2(1.0, 1.0 - m))
    }
}

/// Draws a texture centre-cropped into `rect` with rounded corners.
pub fn rounded_image(painter: &egui::Painter, tex: &egui::TextureHandle, rect: egui::Rect, radius: u8) {
    let uv = crop_uv(tex.size(), rect.size());
    painter.add(egui::epaint::RectShape::filled(rect, radius, Color32::WHITE).with_texture(tex.id(), uv));
}

/// Files dragged onto the window from the desktop: `Some(paths)` once
/// they are dropped. While they hover, a hint saying what dropping does
/// covers the window.
pub fn dropped_files(ctx: &egui::Context, hint: &str) -> Option<Vec<std::path::PathBuf>> {
    let (hovering, dropped) =
        ctx.input(|i| (!i.raw.hovered_files.is_empty(), i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect::<Vec<_>>()));
    if hovering {
        let screen = ctx.content_rect();
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::NULL.with("drop-hint")));
        painter.rect_filled(screen, 0, Color32::from_black_alpha(185));
        painter.rect_stroke(screen.shrink(18.0), 18, Stroke::new(2.0, ACCENT), StrokeKind::Inside);
        Icon::Plus.paint(&painter, screen.center() - Vec2::new(0.0, 34.0), ACCENT);
        let galley = painter.layout(hint.to_owned(), FontId::proportional(17.0), TEXT, screen.width() - 80.0);
        painter.galley(screen.center() - Vec2::new(galley.size().x / 2.0, 6.0), galley, TEXT);
        ctx.request_repaint();
    }
    (!dropped.is_empty()).then_some(dropped)
}

/// A pill that is highlighted when selected.
pub fn chip(ui: &mut Ui, selected: bool, text: &str) -> Response {
    let (fill, color) = if selected { (ACCENT, Color32::BLACK) } else { (RAISED, TEXT) };
    ui.add(egui::Button::new(RichText::new(text).color(color)).fill(fill).corner_radius(18).min_size(Vec2::new(56.0, 40.0)))
}

/// A full-width filled button with centred text.
pub fn wide_button(ui: &mut Ui, text: &str) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 50.0), Sense::click());
    let fill = if !ui.is_enabled() {
        RAISED
    } else if resp.hovered() {
        ACCENT.gamma_multiply(0.85)
    } else {
        ACCENT
    };
    ui.painter().rect_filled(rect, 12, fill);
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, text, FontId::proportional(17.0), Color32::BLACK);
    resp
}

/// The filled call-to-action button.
pub fn primary_button(ui: &mut Ui, text: &str) -> Response {
    ui.add(egui::Button::new(RichText::new(text).color(Color32::BLACK).strong()).fill(ACCENT).min_size(Vec2::new(72.0, 40.0)))
}

/// Square toolbar button: a drawn icon above a caption.
pub fn tool_button(ui: &mut Ui, icon: Icon, label: &str, active: bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(62.0, 58.0), Sense::click());
    let color = if !ui.is_enabled() {
        DIM.gamma_multiply(0.5)
    } else if active {
        ACCENT
    } else {
        TEXT
    };
    if resp.hovered() || active {
        ui.painter().rect_filled(rect, 10, RAISED);
    }
    let c = rect.center_top() + Vec2::new(0.0, 22.0);
    icon.paint(ui.painter(), c, color);
    ui.painter().text(rect.center_bottom() - Vec2::new(0.0, 6.0), egui::Align2::CENTER_BOTTOM, label, FontId::proportional(11.5), color);
    resp
}

/// Icons are drawn with lines so they look the same on every device,
/// whatever fonts it has.
#[derive(Clone, Copy, PartialEq)]
pub enum Icon {
    Plus,
    Text,
    Music,
    Split,
    Trash,
    Speed,
    Volume,
    Fit,
    Filter,
    Transition,
    Left,
    Right,
    Fade,
    Back,
    Undo,
    Redo,
    Play,
    Pause,
    Transform,
    Adjust,
    Copy,
    Layers,
    Opacity,
    Cutout,
    Front,
    Backward,
    Grid,
    Magnet,
    Check,
    Close,
    Open,
    Folder,
    Warning,
    /// A strip of film: the main track.
    Film,
    /// A square and a circle: shapes.
    Shape,
    Paste,
    /// A copy of something kept aside.
    Clipboard,
    /// A picture with a round window: masks.
    Mask,
    /// Sliders of an equaliser.
    Equaliser,
    /// A sound wave leaving a film strip: extract audio.
    Extract,
    /// Three dots: more actions.
    More,
}

impl Icon {
    pub fn paint(self, p: &egui::Painter, c: egui::Pos2, color: Color32) {
        let s = Stroke::new(2.0, color);
        let v = |x: f32, y: f32| c + Vec2::new(x, y);
        let line = |a: (f32, f32), b: (f32, f32)| {
            p.line_segment([v(a.0, a.1), v(b.0, b.1)], s);
        };
        let rect = |x0: f32, y0: f32, x1: f32, y1: f32| {
            p.rect_stroke(egui::Rect::from_min_max(v(x0, y0), v(x1, y1)), 2, s, StrokeKind::Middle);
        };
        match self {
            Icon::Plus => {
                line((-8.0, 0.0), (8.0, 0.0));
                line((0.0, -8.0), (0.0, 8.0));
            }
            Icon::Text => {
                line((-7.0, -8.0), (7.0, -8.0));
                line((0.0, -8.0), (0.0, 8.0));
                line((-3.0, 8.0), (3.0, 8.0));
            }
            Icon::Music => {
                p.circle_filled(v(-5.0, 6.0), 3.5, color);
                line((-1.5, 6.0), (-1.5, -8.0));
                line((-1.5, -8.0), (7.0, -5.0));
            }
            Icon::Split => {
                line((0.0, -10.0), (0.0, 10.0));
                rect(-10.0, -5.0, -3.0, 5.0);
                rect(3.0, -5.0, 10.0, 5.0);
            }
            Icon::Trash => {
                line((-8.0, -6.0), (8.0, -6.0));
                line((-3.0, -9.0), (3.0, -9.0));
                rect(-6.0, -6.0, 6.0, 9.0);
            }
            Icon::Speed => {
                p.circle_stroke(c, 9.0, s);
                line((0.0, 0.0), (5.0, -5.0));
            }
            Icon::Volume => {
                rect(-9.0, -3.0, -4.0, 3.0);
                line((-4.0, -3.0), (2.0, -8.0));
                line((2.0, -8.0), (2.0, 8.0));
                line((2.0, 8.0), (-4.0, 3.0));
                line((6.0, -4.0), (6.0, 4.0));
            }
            Icon::Fit => {
                rect(-9.0, -9.0, 9.0, 9.0);
                rect(-9.0, -4.0, 9.0, 4.0);
            }
            Icon::Filter => {
                p.circle_stroke(v(-4.0, -3.0), 6.0, s);
                p.circle_stroke(v(4.0, -3.0), 6.0, s);
                p.circle_stroke(v(0.0, 4.0), 6.0, s);
            }
            Icon::Transition => {
                rect(-10.0, -7.0, -1.0, 7.0);
                line((1.0, -7.0), (10.0, -7.0));
                line((10.0, -7.0), (10.0, 7.0));
                line((10.0, 7.0), (1.0, 7.0));
                line((1.0, 7.0), (1.0, -7.0));
                line((-10.0, 7.0), (-1.0, -7.0));
            }
            Icon::Left | Icon::Back => {
                line((4.0, -8.0), (-4.0, 0.0));
                line((-4.0, 0.0), (4.0, 8.0));
            }
            Icon::Right => {
                line((-4.0, -8.0), (4.0, 0.0));
                line((4.0, 0.0), (-4.0, 8.0));
            }
            Icon::Fade => {
                line((-9.0, 7.0), (0.0, -7.0));
                line((0.0, -7.0), (9.0, 7.0));
                line((-9.0, 7.0), (9.0, 7.0));
            }
            Icon::Undo | Icon::Redo => {
                let d = if self == Icon::Undo { 1.0 } else { -1.0 };
                line((-8.0 * d, -2.0), (-3.0 * d, -7.0));
                line((-8.0 * d, -2.0), (-3.0 * d, 3.0));
                line((-8.0 * d, -2.0), (4.0 * d, -2.0));
                line((4.0 * d, -2.0), (8.0 * d, 2.0));
                line((8.0 * d, 2.0), (4.0 * d, 6.0));
                line((4.0 * d, 6.0), (-2.0 * d, 6.0));
            }
            Icon::Transform => {
                // A frame with corner handles.
                rect(-7.0, -7.0, 7.0, 7.0);
                for (x, y) in [(-7.0, -7.0), (7.0, -7.0), (7.0, 7.0), (-7.0, 7.0)] {
                    p.circle_filled(v(x, y), 3.0, color);
                }
            }
            Icon::Adjust => {
                // Three sliders.
                for (y, knob) in [(-7.0, 3.0), (0.0, -4.0), (7.0, 1.0)] {
                    line((-9.0, y), (9.0, y));
                    p.circle_filled(v(knob, y), 3.0, color);
                }
            }
            Icon::Copy => {
                rect(-8.0, -8.0, 3.0, 3.0);
                rect(-3.0, -3.0, 8.0, 8.0);
            }
            Icon::Layers => {
                rect(-9.0, -3.0, 4.0, 9.0);
                rect(-4.0, -9.0, 9.0, 3.0);
            }
            Icon::Film => {
                rect(-9.0, -7.0, 9.0, 7.0);
                for x in [-5.0, 0.0, 5.0] {
                    p.rect_filled(egui::Rect::from_center_size(v(x, -4.5), Vec2::splat(2.2)), 0, color);
                    p.rect_filled(egui::Rect::from_center_size(v(x, 4.5), Vec2::splat(2.2)), 0, color);
                }
            }
            Icon::Opacity => {
                p.circle_stroke(c, 9.0, s);
                p.add(egui::Shape::convex_polygon(vec![v(0.0, -9.0), v(6.4, -6.4), v(9.0, 0.0), v(6.4, 6.4), v(0.0, 9.0)], color, Stroke::NONE));
            }
            Icon::Cutout => {
                // A figure inside a dashed frame.
                for i in 0..3 {
                    let o = -9.0 + i as f32 * 7.0;
                    line((o, -9.0), (o + 4.0, -9.0));
                    line((o, 9.0), (o + 4.0, 9.0));
                    line((-9.0, o), (-9.0, o + 4.0));
                    line((9.0, o), (9.0, o + 4.0));
                }
                p.circle_filled(v(0.0, -2.5), 3.0, color);
                line((-4.5, 6.0), (0.0, 2.0));
                line((0.0, 2.0), (4.5, 6.0));
            }
            Icon::Front | Icon::Backward => {
                let d = if self == Icon::Front { -1.0 } else { 1.0 };
                line((0.0, -8.0 * d), (0.0, 8.0 * d));
                line((0.0, 8.0 * d), (-6.0, 2.0 * d));
                line((0.0, 8.0 * d), (6.0, 2.0 * d));
            }
            Icon::Grid => {
                rect(-9.0, -9.0, 9.0, 9.0);
                line((-3.0, -9.0), (-3.0, 9.0));
                line((3.0, -9.0), (3.0, 9.0));
                line((-9.0, -3.0), (9.0, -3.0));
                line((-9.0, 3.0), (9.0, 3.0));
            }
            Icon::Magnet => {
                // A horseshoe magnet, poles up.
                let points: Vec<egui::Pos2> =
                    (0..=12).map(|k| std::f32::consts::PI * k as f32 / 12.0).map(|a| v(-6.0 * a.cos(), 1.0 + 6.0 * a.sin())).collect();
                p.add(egui::Shape::line(points, s));
                line((-6.0, 1.0), (-6.0, -8.0));
                line((6.0, 1.0), (6.0, -8.0));
                p.rect_filled(egui::Rect::from_min_max(v(-8.0, -9.5), v(-4.0, -5.5)), 1, color);
                p.rect_filled(egui::Rect::from_min_max(v(4.0, -9.5), v(8.0, -5.5)), 1, color);
            }
            Icon::Check => {
                p.add(egui::Shape::line(vec![v(-6.0, 0.5), v(-2.0, 4.5), v(6.5, -4.5)], Stroke::new(2.4, color)));
            }
            Icon::Close => {
                line((-6.0, -6.0), (6.0, 6.0));
                line((6.0, -6.0), (-6.0, 6.0));
            }
            Icon::Open => {
                // A play triangle inside a frame.
                rect(-9.0, -7.0, 9.0, 7.0);
                p.add(egui::Shape::convex_polygon(vec![v(-3.0, -4.0), v(4.0, 0.0), v(-3.0, 4.0)], color, Stroke::NONE));
            }
            Icon::Folder => {
                p.rect_filled(egui::Rect::from_min_max(v(-11.0, -6.0), v(11.0, 9.0)), 3, color);
                p.rect_filled(egui::Rect::from_min_max(v(-11.0, -9.0), v(-2.0, -4.0)), 2, color);
            }
            Icon::Warning => {
                p.add(egui::Shape::convex_polygon(vec![v(0.0, -8.0), v(8.0, 7.0), v(-8.0, 7.0)], color, Stroke::NONE));
                p.line_segment([v(0.0, -3.0), v(0.0, 2.0)], Stroke::new(2.0, Color32::BLACK));
                p.circle_filled(v(0.0, 4.5), 1.1, Color32::BLACK);
            }
            Icon::Play => {
                p.add(egui::Shape::convex_polygon(vec![v(-6.0, -9.0), v(9.0, 0.0), v(-6.0, 9.0)], color, Stroke::NONE));
            }
            Icon::Shape => {
                p.rect_stroke(egui::Rect::from_min_max(v(-9.0, -9.0), v(2.0, 2.0)), 1, s, StrokeKind::Middle);
                p.circle_filled(v(4.0, 4.0), 5.5, color);
            }
            Icon::Paste => {
                rect(-7.0, -6.0, 7.0, 9.0);
                p.rect_filled(egui::Rect::from_min_max(v(-3.5, -9.0), v(3.5, -5.0)), 1, color);
                line((-3.5, 0.0), (3.5, 0.0));
                line((-3.5, 4.0), (3.5, 4.0));
            }
            Icon::Clipboard => {
                rect(-6.0, -8.0, 6.0, 8.0);
                line((-3.0, -3.0), (3.0, -3.0));
                line((-3.0, 1.0), (3.0, 1.0));
                line((-3.0, 5.0), (1.0, 5.0));
            }
            Icon::Mask => {
                rect(-9.0, -8.0, 9.0, 8.0);
                p.circle_filled(c, 5.0, color);
            }
            Icon::Equaliser => {
                for (x, top, knob) in [(-6.0, -8.0, 2.0), (0.0, -8.0, -4.0), (6.0, -8.0, 4.0)] {
                    line((x, top), (x, 8.0));
                    p.rect_filled(egui::Rect::from_center_size(v(x, knob), Vec2::new(6.0, 3.0)), 1, color);
                }
            }
            Icon::Extract => {
                // A film frame with a wave coming out of it.
                rect(-9.0, -7.0, -1.0, 7.0);
                let wave: Vec<egui::Pos2> = (0..=12).map(|k| {
                    let x = 1.0 + k as f32 * 0.7;
                    v(x, (k as f32 * 1.1).sin() * 4.0)
                }).collect();
                p.add(egui::Shape::line(wave, s));
            }
            Icon::More => {
                for x in [-6.0, 0.0, 6.0] {
                    p.circle_filled(v(x, 0.0), 2.0, color);
                }
            }
            Icon::Pause => {
                p.rect_filled(egui::Rect::from_min_max(v(-7.0, -9.0), v(-2.0, 9.0)), 1, color);
                p.rect_filled(egui::Rect::from_min_max(v(2.0, -9.0), v(7.0, 9.0)), 1, color);
            }
        }
    }
}

/// A 3 x 3 pad of alignment targets (corners, edges, centre). Returns the
/// tapped one as `(column, row)`, each -1, 0 or 1.
pub fn align_pad(ui: &mut Ui) -> Option<(i8, i8)> {
    let cell = 26.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(cell * 3.0 + 4.0), Sense::hover());
    ui.painter().rect_filled(rect, 8, RAISED);
    let mut picked = None;
    for row in -1i8..=1 {
        for col in -1i8..=1 {
            let c = rect.center() + Vec2::new(col as f32 * cell, row as f32 * cell);
            let r = egui::Rect::from_center_size(c, Vec2::splat(cell));
            let resp = ui.interact(r, ui.scope_id().with(("align", col, row)), Sense::click());
            let color = if resp.hovered() { ACCENT } else { DIM };
            if col == 0 && row == 0 {
                ui.painter().circle_stroke(c, 5.0, Stroke::new(1.5, color));
            } else {
                // A small bracket pointing into its corner / edge.
                let d = Vec2::new(col as f32, row as f32) * 5.0;
                ui.painter().circle_filled(c + d * 0.4, 4.0, color);
            }
            if resp.clicked() {
                picked = Some((col, row));
            }
        }
    }
    picked
}

/// A round icon-only button.
pub fn icon_button(ui: &mut Ui, icon: Icon, size: f32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    let color = if ui.is_enabled() { TEXT } else { DIM.gamma_multiply(0.5) };
    if resp.hovered() {
        ui.painter().circle_filled(rect.center(), size / 2.0, RAISED);
    }
    icon.paint(ui.painter(), rect.center(), color);
    resp
}
