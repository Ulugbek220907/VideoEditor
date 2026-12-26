//! Theme and small shared widgets.

use crate::lang::{decimal, t, tf};
use egui::{pos2, vec2, Color32, CornerRadius, FontFamily, FontId, Rect, Response, RichText, Sense, Stroke, StrokeKind, Ui, Vec2};
use editor_core::TextFont;
use std::ops::RangeInclusive;
use std::sync::Arc;

pub const BG: Color32 = Color32::from_rgb(13, 14, 17);
pub const PANEL: Color32 = Color32::from_rgb(24, 26, 31);
pub const RAISED: Color32 = Color32::from_rgb(40, 43, 51);
pub const ACCENT: Color32 = Color32::from_rgb(45, 212, 191);
/// Text and icons on the accent colour.
pub const ON_ACCENT: Color32 = Color32::from_rgb(4, 38, 34);
pub const TEXT: Color32 = Color32::from_rgb(240, 242, 246);
pub const DIM: Color32 = Color32::from_rgb(154, 160, 172);
pub const DANGER: Color32 = Color32::from_rgb(248, 113, 113);
pub const WARN: Color32 = Color32::from_rgb(250, 204, 21);

/// The heavier letters of titles and buttons.
pub fn strong(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("strong".into()))
}

fn fonts() -> egui::FontDefinitions {
    let mut f = egui::FontDefinitions::default();
    let mut add = |name: &str, file: &'static [u8]| f.font_data.insert(name.to_owned(), Arc::new(egui::FontData::from_static(file)));
    add("inter", include_bytes!("../assets/fonts/Inter-Regular.ttf"));
    add("inter-strong", include_bytes!("../assets/fonts/Inter-SemiBold.ttf"));
    // The fonts that come with egui fill in for symbols and emoji.
    let rest = f.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let family = |first: &[&str]| first.iter().map(|n| n.to_string()).chain(rest.iter().cloned()).collect::<Vec<_>>();
    f.families.insert(FontFamily::Proportional, family(&["inter"]));
    f.families.insert(FontFamily::Name("strong".into()), family(&["inter-strong", "inter"]));
    f
}

pub fn apply_theme(ctx: &egui::Context) {
    ctx.set_fonts(fonts());
    // Letters the app's fonts lack come from the system's.
    ctx.add_font_provider(Arc::new(|want: &egui::epaint::text::FallbackRequest<'_>| {
        let c = want.cluster.chars().next()?;
        let (name, bytes, index) = editor_core::fonts::font_with(c, want.cluster)?;
        let data = egui::FontData { index, ..egui::FontData::from_static(bytes) };
        Some(egui::epaint::text::FontInsert { name, data, families: Vec::new() })
    }));
    ctx.set_visuals(egui::Visuals::dark());
    ctx.all_styles_mut(|style| {
        use egui::TextStyle::*;
        style.text_styles.insert(Body, FontId::proportional(14.5));
        style.text_styles.insert(Button, FontId::proportional(14.5));
        style.text_styles.insert(Heading, strong(21.0));
        style.text_styles.insert(Small, FontId::proportional(12.0));
        style.spacing.item_spacing = Vec2::new(8.0, 8.0);
        style.spacing.button_padding = Vec2::new(14.0, 10.0);
        style.spacing.interact_size = Vec2::new(44.0, 40.0);
        style.spacing.slider_width = 200.0;
        style.spacing.slider_rail_height = 5.0;
        // A plain mouse wheel scrolls rows that only scroll sideways (the
        // tool bar, the picker's folders).
        style.always_scroll_the_only_direction = true;
        // Rows that scroll sideways are swiped: no bar across them.
        style.spacing.scroll = egui::style::ScrollStyle { bar_width: 5.0, floating_width: 0.0, floating_allocated_width: 0.0, ..egui::style::ScrollStyle::thin() };
        let v = &mut style.visuals;
        v.handle_shape = egui::style::HandleShape::Circle;
        v.panel_fill = BG;
        v.window_fill = PANEL;
        v.window_stroke = Stroke::new(1.0, RAISED);
        v.window_corner_radius = CornerRadius::same(18);
        v.menu_corner_radius = CornerRadius::same(12);
        v.override_text_color = Some(TEXT);
        v.selection.bg_fill = ACCENT.gamma_multiply(0.6);
        v.widgets.inactive.weak_bg_fill = RAISED;
        v.widgets.inactive.bg_fill = RAISED;
        v.widgets.hovered.weak_bg_fill = RAISED.gamma_multiply(1.2);
        v.widgets.active.weak_bg_fill = ACCENT.gamma_multiply(0.5);
        for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.noninteractive] {
            w.corner_radius = CornerRadius::same(12);
            w.bg_stroke = Stroke::NONE;
        }
    });
}

/// Distances between and around things, in points. One scale for every
/// screen (the steps that Material, Fluent and Carbon have in common), so
/// that things line up with each other.
pub mod gap {
    pub const XS: f32 = 4.0;
    pub const S: f32 = 8.0;
    pub const M: f32 = 12.0;
    /// Also the margin at the sides of a phone's screen.
    pub const L: f32 = 16.0;
    /// Also the margin at the sides of a tablet's screen.
    pub const XL: f32 = 24.0;
    pub const XXL: f32 = 32.0;
}

/// The least a finger needs to hit something, both ways. Things may look
/// smaller than that, as long as they can be touched around.
pub const FINGER: f32 = 48.0;

/// How tall a button is that is clicked with a mouse.
pub const CLICK: f32 = 36.0;

/// How tall a control has to be on this screen.
pub fn hit(ui: &Ui) -> f32 {
    if touch(ui.ctx()) { FINGER } else { CLICK }
}

/// Where the mouse or the finger is. A finger that was just lifted is where
/// it was last, which is where it dropped what it held.
pub fn pointer(ctx: &egui::Context) -> Option<egui::Pos2> {
    ctx.input(|i| i.pointer.interact_pos().or(i.pointer.latest_pos()))
}

/// Whether the controls are made for fingers.
pub fn touch(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp(egui::Id::NULL.with("touch"))).unwrap_or(false)
}

pub fn set_touch(ctx: &egui::Context, on: bool) {
    let id = egui::Id::NULL.with("touch");
    if ctx.data(|d| d.get_temp(id)) == Some(on) {
        return;
    }
    ctx.data_mut(|d| d.insert_temp(id, on));
    // Plain buttons, menus and boxes follow.
    ctx.all_styles_mut(|style| {
        style.spacing.interact_size.y = if on { FINGER } else { CLICK };
        // A finger that lands just beside something means it.
        style.interaction.interact_radius = if on { gap::S } else { 4.0 };
        // Swiping over words scrolls instead of selecting them.
        style.interaction.selectable_labels = !on;
    });
}

/// Tells screen readers (and tests) what a drawn control is.
fn named(resp: &Response, ui: &Ui, on: bool, name: &str) {
    let enabled = ui.is_enabled();
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, on, name));
    if on {
        // For a row that wants to start where the choice is.
        ui.data_mut(|d| d.insert_temp(egui::Id::unique(CHOSEN), Some(resp.rect)));
    }
}

/// `v` kept between `lo` and `hi`. The usual `clamp` stops the program when
/// they are the wrong way round, as happens when there is no room left; this
/// takes the lower one then.
pub fn within<T: PartialOrd>(v: T, lo: T, hi: T) -> T {
    if v > hi && hi >= lo {
        hi
    } else if v >= lo && v <= hi {
        v
    } else {
        lo
    }
}

/// The place in `rect` nearest to `p`; its middle when `rect` is empty.
pub fn nearest(rect: Rect, p: egui::Pos2) -> egui::Pos2 {
    let axis = |v: f32, lo: f32, hi: f32| if lo < hi { within(v, lo, hi) } else { (lo + hi) / 2.0 };
    pos2(axis(p.x, rect.left(), rect.right()), axis(p.y, rect.top(), rect.bottom()))
}

/// `m:ss.d`
pub fn fmt_time(t: f64) -> String {
    let t = t.max(0.0);
    format!("{}:{:04.1}", (t / 60.0) as u32, t % 60.0)
}

/// `m:ss`, or `h:mm:ss`.
pub fn fmt_clock(t: f64) -> String {
    let s = t.max(0.0).round() as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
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
pub fn rounded_image(painter: &egui::Painter, tex: &egui::TextureHandle, rect: egui::Rect, radius: impl Into<CornerRadius>) {
    let uv = crop_uv(tex.size(), rect.size());
    painter.add(egui::epaint::RectShape::filled(rect, radius.into(), Color32::WHITE).with_texture(tex.id(), uv));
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
        let galley = painter.layout(t(hint).to_owned(), FontId::proportional(17.0), TEXT, screen.width() - 80.0);
        painter.galley(screen.center() - Vec2::new(galley.size().x / 2.0, 6.0), galley, TEXT);
        ctx.request_repaint();
    }
    (!dropped.is_empty()).then_some(dropped)
}

