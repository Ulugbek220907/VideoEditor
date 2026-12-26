//! Speaking over the video: the settings page with the record button, and
//! what happens while it records.

use crate::lang::{t, tf};
use super::{Editor, ExportState, Selection, Sheet};
use crate::platform;
use crate::record::{Recorder, Take};
use crate::widgets::{self, fmt_clock, fmt_time, strong, DIM, TEXT};
use editor_core::Project;
use egui::{vec2, Align2, Color32, FontId, Sense, Stroke, StrokeKind, Ui, Vec2};
use std::path::PathBuf;
use std::time::Instant;

pub(crate) const RECORD: Color32 = Color32::from_rgb(244, 63, 94);
/// Shorter recordings are slips of the finger.
const SHORTEST: f64 = 0.4;

pub(crate) struct Voice {
    recorder: Recorder,
    /// Timeline time of the first thing heard.
    from: f64,
    /// The microphone has started, and the video with it.
    running: bool,
    /// `from` was measured against the sound being played.
    measured: bool,
    begun: Instant,
    /// When the app last drew itself.
    seen: Instant,
}

/// Puts a recording that began at `from` on the timeline.
fn place(project: &mut Project, file: PathBuf, take: Take, from: f64) -> u64 {
    let end = project.duration();
    let id = project.add_audio(file, take.seconds, from.max(0.0));
    if let Some(a) = project.audio.iter_mut().find(|a| a.id == id) {
        // What was said before the video began, or after its end, is cut.
        a.src_in = (-from).clamp(0.0, take.seconds);
        if end > a.start {
            a.src_out = a.src_out.min(a.src_in + end - a.start);
        }
        // Phones record quietly.
        a.volume = ((0.8 / take.peak.max(0.01)).clamp(1.0, 2.0) as f64 * 20.0).round() as f32 / 20.0;
    }
    id
}

impl Editor {
    /// Timeline time where the running recording began.
    pub(crate) fn recording_from(&self) -> Option<f64> {
        self.voice.as_ref().filter(|v| v.running).map(|v| v.from)
    }

    /// While recording without the video's sound the recording itself keeps
    /// the time, so the two cannot drift apart.
    pub(super) fn voice_clock(&self) -> Option<f64> {
        self.voice.as_ref().filter(|v| v.running && !self.prefs.hear_recording).map(|v| v.from + v.recorder.seconds())
    }

    fn start_voice(&mut self, ctx: &egui::Context) {
        self.playing = false;
        if !platform::may_record() {
            self.say(ctx, "Allow the microphone, then tap the button again");
            return;
        }
        if self.time >= self.project.duration() - 0.2 {
            self.time = 0.0;
        }
        let folder = self.prefs_path.with_file_name("recordings");
        let file = (1..).map(|n| folder.join(format!("Voice {n}.wav"))).find(|f| !f.exists()).unwrap_or_default();
        match Recorder::start(file) {
            Ok(recorder) => {
                let now = Instant::now();
                self.voice = Some(Voice { recorder, from: self.time, running: false, measured: false, begun: now, seen: now });
            }
            Err(e) => self.say(ctx, e),
        }
    }

    /// Ends the recording and puts it on the timeline.
    pub(super) fn stop_voice(&mut self, ctx: &egui::Context) {
        let Some(v) = self.voice.take() else { return };
        self.playing = false;
        let from = v.from;
        match v.recorder.finish() {
            Ok((file, take)) if take.seconds < SHORTEST => {
                let _ = std::fs::remove_file(file);
            }
            Ok((file, take)) => {
                let id = place(&mut self.project, file, take, from);
                platform::haptic();
                self.select(Selection::Audio(id));
                self.sheet = Sheet::None;
                if take.peak < 0.005 {
                    self.say(ctx, "Nothing was heard. Is the microphone covered or off?");
                }
            }
            Err(e) => self.say(ctx, e),
        }
    }

    /// Runs every frame, before the playhead moves.
    pub(super) fn voice_tick(&mut self, ctx: &egui::Context) {
        let Some(v) = &mut self.voice else { return };
        ctx.request_repaint();
        if let Some(e) = v.recorder.error() {
            self.voice = None;
            self.playing = false;
            self.say(ctx, e);
            return;
        }
        // The app was out of sight, where microphones hear nothing.
        let away = v.seen.elapsed().as_secs_f32() > 1.5;
        v.seen = Instant::now();
        if !v.running {
            if v.recorder.seconds() > 0.0 {
                v.running = true;
                v.from = self.time;
                self.playing = true;
                platform::haptic();
            } else if v.begun.elapsed().as_secs_f32() > 5.0 {
                self.voice = None;
                self.say(ctx, "The microphone does not answer. Is another app using it?");
                return;
            }
        } else {
            // Playing sound starts a little later than recording: measure
            // where the recording really began once both run.
            if self.prefs.hear_recording && !v.measured && self.time - v.from > 0.3 {
                v.from = self.time - v.recorder.seconds();
                v.measured = true;
            }
            if away || !self.playing {
                self.stop_voice(ctx);
                return;
            }
        }
        if self.sheet != Sheet::Record || !matches!(self.export, ExportState::Idle) {
            self.stop_voice(ctx);
        }
    }

