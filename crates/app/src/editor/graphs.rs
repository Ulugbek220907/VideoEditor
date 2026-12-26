//! Graph editors for sound: the equaliser's frequency curve with a handle
//! per band, and the volume curve drawn over the waveform.

use crate::lang::t;
use crate::waveform::{self, Peaks};
use crate::widgets::{self, ACCENT, DIM, RAISED, TEXT};
use editor_core::fx::eq_response;
use editor_core::{Pace, SoundFx, SpeedPoint, EQ_BANDS, EQ_RANGE, MAX_SPEED, MIN_SPEED};
use egui::{pos2, vec2, Align2, Color32, FontId, Pos2, Rect, Response, Sense, Stroke, Ui};

const LO: f32 = 20.0;
const HI: f32 = 20_000.0;
/// The equaliser graph shows this many dB up and down.
const SPAN_DB: f32 = 15.0;
/// How close (points) the pointer must be to a handle to grab it.
fn grab(ui: &Ui) -> f32 {
    if widgets::touch(ui.ctx()) {
        26.0
    } else {
        16.0
    }
}

/// A finger that goes up or down beside the points is on its way through the
/// page, not drawing. Scrolls the page and returns whether it is.
fn passes(ui: &Ui, resp: &Response, on_point: impl Fn(Pos2) -> bool) -> bool {
    let key = resp.id.with("passes");
    if resp.drag_started() {
        let way = resp.total_drag_delta().unwrap_or_default();
        let beside = !ui.input(|i| i.pointer.press_origin()).is_some_and(on_point);
        let passes = widgets::touch(ui.ctx()) && beside && way.y.abs() > way.x.abs();
        ui.data_mut(|m| m.insert_temp(key, passes));
    }
    let passes = resp.dragged() && ui.data(|m| m.get_temp(key)).unwrap_or(false);
    if passes {
        ui.scroll_with_delta_animation(vec2(0.0, resp.drag_delta().y), egui::style::ScrollAnimation::none());
    }
    passes
}

fn freq_x(rect: Rect, f: f32) -> f32 {
    let t = (f.max(LO).log10() - LO.log10()) / (HI.log10() - LO.log10());
    rect.left() + t * rect.width()
}

fn x_freq(rect: Rect, x: f32) -> f32 {
    let t = ((x - rect.left()) / rect.width()).clamp(0.0, 1.0);
    10f32.powf(LO.log10() + t * (HI.log10() - LO.log10()))
}

fn db_y(rect: Rect, db: f32) -> f32 {
    rect.center().y - db / SPAN_DB * rect.height() / 2.0
}

fn label_hz(f: f32) -> String {
    if f >= 1000.0 {
        format!("{}k", (f / 1000.0).round())
    } else {
        format!("{f:.0}")
    }
}