/// A pill that is highlighted when selected.
pub fn chip(ui: &mut Ui, selected: bool, text: &str) -> Response {
    let text = t(text);
    let (fill, ink) = if selected { (ACCENT, ON_ACCENT) } else { (RAISED, TEXT) };
    let font = if selected { strong(14.0) } else { FontId::proportional(14.0) };
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font, ink);
    let width = (galley.size().x + 2.0 * 14.0).max(52.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(width, hit(ui)), Sense::click());
    let pill = Rect::from_center_size(rect.center(), vec2(width, CLICK));
    let hot = resp.hovered() || resp.is_pointer_button_down_on();
    ui.painter().rect_filled(pill, 18, if hot { fill.gamma_multiply(if selected { 0.86 } else { 1.25 }) } else { fill });
    ui.painter().galley(pill.center() - galley.size() / 2.0, galley, ink);
    named(&resp, ui, selected, text);
    resp
}

/// Words on one line that has to fit `width`: smaller letters when it is too
/// long (other languages need more room than English), and cut short when
/// even that does not help.
pub fn fitting(p: &egui::Painter, text: &str, font: FontId, ink: Color32, width: f32) -> std::sync::Arc<egui::Galley> {
    let galley = p.layout_no_wrap(text.to_owned(), font.clone(), ink);
    if galley.size().x <= width || width <= 0.0 {
        return galley;
    }
    let size = (font.size * width / galley.size().x * 0.99).max(font.size * 0.76).max(9.0).min(font.size);
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), FontId::new(size, font.family), ink);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width);
    p.layout_job(job)
}

/// The name under a tile, centred on `bottom`, translated, and never wider
/// than `width`.
pub fn caption(p: &egui::Painter, bottom: egui::Pos2, text: &str, size: f32, ink: Color32, width: f32) {
    let galley = fitting(p, t(text), FontId::proportional(size), ink, width);
    p.galley(bottom - vec2(galley.size().x / 2.0, galley.size().y), galley, ink);
}

/// The explanation shown while the mouse rests on something, translated.
pub trait Hint {
    fn hint(self, text: impl AsRef<str>) -> Self;
    /// Shown while it cannot be used.
    fn hint_off(self, text: impl AsRef<str>) -> Self;
}

impl Hint for Response {
    fn hint(self, text: impl AsRef<str>) -> Self {
        self.on_hover_text(t(text.as_ref()))
    }

    fn hint_off(self, text: impl AsRef<str>) -> Self {
        self.on_disabled_hover_text(t(text.as_ref()))
    }
}

/// How wide equal tiles are that fill a row, each at least `least` wide with
/// `gap` between them.
pub fn cell(ui: &Ui, least: f32, gap: f32) -> f32 {
    let room = ui.available_width();
    let n = ((room + gap) / (least + gap)).floor().max(1.0);
    ((room - gap * (n - 1.0)) / n).floor()
}

/// A sentence that explains what is above it.
pub fn note(ui: &mut Ui, text: impl Into<String>) {
    ui.add_space(gap::XS);
    ui.label(RichText::new(t(&text.into())).size(13.0).color(DIM));
}

/// A full-width filled button with centred text.
pub fn wide_button(ui: &mut Ui, text: &str) -> Response {
    wide_icon_button(ui, None, text, true)
}

/// A full-width button; `filled` ones are what the screen is about.
pub fn wide_icon_button(ui: &mut Ui, icon: Option<Icon>, text: &str, filled: bool) -> Response {
    let text = t(text);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 52.0), Sense::click());
    let base = if filled && ui.is_enabled() { ACCENT } else { RAISED };
    let fill = if resp.is_pointer_button_down_on() || resp.hovered() { base.gamma_multiply(0.86) } else { base };
    let ink = match (ui.is_enabled(), filled) {
        (false, _) => DIM,
        (true, true) => ON_ACCENT,
        (true, false) => TEXT,
    };
    ui.painter().rect_filled(rect, 14, fill);
    let galley = fitting(ui.painter(), text, strong(16.0), ink, rect.width() - 2.0 * gap::L - if icon.is_some() { 28.0 } else { 0.0 });
    let icon_w = if icon.is_some() { 28.0 } else { 0.0 };
    let left = rect.center().x - (galley.size().x + icon_w) / 2.0;
    if let Some(icon) = icon {
        icon.paint(ui.painter(), pos2(left + 9.0, rect.center().y), ink);
    }
    ui.painter().galley(pos2(left + icon_w, rect.center().y - galley.size().y / 2.0), galley, ink);
    named(&resp, ui, false, text);
    resp
}

/// The filled call-to-action button.
pub fn primary_button(ui: &mut Ui, text: &str) -> Response {
    filled_button(ui, text, ACCENT, ON_ACCENT)
}

fn filled_button(ui: &mut Ui, text: &str, fill: Color32, ink: Color32) -> Response {
    let text = t(text);
    let (fill, ink) = if ui.is_enabled() { (fill, ink) } else { (RAISED, DIM) };
    let galley = ui.painter().layout_no_wrap(text.to_owned(), strong(14.5), ink);
    let tall = if touch(ui.ctx()) { 40.0 } else { CLICK };
    let width = (galley.size().x + 2.0 * gap::L).max(72.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(width, hit(ui)), Sense::click());
    let button = Rect::from_center_size(rect.center(), vec2(width, tall));
    let hot = resp.hovered() || resp.is_pointer_button_down_on();
    ui.painter().rect_filled(button, 12, if hot { fill.gamma_multiply(0.86) } else { fill });
    ui.painter().galley(button.center() - galley.size() / 2.0, galley, ink);
    named(&resp, ui, false, text);
    resp
}

/// A window in the middle of the screen, never closer to its edges than
/// everything else is.
pub fn dialog<R>(ctx: &egui::Context, id: &str, width: f32, add: impl FnOnce(&mut Ui) -> R) -> egui::ModalResponse<R> {
    let frame = egui::Frame::popup(&ctx.global_style()).inner_margin(gap::XL).corner_radius(20);
    let width = width.min(ctx.content_rect().width() - 2.0 * (gap::L + gap::XL));
    egui::Modal::new(egui::Id::unique(id)).frame(frame).show(ctx, |ui| {
        ui.set_width(width);
        add(ui)
    })
}

/// The two buttons a dialog ends with: `Some(true)` when the one that does it
/// was pressed, `Some(false)` for Cancel. `danger` is for what can't be undone.
pub fn dialog_buttons(ui: &mut Ui, does: &str, danger: bool) -> Option<bool> {
    ui.add_space(gap::S);
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
        let (fill, ink) = if danger { (DANGER, BG) } else { (ACCENT, ON_ACCENT) };
        let yes = filled_button(ui, does, fill, ink).clicked();
        let no = chip(ui, false, "Cancel").clicked();
        if yes { Some(true) } else if no { Some(false) } else { None }
    })
    .inner
}

/// The menu a button opens; returns the entry chosen.
pub fn menu(button: &Response, entries: &[&str]) -> Option<usize> {
    let frame = egui::Frame::popup(&button.ctx.global_style()).inner_margin(egui::Margin::symmetric(0, gap::S as i8)).corner_radius(14);
    let mut chosen = None;
    // As wide as its longest entry.
    let long = |name: &&str| button.ctx.fonts_mut(|f| f.layout_no_wrap(t(name).to_owned(), FontId::proportional(15.0), TEXT).size().x);
    let width = entries.iter().map(long).fold(176.0 - 2.0 * gap::L, f32::max).ceil() + 2.0 * gap::L;
    egui::Popup::menu(button).align(egui::RectAlign::BOTTOM_END).frame(frame).width(width).show(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for (i, name) in entries.iter().enumerate() {
            let name = t(name);
            let (rect, resp) = ui.allocate_exact_size(vec2(width, hit(ui)), Sense::click());
            if resp.hovered() || resp.is_pointer_button_down_on() {
                ui.painter().rect_filled(rect, 0, RAISED);
            }
            ui.painter().text(rect.left_center() + vec2(gap::L, 0.0), egui::Align2::LEFT_CENTER, name, FontId::proportional(15.0), TEXT);
            named(&resp, ui, false, name);
            if resp.clicked() {
                chosen = Some(i);
                ui.close();
            }
        }
    });
    chosen
}

