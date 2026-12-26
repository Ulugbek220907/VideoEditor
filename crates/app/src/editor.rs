//! The editing screen: preview, transport, timeline, tools and export.
//!
//! * `preview` - the picture, and handling what is on it
//! * `phone` - the layout for phones: bars, tools, settings sheets
//! * `tools` - the buttons for the selection, and the inspector on computers
//! * `sheets` - the settings each tool opens
//! * `text_ui`, `animate`, `stickers` - the settings with a screenful of
//!   their own
//! * `graphs` - the equaliser and volume curve editors
//! * `library` - the media library of the desktop layout
//! * `menu` - the desktop menu bar
//! * `export_ui` - the export dialog

mod animate;
mod arrange_ui;
mod export_ui;
mod follow_ui;
mod auto_ui;
mod beats;
mod blend_ui;
mod captions_ui;
mod effects_ui;
mod graphs;
mod jobs;
mod keys;
mod library;
mod listen_ui;
mod look_ui;
mod map_ui;
mod menu;
mod pauses_ui;
mod people_ui;
mod montage_ui;
mod phone;
mod read_ui;
mod preview;
mod sheets;
mod sounds_ui;
mod speed;
mod split_ui;
mod steady_ui;
mod stickers;
mod text_ui;
mod tools;
pub(crate) mod voice;
#[cfg(test)]
mod layout_tests;

pub(crate) use beats::paint_beats;
pub(crate) use export_ui::ExportState;
pub(crate) use library::LibraryDrag;
pub(crate) use library::LibraryDrop;
pub(crate) use sheets::{format_tile, paint_shape_icon, Sheet};
pub(crate) use stickers::{emoji_picture, is_sticker, paint_sticker};

use crate::lang::{t, tf, tn};
use crate::browser::{Browser, BrowserEvent, Pick};
use crate::platform;
use crate::home::Goal;
use crate::looks::{Looks, Previews};
use crate::player::Player;
use crate::prefs::Prefs;
use crate::sound::Sound;
use crate::thumbs::Thumbs;
use crate::timeline::{Action, TimelineState, Track};
use crate::tracks::DeskState;
use crate::waveform::Waveforms;
use crate::widgets::{Hint, self, chip, fmt_time, icon_button, primary_button, Icon, ACCENT, BG, DIM, PANEL, TEXT};
pub(crate) use read_ui::is_reading;
use preview::{Placement, PreviewAsk, PreviewDrag};
use crate::Shared;
use editor_core::media::{is_audio, is_image, is_video};
use editor_core::{Clip, ClipKind, MediaBackend, Project, ShapeItem, ShapeKind};
use egui::{Align, Align2, Color32, FontId, Layout, Panel, Rect, Sense, Stroke, Ui, Vec2};
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Selection {
    None,
    Clip(u64),
    Text(u64),
    Audio(u64),
    Overlay(u64),
    Shape(u64),
    /// A filter on its own row of the timeline.
    Filter(u64),
}

/// What Ctrl+C / Ctrl+X put aside for Ctrl+V.
#[derive(Clone)]
enum Clipboard {
    /// A main track clip.
    Clip(Clip),
    /// A picture from a layer, and its layer.
    Layer(Clip, u32),
    Text(editor_core::TextOverlay),
    Audio(editor_core::AudioClip),
    Shape(ShapeItem),
    Filter(editor_core::FilterItem),
}

/// Put on the system clipboard by Copy, so that Ctrl+V (which only arrives
/// while the clipboard holds something) reaches the editor.
const CLIPBOARD_MARK: &str = "[video editor item]";

/// Width of the inspector in the wide (landscape) layout, for a window
/// `width` points wide.
fn inspector_width(width: f32) -> f32 {
    (width * 0.22).clamp(320.0, 420.0)
}

pub struct Editor {
    pub(crate) project: Project,
    path: PathBuf,
    backend: Arc<dyn MediaBackend>,
    /// The project as of the last finished edit, for undo.
    committed: Project,
    undo: Vec<Project>,
    redo: Vec<Project>,
    /// Snapshot handed to the preview thread.
    snapshot: Arc<Project>,
    requested: Option<(Arc<Project>, f64, bool)>,
    /// Keeps the playhead from trembling with the sound device.
    even: crate::player::Even,
    pub(crate) time: f64,
    pub(crate) playing: bool,
    pub(crate) selection: Selection,
    pub(crate) sheet: Sheet,
    /// How far the open settings stuck out past their panel last frame, in
    /// points (0 when they fit). Checked by the layout tests.
    pub(crate) overflow: f32,
    /// Timeline scale in points per second.
    pub(crate) zoom: f32,
    pub(crate) tl: TimelineState,
    /// The desktop timeline's state.
    pub(crate) desk: DeskState,
    /// Share of the window's height the desktop timeline takes, and the
    /// height it is a share of.
    pub(crate) timeline_share: f32,
    /// The desktop timeline grows to show all its rows (up to about half
    /// the window) until its edge is dragged.
    pub(crate) timeline_auto: bool,
    pub(crate) layout_height: f32,
    pub(crate) prefs: Prefs,
    prefs_path: PathBuf,
    /// A hint to show once as a toast.
    pub(crate) tip: Option<String>,
    /// Files being picked that are not for the timeline.
    bringing: Option<platform::Files>,
    /// A file is being saved outside the app.
    saving: bool,
    /// Whether all captions change together, and how the selected one was.
    captions_alike: bool,
    caption_was: Option<editor_core::TextOverlay>,
    /// Where the captions' pages are on computers, and whose words are
    /// written down.
    captions_page: Sheet,
    speaker: editor_core::hear::Speaker,
    /// The line the list last went to while playing.
    caption_seen: u64,
    /// The colour the letters fade to is being chosen, not the main one.
    text_fade: bool,
    preview_drag: PreviewDrag,
    /// Where what is being moved would be without snapping, and what it was
    /// snapped to last (to feel new ones).
    raw_place: Option<Placement>,
    /// What has keyframes, while a page is drawn, and the playhead then.
    held: Vec<keys::Held>,
    held_at: f64,
    pulled: u32,
    want_back: bool,
    /// Just made, and nothing was ever added: leaving it empty deletes it.
    fresh: bool,
    /// Takes the shape of the first picture put in.
    adapt: bool,
    /// The clip whose file the picker is choosing a new one for.
    replacing: Option<u64>,
    player: Player,
    /// Sound while playing; it also keeps the time.
    sound: Sound,
    /// The project the sound was started with, when it was (re)started and
    /// the time playback reached last frame.
    sound_for: Option<Arc<Project>>,
    sound_started: f64,
    play_clock: f64,
    preview: Option<egui::TextureHandle>,
    preview_error: Option<String>,
    pub(crate) thumbs: Thumbs,
    browser: Option<Browser>,
    /// What the system's picker was opened for, until it answers.
    awaiting: Option<Pick>,
    /// Where the next picked clip goes, so several picks keep their order.
    insert_at: Option<usize>,
    export: ExportState,
    /// Brief message and the time it disappears.
    toast: Option<(String, f64)>,
    /// Show the positioning grid over the preview.
    grid: bool,
    /// The next tap on the preview picks the colour to remove.
    picking_key: bool,
    preview_pixels: Option<editor_core::Frame>,
    /// Which frame edges the picture snapped to in the current gesture:
    /// left, right, top, bottom.
    edge_snap: [bool; 4],
    /// Laid out for a landscape window (settings in a side panel).
    wide: bool,
    clipboard: Option<Clipboard>,
    /// The item a copied look is given to, as it was before.
    look_before: Option<editor_core::alike::Sample>,
    /// Whether the phone's row of tools was last shown for a selection.
    tools_for: bool,
    pub(crate) waveforms: Waveforms,
    /// Saved filter looks, and previews of the filters on the selection.
    looks: Looks,
    previews: Previews,
    /// The name being typed for a look about to be saved.
    naming_look: Option<String>,
    /// The library panel's tab (desktop).
    library_tab: library::Tab,
    /// A volume curve point being dragged: its index.
    curve_drag: Option<usize>,
    /// An equaliser band being dragged.
    eq_drag: Option<usize>,
    /// The keyboard shortcuts window is open.
    show_keys: bool,
    /// The project's new name while it is being typed.
    renaming: Option<String>,
    /// The words of the selected text are about to be typed.
    focus_text: bool,
    /// Tabs open in the settings with tabs, and which colour setting shows.
    text_tab: usize,
    background_tab: usize,
    anim_tab: usize,
    filter_tab: usize,
    adjust_open: sheets::AdjustOpen,
    autos: auto_ui::Autos,
    transitions: animate::TransitionTiles,
    /// Playing just a part, to show an animation: where it ends and where
    /// the playhead goes back to.
    stop_at: Option<(f64, f64)>,
    /// Bottom of the room for the picture on phones: messages show there,
    /// where they cover neither the timeline nor the tools.
    picture_bottom: f32,
    /// The voice being recorded.
    voice: Option<voice::Voice>,
    /// Slow work the editor waits for.
    job: Option<crate::jobs::Job<jobs::Finish>>,
    /// The project is being saved as a file.
    transfer: Option<crate::transfer::Transfer>,
    beats: beats::Beats,
    pauses: pauses_ui::Pauses,
    mixes: blend_ui::Mixes,
    follow: follow_ui::Follow,
    reading: read_ui::ReadPage,
    montage: montage_ui::MontagePage,
    arrange: arrange_ui::ArrangePage,
    split_page: split_ui::SplitPage,
    /// The button for comparing is held; and it was when the picture was
    /// asked for.
    comparing: bool,
    compared: bool,
    /// Where everything is on the timeline, for the tests.
    #[cfg(test)]
    pub(crate) seen: Vec<(crate::timeline::Item, egui::Rect)>,
    /// Where the picture is, for the tests.
    #[cfg(test)]
    picture: egui::Rect,
    /// How much taller a part of the text page is than the others.
    #[cfg(test)]
    taller: f32,
    /// What the video was started for, until there is something in it.
    goal: Option<Goal>,
    effect_tiles: effects_ui::EffectTiles,
    /// The app's own sound effects.
    sounds: sounds_ui::Sounds,
    /// Which group of effects is open, and for which item.
    effect_tab: Option<(u64, editor_core::EffectGroup)>,
    /// Which page for speed is open, and for which clip.
    speed_page: Option<(u64, bool)>,
    /// Clips that were made to play forwards again, and their files.
    reversed: Vec<(editor_core::Forward, PathBuf)>,
    /// The screen is kept on.
    awake: bool,
    /// Only the picture, as big as the screen (phones).
    fullscreen: bool,
    /// The phone was turned sideways for it.
    sideways: bool,
    sticker_tab: usize,
}