    pub(super) fn voice_ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let recording = self.voice.is_some();
        let (seconds, level) = self.voice.as_ref().map_or((0.0, 0.0), |v| (v.recorder.seconds(), v.recorder.level()));
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 132.0), Sense::hover());
        let c = rect.center_top() + vec2(0.0, 48.0);
        let resp = ui.interact(egui::Rect::from_center_size(c, Vec2::splat(88.0)), ui.scope_id().with("record"), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, if recording { "Stop recording" } else { "Record" }));
        let p = ui.painter();
        if recording {
            // The voice makes the ring swell. Quiet speech shows too.
            p.circle_filled(c, 34.0 + 14.0 * level.sqrt(), RECORD.gamma_multiply(0.25));
        }
        p.circle_stroke(c, 34.0, Stroke::new(3.0, if recording { RECORD } else { TEXT }));
        let pressed = if resp.is_pointer_button_down_on() { 0.9 } else { 1.0 };
        // A round button becomes a square one.
        let how = ctx.animate_bool_with_time(resp.id, recording, 0.15);
        let half = egui::lerp(28.0..=13.0, how) * pressed;
        p.rect_filled(egui::Rect::from_center_size(c, Vec2::splat(half * 2.0)), egui::lerp(half..=5.0, how), RECORD);
        let (text, font, color) = if recording { (fmt_time(seconds), strong(17.0), TEXT) } else { (t("Tap and speak while the video plays").to_owned(), FontId::proportional(13.5), DIM) };
        p.text(rect.center_top() + vec2(0.0, 108.0), Align2::CENTER_CENTER, text, font, color);
        if recording {
            let left = (self.project.duration() - self.time).max(0.0);
            p.text(rect.right_top() + vec2(0.0, 48.0), Align2::RIGHT_CENTER, tf!("{time} left", time = fmt_clock(left)), FontId::proportional(13.0), DIM);
        }
        if resp.clicked() {
            if recording {
                self.stop_voice(&ctx);
            } else {
                self.start_voice(&ctx);
            }
        }
        ui.add_enabled_ui(!recording, |ui| {
            if widgets::switch(ui, "Hear the video while recording", "Use earphones, or it is recorded too", &mut self.prefs.hear_recording).changed() {
                self.save_prefs();
            }
        });
    }
}

/// Marks what is being recorded on a timeline.
pub(crate) fn paint_recording(p: &egui::Painter, rect: egui::Rect) {
    p.rect_filled(rect, 4, RECORD.gamma_multiply(0.3));
    p.rect_stroke(rect, 4, Stroke::new(1.0, RECORD), StrokeKind::Inside);
}

#[cfg(test)]
mod tests {
    use super::*;
    use editor_core::{ClipKind, MediaInfo, Orientation, Resolution, Settings};

    #[test]
    fn a_recording_lands_where_it_was_spoken() {
        let mut p = Project::new("t", Settings::new(Resolution::K1, Orientation::Portrait));
        let info = MediaInfo { duration: 10.0, width: 100, height: 100, has_video: true, has_audio: true };
        p.add_clip("a.mp4".into(), ClipKind::Video, &info, None);
        let take = Take { seconds: 4.0, peak: 0.5 };
        let id = place(&mut p, "v.wav".into(), take, 3.0);
        let a = p.audio.iter().find(|a| a.id == id).unwrap();
        assert_eq!((a.start, a.src_in, a.src_out, a.volume), (3.0, 0.0, 4.0, 1.6));
        // Begun a moment before the start, and running past the end.
        let id = place(&mut p, "v.wav".into(), take, -0.25);
        let a = p.audio.iter().find(|a| a.id == id).unwrap();
        assert_eq!((a.start, a.src_in, a.src_out), (0.0, 0.25, 4.0));
        let id = place(&mut p, "v.wav".into(), take, 8.0);
        let a = p.audio.iter().find(|a| a.id == id).unwrap();
        assert_eq!((a.start, a.src_out), (8.0, 2.0));
    }
}