/// A message over everything else, for a moment.
pub fn toast(ctx: &egui::Context, anchor: egui::Align2, offset: f32, message: &str) {
    egui::Area::new(egui::Id::unique("toast")).order(egui::Order::Tooltip).anchor(anchor, [0.0, offset]).interactable(false).show(ctx, |ui| {
        egui::Frame::new().fill(Color32::from_rgb(55, 58, 68)).corner_radius(14).inner_margin(egui::Margin::symmetric(16, 12)).show(ui, |ui| {
            ui.set_max_width(ctx.content_rect().width() - 64.0);
            ui.label(t(message));
        });
    });
    ctx.request_repaint_after(std::time::Duration::from_millis(250));
}

/// Toolbar button: a drawn icon above a caption, as wide as asked (wider when
/// its caption needs it).
pub fn tool_button(ui: &mut Ui, icon: Icon, label: &str, active: bool, width: f32) -> Response {
    let label = t(label);
    let color = if !ui.is_enabled() {
        DIM.gamma_multiply(0.5)
    } else if active {
        ACCENT
    } else {
        TEXT
    };
    let galley = ui.painter().layout_no_wrap(label.to_owned(), FontId::proportional(11.5), color);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width.max(galley.size().x + gap::S), 56.0), Sense::click());
    if resp.hovered() || resp.is_pointer_button_down_on() || active {
        ui.painter().rect_filled(rect.shrink2(vec2(1.0, 1.0)), 12, RAISED);
    }
    icon.paint(ui.painter(), rect.center_top() + vec2(0.0, 20.0), color);
    ui.painter().galley(pos2(rect.center().x - galley.size().x / 2.0, rect.bottom() - 8.0 - galley.size().y), galley, color);
    named(&resp, ui, active, label);
    resp
}

/// A row of choices of equal width, one of which is on.
pub fn segments<T: PartialEq + Copy>(ui: &mut Ui, choices: &[(String, T)], value: &mut T) -> bool {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), hit(ui)), Sense::hover());
    ui.painter().rect_filled(rect, 12, PANEL);
    let width = rect.width() / choices.len().max(1) as f32;
    let mut changed = false;
    for (i, (label, choice)) in choices.iter().enumerate() {
        let label = t(label);
        let r = Rect::from_min_size(rect.min + vec2(i as f32 * width, 0.0), vec2(width, rect.height()));
        let resp = ui.interact(r, ui.scope_id().with(("segment", label, i)), Sense::click());
        let on = *value == *choice;
        if on {
            ui.painter().rect_filled(r.shrink(3.0), 10, ACCENT);
        } else if resp.hovered() || resp.is_pointer_button_down_on() {
            ui.painter().rect_filled(r.shrink(3.0), 10, RAISED);
        }
        let (font, ink) = if on { (strong(14.0), ON_ACCENT) } else { (FontId::proportional(14.0), TEXT) };
        let galley = fitting(ui.painter(), label, font, ink, r.width() - gap::M);
        ui.painter().galley(r.center() - galley.size() / 2.0, galley, ink);
        named(&resp, ui, on, label);
        if resp.clicked() && !on {
            *value = *choice;
            changed = true;
        }
    }
    changed
}

/// Fades the ends of a row that scrolls sideways where it goes on.
pub fn fade_ends(ui: &Ui, rect: Rect, offset: f32, length: f32, color: Color32) {
    let clear = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 0);
    for (more, x0, x1) in [(offset > 1.0, rect.left(), rect.left() + 22.0), (offset + rect.width() < length - 1.0, rect.right(), rect.right() - 22.0)] {
        if more {
            let mut mesh = egui::Mesh::default();
            for (x, c) in [(x0, color), (x1, clear)] {
                mesh.colored_vertex(pos2(x, rect.top()), c);
                mesh.colored_vertex(pos2(x, rect.bottom()), c);
            }
            mesh.add_triangle(0, 1, 2);
            mesh.add_triangle(2, 1, 3);
            ui.painter().add(mesh);
        }
    }
}

/// Where the last chosen thing on the screen is remembered.
const CHOSEN: &str = "chosen";

/// A row that is swiped sideways. It starts at the margin like everything
/// else, but runs on to the edge of the screen, fading into `back` there, so
/// that one sees it goes on.
pub fn swipe_row(ui: &mut Ui, id: &str, back: Color32, add: impl FnOnce(&mut Ui)) {
    // In a page that scrolls there can be no room left in sight; the row is
    // as tall as what is in it all the same.
    let mut room = ui.available_rect_before_wrap();
    room.max.y = room.max.y.max(room.min.y + 400.0);
    let mut wide = ui.new_child(egui::UiBuilder::new().id_salt(id).max_rect(room.expand2(vec2(gap::L, 0.0))).layout(egui::Layout::top_down(egui::Align::Min)));
    wide.set_clip_rect(wide.clip_rect().expand2(vec2(gap::L, 0.0)));
    let row = egui::ScrollArea::horizontal()
        .id_salt(id)
        .auto_shrink([false, true])
        .content_margin(egui::Margin::symmetric(gap::L as i8, 0))
        .scroll_source(no_bar())
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .show(&mut wide, |ui| {
            let chosen = egui::Id::unique(CHOSEN);
            let shown = ui.scope_id().with("shown");
            let now = ui.ctx().cumulative_frame_nr();
            let before = ui.data_mut(|d| {
                d.insert_temp(chosen, None::<Rect>);
                std::mem::replace(d.get_temp_mut_or(shown, 0), now)
            });
            ui.horizontal(add);
            // What is chosen may be further along the row than one sees.
            if let Some(r) = ui.data(|d| d.get_temp::<Option<Rect>>(chosen)).flatten().filter(|_| before + 1 < now) {
                let y = ui.clip_rect().center().y;
                ui.scroll_to_rect_animation(Rect::from_x_y_ranges(r.x_range().expand(40.0), y..=y), None, egui::style::ScrollAnimation::none());
            }
        });
    let seen = row.inner_rect.with_max_y(row.inner_rect.top() + row.content_size.y);
    fade_ends(&wide, seen, row.state.unclamped_offset().x, row.content_size.x, back);
    ui.advance_cursor_after_rect(Rect::from_min_size(room.min, vec2(room.width(), row.content_size.y)));
}

/// Scrolling without a bar to take hold of: a finger next to it means what
/// is under the bar.
fn no_bar() -> egui::scroll_area::ScrollSource {
    egui::scroll_area::ScrollSource { scroll_bar: false, ..Default::default() }
}

/// A list or page that scrolls up and down.
pub fn scroll_down(ui: &Ui) -> egui::ScrollArea {
    let area = egui::ScrollArea::vertical();
    if touch(ui.ctx()) { area.scroll_source(no_bar()) } else { area }
}

/// A row of pictures that scrolls sideways.
pub fn scroll_across(ui: &Ui) -> egui::ScrollArea {
    let area = egui::ScrollArea::horizontal();
    if touch(ui.ctx()) { area.scroll_source(no_bar()) } else { area }
}

/// Tabs in a row; returns the one tapped. More than fit are swiped.
pub fn tabs(ui: &mut Ui, id: &str, back: Color32, names: &[&str], open: usize) -> Option<usize> {
    let mut picked = None;
    let mut row = |ui: &mut Ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        for (i, name) in names.iter().enumerate() {
            let name = t(name);
            let on = i == open;
            let font = if on { strong(14.0) } else { FontId::proportional(14.0) };
            let galley = ui.painter().layout_no_wrap(name.to_owned(), font, if on { TEXT } else { DIM });
            let width = (galley.size().x + gap::XL).max(FINGER);
            if i == 0 {
                // The first name starts where everything else does.
                ui.add_space((galley.size().x - width) / 2.0);
            }
            let (rect, resp) = ui.allocate_exact_size(vec2(width, hit(ui)), Sense::click());
            ui.painter().galley(rect.center() - galley.size() / 2.0, galley, TEXT);
            if on {
                let line = Rect::from_center_size(rect.center() + vec2(0.0, 15.0), vec2(18.0, 3.0));
                ui.painter().rect_filled(line, 2, ACCENT);
            }
            named(&resp, ui, on, name);
            if resp.clicked() {
                picked = Some(i);
                // Its neighbours come into sight as well.
                resp.scroll_to_me(Some(egui::Align::Center));
            }
        }
    };
    swipe_row(ui, id, back, &mut row);
    picked
}