impl Editor {
    pub fn open(path: &Path, backend: Arc<dyn MediaBackend>, ctx: &egui::Context, dirs: &platform::Dirs) -> Result<Self, String> {
        let prefs_path = dirs.prefs_file();
        let json = std::fs::read_to_string(path).map_err(|e| tf!("Could not open the project: {e}", e = e))?;
        let project = Project::from_json(&json).map_err(|e| tf!("The project file is damaged: {e}", e = e))?;
        Ok(Editor {
            committed: project.clone(),
            snapshot: Arc::new(project.clone()),
            project,
            path: path.to_owned(),
            undo: Vec::new(),
            redo: Vec::new(),
            requested: None,
            even: Default::default(),
            time: 0.0,
            playing: false,
            selection: Selection::None,
            sheet: Sheet::None,
            overflow: 0.0,
            zoom: 60.0,
            tl: TimelineState::default(),
            desk: DeskState::default(),
            timeline_share: 0.36,
            timeline_auto: true,
            layout_height: 800.0,
            prefs: Prefs::load(&prefs_path),
            prefs_path,
            tip: None,
            bringing: None,
            saving: false,
            captions_alike: true,
            caption_was: None,
            captions_page: Sheet::Captions,
            speaker: Default::default(),
            caption_seen: 0,
            text_fade: false,
            preview_drag: PreviewDrag::None,
            raw_place: None,
            held: Vec::new(),
            held_at: 0.0,
            pulled: 0,
            want_back: false,
            fresh: false,
            adapt: false,
            replacing: None,
            player: Player::new(backend.clone(), ctx.clone()),
            sound: Sound::new(backend.clone()),
            sound_for: None,
            sound_started: 0.0,
            play_clock: 0.0,
            preview: None,
            preview_error: None,
            thumbs: Thumbs::new(backend.clone(), ctx.clone()),
            browser: None,
            awaiting: None,
            insert_at: None,
            export: ExportState::Idle,
            toast: None,
            grid: false,
            picking_key: false,
            preview_pixels: None,
            edge_snap: [false; 4],
            wide: false,
            clipboard: None,
            look_before: None,
            tools_for: false,
            waveforms: Waveforms::new(backend.clone(), ctx.clone()),
            looks: Looks::load(dirs.data.join("looks.json")),
            previews: Previews::new(),
            naming_look: None,
            library_tab: library::Tab::Media,
            curve_drag: None,
            eq_drag: None,
            show_keys: false,
            renaming: None,
            focus_text: false,
            text_tab: 0,
            background_tab: 0,
            anim_tab: 0,
            filter_tab: 0,
            adjust_open: Default::default(),
            autos: Default::default(),
            transitions: Default::default(),
            stop_at: None,
            picture_bottom: 0.0,
            voice: None,
            job: None,
            transfer: None,
            beats: Default::default(),
            pauses: Default::default(),
            mixes: Default::default(),
            follow: Default::default(),
            reading: Default::default(),
            montage: Default::default(),
            arrange: Default::default(),
            split_page: Default::default(),
            goal: None,
            #[cfg(test)]
            seen: Vec::new(),
            #[cfg(test)]
            picture: egui::Rect::NOTHING,
            #[cfg(test)]
            taller: 0.0,
            comparing: false,
            compared: false,
            effect_tiles: Default::default(),
            sounds: Default::default(),
            effect_tab: None,
            speed_page: None,
            reversed: Vec::new(),
            awake: false,
            fullscreen: false,
            sideways: false,
            sticker_tab: 0,
            backend,
        })
    }

    /// Starts a project just made: asks for its first videos at once (on
    /// phones). Leaving without any deletes it again.
    /// Once there are any, the tool for its `goal` opens.
    /// With `adapt` the video takes the shape of what goes in first.
    pub fn begin(&mut self, shared: &Shared, pick: bool, adapt: bool, goal: Option<Goal>) {
        self.fresh = true;
        self.goal = goal;
        self.adapt = adapt;
        if pick {
            self.open_browser(Pick::Media, shared);
        }
    }

    /// Whether nothing was ever put into this new project.
    pub fn unused(&self) -> bool {
        self.fresh && self.project.duration() <= 0.0
    }

    pub fn file(&self) -> &Path {
        &self.path
    }

    /// Puts a filter on its own row of the timeline from `at`, selects it
    /// and opens its settings. Returns its id.
    /// Where something new that lasts `length` seconds goes: to the playhead.
    /// After the last picture nobody would ever see or hear it, and there the
    /// playhead is whenever the video was watched to its end. So there it
    /// ends with the video, and the playhead goes to where it starts.
    pub(crate) fn start_new(&mut self, length: f64) -> f64 {
        let end = self.project.video_duration();
        if end > 0.0 && (end - 0.25..end + 1e-3).contains(&self.time) {
            self.time = (end - length).max(0.0);
        }
        self.time
    }

    pub(crate) fn add_filter_item(&mut self, filter: editor_core::Filter, at: f64) -> u64 {
        let id = self.project.add_filter(filter, at.max(0.0));
        self.select(Selection::Filter(id));
        self.sheet = Sheet::Filter;
        id
    }