/// The equaliser: drag a band's handle up or down, double click it to put
/// it back to 0 dB. Returns whether anything changed.
pub(crate) fn eq_editor(ui: &mut Ui, eq: &mut [f32; 5], drag: &mut Option<usize>) -> bool {
    let height = 150.0;
    let (outer, resp) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click_and_drag());
    let p = ui.painter().with_clip_rect(outer);
    p.rect_filled(outer, 8, RAISED.gamma_multiply(0.7));
    let rect = outer.shrink2(vec2(10.0, 16.0));
    let rect = Rect::from_min_max(rect.min, pos2(rect.right(), rect.bottom() - 6.0));
    // Grid: decades and dB steps.
    for f in [50.0, 100.0, 200.0, 500.0, 1000.0, 2000.0, 5000.0, 10000.0] {
        let x = freq_x(rect, f);
        p.line_segment([pos2(x, rect.top()), pos2(x, rect.bottom())], Stroke::new(1.0, Color32::from_white_alpha(14)));
        if [100.0, 1000.0, 10000.0].contains(&f) {
            p.text(pos2(x, outer.bottom() - 2.0), Align2::CENTER_BOTTOM, label_hz(f), FontId::proportional(9.5), DIM);
        }
    }
    for db in [-12.0, -6.0, 0.0, 6.0, 12.0] {
        let y = db_y(rect, db);
        let stroke = if db == 0.0 { Stroke::new(1.0, Color32::from_white_alpha(60)) } else { Stroke::new(1.0, Color32::from_white_alpha(14)) };
        p.line_segment([pos2(rect.left(), y), pos2(rect.right(), y)], stroke);
        if db != 0.0 {
            p.text(pos2(outer.left() + 3.0, y), Align2::LEFT_CENTER, format!("{db:+.0}"), FontId::proportional(9.0), DIM.gamma_multiply(0.8));
        }
    }
    // The curve.
    let points: Vec<Pos2> = (0..=160)
        .map(|k| {
            let x = rect.left() + rect.width() * k as f32 / 160.0;
            let db = eq_response(eq, x_freq(rect, x)).clamp(-SPAN_DB, SPAN_DB);
            pos2(x, db_y(rect, db))
        })
        .collect();
    // Shaded between the curve and 0 dB, a column at a time.
    let zero = db_y(rect, 0.0);
    for w in points.windows(2) {
        let (a, b) = (w[0], w[1]);
        let mid = pos2((a.x + b.x) / 2.0, (a.y + b.y) / 2.0);
        p.line_segment([pos2(mid.x, zero), mid], Stroke::new(b.x - a.x + 0.5, ACCENT.gamma_multiply(0.12)));
    }
    p.add(egui::Shape::line(points, Stroke::new(2.0, ACCENT)));

    // Handles.
    let handle = |gains: &[f32; 5], i: usize| pos2(freq_x(rect, EQ_BANDS[i]), db_y(rect, gains[i]));
    let before = *eq;
    let pointer = ui.input(|i| i.pointer.interact_pos());
    let reach = grab(ui);
    let nearest =
        |pos: Pos2| (0..5).map(|i| (i, (handle(&before, i) - pos).length())).filter(|(_, d)| *d <= reach).min_by(|a, b| a.1.total_cmp(&b.1)).map(|(i, _)| i);
    let passing = passes(ui, &resp, |at| nearest(at).is_some());
    if resp.drag_started() && !passing {
        *drag = ui.input(|i| i.pointer.press_origin()).and_then(nearest).or_else(|| {
            // Pressing anywhere in a band's column grabs that band.
            let x = ui.input(|i| i.pointer.press_origin()).map(|p| p.x)?;
            (0..5).min_by(|a, b| (freq_x(rect, EQ_BANDS[*a]) - x).abs().total_cmp(&(freq_x(rect, EQ_BANDS[*b]) - x).abs()))
        });
    }
    let mut changed = false;
    if let (Some(i), Some(pos)) = (*drag, pointer) {
        if resp.dragged() {
            let db = (-(pos.y - rect.center().y) / (rect.height() / 2.0) * SPAN_DB).clamp(-EQ_RANGE, EQ_RANGE);
            // Whole and half dB are easier to read back.
            let db = (db * 2.0).round() / 2.0;
            if db != eq[i] {
                eq[i] = db;
                changed = true;
            }
        }
    }
    if resp.drag_stopped() || !ui.input(|i| i.pointer.any_down()) {
        *drag = None;
    }
    if resp.double_clicked() {
        if let Some(i) = pointer.and_then(nearest) {
            eq[i] = 0.0;
            changed = true;
        }
    }
    let hover = ui.input(|i| i.pointer.hover_pos()).filter(|p| outer.contains(*p)).and_then(nearest);
    for i in 0..5 {
        let c = handle(eq, i);
        let active = *drag == Some(i) || hover == Some(i);
        p.circle_filled(c, if active { 8.0 } else { 6.5 }, if active { ACCENT } else { Color32::WHITE });
        p.circle_stroke(c, if active { 8.0 } else { 6.5 }, Stroke::new(1.5, Color32::from_black_alpha(160)));
        let below = c.y < rect.bottom() - 18.0;
        let at = if below { c + vec2(0.0, 11.0) } else { c - vec2(0.0, 11.0) };
        let anchor = if below { Align2::CENTER_TOP } else { Align2::CENTER_BOTTOM };
        let text = if active { format!("{} Hz {:+.1} dB", label_hz(EQ_BANDS[i]), eq[i]) } else { label_hz(EQ_BANDS[i]) };
        p.text(at, anchor, text, FontId::proportional(if active { 11.0 } else { 9.5 }), if active { TEXT } else { DIM });
    }
    if hover.is_some() || drag.is_some() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
    }
    changed
}