/// A setting that is on or off, with a switch at the end of the row.
pub fn switch(ui: &mut Ui, label: &str, detail: &str, on: &mut bool) -> Response {
    let (label, detail) = (t(label), t(detail));
    let below = (!detail.is_empty()).then(|| {
        let mut job = egui::text::LayoutJob::simple(detail.to_owned(), FontId::proportional(12.0), DIM, ui.available_width() - 62.0);
        job.wrap.max_rows = 2;
        ui.painter().layout_job(job)
    });
    let extra = below.as_ref().map_or(0.0, |g| (g.size().y - 16.0).max(0.0));
    let height = if below.is_none() { hit(ui).max(40.0) } else { 56.0 + extra };
    let (rect, mut resp) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let p = ui.painter();
    let y = if below.is_none() { rect.center().y } else { rect.center().y - 9.0 - extra / 2.0 };
    let name = fitting(p, label, FontId::proportional(14.5), TEXT, rect.width() - 62.0);
    p.galley(pos2(rect.left(), y - name.size().y / 2.0), name, TEXT);
    if let Some(words) = below {
        p.galley(pos2(rect.left(), y + 11.0), words, DIM);
    }
    let how = ui.ctx().animate_bool_with_time(resp.id, *on, 0.12);
    let track = Rect::from_center_size(pos2(rect.right() - 24.0, rect.center().y), vec2(46.0, 28.0));
    let fill = if *on { ACCENT } else { RAISED };
    p.rect_filled(track, 14, fill);
    p.circle_filled(pos2(track.left() + 14.0 + how * 18.0, track.center().y), 11.0, Color32::WHITE);
    let (enabled, on) = (ui.is_enabled(), *on);
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Switch, enabled, on, label));
    resp
}

/// A setting that slides. Under a finger its whole row can be dragged from
/// wherever it is touched, so a slip never makes it jump; a tap on the line
/// sets it there, a double tap puts it back to its usual value, and a swipe
/// up or down scrolls the settings instead. Computers get a plain slider
/// with a box for typing.
pub struct Slide<'a> {
    label: &'a str,
    range: (f64, f64),
    log: bool,
    neutral: Option<f64>,
    show: &'a dyn Fn(f64) -> String,
}

/// What a touch on a slider turned out to be.
#[derive(Clone, Copy)]
enum Grip {
    Slide { x0: f32, at0: f32 },
    Scroll,
}

/// Room for a slider's name.
const LABEL_W: f32 = 82.0;

pub fn pct(v: f64) -> String {
    format!("{:.0}%", v * 100.0)
}

pub fn signed(v: f64) -> String {
    let v = (v * 100.0).round();
    if v == 0.0 { "0".into() } else { format!("{v:+.0}") }
}

pub fn degrees(v: f64) -> String {
    format!("{v:.0}°")
}

pub fn seconds(v: f64) -> String {
    tf!("{n} s", n = decimal(v, 1))
}

pub fn times(v: f64) -> String {
    format!("{}x", decimal(v, 2).trim_end_matches('0').trim_end_matches(['.', ',']))
}

/// What was typed into a slider's box, which shows its values in a way of its
/// own: "70" means 0.7 where that is shown as "70%".
fn typed(text: &str, (lo, hi): (f64, f64), show: &dyn Fn(f64) -> String) -> Option<f64> {
    let number = |s: &str| {
        let s: String = s.trim().replace('−', "-").replace(',', ".").chars().take_while(|c| c.is_ascii_digit() || "+-.".contains(*c)).collect();
        s.parse::<f64>().ok()
    };
    let (a, b) = (number(&show(lo))?, number(&show(hi))?);
    let at = (number(text)? - a) / (b - a);
    at.is_finite().then_some(lo + at * (hi - lo))
}

impl<'a> Slide<'a> {
    pub fn new(label: &'a str, range: RangeInclusive<f64>, show: &'a dyn Fn(f64) -> String) -> Self {
        Slide { label: t(label), range: (*range.start(), *range.end()), log: false, neutral: None, show }
    }

    /// Even steps in how many times bigger, not in how much bigger.
    pub fn log(mut self) -> Self {
        self.log = true;
        self
    }

    /// The usual value: the line fills from there, and it is a little sticky.
    pub fn neutral(mut self, v: f64) -> Self {
        self.neutral = Some(v);
        self
    }

    fn to_line(&self, v: f64) -> f32 {
        let (lo, hi) = self.range;
        let v = v.clamp(lo, hi);
        (if self.log { (v / lo).ln() / (hi / lo).ln() } else { (v - lo) / (hi - lo) }) as f32
    }

    fn value_at(&self, at: f32) -> f64 {
        let (lo, hi) = self.range;
        let at = at.clamp(0.0, 1.0) as f64;
        if self.log { lo * (hi / lo).powf(at) } else { lo + (hi - lo) * at }
    }

    pub fn ui<N: egui::emath::Numeric>(self, ui: &mut Ui, value: &mut N) -> Response {
        if touch(ui.ctx()) { self.finger(ui, value) } else { self.mouse(ui, value) }
    }

    fn mouse<N: egui::emath::Numeric>(self, ui: &mut Ui, value: &mut N) -> Response {
        ui.horizontal(|ui| {
            if !self.label.is_empty() {
                let (rect, _) = ui.allocate_exact_size(vec2(LABEL_W - 4.0, 20.0), Sense::hover());
                let galley = fitting(ui.painter(), self.label, FontId::proportional(14.0), DIM, rect.width());
                ui.painter().galley(rect.center() - galley.size() / 2.0, galley, DIM);
            }
            ui.spacing_mut().slider_width = (ui.available_width() - ui.spacing().item_spacing.x - 84.0).clamp(40.0, 420.0);
            let (lo, hi) = self.range;
            let show = self.show;
            let mut v = value.to_f64();
            let mut resp = ui.add(egui::Slider::new(&mut v, lo..=hi).logarithmic(self.log).custom_formatter(move |v, _| show(v)).custom_parser(move |s| typed(s, (lo, hi), show)));
            if resp.changed() {
                *value = N::from_f64(v);
            }
            if let Some(n) = self.neutral.filter(|_| resp.double_clicked()) {
                *value = N::from_f64(n);
                resp.mark_changed();
            }
            resp
        })
        .inner
    }

    fn finger<N: egui::emath::Numeric>(self, ui: &mut Ui, value: &mut N) -> Response {
        let (row, mut resp) = ui.allocate_exact_size(vec2(ui.available_width().min(560.0), FINGER), Sense::click_and_drag());
        let label_w = if self.label.is_empty() { 12.0 } else { LABEL_W };
        let line = Rect::from_min_max(pos2(row.left() + label_w, row.center().y - 2.0), pos2(row.right() - 62.0, row.center().y + 2.0));
        let key = resp.id.with("grip");
        let before = value.to_f64();
        let mut now = before;
        let sticky = |at: f32| match self.neutral {
            Some(n) if (at - self.to_line(n)).abs() < 0.018 => n,
            _ => self.value_at(at),
        };
        if resp.drag_started() {
            let d = resp.total_drag_delta().unwrap_or_default();
            let x = resp.interact_pointer_pos().map_or(0.0, |p| p.x);
            let grip = if d.y.abs() > d.x.abs() { Grip::Scroll } else { Grip::Slide { x0: x, at0: self.to_line(before) } };
            ui.data_mut(|m| m.insert_temp(key, grip));
        }
        if resp.dragged() {
            match (ui.data(|m| m.get_temp::<Grip>(key)), resp.interact_pointer_pos()) {
                (Some(Grip::Slide { x0, at0 }), Some(p)) => now = sticky(at0 + (p.x - x0) / line.width()),
                (Some(Grip::Scroll), _) => ui.scroll_with_delta_animation(vec2(0.0, resp.drag_delta().y), egui::style::ScrollAnimation::none()),
                _ => {}
            }
        }
        if let (true, Some(n)) = (resp.double_clicked(), self.neutral) {
            now = n;
        } else if let Some(p) = resp.interact_pointer_pos().filter(|p| resp.clicked() && p.x > line.left() - 14.0 && p.x < line.right() + 14.0) {
            now = sticky((p.x - line.left()) / line.width());
        }
        if now != before {
            *value = N::from_f64(now);
            resp.mark_changed();
            let edge = |v: f64| Some(v) == self.neutral || v == self.range.0 || v == self.range.1;
            if edge(now) {
                crate::platform::haptic();
            }
        }

        let held = resp.is_pointer_button_down_on() || resp.dragged();
        let ink = if ui.is_enabled() { TEXT } else { DIM.gamma_multiply(0.6) };
        let p = ui.painter();
        if !self.label.is_empty() {
            let ink = if held { TEXT } else { DIM };
            let galley = fitting(p, self.label, FontId::proportional(13.5), ink, LABEL_W - gap::M);
            p.galley(pos2(row.left(), row.center().y - galley.size().y / 2.0), galley, ink);
        }
        let x = |at: f32| line.left() + line.width() * at.clamp(0.0, 1.0);
        let (from, to) = (x(self.to_line(self.neutral.unwrap_or(self.range.0))), x(self.to_line(now)));
        p.rect_filled(line, 2, RAISED.gamma_multiply(1.35));
        let fill = if ui.is_enabled() { ACCENT } else { DIM };
        p.rect_filled(Rect::from_x_y_ranges(from.min(to)..=from.max(to), line.y_range()), 2, fill);
        if self.neutral.is_some_and(|n| n != self.range.0) {
            p.circle_filled(pos2(from, line.center().y), 3.0, fill);
        }
        p.circle_filled(pos2(to, line.center().y + 1.0), if held { 13.0 } else { 11.0 }, Color32::from_black_alpha(90));
        p.circle_filled(pos2(to, line.center().y), if held { 12.0 } else { 10.0 }, ink);
        p.text(row.right_center(), egui::Align2::RIGHT_CENTER, (self.show)(now), strong(13.0), ink);
        let enabled = ui.is_enabled();
        resp.widget_info(|| egui::WidgetInfo::slider(enabled, now, self.label));
        resp
    }
}