    pub(crate) fn save_prefs(&self) {
        self.prefs.save(&self.prefs_path);
    }

    pub(crate) fn select(&mut self, selection: Selection) {
        if selection != self.selection {
            self.picking_key = false;
            self.naming_look = None;
            self.selection = selection;
            self.sheet = Sheet::None;
        }
    }

    pub(crate) fn say(&mut self, ctx: &egui::Context, message: impl Into<String>) {
        self.toast = Some((message.into(), ctx.input(|i| i.time) + 3.5));
    }

    fn save(&self) {
        if let Err(e) = std::fs::write(&self.path, self.project.to_json()) {
            log::error!("saving {}: {e}", self.path.display());
        }
    }

    /// Puts everything away that was open, after a mistake in it.
    pub(crate) fn settle(&mut self) {
        (self.sheet, self.selection, self.playing) = (Sheet::None, Selection::None, false);
        (self.browser, self.renaming) = (None, None);
        self.tl = Default::default();
        self.save();
        self.tip = Some("Something went wrong. Your video is saved.".into());
    }

    /// Drops a selection whose item no longer exists.
    fn fix_selection(&mut self) {
        let p = &self.project;
        let alive = match self.selection {
            Selection::None => true,
            Selection::Overlay(id) => p.overlays.iter().any(|o| o.clip.id == id),
            Selection::Clip(id) => p.clip(id).is_some(),
            Selection::Text(id) => p.texts.iter().any(|t| t.id == id),
            Selection::Audio(id) => p.audio.iter().any(|a| a.id == id),
            Selection::Shape(id) => p.shape(id).is_some(),
            Selection::Filter(id) => p.filter_item(id).is_some(),
        };
        if !alive {
            self.selection = Selection::None;
            self.sheet = Sheet::None;
        }
    }

    fn step_history(&mut self, back: bool) {
        let (from, to) = if back { (&mut self.undo, &mut self.redo) } else { (&mut self.redo, &mut self.undo) };
        if let Some(p) = from.pop() {
            to.push(std::mem::replace(&mut self.project, p));
            self.held.clear();
            self.caption_was = None;
            // What it said was about a step that is undone now.
            self.toast = None;
            self.committed = self.project.clone();
            self.fix_selection();
            self.save();
        }
    }

    /// Per-frame housekeeping: playback clock, undo history, autosave and
    /// preview requests.
    fn tick(&mut self, ctx: &egui::Context) {
        self.voice_tick(ctx);
        let busy = self.playing || self.voice.is_some() || self.job.is_some() || matches!(self.export, ExportState::Running { .. });
        if busy != self.awake {
            self.awake = busy;
            platform::keep_awake(busy);
        }
        let duration = self.project.duration();
        if self.playing {
            // The sound starts again from the playhead when playback starts,
            // when the playhead was moved, and (at most a few times a second)
            // while the project is being changed.
            let now = ctx.input(|i| i.time);
            let moved = (self.time - self.play_clock).abs() > 1e-6;
            let changed = self.sound_for.as_ref().is_some_and(|p| !Arc::ptr_eq(p, &self.snapshot));
            let own_clock = self.voice_clock();
            if own_clock.is_none() && (self.sound_for.is_none() || moved || (changed && now - self.sound_started > 0.3)) {
                self.sound.play(self.snapshot.clone(), self.time);
                self.even.stop();
                self.sound_for = Some(self.snapshot.clone());
                self.sound_started = now;
            }
            // The sound keeps the time; without a sound device, the clock.
            self.time = match own_clock.or_else(|| self.sound.position()) {
                Some(t) => self.even.follow(now, t),
                None => self.time + ctx.input(|i| i.stable_dt).min(0.1) as f64,
            };
            if self.time >= duration {
                self.time = duration;
                self.playing = false;
            }
            if let Some((end, back)) = self.stop_at {
                if self.time >= end || !self.playing {
                    self.playing = false;
                    self.time = back;
                }
            }
            self.play_clock = self.time;
            ctx.request_repaint();
        }
        if !self.playing {
            self.even.stop();
            self.stop_at = None;
            if self.sound_for.take().is_some() {
                self.sound.stop();
            }
        }
        self.sounds_tick(ctx);
        self.time = self.time.clamp(0.0, duration);

        self.captions_tick();
        self.look_tick();
        // An edit is finished once the finger / mouse is up.
        if self.project != self.committed && !ctx.input(|i| i.pointer.any_down()) {
            self.project.tidy_layers();
            self.fix_selection();
            self.undo.push(std::mem::replace(&mut self.committed, self.project.clone()));
            if self.undo.len() > 100 {
                self.undo.remove(0);
            }
            self.redo.clear();
            self.save();
        }

        // Pictures are asked for a little before their time. Where playback
        // is stopped, the last one stays: going back to the one before would
        // be seen, and the decoder would have to start again for it.
        if !self.playing && self.time < duration - 0.05 {
            if let Some((_, t, true)) = self.requested {
                if (t - self.time).abs() < 0.2 {
                    self.time = t;
                }
            }
        }

        // While a clip is being cropped its whole picture shows.
        let crop = self.crop_view();
        self.playing &= crop.is_none();
        let compare = self.compare_view();
        let other = crop.or_else(|| compare.or_else(|| self.rest_view()).map(|p| (p, self.time)));
        // While an end is dragged, the picture at that end.
        let time = other.as_ref().map(|(_, t)| *t).or_else(|| self.cut_shown()).unwrap_or(self.time);
        let shown = other.as_ref().map_or(&self.project, |(p, _)| p);
        if *self.snapshot != *shown {
            self.snapshot = Arc::new(shown.clone());
        }
        // Playing, one picture for each the video has; when it stops, the
        // very one that is seen, as fine as it gets.
        let playing = self.playing;
        let time = if playing { self.player.moment(time, self.snapshot.settings.fps).min(duration) } else { time };
        let stale = self.requested.as_ref().is_none_or(|(p, t, was)| !Arc::ptr_eq(p, &self.snapshot) || (*t - time).abs() > 1e-4 || *was != playing);
        if stale {
            self.player.request(self.snapshot.clone(), time, playing);
            self.requested = Some((self.snapshot.clone(), time, playing));
        }
        if let Some(r) = self.player.poll() {
            match &mut self.preview {
                Some(tex) => tex.set(r.image, egui::TextureOptions::LINEAR),
                None => self.preview = Some(ctx.load_texture("preview", r.image, egui::TextureOptions::LINEAR)),
            }
            self.preview_error = r.error;
            self.preview_pixels = Some(r.frame);
        }

        // The system back button (Escape on desktop) closes the innermost
        // open thing first.
        let back = ctx.input_mut(|i| {
            i.consume_key(egui::Modifiers::NONE, egui::Key::BrowserBack) | i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)
        });
        if let Some(tip) = self.tip.take() {
            self.toast = Some((tip, ctx.input(|i| i.time) + 5.0));
        }
        if back && self.job.is_some() {
            self.stop_job();
        } else if back && matches!(self.export, ExportState::Form(_) | ExportState::Finished(_)) {
            self.export = ExportState::Idle;
        } else if back && matches!(self.export, ExportState::Idle) {
            if self.browser.take().is_some() {
                self.thumbs.cancel_pending();
            } else if self.fullscreen {
                self.fullscreen = false;
            } else if self.renaming.take().is_some() || self.naming_look.take().is_some() {
            } else if self.sheet != Sheet::None {
                self.sheet = self.sheet.before();
            } else if self.selection != Selection::None {
                self.selection = Selection::None;
            } else {
                self.save();
                self.want_back = true;
            }
        }