/// The volume curve over the sound's waveform, for source times
/// `range.0..range.1`. Click to add a point, drag points, double click one
/// to remove it. `volume` scales the waveform as it will be heard.
#[allow(clippy::too_many_arguments)]
pub(crate) fn curve_editor(
    ui: &mut Ui,
    sound: &mut SoundFx,
    range: (f64, f64),
    peaks: Option<&Peaks>,
    volume: f32,
    playhead: Option<f64>,
    drag: &mut Option<usize>,
) -> bool {
    let height = 130.0;
    let (outer, resp) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click_and_drag());
    let p = ui.painter().with_clip_rect(outer);
    p.rect_filled(outer, 8, RAISED.gamma_multiply(0.7));
    let rect = outer.shrink2(vec2(10.0, 8.0));
    let (from, to) = (range.0, range.1.max(range.0 + 0.01));
    let x_of = |t: f64| rect.left() + ((t - from) / (to - from)) as f32 * rect.width();
    let t_of = |x: f32| from + ((x - rect.left()) / rect.width()).clamp(0.0, 1.0) as f64 * (to - from);
    let y_of = |g: f32| rect.bottom() - g.clamp(0.0, 2.0) / 2.0 * rect.height();
    let g_of = |y: f32| ((rect.bottom() - y) / rect.height() * 2.0).clamp(0.0, 2.0);

    // Half height at 100%, so turning it up shows too.
    match peaks {
        Some(peaks) => {
            let sound_ref = &*sound;
            waveform::paint(&p, rect, outer, peaks, from, to, Color32::from_rgb(96, 165, 250).gamma_multiply(0.75), &|t| 0.5 * volume * sound_ref.gain_at(t));
        }
        None => {
            p.text(rect.center(), Align2::CENTER_CENTER, t("Reading the sound…"), FontId::proportional(12.0), DIM);
        }
    }
    // 100% and 200% lines.
    for (g, label) in [(1.0, "100%"), (2.0, "200%")] {
        let y = y_of(g);
        p.add(egui::Shape::dashed_line(&[pos2(rect.left(), y), pos2(rect.right(), y)], Stroke::new(1.0, Color32::from_white_alpha(50)), 4.0, 4.0));
        p.text(pos2(rect.right() - 2.0, y + 2.0), Align2::RIGHT_TOP, label, FontId::proportional(9.0), DIM);
    }
    if let Some(t) = playhead.filter(|t| *t >= from && *t <= to) {
        let x = x_of(t);
        p.line_segment([pos2(x, outer.top()), pos2(x, outer.bottom())], Stroke::new(1.5, Color32::WHITE.gamma_multiply(0.8)));
    }

    // The curve itself.
    let points: Vec<Pos2> = sound.envelope.iter().map(|pt| pos2(x_of(pt.t), y_of(pt.gain))).collect();
    let line: Vec<Pos2> = if points.is_empty() {
        vec![pos2(rect.left(), y_of(1.0)), pos2(rect.right(), y_of(1.0))]
    } else {
        let mut l = vec![pos2(rect.left(), points[0].y)];
        l.extend(points.iter().copied());
        l.push(pos2(rect.right(), points[points.len() - 1].y));
        l
    };
    p.add(egui::Shape::line(line, Stroke::new(2.0, ACCENT)));

    let pointer = ui.input(|i| i.pointer.interact_pos());
    let reach = grab(ui);
    let nearest = |pos: Pos2| points.iter().enumerate().map(|(i, c)| (i, (*c - pos).length())).filter(|(_, d)| *d <= reach).min_by(|a, b| a.1.total_cmp(&b.1)).map(|(i, _)| i);
    let mut changed = false;
    let passing = passes(ui, &resp, |at| nearest(at).is_some());
    if resp.drag_started() && !passing {
        let origin = ui.input(|i| i.pointer.press_origin());
        *drag = match origin.and_then(&nearest) {
            Some(i) => Some(i),
            // Dragging from empty space makes a point there and moves it.
            None => origin.filter(|o| rect.expand(4.0).contains(*o)).map(|o| {
                changed = true;
                sound.set_point(t_of(o.x), g_of(o.y))
            }),
        };
    }
    if let (Some(i), Some(pos), true) = (*drag, pointer, resp.dragged()) {
        if i < sound.envelope.len() {
            let lo = if i > 0 { sound.envelope[i - 1].t + 0.01 } else { from };
            let hi = if i + 1 < sound.envelope.len() { sound.envelope[i + 1].t - 0.01 } else { to };
            let t = t_of(pos.x).clamp(lo, hi.max(lo));
            let g = g_of(pos.y);
            // Snap to 100% so a flat stretch is easy to get back.
            let g = if (g - 1.0).abs() < 0.04 { 1.0 } else { g };
            sound.envelope[i] = editor_core::VolumePoint { t, gain: g };
            changed = true;
        }
    }
    if resp.drag_stopped() || !ui.input(|i| i.pointer.any_down()) {
        *drag = None;
    }
    if resp.double_clicked() {
        if let Some(i) = pointer.and_then(&nearest) {
            sound.envelope.remove(i);
            changed = true;
        }
    } else if resp.clicked() && drag.is_none() {
        if let Some(pos) = pointer.filter(|p| rect.expand(4.0).contains(*p)) {
            if nearest(pos).is_none() {
                sound.set_point(t_of(pos.x), g_of(pos.y));
                changed = true;
            }
        }
    }
    let hover = ui.input(|i| i.pointer.hover_pos()).filter(|p| outer.contains(*p));
    let hovered = hover.and_then(&nearest);
    for (i, pt) in sound.envelope.iter().enumerate() {
        let c = pos2(x_of(pt.t), y_of(pt.gain));
        let active = *drag == Some(i) || hovered == Some(i);
        p.circle_filled(c, if active { 7.0 } else { 5.5 }, if active { ACCENT } else { Color32::WHITE });
        p.circle_stroke(c, if active { 7.0 } else { 5.5 }, Stroke::new(1.5, Color32::from_black_alpha(160)));
        if active {
            let label = format!("{:.0}%", pt.gain * 100.0);
            p.text(c - vec2(0.0, 10.0), Align2::CENTER_BOTTOM, label, FontId::proportional(11.0), TEXT);
        }
    }
    if hovered.is_some() || drag.is_some() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
    } else if hover.is_some() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
    }
    changed
}