/// A box for typing. Phones open their own keyboard window for it (the only
/// way every keyboard works there: suggestions, swiping, any language).
/// With `focus` it is ready to be typed over at once.
pub fn text_input(ui: &mut Ui, key: &str, text: &mut String, hint: &str, many_lines: bool, focus: bool) -> Response {
    let hint = t(hint);
    if crate::platform::OWN_KEYBOARD {
        let shown = if text.trim().is_empty() { hint } else { text.trim_end() };
        let color = if text.trim().is_empty() { DIM } else { TEXT };
        let height = FINGER;
        let (rect, mut resp) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
        ui.painter().rect_filled(rect, 12, BG);
        ui.painter().rect_stroke(rect, 12, Stroke::new(1.0, RAISED), StrokeKind::Inside);
        let inner = ui.painter().with_clip_rect(rect.shrink2(vec2(12.0, 0.0)).with_max_x(rect.right() - 40.0));
        let room = Rect::from_min_max(pos2(rect.left() + 14.0, rect.top()), pos2(rect.right() - 40.0, rect.bottom()));
        words(&inner, room, &shown.replace('\n', "  "), 16.0, color);
        Icon::Edit.paint_sized(ui.painter(), rect.right_center() - vec2(22.0, 0.0), DIM, 0.8);
        if resp.clicked() || focus {
            crate::platform::edit_text(key, text, hint, many_lines, focus);
        }
        if let Some(new) = crate::platform::edited_text(key) {
            if new != *text {
                *text = new;
                resp.mark_changed();
            }
        }
        if crate::platform::typing(key) {
            // Shows what is typed as it is typed.
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(50));
        }
        return resp;
    }
    let id = egui::Id::NULL.with(("text-input", key));
    // Shown in its right order unless it is being written.
    let shown = (runs_left(text) && !focus && !ui.memory(|m| m.has_focus(id))).then(|| text.trim_end().replace('\n', "  "));
    let edit = if many_lines { egui::TextEdit::multiline(text).desired_rows(2) } else { egui::TextEdit::singleline(text) };
    let edit = if shown.is_some() { edit.text_color(Color32::TRANSPARENT) } else { edit };
    let resp = ui.add(edit.id(id).hint_text(hint).font(FontId::proportional(16.0)).margin(vec2(12.0, 10.0)).align(egui::Align2::LEFT_CENTER).desired_width(f32::INFINITY));
    if focus {
        resp.request_focus();
        let mut state = egui::text_edit::TextEditState::load(ui.ctx(), id).unwrap_or_default();
        let all = egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(text.chars().count()));
        state.cursor.set_char_range(Some(all));
        state.store(ui.ctx(), id);
    }
    if let Some(shown) = shown {
        words(ui.painter(), resp.rect.shrink2(vec2(12.0, 0.0)), &shown, 16.0, TEXT);
    }
    resp
}

/// Whether a text has letters that are written from right to left, which the
/// interface's own lettering cannot.
pub fn runs_left(text: &str) -> bool {
    text.chars().any(|c| matches!(c as u32, 0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFC))
}

/// One line of somebody's own words in `rect`, whatever the script, cut short
/// where it does not fit.
pub fn words(p: &egui::Painter, rect: Rect, text: &str, size: f32, color: Color32) {
    let p = p.with_clip_rect(rect.intersect(p.clip_rect()));
    if !runs_left(text) {
        let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), FontId::proportional(size), color);
        job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width());
        let galley = p.layout_job(job);
        p.galley(pos2(rect.left(), rect.center().y - galley.size().y / 2.0), galley, color);
        return;
    }
    // Written like the texts on the video.
    let ctx = p.ctx();
    let k = ctx.pixels_per_point();
    let key = egui::Id::NULL.with(("written", text, (size * k) as u32, color));
    let tex = ctx.data(|d| d.get_temp::<egui::TextureHandle>(key)).unwrap_or_else(|| {
        let h = (size * 2.0 * k).ceil() as u32;
        let look = editor_core::TextOverlay { text: text.replace('\n', " "), size: 0.56, font: TextFont::Clean, shadow: false, color: [color.r(), color.g(), color.b()], ..Default::default() };
        let b = editor_core::text::text_bounds(&look, 16_000, h);
        let w = ((b[2] - b[0]) * 1.08).ceil().clamp(8.0, 4000.0) as u32;
        let f = editor_core::text::TextPainter::default().alone(&look, (w, h));
        let tex = ctx.load_texture("written", egui::ColorImage::from_rgba_premultiplied([w as usize, h as usize], &f.data), egui::TextureOptions::LINEAR);
        ctx.data_mut(|d| d.insert_temp(key, tex.clone()));
        tex
    });
    let full = tex.size_vec2() / k;
    // Its beginning is on the right.
    let left = if full.x > rect.width() { rect.right() - full.x } else { rect.left() - size * 0.5 };
    p.image(tex.id(), Rect::from_min_size(pos2(left, rect.center().y - full.y / 2.0), full), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
}

/// A square button with a drawn picture and a caption under it.
pub fn picture_button(ui: &mut Ui, selected: bool, label: &str, draw: impl FnOnce(&egui::Painter, Rect, Color32)) -> Response {
    let label = t(label);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(66.0, 66.0), Sense::click());
    let hot = resp.hovered() || resp.is_pointer_button_down_on();
    let fill = if selected { ACCENT.gamma_multiply(0.2) } else if hot { RAISED.gamma_multiply(1.3) } else { RAISED };
    ui.painter().rect_filled(rect, 12, fill);
    if selected {
        ui.painter().rect_stroke(rect, 12, Stroke::new(1.5, ACCENT), StrokeKind::Inside);
    }
    let icon = Rect::from_min_size(rect.min + Vec2::new(13.0, 8.0), Vec2::new(40.0, 34.0));
    draw(ui.painter(), icon, if selected { ACCENT } else { TEXT });
    let color = if selected { ACCENT } else { TEXT };
    caption(ui.painter(), rect.center_bottom() - Vec2::new(0.0, 6.0), label, 11.5, color, rect.width() - 6.0);
    named(&resp, ui, selected, label);
    resp
}

/// A square picture to pick, `side` points wide, with its name under it.
pub fn picture_tile(ui: &mut Ui, side: f32, picture: Option<&egui::TextureHandle>, selected: bool, label: &str, sense: Sense) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(side, side + 16.0), sense);
    let pic = Rect::from_min_size(rect.min, Vec2::splat(side));
    ui.painter().rect_filled(pic, 10, RAISED);
    if let Some(tex) = picture {
        rounded_image(ui.painter(), tex, pic, 10);
    }
    if selected {
        ui.painter().rect_stroke(pic, 10, Stroke::new(2.5, ACCENT), StrokeKind::Inside);
    } else if resp.hovered() {
        ui.painter().rect_stroke(pic, 10, Stroke::new(1.5, Color32::from_white_alpha(160)), StrokeKind::Inside);
    }
    let color = if selected { ACCENT } else { TEXT };
    let galley = fitting(ui.painter(), t(label), FontId::proportional(11.0), color, side);
    ui.painter().galley(pos2(rect.center().x - galley.size().x / 2.0, pic.bottom() + 2.0), galley, color);
    named(&resp, ui, selected, t(label));
    resp
}