        if !ctx.text_edit_focused() && self.browser.is_none() && matches!(self.export, ExportState::Idle) {
            self.shortcuts(ctx);
        }
    }

    /// Keyboard shortcuts (desktop), much like other video editors.
    fn shortcuts(&mut self, ctx: &egui::Context) {
        use egui::{Key, Modifiers};
        let key = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_key(m, k));
        if key(Modifiers::NONE, Key::Space) {
            self.toggle_play();
        }
        if key(Modifiers::NONE, Key::Delete) || key(Modifiers::NONE, Key::Backspace) {
            self.delete_selection();
        }
        if key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z) || key(Modifiers::COMMAND, Key::Y) {
            self.step_history(false);
        } else if key(Modifiers::COMMAND, Key::Z) {
            self.step_history(true);
        }
        // Copy, cut and paste arrive as their own events (Ctrl+C / X / V).
        let (copy, cut, paste) = ctx.input(|i| {
            i.events.iter().fold((false, false, false), |(c, x, v), e| match e {
                egui::Event::Copy => (true, x, v),
                egui::Event::Cut => (c, true, v),
                egui::Event::Paste(_) | egui::Event::PasteImage(_) => (c, x, true),
                _ => (c, x, v),
            })
        });
        if copy || cut {
            self.copy_selection(ctx, cut);
        }
        if paste || key(Modifiers::COMMAND, Key::V) {
            self.paste(ctx);
        }
        if key(Modifiers::COMMAND, Key::D) {
            self.duplicate_selection(ctx);
        }
        if key(Modifiers::COMMAND, Key::B) || key(Modifiers::NONE, Key::S) {
            self.split(ctx);
        }
        if key(Modifiers::COMMAND, Key::T) {
            self.add_text();
        }
        if key(Modifiers::COMMAND, Key::Equals) || key(Modifiers::COMMAND, Key::Plus) {
            self.zoom = (self.zoom * 1.4).clamp(crate::tracks::MIN_ZOOM, crate::tracks::MAX_ZOOM);
        }
        if key(Modifiers::COMMAND, Key::Minus) {
            self.zoom = (self.zoom / 1.4).clamp(crate::tracks::MIN_ZOOM, crate::tracks::MAX_ZOOM);
        }
        if key(Modifiers::COMMAND, Key::Num0) {
            self.desk.fit = true;
        }
        if key(Modifiers::NONE, Key::K) {
            self.toggle_key(ctx);
        }
        if key(Modifiers::NONE, Key::G) {
            self.grid = !self.grid;
        }
        if key(Modifiers::NONE, Key::M) {
            self.prefs.snap = !self.prefs.snap;
            self.save_prefs();
            self.say(ctx, if self.prefs.snap { "Snapping on" } else { "Snapping off" });
        }
        // The playhead: a frame at a time, a second with Shift, or to either
        // end; Up / Down jump between cuts.
        let frame = 1.0 / self.project.settings.fps.max(1) as f64;
        let duration = self.project.duration();
        let step = if key(Modifiers::SHIFT, Key::ArrowLeft) {
            -1.0
        } else if key(Modifiers::SHIFT, Key::ArrowRight) {
            1.0
        } else if key(Modifiers::NONE, Key::ArrowLeft) {
            -frame
        } else if key(Modifiers::NONE, Key::ArrowRight) {
            frame
        } else {
            0.0
        };
        if step != 0.0 {
            self.playing = false;
            self.time = (self.time + step).clamp(0.0, duration);
        }
        if key(Modifiers::NONE, Key::Home) {
            self.time = 0.0;
        }
        if key(Modifiers::NONE, Key::End) {
            self.playing = false;
            self.time = duration;
        }
        let up = key(Modifiers::NONE, Key::ArrowUp);
        let down = key(Modifiers::NONE, Key::ArrowDown);
        if up || down {
            let mut cuts: Vec<f64> = self.project.layout().iter().flat_map(|s| [s.start, s.end]).collect();
            cuts.push(0.0);
            let next = if down {
                cuts.into_iter().filter(|c| *c > self.time + 1e-6).fold(f64::INFINITY, f64::min)
            } else {
                cuts.into_iter().filter(|c| *c < self.time - 1e-6).fold(f64::NEG_INFINITY, f64::max)
            };
            if next.is_finite() {
                self.playing = false;
                self.time = next.clamp(0.0, duration);
            }
        }
    }

    /// Ctrl+C (or Ctrl+X with `cut`): keeps a copy of the selected item.
    pub(crate) fn copy_selection(&mut self, ctx: &egui::Context, cut: bool) {
        let p = &self.project;
        let item = match self.selection {
            Selection::None => None,
            Selection::Clip(id) => p.clip(id).cloned().map(Clipboard::Clip),
            Selection::Overlay(id) => p.overlay(id).map(|o| Clipboard::Layer(o.clip.clone(), o.layer)),
            Selection::Text(id) => p.texts.iter().find(|t| t.id == id).cloned().map(Clipboard::Text),
            Selection::Audio(id) => p.audio.iter().find(|a| a.id == id).cloned().map(Clipboard::Audio),
            Selection::Shape(id) => p.shape(id).cloned().map(Clipboard::Shape),
            Selection::Filter(id) => p.filter_item(id).cloned().map(Clipboard::Filter),
        };
        let Some(item) = item else {
            self.say(ctx, "Select something on the timeline to copy it");
            return;
        };
        self.clipboard = Some(item);
        ctx.copy_text(CLIPBOARD_MARK.to_owned());
        if cut {
            self.delete_selection();
            self.say(ctx, "Cut · Ctrl+V puts it at the playhead");
        } else if self.wide {
            self.say(ctx, "Copied · Ctrl+V puts it at the playhead");
        } else {
            self.say(ctx, "Copied. Tap Paste to add it at the playhead, or select another one to paste only its look.");
            self.select(Selection::None);
        }
    }

    pub(crate) fn has_clipboard(&self) -> bool {
        self.clipboard.is_some()
    }

    /// Lifts a main track clip onto a new layer on top, where it stays at
    /// the same time.
    pub(crate) fn clip_to_new_layer(&mut self, ctx: &egui::Context, id: u64) {
        let Some(index) = self.project.clip_index(id) else { return };
        let start = self.project.layout()[index].start;
        let top = self.project.layer_count();
        if self.project.clip_to_layer(id, start, top, false) {
            self.selection = Selection::Overlay(id);
            self.say(ctx, "Moved onto a layer above the main track");
        }
    }

    /// Puts a layer's picture into the main track, at the cut nearest to
    /// where it starts.
    pub(crate) fn layer_to_main_track(&mut self, ctx: &egui::Context, id: u64) {
        let Some(start) = self.project.overlay(id).map(|o| o.start) else { return };
        let layout = self.project.layout();
        let end = self.project.video_duration();
        let at = |i: usize| layout.get(i).map_or(end, |s| s.start);
        let index = (0..=layout.len()).min_by(|a, b| (at(*a) - start).abs().total_cmp(&(at(*b) - start).abs())).unwrap_or(0);
        if self.project.layer_to_main(id, index) {
            self.selection = Selection::Clip(id);
            self.say(ctx, "Moved into the main track");
        }
    }

    /// Ctrl+V: puts a copy of what was copied at the playhead.
    pub(crate) fn paste(&mut self, ctx: &egui::Context) {
        let Some(item) = self.clipboard.clone() else {
            self.say(ctx, "Nothing copied yet");
            return;
        };
        self.playing = false;
        let t = match &item {
            Clipboard::Clip(_) => self.time,
            Clipboard::Layer(clip, _) => self.start_new(clip.duration()),
            Clipboard::Text(text) => self.start_new(text.duration),
            Clipboard::Audio(audio) => self.start_new(audio.duration()),
            Clipboard::Shape(shape) => self.start_new(shape.duration),
            Clipboard::Filter(f) => self.start_new(f.duration),
        };
        let p = &mut self.project;
        self.selection = match item {
            Clipboard::Clip(clip) => {
                // After the clip under the playhead.
                let index = p.clip_at(t).map_or(p.clips.len(), |i| i + 1);
                Selection::Clip(p.insert_clip(clip, index))
            }
            Clipboard::Layer(clip, layer) => Selection::Overlay(p.insert_overlay(clip, t, layer)),
            Clipboard::Text(text) => Selection::Text(p.insert_text(editor_core::TextOverlay { start: t, ..text })),
            Clipboard::Audio(audio) => Selection::Audio(p.insert_audio(editor_core::AudioClip { start: t, ..audio })),
            Clipboard::Shape(shape) => Selection::Shape(p.insert_shape(ShapeItem { start: t, ..shape })),
            Clipboard::Filter(f) => Selection::Filter(p.insert_filter(editor_core::FilterItem { start: t, ..f })),
        };
        self.sheet = Sheet::None;
        self.say(ctx, "Pasted");
    }

    /// Ctrl+D: a copy of the selected item, right after it.
    pub(crate) fn duplicate_selection(&mut self, ctx: &egui::Context) {
        let p = &mut self.project;
        let copy = match self.selection {
            Selection::Clip(id) => p.duplicate_clip(id).map(Selection::Clip),
            Selection::Overlay(id) => {
                p.overlay(id).cloned().map(|o| Selection::Overlay(p.insert_overlay(o.clip.clone(), o.end(), o.layer)))
            }
            Selection::Text(id) => p
                .texts
                .iter()
                .find(|x| x.id == id)
                .cloned()
                .map(|x| Selection::Text(p.insert_text(editor_core::TextOverlay { start: x.start + x.duration, ..x }))),
            Selection::Audio(id) => p
                .audio
                .iter()
                .find(|a| a.id == id)
                .cloned()
                .map(|a| Selection::Audio(p.insert_audio(editor_core::AudioClip { start: a.start + a.duration(), ..a }))),
            Selection::Shape(id) => p.shape(id).cloned().map(|s| Selection::Shape(p.insert_shape(ShapeItem { start: s.start + s.duration, ..s }))),
            Selection::Filter(id) => p.filter_item(id).cloned().map(|f| Selection::Filter(p.insert_filter(editor_core::FilterItem { start: f.start + f.duration, ..f }))),
            Selection::None => None,
        };
        match copy {
            Some(selection) => {
                self.selection = selection;
                self.sheet = Sheet::None;
            }
            None => self.say(ctx, "Select something on the timeline to duplicate it"),
        }
    }

    /// Splits the selected item at the playhead (the main track clip there
    /// when nothing, or a main track clip, is selected).
    pub(crate) fn split(&mut self, ctx: &egui::Context) {
        let t = self.time;
        let p = &mut self.project;
        let done = match self.selection {
            Selection::Overlay(id) => p.split_overlay(id, t),
            Selection::Text(id) => p.split_text(id, t),
            Selection::Audio(id) => p.split_audio(id, t),
            Selection::Shape(id) => p.split_shape(id, t),
            Selection::Filter(id) => p.split_filter(id, t),
            Selection::Clip(_) | Selection::None => p.split_at(t),
        };
        if done.is_none() {
            self.say(ctx, "Move the playhead inside the item to split it there");
        }
    }

    /// Cuts away what the selected item shows before (`left`) or after the
    /// playhead.
    fn trim_at_playhead(&mut self, ctx: &egui::Context, left: bool) {
        use crate::timeline::{Edge, Item};
        self.playing = false;
        let t = self.time;
        let before = self.project.clone();
        match self.selection {
            Selection::Clip(_) | Selection::None => {
                let start = self.project.clip_at(t).map(|i| self.project.layout()[i].start);
                if self.project.trim_to(t, left).is_some() && left {
                    // What was under the playhead stays under it.
                    self.time = start.unwrap_or(t);
                }
            }
            other => {
                if let Some((item, (start, end))) = Item::of(other).and_then(|i| self.span_of(i).map(|s| (i, s))) {
                    if t > start + editor_core::MIN_CLIP && t < end - editor_core::MIN_CLIP {
                        let spans = self.project.layout();
                        self.trim_to(&spans, item, if left { Edge::Start } else { Edge::End }, t);
                    }
                }
            }
        }
        if self.project == before {
            self.say(ctx, "Move the playhead inside the item to trim it there");
        }
    }

    /// Holds the picture under the playhead for two seconds.
    fn freeze(&mut self, ctx: &egui::Context) {
        self.playing = false;
        let t = self.time;
        let Some(i) = self.project.clip_at(t) else { return };
        let c = &self.project.clips[i];
        let at = c.picture_at(t - self.project.layout()[i].start);
        let folder = self.prefs_path.with_file_name("stills");
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
        let file = folder.join(format!("{stamp}.png"));
        // The very picture, not one near it as for the timeline.
        let picture = self.backend.open_video(&c.path, at, 0.05, 3840, 3840).and_then(|mut r| r.next_frame().ok_or("There is no picture here".into()));
        let still = picture.and_then(|f| {
            let f = c.steady.as_ref().map(|s| s.hold(&f, at + editor_core::media::picture_slack(0.05), (3840, 3840), true)).unwrap_or(f);
            std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
            image::save_buffer(&file, &f.data, f.width, f.height, image::ColorType::Rgba8).map_err(|e| e.to_string())?;
            Ok((f.width, f.height))
        });
        match still {
            Ok((w, h)) => {
                if let Some(id) = self.project.freeze_at(t, file, w, h, 2.0) {
                    self.select(Selection::Clip(id));
                    self.say(ctx, "The picture holds for 2 seconds. Drag its edges to change that.");
                }
            }
            Err(e) => self.say(ctx, tf!("Could not take the picture: {e}", e = e)),
        }
    }

    fn toggle_play(&mut self) {
        let duration = self.project.duration();
        if duration <= 0.0 {
            return;
        }
        self.playing = !self.playing;
        if self.playing && self.time >= duration - 0.05 {
            self.time = 0.0;
        }
    }

    /// Plays from `from` to `to` and then goes back to where it was, to
    /// show what was just chosen.
    fn play_part(&mut self, from: f64, to: f64) {
        let (from, to) = (from.max(0.0), to.min(self.project.duration()));
        if to - from < 0.05 {
            return;
        }
        let back = self.stop_at.map_or(self.time, |(_, back)| back).clamp(from, to);
        self.time = from;
        self.playing = true;
        self.stop_at = Some((to, back));
    }

    /// A copy of the selected text, shape or layer at the same time, a bit
    /// further down (from its button on the picture).
    fn duplicate_beside(&mut self) {
        const STEP: f32 = 0.05;
        let p = &mut self.project;
        self.selection = match self.selection {
            Selection::Text(id) => match p.texts.iter().find(|t| t.id == id).cloned() {
                Some(mut t) => {
                    t.keys.offset(STEP, STEP);
                    Selection::Text(p.insert_text(editor_core::TextOverlay { x: t.x + STEP, y: t.y + STEP, ..t }))
                }
                None => return,
            },
            Selection::Shape(id) => match p.shape(id).cloned() {
                Some(mut s) => {
                    s.keys.offset(STEP, STEP);
                    Selection::Shape(p.insert_shape(ShapeItem { x: s.x + STEP, y: s.y + STEP, ..s }))
                }
                None => return,
            },
            Selection::Overlay(id) => match p.overlay(id).cloned() {
                Some(o) => {
                    let mut clip = o.clip.clone();
                    (clip.xform.x, clip.xform.y) = (clip.xform.x + STEP, clip.xform.y + STEP);
                    clip.keys.offset(STEP, STEP);
                    let new = p.insert_overlay(clip, o.start, o.layer + 1);
                    p.tidy_layers();
                    Selection::Overlay(new)
                }
                None => return,
            },
            _ => return,
        };
    }

    pub(crate) fn delete_selection(&mut self) {
        match self.selection {
            Selection::Clip(id) => self.project.remove_clip(id),
            Selection::Text(id) => self.project.remove_text(id),
            Selection::Audio(id) => self.project.remove_audio(id),
            Selection::Shape(id) => self.project.remove_shape(id),
            Selection::Filter(id) => self.project.remove_filter(id),
            Selection::None => false,
            Selection::Overlay(id) => self.project.remove_overlay(id),
        };
        self.fix_selection();
    }

    /// Adds what was picked, in the order it was picked: clips go after the
    /// clip under the playhead, pictures for a layer and sounds are laid one
    /// after another from the playhead.
    fn add_picked(&mut self, ctx: &egui::Context, paths: Vec<PathBuf>, pick: Pick) {
        if let Some(id) = self.replacing.take() {
            if let Some(path) = paths.into_iter().next() {
                let kind = if is_image(&path) { ClipKind::Image } else { ClipKind::Video };
                match self.backend.probe(&path) {
                    Ok(info) if info.has_video => {
                        self.project.replace_media(id, path, kind, &info);
                    }
                    Ok(_) => self.say(ctx, tf!("{file} has no picture", file = file_label(&path))),
                    Err(e) => self.say(ctx, e),
                }
            }
            return;
        }
        if let Some(split) = self.split_page.filling.take().filter(|_| pick == Pick::Overlay) {
            return self.fill_split(ctx, paths, split);
        }
        let first = self.project.clips.is_empty() && self.fresh;
        let total = paths.len();
        let mut added = 0;
        let mut problem = None;
        // Where the next one goes; the first one to the playhead.
        let mut at = None;
        let mut layer = None;
        for path in paths {
            let info = match self.backend.probe(&path) {
                Ok(info) => info,
                Err(e) => {
                    problem = Some(e);
                    continue;
                }
            };
            let kind = if is_image(&path) { ClipKind::Image } else { ClipKind::Video };
            let has_picture = info.has_video && (kind == ClipKind::Image || (is_video(&path) && info.duration > 0.0));
            match pick {
                Pick::Media | Pick::Overlay if !has_picture => {
                    problem = Some(tf!("{file} has no picture", file = file_label(&path)));
                    continue;
                }
                Pick::Media => {
                    // A new video takes the shape of what goes in first.
                    if self.adapt && first && self.project.clips.is_empty() {
                        self.project.settings.orientation = editor_core::Orientation::nearest(info.width, info.height);
                    }
                    self.project.add_clip(path, kind, &info, self.insert_at);
                    self.insert_at = self.insert_at.map(|i| i + 1);
                }
                Pick::Overlay => {
                    let length = if kind == ClipKind::Image { editor_core::IMAGE_DURATION } else { info.duration };
                    let layer_at = at.unwrap_or_else(|| self.start_new(length * total as f64));
                    let id = self.project.add_overlay(path, kind, &info, layer_at);
                    let p = &mut self.project;
                    let (end, own) = p.overlay(id).map_or((layer_at, 0), |o| (o.end(), o.layer));
                    // Keep the pictures of one pick together on one layer.
                    match layer {
                        Some(l) if p.layer_free(l, layer_at, end, Some(id)) => {
                            if let Some(o) = p.overlay_mut(id) {
                                o.layer = l;
                            }
                        }
                        _ => layer = Some(own),
                    }
                    p.tidy_layers();
                    at = Some(end);
                    self.selection = Selection::Overlay(id);
                    self.sheet = Sheet::None;
                }
                Pick::Audio => {
                    if !info.has_audio || info.duration <= 0.0 || !(is_audio(&path) || is_video(&path)) {
                        problem = Some(tf!("{file} has no sound", file = file_label(&path)));
                        continue;
                    }
                    let audio_at = at.unwrap_or_else(|| self.start_new(info.duration * total as f64));
                    self.project.add_audio(path, info.duration, audio_at);
                    at = Some(audio_at + info.duration);
                }
            }
            added += 1;
        }
        if added > 0 {
            self.fresh = false;
            // The picture shows that it worked.
            if first && problem.is_none() {
                if let Some(goal) = self.goal.take() {
                    self.reach(ctx, goal);
                }
                return;
            }
        }
        let message = match (added, problem) {
            (0, Some(e)) => e,
            (n, Some(e)) => tf!("Added {n} of {total}. {e}", n = n, total = total, e = e),
            (n, None) => match pick {
                Pick::Media => tn!(n, "Added {n} clip|Added {n} clips"),
                Pick::Overlay => tn!(n, "Added {n} picture on a layer|Added {n} pictures on a layer"),
                Pick::Audio => tn!(n, "Added {n} sound|Added {n} sounds"),
            },
        };
        self.say(ctx, message);
    }

    /// Opens the tool a new video was started for.
    fn reach(&mut self, ctx: &egui::Context, goal: Goal) {
        let Some((id, kind)) = self.project.clips.first().map(|c| (c.id, c.kind)) else { return };
        let sheet = match goal {
            Goal::Montage if self.project.clips.len() < 2 => {
                return self.say(ctx, "Auto edit needs two or more videos or photos. Add some with the plus.");
            }
            Goal::Steady if kind != ClipKind::Video => return self.say(ctx, "Only videos can be stabilised"),
            Goal::Montage => Sheet::Montage,
            Goal::Captions => return self.open_captions(Sheet::Listen),
            Goal::Background => Sheet::Cutout,
            Goal::Steady => Sheet::Steady,
        };
        if goal != Goal::Montage {
            self.select(Selection::Clip(id));
        }
        self.sheet = sheet;
    }

    /// Adds files given from outside the app (dropped onto the window):
    /// videos and photos after the clip under the playhead, sounds from the
    /// playhead on.
    pub fn add_files(&mut self, ctx: &egui::Context, paths: Vec<PathBuf>) {
        self.playing = false;
        let (pictures, rest): (Vec<_>, Vec<_>) = paths.into_iter().partition(|p| is_video(p) || is_image(p));
        let (sounds, other): (Vec<_>, Vec<_>) = rest.into_iter().partition(|p| is_audio(p));
        if !pictures.is_empty() {
            self.insert_at = self.project.clip_at(self.time).map(|i| i + 1);
            self.add_picked(ctx, pictures, Pick::Media);
        }
        if !sounds.is_empty() {
            self.add_picked(ctx, sounds, Pick::Audio);
        }
        if let Some(p) = other.first() {
            self.say(ctx, tf!("{file} is not a video, photo or sound file", file = file_label(p)));
        }
    }

    /// Draws the screen. Returns true when the user leaves the editor.
    pub fn ui(&mut self, ui: &mut Ui, shared: &Shared) -> bool {
        let ctx = ui.ctx().clone();
        // Landscape windows on computers get the timeline across the bottom,
        // the library on the left, the preview in the middle and the
        // inspector on the right; tall ones, phones and tablets stack
        // everything and are made for fingers.
        let size = ui.available_size();
        self.wide = !platform::touch_screen(&ctx) && size.x >= 760.0 && size.x > size.y * 1.15 && size.y >= 480.0;
        widgets::set_touch(&ctx, !self.wide);
        self.tick(&ctx);
        let free = !ctx.text_edit_focused() && self.browser.is_none() && matches!(self.export, ExportState::Idle);
        if free && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::I)) {
            self.import(&ctx, shared, false);
        }
        if free && self.project.duration() > 0.0 && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::E)) {
            self.open_export(shared);
        }
        if let Some(files) = widgets::dropped_files(&ctx, "Drop to add videos, photos and music") {
            if self.browser.take().is_some() {
                self.thumbs.cancel_pending();
            }
            self.add_files(&ctx, files);
        }

        if let Some(files) = self.bringing {
            match platform::picked() {
                None => ctx.request_repaint_after(std::time::Duration::from_millis(100)),
                Some(answer) => {
                    self.bringing = None;
                    match answer {
                        Ok(paths) => self.brought(files, paths),
                        Err(e) => self.say(&ctx, e),
                    }
                }
            }
        }
        if self.saving {
            match platform::saved() {
                None => ctx.request_repaint_after(std::time::Duration::from_millis(100)),
                Some(how) => {
                    self.saving = false;
                    if let Some(message) = how.unwrap_or_else(Some) {
                        self.say(&ctx, message);
                    }
                }
            }
        }
        if let Some(pick) = self.awaiting {
            match platform::picked() {
                None => ctx.request_repaint_after(std::time::Duration::from_millis(100)),
                Some(answer) => {
                    self.awaiting = None;
                    match answer {
                        Ok(paths) if !paths.is_empty() => self.add_picked(&ctx, paths, pick),
                        Ok(_) => {
                            self.replacing = None;
                            self.want_back |= self.unused();
                        }
                        Err(e) => {
                            self.replacing = None;
                            self.say(&ctx, e);
                        }
                    }
                }
            }
        }

        if self.split_page.ask {
            self.open_browser(Pick::Overlay, shared);
        }
        if let Some(mut browser) = self.browser.take() {
            self.sounds_tick(&ctx);
            browser.heard = self.sounds.heard.as_ref().map(|(path, _)| path.clone());
            let event = egui::Frame::new().inner_margin(egui::Margin::symmetric(if ui.available_width() < 600.0 { 16 } else { 24 }, 8)).show(ui, |ui| browser.ui(ui, shared, &mut self.thumbs)).inner;
            match event {
                BrowserEvent::Close => {
                    self.stop_hearing();
                    self.thumbs.cancel_pending();
                    self.replacing = None;
                    // A new project left without anything in it goes away.
                    if self.fresh && self.project.duration() <= 0.0 {
                        self.want_back = true;
                    }
                }
                BrowserEvent::Hear(path, seconds) => {
                    self.hear(path, seconds);
                    self.browser = Some(browser);
                }
                BrowserEvent::Add(paths) => {
                    self.stop_hearing();
                    self.thumbs.cancel_pending();
                    self.add_picked(&ctx, paths, browser.pick);
                }
                BrowserEvent::None => self.browser = Some(browser),
            }
            self.toast_ui(&ctx);
            return std::mem::take(&mut self.want_back);
        }

        // Exporting takes the whole screen on phones.
        if !self.wide && self.exporting() {
            self.export_page(ui, shared);
            self.toast_ui(&ctx);
            return false;
        }

        let mut back = false;
        self.hold_keys();
        let (action, ask) = if self.wide { self.desk_ui(ui, shared, &mut back) } else { self.phone_ui(ui, shared, &mut back) };
        self.release_keys();
        if let PreviewAsk::AddMedia = ask {
            self.open_browser(Pick::Media, shared);
        }
        if std::mem::take(&mut self.montage.wants_music) {
            self.open_browser(Pick::Audio, shared);
        }
        match action {
            Some(Action::Add(Track::Overlay)) => self.open_browser(Pick::Overlay, shared),
            Some(Action::Add(Track::Audio)) => self.open_browser(Pick::Audio, shared),
            Some(Action::Add(Track::Text)) => self.add_text(),
            Some(Action::AddMedia) => self.open_browser(Pick::Media, shared),
            Some(Action::Transition(id)) => {
                self.select(Selection::Clip(id));
                self.sheet = Sheet::Transition;
            }
            None => {}
        }

        if self.wide {
            self.export_ui(&ctx, shared);
        }
        self.keys_ui(&ctx);
        self.rename_ui(&ctx);
        self.job_ui(&ctx);
        self.take_autos(&ctx);
        if let Some(t) = self.transfer.take() {
            use crate::transfer::Outcome;
            let (next, outcome) = t.step(&ctx, &shared.dirs);
            self.transfer = next;
            if let Some(Outcome::Said(text) | Outcome::Failed(text)) = outcome {
                self.say(&ctx, text);
            }
        }
        self.toast_ui(&ctx);
        back || std::mem::take(&mut self.want_back)
    }

    /// The layout for computers and tablets held sideways.
    fn desk_ui(&mut self, ui: &mut Ui, shared: &Shared, back: &mut bool) -> (Option<Action>, PreviewAsk) {
        let bar = |fill: Color32, x: i8, y: i8| egui::Frame::new().fill(fill).inner_margin(egui::Margin::symmetric(x, y));
        Panel::top("top").frame(bar(BG, 8, 6)).show_separator_line(false).show(ui, |ui| self.top_bar(ui, shared, back));
        // The timeline's height follows the window (dragging its top edge
        // changes the share).
        let height = ui.available_height();
        self.layout_height = height;
        let mut size = (height * self.timeline_share).clamp(170.0f32.min(height * 0.5), (height * 0.7).max(170.0));
        // Grown to show every row, but the picture and the inspector above
        // keep at least 380 points.
        if self.timeline_auto && self.desk.wanted > size {
            let grown = self.desk.wanted.min(height * 0.5).min(height - 380.0).round();
            if grown > size + 0.5 {
                size = grown;
            }
        }
        let action = Panel::bottom("desk-timeline")
            .frame(bar(PANEL, 0, 0))
            .show_separator_line(false)
            .resizable(false)
            .exact_size(size)
            .show(ui, |ui| self.desk_timeline_ui(ui))
            .inner;
        let total = ui.available_width();
        Panel::right("inspector")
            .frame(bar(PANEL, 16, 12))
            .show_separator_line(false)
            .resizable(false)
            .exact_size(inspector_width(total))
            .show(ui, |ui| self.inspector(ui, shared));
        // The library when there is room for it beside the preview.
        if self.prefs.show_library && ui.available_width() >= 820.0 {
            Panel::left("library")
                .frame(bar(PANEL, 12, 12))
                .show_separator_line(false)
                .resizable(false)
                .exact_size(library::library_width(total))
                .show(ui, |ui| self.library_ui(ui, shared));
        }
        Panel::bottom("transport").frame(bar(BG, 12, 4)).show_separator_line(false).show(ui, |ui| self.transport(ui));
        let ask = egui::CentralPanel::default().frame(bar(BG, 12, 4)).show(ui, |ui| self.preview_ui(ui)).inner;
        (action, ask)
    }

    fn top_bar(&mut self, ui: &mut Ui, shared: &Shared, back: &mut bool) {
        ui.horizontal(|ui| {
            if icon_button(ui, Icon::Back, 40.0).hint("Back to projects").clicked() {
                self.save();
                *back = true;
            }
            // The menu bar takes all the width it is given: give it its own.
            ui.allocate_ui_with_layout(Vec2::new(250.0, 36.0), Layout::left_to_right(Align::Center), |ui| self.menu_bar(ui, shared, back));
            ui.add_space(4.0);
            // The project's name (click to rename it), leaving room for the
            // buttons on the right.
            let room = (ui.available_width() - 320.0).max(40.0);
            ui.allocate_ui_with_layout(Vec2::new(room, 36.0), Layout::left_to_right(Align::Center), |ui| {
                let name = ui.add(egui::Label::new(egui::RichText::new(&self.project.name).size(16.0)).truncate().sense(Sense::click()));
                if name.hint("Click to rename").clicked() {
                    self.renaming = Some(self.project.name.clone());
                }
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add_enabled_ui(self.project.duration() > 0.0, |ui| primary_button(ui, "Export")).inner.hint(&crate::lang::shortcut("Ctrl+E")).clicked() {
                    self.open_export(shared);
                }
                let s = self.project.settings;
                let label = format!("{} · {}", s.orientation.label(), t(s.resolution.label()));
                if chip(ui, self.sheet == Sheet::Settings, &label).clicked() {
                    self.sheet = if self.sheet == Sheet::Settings { Sheet::None } else { Sheet::Settings };
                }
                if ui.add_enabled_ui(!self.redo.is_empty(), |ui| icon_button(ui, Icon::Redo, 36.0)).inner.clicked() {
                    self.step_history(false);
                }
                if ui.add_enabled_ui(!self.undo.is_empty(), |ui| icon_button(ui, Icon::Undo, 36.0)).inner.clicked() {
                    self.step_history(true);
                }
            });
        });
    }

    fn transport(&mut self, ui: &mut Ui) {
        let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 44.0), Sense::hover());
        let label = format!("{} / {}", fmt_time(self.time), fmt_time(self.project.duration()));
        ui.painter().text(rect.left_center(), Align2::LEFT_CENTER, label, FontId::monospace(13.0), DIM);

        let play = Rect::from_center_size(rect.center(), Vec2::splat(44.0));
        let resp = ui.interact(play, ui.scope_id().with("play"), Sense::click());
        ui.painter().circle_filled(play.center(), 21.0, if resp.hovered() { widgets::RAISED } else { PANEL });
        let icon = if self.playing { Icon::Pause } else { Icon::Play };
        icon.paint(ui.painter(), play.center(), TEXT);
        if resp.clicked() {
            self.toggle_play();
        }
        if let Some(button) = self.key_button() {
            let r = Rect::from_center_size(play.center() - Vec2::new(46.0, 0.0), Vec2::splat(36.0));
            let on = button != keys::KeyButton::Off;
            let resp = ui.interact(r, ui.scope_id().with("keyframe"), if on { Sense::click() } else { Sense::hover() });
            let name = if button == keys::KeyButton::Remove { "Remove this keyframe (K)" } else { "Add a keyframe: what is moved, sized, turned or faded here is reached at this moment (K)" };
            let resp = resp.hint(name);
            let ground = if on && resp.hovered() { widgets::RAISED } else { BG };
            ui.painter().circle_filled(r.center(), 18.0, ground);
            let ink = match button {
                keys::KeyButton::Off => DIM.gamma_multiply(0.45),
                keys::KeyButton::Add => TEXT,
                keys::KeyButton::Remove => ACCENT,
            };
            keys::paint_button(ui.painter(), r.center(), button, ink, ground, 0.9);
            if resp.clicked() {
                let ctx = ui.ctx().clone();
                self.toggle_key(&ctx);
            }
        }

        // Round buttons from the right: zoom (when there is room), the
        // positioning grid and the timeline magnet.
        let slot = |k: usize| Rect::from_center_size(rect.right_center() - Vec2::new(18.0 + k as f32 * 40.0, 0.0), Vec2::splat(36.0));
        let room = rect.right() - play.right() - 6.0;
        let mut k = 0;
        if room >= 4.0 * 40.0 {
            for (name, factor) in [("Zoom in", 1.4), ("Zoom out", 1.0 / 1.4)] {
                let r = slot(k);
                let resp = ui.interact(r, ui.scope_id().with(name), Sense::click()).hint(name);
                if resp.hovered() {
                    ui.painter().circle_filled(r.center(), 18.0, widgets::RAISED);
                }
                let line = Stroke::new(1.8, DIM);
                ui.painter().hline(r.center().x - 7.0..=r.center().x + 7.0, r.center().y, line);
                if factor > 1.0 {
                    ui.painter().vline(r.center().x, r.center().y - 7.0..=r.center().y + 7.0, line);
                }
                if resp.clicked() {
                    self.zoom = (self.zoom * factor).clamp(8.0, 600.0);
                }
                k += 1;
            }
        }
        let toggle = |ui: &mut Ui, r: Rect, icon: Icon, on: bool, name: &str| {
            let resp = ui.interact(r, ui.scope_id().with(name), Sense::click());
            if on || resp.hovered() {
                ui.painter().circle_filled(r.center(), 18.0, widgets::RAISED);
            }
            icon.paint(ui.painter(), r.center(), if on { ACCENT } else { DIM });
            resp.clicked()
        };
        if toggle(ui, slot(k), Icon::Grid, self.grid, "grid") {
            self.grid = !self.grid;
        }
        if toggle(ui, slot(k + 1), Icon::Magnet, self.prefs.snap, "magnet") {
            self.prefs.snap = !self.prefs.snap;
            self.save_prefs();
            let ctx = ui.ctx().clone();
            self.say(&ctx, if self.prefs.snap { "Snapping on: items lock to the playhead and to each other" } else { "Snapping off: items go exactly where you drop them" });
        }
    }

    fn open_browser(&mut self, pick: Pick, shared: &Shared) {
        self.playing = false;
        if !std::mem::take(&mut self.split_page.ask) {
            self.split_page.filling = None;
        }
        // New clips go after the one under the playhead.
        self.insert_at = self.project.clip_at(self.time).map(|i| i + 1);
        if platform::OWN_PICKER {
            platform::pick(if pick == Pick::Audio { platform::Files::Sounds } else { platform::Files::Media }, self.replacing.is_none());
            self.awaiting = Some(pick);
        } else {
            let mut browser = Browser::new(pick, shared);
            browser.single = self.replacing.is_some();
            self.browser = Some(browser);
        }
    }

    /// Adds a shape at the playhead and opens its settings.
    pub(crate) fn add_shape(&mut self, kind: ShapeKind) {
        self.playing = false;
        let at = self.start_new(ShapeItem::new(kind, 0.0).duration);
        let id = self.project.add_shape(kind, at);
        self.selection = Selection::Shape(id);
        self.sheet = Sheet::Shape;
    }

    /// Moves the selected clip's sound to the audio track.
    pub(crate) fn extract_audio(&mut self, ctx: &egui::Context) {
        let id = match self.selection {
            Selection::Clip(id) | Selection::Overlay(id) => id,
            _ => return,
        };
        match self.project.extract_audio(id) {
            Some(audio) => {
                self.selection = Selection::Audio(audio);
                self.sheet = Sheet::None;
                self.say(ctx, "The sound is now on the audio track, in step with the picture");
            }
            None => self.say(ctx, "This clip has no sound to take out"),
        }
    }

    /// The small window for renaming the project.
    fn rename_ui(&mut self, ctx: &egui::Context) {
        let Some(name) = &mut self.renaming else { return };
        let mut done = None;
        widgets::dialog(ctx, "rename", 340.0, |ui| {
            ui.heading(t("Rename"));
            let fresh = ui.data(|d| d.get_temp::<String>(egui::Id::NULL.with("renaming"))).is_none();
            ui.data_mut(|d| d.insert_temp(egui::Id::NULL.with("renaming"), name.clone()));
            let edit = widgets::text_input(ui, "project-name", name, "Name", false, fresh);
            let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            done = widgets::dialog_buttons(ui, "Rename", false).or(enter.then_some(true));
        });
        match done {
            Some(true) => {
                let name = self.renaming.take().unwrap_or_default();
                let name = name.trim();
                if !name.is_empty() {
                    self.project.name = name.to_owned();
                }
            }
            Some(false) => self.renaming = None,
            None => {}
        }
        if self.renaming.is_none() {
            ctx.data_mut(|d| d.remove::<String>(egui::Id::NULL.with("renaming")));
        }
    }

    fn toast_ui(&mut self, ctx: &egui::Context) {
        let Some((message, until)) = &self.toast else { return };
        if ctx.input(|i| i.time) > *until {
            self.toast = None;
            return;
        }
        // On phones over the lower edge of the picture, so that the timeline
        // and the tools, which it is often about, stay in sight.
        let (anchor, offset) = if self.wide {
            (Align2::CENTER_TOP, 64.0)
        } else if self.exporting() || self.fullscreen || self.picture_bottom <= 0.0 {
            (Align2::CENTER_BOTTOM, -84.0 - platform::safe_insets(ctx).bottom)
        } else {
            (Align2::CENTER_BOTTOM, self.picture_bottom - ctx.content_rect().bottom() - 10.0)
        };
        widgets::toast(ctx, anchor, offset, message);
    }
}

fn file_label(path: &Path) -> String {
    editor_core::media::display_name(path)
}