/// A speed curve over source times `range.0..range.1`: normal speed in the
/// middle, ten times as fast at the top, ten times slower at the bottom.
/// Works like the volume curve.
pub(crate) fn speed_editor(ui: &mut Ui, points: &mut Vec<SpeedPoint>, range: (f64, f64), playhead: Option<f64>, drag: &mut Option<usize>) {
    let (outer, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 130.0), Sense::click_and_drag());
    let p = ui.painter().with_clip_rect(outer);
    p.rect_filled(outer, 8, RAISED.gamma_multiply(0.7));
    let rect = outer.shrink2(vec2(12.0, 12.0));
    let (from, to) = (range.0, range.1.max(range.0 + 0.01));
    let x_of = |t: f64| rect.left() + ((t - from) / (to - from)) as f32 * rect.width();
    let t_of = |x: f32| from + ((x - rect.left()) / rect.width()).clamp(0.0, 1.0) as f64 * (to - from);
    let y_of = |v: f64| rect.center().y - v.clamp(MIN_SPEED, MAX_SPEED).log10() as f32 * rect.height() / 2.0;
    let v_of = |y: f32| 10f64.powf(((rect.center().y - y) / (rect.height() / 2.0)).clamp(-1.0, 1.0) as f64);
    for (v, label) in [(10.0, "10x"), (1.0, "1x"), (0.1, "0.1x")] {
        let y = y_of(v);
        p.add(egui::Shape::dashed_line(&[pos2(rect.left(), y), pos2(rect.right(), y)], Stroke::new(1.0, Color32::from_white_alpha(if v == 1.0 { 70 } else { 35 })), 4.0, 4.0));
        p.text(pos2(rect.right(), if v < 1.0 { y - 1.0 } else { y + 1.0 }), if v < 1.0 { Align2::RIGHT_BOTTOM } else { Align2::RIGHT_TOP }, label, FontId::proportional(9.5), DIM);
    }
    if let Some(t) = playhead.filter(|t| *t >= from && *t <= to) {
        p.vline(x_of(t), outer.y_range(), Stroke::new(1.5, Color32::WHITE.gamma_multiply(0.8)));
    }
    let pace = Pace { speed: 1.0, curve: points };
    let line: Vec<Pos2> = (0..=(rect.width() / 3.0) as usize).map(|i| rect.left() + i as f32 * 3.0).map(|x| pos2(x, y_of(pace.at(t_of(x))))).collect();
    p.add(egui::Shape::line(line, Stroke::new(2.0, ACCENT)));

    // Adds a point; the first one comes with one at each end, so only the
    // part around it changes.
    let add = |points: &mut Vec<SpeedPoint>, at: Pos2| -> usize {
        if points.is_empty() {
            points.extend([from, to].map(|t| SpeedPoint { t, speed: 1.0 }));
        }
        let t = t_of(at.x);
        let i = points.partition_point(|p| p.t < t);
        points.insert(i, SpeedPoint { t, speed: v_of(at.y) });
        i
    };
    let reach = grab(ui);
    let nearest = |points: &[SpeedPoint], pos: Pos2| {
        let away = |p: &SpeedPoint| (pos2(x_of(p.t), y_of(p.speed)) - pos).length();
        (0..points.len()).filter(|i| away(&points[*i]) <= reach).min_by(|a, b| away(&points[*a]).total_cmp(&away(&points[*b])))
    };
    let pointer = ui.input(|i| i.pointer.interact_pos());
    let passing = passes(ui, &resp, |at| nearest(points, at).is_some());
    if resp.drag_started() && !passing {
        let origin = ui.input(|i| i.pointer.press_origin());
        *drag = origin.and_then(|o| nearest(points, o).or_else(|| rect.expand(6.0).contains(o).then(|| add(points, o))));
    }
    if let (Some(i), Some(pos), true) = (*drag, pointer, resp.dragged()) {
        if i < points.len() {
            let lo = if i > 0 { points[i - 1].t + 0.02 } else { from };
            let hi = if i + 1 < points.len() { points[i + 1].t - 0.02 } else { to };
            let speed = v_of(pos.y);
            // Normal speed is easy to get back to.
            let speed = if (speed.log10()).abs() < 0.04 { 1.0 } else { speed };
            points[i] = SpeedPoint { t: t_of(pos.x).clamp(lo, hi.max(lo)), speed };
        }
    }
    if resp.drag_stopped() || !ui.input(|i| i.pointer.any_down()) {
        *drag = None;
    }
    if resp.double_clicked() {
        if let Some(i) = pointer.and_then(|o| nearest(points, o)) {
            points.remove(i);
        }
    } else if resp.clicked() && drag.is_none() {
        if let Some(pos) = pointer.filter(|p| rect.expand(6.0).contains(*p)) {
            if nearest(points, pos).is_none() {
                add(points, pos);
            }
        }
    }
    let hover = ui.input(|i| i.pointer.hover_pos()).filter(|p| outer.contains(*p));
    let hovered = hover.and_then(|h| nearest(points, h));
    for (i, pt) in points.iter().enumerate().filter(|(_, p)| p.t >= from - 1e-6 && p.t <= to + 1e-6) {
        let c = pos2(x_of(pt.t), y_of(pt.speed));
        let active = *drag == Some(i) || hovered == Some(i);
        p.circle_filled(c, if active { 7.0 } else { 5.5 }, if active { ACCENT } else { Color32::WHITE });
        p.circle_stroke(c, if active { 7.0 } else { 5.5 }, Stroke::new(1.5, Color32::from_black_alpha(160)));
        if active {
            let below = c.y < rect.top() + 16.0;
            let (at, anchor) = if below { (c + vec2(0.0, 10.0), Align2::CENTER_TOP) } else { (c - vec2(0.0, 10.0), Align2::CENTER_BOTTOM) };
            p.text(at, anchor, crate::widgets::times((pt.speed * 10.0).round() / 10.0), FontId::proportional(11.0), TEXT);
        }
    }
    if hovered.is_some() || drag.is_some() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
    } else if hover.is_some() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frequency_axis_round_trips() {
        let r = Rect::from_min_size(pos2(10.0, 0.0), vec2(300.0, 100.0));
        for f in [20.0, 100.0, 1000.0, 12000.0, 20000.0] {
            assert!((x_freq(r, freq_x(r, f)) - f).abs() / f < 1e-3, "{f}");
        }
        assert!((freq_x(r, 20.0) - 10.0).abs() < 1e-3 && (freq_x(r, 20000.0) - 310.0).abs() < 1e-3);
        assert_eq!(label_hz(12000.0), "12k");
        assert_eq!(label_hz(250.0), "250");
        assert!((db_y(r, 0.0) - 50.0).abs() < 1e-3 && db_y(r, 6.0) < 50.0);
    }
}