/// A way to share the frame, drawn as the frame with its places. The first
/// `taken` of them have pictures already.
pub fn split_tile(ui: &mut Ui, side: f32, split: editor_core::Split, aspect: f32, taken: usize, selected: bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(side, side.max(FINGER) + 4.0), Sense::click());
    let p = ui.painter();
    p.rect_filled(rect, 10, if selected { ACCENT.gamma_multiply(0.22) } else { RAISED });
    if selected {
        p.rect_stroke(rect, 10, Stroke::new(2.0, ACCENT), StrokeKind::Inside);
    } else if resp.hovered() {
        p.rect_stroke(rect, 10, Stroke::new(1.5, Color32::from_white_alpha(120)), StrokeKind::Inside);
    }
    let room = rect.shrink(9.0).size();
    let size = if room.x / room.y > aspect { vec2(room.y * aspect, room.y) } else { vec2(room.x, room.x / aspect) };
    let frame = Rect::from_center_size(rect.center(), size);
    let back = if selected { ACCENT.lerp_to_gamma(PANEL, 0.78) } else { RAISED };
    for (i, c) in split.cells(aspect).into_iter().enumerate() {
        let place = Rect::from_min_size(frame.min + vec2(c.x, c.y) * size, vec2(c.w, c.h) * size);
        // On top of another one, it needs an edge.
        p.rect_filled(place.expand(0.5), 2, back);
        let ink = if selected { ACCENT } else { TEXT };
        p.rect_filled(place.shrink(1.0), 2, ink.gamma_multiply(if i < taken { 0.85 } else { 0.32 }));
    }
    named(&resp, ui, selected, t(split.label()));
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
    /// A speaker, struck out.
    Silent,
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
    /// Done as if by itself.
    Magic,
    /// Kept from trembling.
    Steady,
    /// Something is said.
    Read,
    /// A box around something, and the way it goes.
    Follow,
    /// Two pictures in one.
    Blend,
    /// Speech with a quiet moment in it.
    Pauses,
    /// Something behind a person.
    Behind,
    Front,
    Backward,
    Grid,
    Compare,
    Arrange,
    SplitScreen,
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
    /// A paint roller: giving a look to something else.
    Brush,
    /// A picture with a round window: masks.
    Mask,
    /// Sliders of an equaliser.
    Equaliser,
    /// A sound wave leaving a film strip: extract audio.
    Extract,
    /// Three dots: more actions.
    More,
    /// A pencil.
    Edit,
    ZoomIn,
    ZoomOut,
    /// Cut away what is before (after) the playhead.
    TrimLeft,
    TrimRight,
    /// A snowflake: hold one picture.
    Freeze,
    Key,
    Reverse,
    Beats,
    Bell,
    Captions,
    Join,
    /// Stars.
    Effects,
    /// Two arrows in a circle: put another file in its place.
    Replace,
    /// A square leaving a trail: animations.
    Animate,
    /// Corners pointing outwards: full screen.
    Expand,
    /// An arrow both ways: drag to size and turn.
    Resize,
    /// Two frames of different shapes: the video's format.
    Format,
    Share,
    Info,
    /// Lines of text, lined up.
    AlignLeft,
    AlignCenter,
    AlignRight,
    /// A frame with overlapping corners.
    Crop,
    Mic,
    /// A smiling face.
    Smile,
}

impl Icon {
    pub fn paint(self, p: &egui::Painter, c: egui::Pos2, color: Color32) {
        self.paint_sized(p, c, color, 1.0);
    }

    /// Icons are about 20 points across; `k` times that.
    pub fn paint_sized(self, p: &egui::Painter, c: egui::Pos2, color: Color32, k: f32) {
        let s = Stroke::new((1.8 * k).max(1.2), color);
        let v = |x: f32, y: f32| c + Vec2::new(x, y) * k;
        let line = |a: (f32, f32), b: (f32, f32)| {
            p.line_segment([v(a.0, a.1), v(b.0, b.1)], s);
        };
        let rect = |x0: f32, y0: f32, x1: f32, y1: f32| {
            p.rect_stroke(egui::Rect::from_min_max(v(x0, y0), v(x1, y1)), 2, s, StrokeKind::Middle);
        };
        match self {
            Icon::Resize => {
                line((-6.0, -6.0), (6.0, 6.0));
                for d in [-1.0, 1.0] {
                    line((6.5 * d, 6.5 * d), (6.5 * d, 0.5 * d));
                    line((6.5 * d, 6.5 * d), (0.5 * d, 6.5 * d));
                }
            }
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
                p.circle_filled(v(-5.0, 6.0), 3.5 * k, color);
                line((-1.5, 6.0), (-1.5, -8.0));
                line((-1.5, -8.0), (7.0, -5.0));
            }
            Icon::Split => {
                line((0.0, -10.0), (0.0, 10.0));
                for d in [-1.0, 1.0] {
                    p.add(egui::Shape::line(vec![v(10.0 * d, -6.0), v(4.0 * d, -6.0), v(4.0 * d, 6.0), v(10.0 * d, 6.0)], s));
                }
            }
            Icon::Trash => {
                line((-8.0, -6.0), (8.0, -6.0));
                line((-3.0, -9.0), (3.0, -9.0));
                rect(-6.0, -6.0, 6.0, 9.0);
            }
            Icon::Speed => {
                p.circle_stroke(c, 9.0 * k, s);
                line((0.0, 0.0), (5.0, -5.0));
            }
            Icon::Volume => {
                rect(-9.0, -3.0, -4.0, 3.0);
                line((-4.0, -3.0), (2.0, -8.0));
                line((2.0, -8.0), (2.0, 8.0));
                line((2.0, 8.0), (-4.0, 3.0));
                line((6.0, -4.0), (6.0, 4.0));
            }
            Icon::Silent => {
                rect(-9.0, -3.0, -4.0, 3.0);
                line((-4.0, -3.0), (2.0, -8.0));
                line((2.0, -8.0), (2.0, 8.0));
                line((2.0, 8.0), (-4.0, 3.0));
                line((5.5, -3.0), (10.5, 3.0));
                line((10.5, -3.0), (5.5, 3.0));
            }
            Icon::ZoomIn | Icon::ZoomOut => {
                p.circle_stroke(v(-1.5, -1.5), 6.8 * k, s);
                line((3.6, 3.6), (8.8, 8.8));
                line((-4.5, -1.5), (1.5, -1.5));
                if self == Icon::ZoomIn {
                    line((-1.5, -4.5), (-1.5, 1.5));
                }
            }
            Icon::Fit => {
                rect(-9.0, -9.0, 9.0, 9.0);
                rect(-9.0, -4.0, 9.0, 4.0);
            }
            Icon::Filter => {
                p.circle_stroke(v(-4.0, -3.0), 6.0 * k, s);
                p.circle_stroke(v(4.0, -3.0), 6.0 * k, s);
                p.circle_stroke(v(0.0, 4.0), 6.0 * k, s);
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
                    p.circle_filled(v(x, y), 3.0 * k, color);
                }
            }
            Icon::Adjust => {
                // Three sliders.
                for (y, knob) in [(-7.0, 3.0), (0.0, -4.0), (7.0, 1.0)] {
                    line((-9.0, y), (9.0, y));
                    p.circle_filled(v(knob, y), 3.0 * k, color);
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
                    p.rect_filled(egui::Rect::from_center_size(v(x, -4.5), Vec2::splat(2.2 * k)), 0, color);
                    p.rect_filled(egui::Rect::from_center_size(v(x, 4.5), Vec2::splat(2.2 * k)), 0, color);
                }
            }
            Icon::Opacity => {
                p.circle_stroke(c, 9.0 * k, s);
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
                p.circle_filled(v(0.0, -2.5), 3.0 * k, color);
                line((-4.5, 6.0), (0.0, 2.0));
                line((0.0, 2.0), (4.5, 6.0));
            }
            Icon::Behind => {
                // Head and shoulders, and lines that end where they begin.
                p.circle_filled(v(0.0, -3.5), 3.6 * k, color);
                let round: Vec<egui::Pos2> = (0..=12).map(|n| std::f32::consts::PI * n as f32 / 12.0).map(|a| v(-6.5 * a.cos(), 8.5 - 6.5 * a.sin())).collect();
                p.add(egui::Shape::convex_polygon(round, color, egui::Stroke::NONE));
                for side in [-1.0, 1.0] {
                    line((side * 10.0, -6.5), (side * 6.0, -6.5));
                    line((side * 10.0, -1.0), (side * 6.0, -1.0));
                }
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
            Icon::Arrange => {
                // Tiles, one of them on its way to another place.
                for (x, y) in [(-9.0, -9.0), (-9.0, 1.5), (1.5, 1.5)] {
                    rect(x, y, x + 7.5, y + 7.5);
                }
                p.rect_filled(Rect::from_min_max(v(3.0, -10.5), v(10.5, -3.0)), 1.5 * k, color);
            }
            Icon::SplitScreen => {
                rect(-7.5, -10.0, 7.5, 10.0);
                line((-7.5, 1.5), (7.5, 1.5));
                line((0.0, 1.5), (0.0, 10.0));
            }
            Icon::Compare => {
                // One half as it was, the other filled.
                rect(-9.0, -7.0, 9.0, 7.0);
                line((0.0, -10.0), (0.0, 10.0));
                p.rect_filled(Rect::from_min_max(v(0.0, -7.0), v(9.0, 7.0)), 0, color);
            }
            Icon::Magnet => {
                // A horseshoe magnet, poles up.
                let points: Vec<egui::Pos2> =
                    (0..=12).map(|n| std::f32::consts::PI * n as f32 / 12.0).map(|a| v(-6.0 * a.cos(), 1.0 + 6.0 * a.sin())).collect();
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
                p.circle_filled(v(0.0, 4.5), 1.1 * k, Color32::BLACK);
            }
            Icon::Play => {
                p.add(egui::Shape::convex_polygon(vec![v(-6.0, -9.0), v(9.0, 0.0), v(-6.0, 9.0)], color, Stroke::NONE));
            }
            Icon::Shape => {
                p.rect_stroke(egui::Rect::from_min_max(v(-9.0, -9.0), v(2.0, 2.0)), 1, s, StrokeKind::Middle);
                p.circle_filled(v(4.0, 4.0), 5.5 * k, color);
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
                p.circle_filled(c, 5.0 * k, color);
            }
            Icon::Equaliser => {
                for (x, top, knob) in [(-6.0, -8.0, 2.0), (0.0, -8.0, -4.0), (6.0, -8.0, 4.0)] {
                    line((x, top), (x, 8.0));
                    p.rect_filled(egui::Rect::from_center_size(v(x, knob), Vec2::new(6.0, 3.0) * k), 1, color);
                }
            }
            Icon::Extract => {
                // A film frame with a wave coming out of it.
                rect(-9.0, -7.0, -1.0, 7.0);
                let wave: Vec<egui::Pos2> = (0..=12).map(|n| {
                    let x = 1.0 + n as f32 * 0.7;
                    v(x, (n as f32 * 1.1).sin() * 4.0)
                }).collect();
                p.add(egui::Shape::line(wave, s));
            }
            Icon::More => {
                for x in [-6.0, 0.0, 6.0] {
                    p.circle_filled(v(x, 0.0), 2.0 * k, color);
                }
            }
            Icon::Edit => {
                p.add(egui::Shape::closed_line(vec![v(-8.0, 8.0), v(-7.0, 3.5), v(4.0, -7.5), v(7.5, -4.0), v(-3.5, 7.0)], s));
                line((1.5, -5.0), (5.0, -1.5));
            }
            Icon::Brush => {
                p.rect_stroke(egui::Rect::from_two_pos(v(-9.0, -9.0), v(5.5, -3.5)), 1.5 * k, s, egui::StrokeKind::Middle);
                p.add(egui::Shape::line(vec![v(5.5, -6.2), v(9.0, -6.2), v(9.0, -0.5), v(-1.5, -0.5), v(-1.5, 3.0)], s));
                p.rect_filled(egui::Rect::from_two_pos(v(-3.4, 3.0), v(0.4, 10.0)), 1.4 * k, color);
            }
            Icon::TrimLeft | Icon::TrimRight => {
                // What is cut away is dashed, what stays is solid.
                let d = if self == Icon::TrimLeft { 1.0 } else { -1.0 };
                line((0.0, -10.0), (0.0, 10.0));
                p.rect_filled(egui::Rect::from_two_pos(v(3.0 * d, -5.5), v(10.0 * d, 5.5)), 2.0 * k, color);
                for y in [-5.0, 5.0] {
                    line((-3.5 * d, y), (-5.5 * d, y));
                    line((-8.0 * d, y), (-10.0 * d, y));
                }
                line((-10.0 * d, -1.5), (-10.0 * d, 1.5));
            }
            Icon::Key => {
                // Two marks with a way between them.
                for (x, y, r) in [(-6.0, 4.0, 4.6), (6.0, -4.0, 4.6)] {
                    line((x - r, y), (x, y - r));
                    line((x, y - r), (x + r, y));
                    line((x + r, y), (x, y + r));
                    line((x, y + r), (x - r, y));
                }
                line((-2.6, 1.7), (2.6, -1.7));
            }
            Icon::Reverse => {
                for x in [-1.0, 8.5] {
                    p.add(egui::Shape::closed_line(vec![v(x - 8.0, 0.0), v(x, -6.0), v(x, 6.0)], s));
                }
            }
            Icon::Effects => {
                for (x, y, r) in [(-2.5, 1.5, 8.5), (7.0, -6.5, 4.0)] {
                    let star: Vec<egui::Pos2> = (0..=32)
                        .map(|i| {
                            let a = i as f32 / 32.0 * std::f32::consts::TAU;
                            // Pulled in between its four points.
                            v(x + r * a.cos().powi(3), y + r * a.sin().powi(3))
                        })
                        .collect();
                    p.add(egui::Shape::line(star, s));
                }
            }
            Icon::Captions => {
                p.rect_stroke(egui::Rect::from_min_max(v(-10.0, -7.5), v(10.0, 7.5)), 4, s, StrokeKind::Middle);
                for x in [-3.6, 4.6] {
                    // A "c", open to the right.
                    let arc: Vec<egui::Pos2> = (0..=8).map(|i| (0.8 + i as f32 * 0.585, 2.9)).map(|(a, r)| v(x + r * a.cos() * 0.85, r * a.sin())).collect();
                    p.add(egui::Shape::line(arc, s));
                }
            }
            Icon::Join => {
                line((-10.0, 0.0), (-3.0, 0.0));
                line((-6.0, -3.5), (-2.5, 0.0));
                line((-6.0, 3.5), (-2.5, 0.0));
                line((10.0, 0.0), (3.0, 0.0));
                line((6.0, -3.5), (2.5, 0.0));
                line((6.0, 3.5), (2.5, 0.0));
                line((0.0, -8.0), (0.0, 8.0));
            }
            Icon::Bell => {
                let dome: Vec<(f32, f32)> = (0..=10).map(|k| std::f32::consts::PI * (1.0 + k as f32 / 10.0)).map(|a| (6.0 * a.cos(), -2.0 + 6.5 * a.sin())).collect();
                dome.windows(2).for_each(|w| line(w[0], w[1]));
                line((-6.0, -2.0), (-6.0, 2.0));
                line((6.0, -2.0), (6.0, 2.0));
                line((-6.0, 2.0), (-8.5, 5.5));
                line((6.0, 2.0), (8.5, 5.5));
                line((-8.5, 5.5), (8.5, 5.5));
                line((-2.0, 9.0), (2.0, 9.0));
            }
            Icon::Beats => {
                for (x, h) in [(-8.0, 3.0), (-4.0, 7.5), (0.0, 4.5), (4.0, 7.5), (8.0, 3.0)] {
                    line((x, -h), (x, h));
                }
            }
            Icon::Steady => {
                // A camera, and its trembling on both sides.
                p.rect_stroke(Rect::from_center_size(c, vec2(11.0, 9.0) * k), 2.0 * k, s, StrokeKind::Middle);
                p.circle_stroke(c, 2.2 * k, s);
                for side in [-1.0, 1.0] {
                    let x = 9.0 * side;
                    let way = [(x, -6.0), (x + 1.4 * side, -3.0), (x, 0.0), (x + 1.4 * side, 3.0), (x, 6.0)];
                    p.add(egui::Shape::line(way.map(|(x, y)| v(x, y)).to_vec(), s));
                }
            }
            Icon::Magic => {
                // A wand with sparks.
                line((-8.0, 8.0), (1.5, -1.5));
                let star = |x: f32, y: f32, r: f32| {
                    let q = r * 0.3;
                    let around = [(0.0, -r), (q, -q), (r, 0.0), (q, q), (0.0, r), (-q, q), (-r, 0.0), (-q, -q)];
                    p.add(egui::Shape::closed_line(around.map(|(dx, dy)| v(x + dx, y + dy)).to_vec(), Stroke::new(s.width * 0.8, s.color)));
                };
                star(5.0, -5.0, 4.6);
                star(-4.5, -5.5, 2.4);
                star(6.0, 5.5, 2.4);
            }
            Icon::Read => {
                // A speech bubble with the sound of a voice in it.
                let r = Rect::from_min_max(v(-9.0, -8.0), v(9.0, 5.0));
                p.rect_stroke(r, 3.5 * k, s, egui::StrokeKind::Middle);
                line((-4.0, 5.0), (-4.0, 9.0));
                line((-4.0, 9.0), (0.5, 5.0));
                for (x, h) in [(-4.5, 1.2), (-1.5, 3.2), (1.5, 2.0), (4.5, 3.2)] {
                    line((x, -1.5 - h), (x, -1.5 + h));
                }
            }
            Icon::Follow => {
                for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                    line((8.5 * sx, 8.5 * sy), (4.0 * sx, 8.5 * sy));
                    line((8.5 * sx, 8.5 * sy), (8.5 * sx, 4.0 * sy));
                }
                p.circle_stroke(c, 3.0 * k, s);
            }
            Icon::Blend => {
                for x in [-3.5, 3.5] {
                    p.circle_stroke(c + vec2(x, 0.0) * k, 6.0 * k, s);
                }
                // The part they share.
                for (y, w) in [(-3.0, 1.2), (0.0, 1.6), (3.0, 1.2)] {
                    line((-w, y), (w, y));
                }
            }
            Icon::Pauses => {
                for (x, h) in [(-9.0, 4.0), (-5.5, 7.5), (5.5, 7.5), (9.0, 4.0)] {
                    line((x, -h), (x, h));
                }
                for y in [-7.0, -2.0, 3.0] {
                    line((0.0, y), (0.0, y + 4.0));
                }
            }
            Icon::Freeze => {
                for turn in 0..3 {
                    let a = turn as f32 * std::f32::consts::PI / 3.0 + std::f32::consts::FRAC_PI_2;
                    let (x, y) = (a.cos(), a.sin());
                    line((-9.5 * x, -9.5 * y), (9.5 * x, 9.5 * y));
                    for end in [-1.0, 1.0] {
                        for side in [-0.6f32, 0.6] {
                            let b = a + side;
                            line((6.0 * x * end, 6.0 * y * end), ((6.0 * x + 3.6 * b.cos()) * end, (6.0 * y + 3.6 * b.sin()) * end));
                        }
                    }
                }
            }
            Icon::Replace => {
                for d in [1.0, -1.0] {
                    let arc = |n: i32| {
                        let a = (-160.0 + n as f32 * 14.0f32).to_radians();
                        v(a.cos() * 8.5 * d, a.sin() * 8.5 * d)
                    };
                    p.add(egui::Shape::line((0..=10).map(arc).collect(), s));
                    line((8.0 * d, -3.0 * d), (8.8 * d, -8.0 * d));
                    line((8.0 * d, -3.0 * d), (3.4 * d, -3.6 * d));
                }
            }
            Icon::Animate => {
                p.rect_filled(egui::Rect::from_min_max(v(0.0, -6.0), v(10.0, 4.0)), 2.5 * k, color);
                line((-9.0, -4.5), (-3.5, -4.5));
                line((-6.5, 0.0), (-3.5, 0.0));
                line((-9.0, 4.0), (-3.5, 4.0));
                line((-3.0, 8.5), (7.0, 8.5));
            }
            Icon::Expand => {
                for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                    line((8.0 * x, 8.0 * y), (3.0 * x, 8.0 * y));
                    line((8.0 * x, 8.0 * y), (8.0 * x, 3.0 * y));
                }
            }
            Icon::Format => {
                rect(-9.0, -9.0, 1.0, 9.0);
                line((4.5, -2.0), (9.5, -2.0));
                line((9.5, -2.0), (9.5, 9.0));
                line((9.5, 9.0), (4.5, 9.0));
            }
            Icon::Share => {
                line((0.0, 3.0), (0.0, -9.0));
                line((0.0, -9.0), (-4.5, -4.5));
                line((0.0, -9.0), (4.5, -4.5));
                p.add(egui::Shape::line(vec![v(-4.0, -1.0), v(-8.0, -1.0), v(-8.0, 9.0), v(8.0, 9.0), v(8.0, -1.0), v(4.0, -1.0)], s));
            }
            Icon::Info => {
                p.circle_stroke(c, 9.0 * k, s);
                line((0.0, -0.5), (0.0, 5.0));
                p.circle_filled(v(0.0, -4.2), 1.3 * k, color);
            }
            Icon::AlignLeft | Icon::AlignCenter | Icon::AlignRight => {
                for (y, w) in [(-6.0, 8.0), (0.0, 4.5), (6.0, 7.0)] {
                    let shift = match self {
                        Icon::AlignLeft => w - 8.0,
                        Icon::AlignRight => 8.0 - w,
                        _ => 0.0,
                    };
                    line((shift - w, y), (shift + w, y));
                }
            }
            Icon::Crop => {
                p.add(egui::Shape::line(vec![v(-5.0, -10.0), v(-5.0, 5.0), v(10.0, 5.0)], s));
                p.add(egui::Shape::line(vec![v(-10.0, -5.0), v(5.0, -5.0), v(5.0, 10.0)], s));
            }
            Icon::Mic => {
                p.rect_filled(egui::Rect::from_min_max(v(-3.5, -9.5), v(3.5, 2.0)), 3.5 * k, color);
                let cup: Vec<egui::Pos2> = (0..=12).map(|n| std::f32::consts::PI * n as f32 / 12.0).map(|a| v(-7.0 * a.cos(), -1.0 + 7.0 * a.sin())).collect();
                p.add(egui::Shape::line(cup, s));
                line((0.0, 6.0), (0.0, 9.5));
                line((-3.5, 9.5), (3.5, 9.5));
            }
            Icon::Smile => {
                p.circle_stroke(c, 9.0 * k, s);
                p.circle_filled(v(-3.2, -2.5), 1.4 * k, color);
                p.circle_filled(v(3.2, -2.5), 1.4 * k, color);
                let smile: Vec<egui::Pos2> = (0..=10).map(|n| (20.0 + n as f32 * 14.0f32).to_radians()).map(|a| v(5.0 * a.cos(), 0.8 + 4.4 * a.sin())).collect();
                p.add(egui::Shape::line(smile, s));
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
    let cell = if touch(ui.ctx()) { FINGER } else { 28.0 };
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(cell * 3.0), Sense::hover());
    ui.painter().rect_filled(rect, 12, RAISED);
    let mut picked = None;
    for (k, name) in ["Top left", "Top", "Top right", "Left", "Middle", "Right", "Bottom left", "Bottom", "Bottom right"].into_iter().enumerate() {
        let (col, row) = ((k % 3) as i8 - 1, (k / 3) as i8 - 1);
        let side = vec2(col as f32, row as f32);
        let r = Rect::from_center_size(rect.center() + side * cell, Vec2::splat(cell));
        let resp = ui.interact(r, ui.scope_id().with(("align", col, row)), Sense::click());
        let hot = resp.hovered() || resp.is_pointer_button_down_on();
        if hot {
            ui.painter().rect_filled(r.shrink(3.0), 9, ACCENT.gamma_multiply(0.2));
        }
        // Small frames with a block where the picture would go.
        let ink = if hot { ACCENT } else { TEXT };
        let frame = Rect::from_center_size(r.center(), Vec2::splat(cell * 0.46));
        ui.painter().rect_stroke(frame, 3, Stroke::new(1.2, ink.gamma_multiply(0.45)), StrokeKind::Inside);
        let block = frame.width() * 0.42;
        let reach = (frame.width() - block) / 2.0 - 2.5;
        ui.painter().rect_filled(Rect::from_center_size(frame.center() + side * reach, Vec2::splat(block)), 2, ink);
        named(&resp, ui, false, name);
        if resp.clicked() {
            picked = Some((col, row));
        }
    }
    picked
}

/// A square icon-only button that stays lit while `on`.
pub fn icon_toggle(ui: &mut Ui, icon: Icon, size: f32, on: bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    if on || resp.hovered() {
        ui.painter().rect_filled(rect, 10, if on { ACCENT.gamma_multiply(0.2) } else { RAISED });
    }
    icon.paint(ui.painter(), rect.center(), if on { ACCENT } else { TEXT });
    resp
}

/// A round icon-only button.
pub fn icon_button(ui: &mut Ui, icon: Icon, size: f32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    let color = if ui.is_enabled() { TEXT } else { DIM.gamma_multiply(0.5) };
    if resp.hovered() || resp.is_pointer_button_down_on() {
        ui.painter().circle_filled(rect.center(), size / 2.0, RAISED);
    }
    icon.paint(ui.painter(), rect.center(), color);
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A number typed into a slider's box means what the box shows.
    #[test]
    fn typed_numbers_mean_what_is_shown() {
        assert_eq!(typed("70", (0.0, 1.0), &pct), Some(0.7));
        assert_eq!(typed(" 70 %", (0.0, 1.0), &pct), Some(0.7));
        assert_eq!(typed("-50", (-1.0, 1.0), &signed), Some(-0.5));
        assert_eq!(typed("90°", (-180.0, 180.0), &degrees), Some(90.0));
        assert!((typed("2.5", (0.1, 60.0), &seconds).unwrap() - 2.5).abs() < 1e-9);
        assert!((typed("1,5x", (0.1, 10.0), &times).unwrap() - 1.5).abs() < 1e-9);
        assert_eq!(typed("abc", (0.0, 1.0), &pct), None);
    }
}
