//! Every settings panel, for every kind of item, has to fit the space it is
//! given: the sheet under the timeline on phones and the inspector on the
//! right on computers, at the window sizes people actually use. A panel that
//! is too wide pushes the inspector partly off screen.

use super::tools::Kind;
use super::{Editor, Selection, Sheet};
use crate::browser::{Browser, Pick};
use crate::platform::Dirs;
use crate::{widgets, Shared};
use editor_core::media::{AudioReader, EncodeParams, Result, VideoEncoder, VideoReader};
use editor_core::{Behind, ChromaKey, ClipKind, MediaBackend, MediaInfo, Orientation, Person, Project, Resolution, Settings, ShapeKind};
use egui::{pos2, vec2, Rect};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// A backend without any media: pictures and sounds simply fail to load.
struct NoMedia;

impl MediaBackend for NoMedia {
    fn probe(&self, path: &Path) -> Result<MediaInfo> {
        Err(format!("{}: no media in tests", path.display()))
    }

    fn open_video(&self, path: &Path, _: f64, _: f64, _: u32, _: u32) -> Result<Box<dyn VideoReader>> {
        Err(format!("{}: no media in tests", path.display()))
    }

    fn open_audio(&self, path: &Path, _: f64) -> Result<Box<dyn AudioReader>> {
        Err(format!("{}: no media in tests", path.display()))
    }

    fn create_encoder(&self, _: &EncodeParams) -> Result<Box<dyn VideoEncoder>> {
        Err("no encoding in tests".into())
    }
}

/// A new, empty folder for everything the app keeps.
fn shared(name: &str) -> (Shared, Arc<dyn MediaBackend>, PathBuf) {
    let tmp = std::env::temp_dir().join(format!("{name}-test-{}", std::process::id()));
    let dirs = Dirs {
        data: tmp.join("data"),
        projects: tmp.join("projects"),
        tmp: tmp.join("tmp"),
        exports: tmp.join("exports"),
        roots: vec![("Videos".into(), tmp.join("videos")), ("Music".into(), tmp.join("music"))],
        media_roots: Vec::new(),
        audio_roots: Vec::new(),
    };
    for d in [&dirs.data, &dirs.projects, &dirs.tmp, &dirs.exports] {
        std::fs::create_dir_all(d).unwrap();
    }
    let backend: Arc<dyn MediaBackend> = Arc::new(NoMedia);
    (Shared { backend: Ok(backend.clone()), dirs }, backend, tmp)
}

/// One of everything, with long names where names are shown.
fn project(orientation: Orientation) -> Project {
    let mut p = Project::new("A project with a fairly long name", Settings::new(Resolution::K1, orientation));
    let video = MediaInfo { duration: 8.0, width: 1920, height: 1080, has_video: true, has_audio: true };
    let photo = MediaInfo { duration: 0.0, width: 1200, height: 900, has_video: true, has_audio: false };
    p.add_clip(PathBuf::from("Man_shows_laptop_to_mother_94cf36d8_1080p.mp4"), ClipKind::Video, &video, None);
    p.add_clip(PathBuf::from("holiday photo.jpg"), ClipKind::Image, &photo, None);
    p.add_overlay(PathBuf::from("logo.png"), ClipKind::Image, &photo, 1.0);
    p.add_overlay(PathBuf::from("picture in picture.mp4"), ClipKind::Video, &video, 2.0);
    p.add_text("A title that is a little long", 0.5);
    let line = |start: f64, text: &str| editor_core::subtitles::Line { start, end: start + 1.5, text: text.into(), words: Vec::new() };
    p.add_captions(&[line(3.0, "What is said in the video, and that is quite a lot at once"), line(5.0, "السلام عليكم")], &Default::default());
    p.add_shape(ShapeKind::Star, 1.0);
    p.add_audio(PathBuf::from("Background music with a long file name.mp3"), 30.0, 0.0);
    p.add_filter(editor_core::Filter::Cinematic, 1.0);
    p.insert_filter(editor_core::FilterItem::effect(editor_core::Effect::NightVision, 2.0));
    // The first of each kind has keyframes.
    let key = |t: f64| editor_core::Key { t, x: 0.1 * t as f32, y: 0.2, size: 0.3 + 0.1 * t as f32, turn: 20.0 * t as f32, opacity: 1.0 };
    let keys = editor_core::Keys { list: vec![key(0.0), key(1.5)], ..Default::default() };
    p.clips[0].keys = keys.clone();
    p.overlays[0].clip.keys = keys.clone();
    p.texts[0].keys = keys.clone();
    p.shapes[0].keys = keys;
    // People without their background, in all the ways that have settings.
    p.clips[0].person = Some(Person { behind: Behind::Color, line: 0.5, ..Default::default() });
    p.clips[1].person = Some(Person { line: 0.5, ..Default::default() });
    p.overlays[0].clip.person = Some(Person { behind: Behind::Blur, line: 0.5, ..Default::default() });
    p.overlays[0].clip.key = Some(ChromaKey { color: [0, 200, 0], tolerance: 0.2 });
    p
}

fn selections(p: &Project) -> Vec<Selection> {
    let mut all = vec![Selection::None];
    all.extend(p.clips.iter().map(|c| Selection::Clip(c.id)));
    all.extend(p.overlays.iter().map(|o| Selection::Overlay(o.clip.id)));
    all.extend(p.texts.iter().map(|t| Selection::Text(t.id)));
    all.extend(p.shapes.iter().map(|s| Selection::Shape(s.id)));
    all.extend(p.audio.iter().map(|a| Selection::Audio(a.id)));
    all.extend(p.filters.iter().map(|f| Selection::Filter(f.id)));
    all
}

/// The panels the selected item has.
fn sheets(editor: &mut Editor) -> Vec<Sheet> {
    let tools = editor.tool_list();
    let mut all: Vec<Sheet> = tools
        .iter()
        .filter_map(|t| match t.kind {
            Kind::Sheet(s) if t.enabled => Some(s),
            _ => None,
        })
        .collect();
    if editor.selection == Selection::None {
        // Opened from the captions.
        all.extend([Sheet::Listen, Sheet::Language]);
    }
    all
}

/// How many tabs a panel has on phones.
fn parts(sheet: Sheet) -> usize {
    match sheet {
        Sheet::Text => super::text_ui::PARTS,
        Sheet::Cutout => super::people_ui::PARTS.len(),
        _ => 1,
    }
}

/// What was written on the screen.
fn written(shape: &egui::Shape, out: &mut Vec<String>) {
    match shape {
        egui::Shape::Text(t) => out.push(t.galley.job.text.clone()),
        egui::Shape::Vec(all) => all.iter().for_each(|s| written(s, out)),
        _ => {}
    }
}

fn draw(ctx: &egui::Context, size: (f32, f32), add: impl FnMut(&mut egui::Ui)) -> Vec<String> {
    let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(size.0, size.1))), ..Default::default() };
    let mut add = add;
    let mut shown = ctx.run_ui(input, |ui| {
        egui::CentralPanel::default().frame(egui::Frame::new()).show(ui, &mut add);
    });
    // Nothing draws here, and egui insists on that being meant.
    shown.textures_delta.clear();
    let mut texts = Vec::new();
    shown.shapes.iter().for_each(|s| written(&s.shape, &mut texts));
    texts
}

fn frame(ctx: &egui::Context, editor: &mut Editor, shared: &Shared, size: (f32, f32)) -> Vec<String> {
    draw(ctx, size, |ui| {
        editor.ui(ui, shared);
    })
}

#[test]
fn every_panel_fits_its_space() {
    let (shared, backend, tmp) = shared("layout");

    // Window sizes in points: laptops and monitors (also at 125% and 150%
    // scaling), phones, a tablet held upright, and what phones show for a
    // moment while they are turned, or beside another app.
    let sizes = [(1024.0, 640.0), (1280.0, 720.0), (1536.0, 864.0), (1920.0, 1080.0), (2560.0, 1440.0), (360.0, 740.0), (412.0, 915.0), (800.0, 1280.0), (780.0, 360.0), (320.0, 600.0), (320.0, 300.0)];
    let mut problems = Vec::new();
    let mut checked = 0;
    let plans = [Orientation::Portrait, Orientation::Landscape].map(|o| (o, "en", &sizes[..]));
    // Other languages have longer words: the tightest layouts in all of them.
    let tight = [(1024.0, 640.0), (360.0, 740.0), (780.0, 360.0), (320.0, 600.0)];
    let others = crate::lang::LANGUAGES[1..].iter().map(|l| (Orientation::Portrait, l.code, &tight[..]));
    for (orientation, language, sizes) in plans.into_iter().chain(others) {
        crate::lang::choose(Some(language), []);
        let path = shared.dirs.projects.join("layout.json");
        std::fs::write(&path, project(orientation).to_json()).unwrap();
        for &size in sizes {
            let ctx = egui::Context::default();
            widgets::apply_theme(&ctx);
            let mut editor = Editor::open(&path, backend.clone(), &ctx, &shared.dirs).unwrap();
            frame(&ctx, &mut editor, &shared, size);
            for selection in selections(&editor.project) {
                editor.select(selection);
                for (sheet, tab) in sheets(&mut editor).into_iter().flat_map(|s| (0..parts(s)).map(move |t| (s, t))) {
                    (editor.sheet, editor.text_tab, editor.background_tab) = (sheet, tab, tab);
                    editor.overflow = 0.0;
                    // Panels take their size from the frame before.
                    for _ in 0..3 {
                        frame(&ctx, &mut editor, &shared, size);
                    }
                    checked += 1;
                    if editor.overflow > 0.5 {
                        let what = editor.selection_title().0;
                        problems.push(format!("{language} {}x{} ({orientation:?} video): {what} / {sheet:?} {tab} sticks out {:.0} pt", size.0, size.1, editor.overflow));
                    }
                }
            }
        }
    }
    crate::lang::choose(None, []);
    let _ = std::fs::remove_dir_all(&tmp);
    assert!(checked > 100, "only {checked} panels were checked");
    assert!(problems.is_empty(), "{} of {checked} panels are wider than their space:\n{}", problems.len(), problems.join("\n"));
}

/// Looks at what was last drawn for things to tap that are too small for a
/// finger. 48 points is what Android's guidelines ask for.
struct Targets {
    checked: usize,
    small: BTreeMap<String, String>,
}

impl Targets {
    fn check(&mut self, ctx: &egui::Context, size: (f32, f32), place: &str) {
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(size.0, size.1));
        ctx.viewport(|v| {
            for (_, widgets) in v.prev_pass.widgets.layers() {
                for w in widgets.iter().filter(|w| w.enabled && w.visible && w.sense.senses_click()) {
                    // Only what is wholly in view: rows that scroll cut some off.
                    if !screen.contains_rect(w.rect) || (w.interact_rect.size() - w.rect.size()).length() > 1.0 {
                        continue;
                    }
                    self.checked += 1;
                    if w.rect.width() < 47.5 || w.rect.height() < 47.5 {
                        let name = v.prev_pass.widgets.info(w.id).and_then(|i| i.label.clone()).unwrap_or_default();
                        let at = w.rect;
                        let what = format!("{:.0}x{:.0} at {:.0},{:.0} {name:?}", at.width(), at.height(), at.left(), at.top());
                        self.small.entry(what).or_insert_with(|| format!("{}x{} {place}", size.0, size.1));
                    }
                }
            }
        });
    }
}

#[test]
fn fingers_can_hit_everything() {
    let (shared, backend, tmp) = shared("target");
    let path = shared.dirs.projects.join("layout.json");
    std::fs::write(&path, project(Orientation::Portrait).to_json()).unwrap();
    let mut targets = Targets { checked: 0, small: BTreeMap::new() };
    // Small and common phones, and a tablet both ways.
    for size in [(320.0, 600.0), (360.0, 640.0), (412.0, 860.0), (800.0, 1280.0), (1280.0, 800.0)] {
        let ctx = egui::Context::default();
        widgets::apply_theme(&ctx);
        ctx.data_mut(|d| d.insert_temp(egui::Id::NULL.with("touch screen"), true));

        let mut home = crate::home::Home::new(&shared);
        for _ in 0..3 {
            draw(&ctx, size, |ui| {
                home.ui(ui, &shared);
            });
        }
        targets.check(&ctx, size, "home");

        for pick in [Pick::Media, Pick::Audio] {
            let mut thumbs = crate::thumbs::Thumbs::new(backend.clone(), ctx.clone());
            let mut browser = Browser::new(pick, &shared);
            for _ in 0..3 {
                draw(&ctx, size, |ui| {
                    browser.ui(ui, &shared, &mut thumbs);
                });
            }
            targets.check(&ctx, size, "picker");
        }

        let mut editor = Editor::open(&path, backend.clone(), &ctx, &shared.dirs).unwrap();
        frame(&ctx, &mut editor, &shared, size);
        for selection in selections(&editor.project) {
            editor.select(selection);
            let mut all = sheets(&mut editor);
            all.insert(0, Sheet::None);
            for (sheet, tab) in all.into_iter().flat_map(|s| (0..parts(s)).map(move |t| (s, t))) {
                (editor.sheet, editor.text_tab, editor.background_tab) = (sheet, tab, tab);
                for _ in 0..3 {
                    frame(&ctx, &mut editor, &shared, size);
                }
                targets.check(&ctx, size, &format!("{} / {sheet:?} {tab}", editor.selection_title().0));
                // Going from one to the other, nothing jumps.
                assert!(sheet != Sheet::Text || editor.taller <= 0.0, "part {tab} of the text page is {} taller at {size:?}", editor.taller);
            }
        }
        editor.open_export(&shared);
        for _ in 0..3 {
            frame(&ctx, &mut editor, &shared, size);
        }
        assert!(editor.exporting());
        targets.check(&ctx, size, "export");
    }
    let _ = std::fs::remove_dir_all(&tmp);
    assert!(targets.checked > 2000, "only {} things to tap were checked", targets.checked);
    let small: Vec<String> = targets.small.iter().map(|(what, place)| format!("{what} ({place})")).collect();
    assert!(small.is_empty(), "{} things are too small for a finger:\n{}", small.len(), small.join("\n"));
}

/// All captions look alike, whichever of them is changed, until that is
/// switched off.
#[test]
fn captions_change_together() {
    use editor_core::subtitles::Line;
    let (shared, backend, tmp) = shared("captions");
    let path = shared.dirs.projects.join("captions.json");
    let mut p = Project::new("p", Settings::new(Resolution::K1, Orientation::Portrait));
    let photo = MediaInfo { duration: 0.0, width: 1200, height: 900, has_video: true, has_audio: false };
    p.add_clip(PathBuf::from("a.jpg"), ClipKind::Image, &photo, None);
    let title = p.add_text("Title", 0.0);
    std::fs::write(&path, p.to_json()).unwrap();
    let ctx = egui::Context::default();
    widgets::apply_theme(&ctx);
    let mut editor = Editor::open(&path, backend, &ctx, &shared.dirs).unwrap();
    let step = |editor: &mut Editor| frame(&ctx, editor, &shared, (412.0, 860.0));
    step(&mut editor);

    let line = |start: f64, text: &str| Line { start, end: start + 1.0, text: text.into(), words: Vec::new() };
    editor.take_subtitles(&[line(0.0, "one"), line(1.0, "two"), line(2.0, "three")]);
    assert_eq!(editor.sheet, Sheet::Captions);
    step(&mut editor);
    let ids: Vec<u64> = editor.project.captions().iter().map(|t| t.id).collect();
    assert_eq!(ids.len(), 3);
    // The page has one line open, without moving the playhead or making a step.
    assert_eq!((editor.selection, editor.time, editor.undo.len()), (Selection::Text(ids[0]), 0.0, 1));

    let colors = |editor: &Editor| editor.project.captions().iter().map(|t| (t.color, t.y)).collect::<Vec<_>>();
    let was = colors(&editor)[0];
    let text = editor.project.text_mut(ids[1]).unwrap();
    (text.color, text.y) = ([1, 2, 3], 0.2);
    editor.selection = Selection::Text(ids[1]);
    step(&mut editor);
    // Not known as changed: it was just selected.
    assert_eq!(colors(&editor), [was, ([1, 2, 3], 0.2), was]);
    editor.project.text_mut(ids[1]).unwrap().color = [9, 9, 9];
    step(&mut editor);
    assert_eq!(colors(&editor), [([9, 9, 9], 0.2); 3]);
    assert_eq!(editor.project.captions().iter().map(|t| t.text.as_str()).collect::<Vec<_>>(), ["one", "two", "three"]);
    assert_ne!(editor.project.texts.iter().find(|t| t.id == title).unwrap().color, [9, 9, 9]);

    editor.captions_alike = false;
    editor.project.text_mut(ids[1]).unwrap().color = [5, 5, 5];
    step(&mut editor);
    assert_eq!(colors(&editor)[0].0, [9, 9, 9]);

    // Another file takes the place of these and keeps their look.
    editor.take_subtitles(&[line(0.5, "new")]);
    step(&mut editor);
    let now = editor.project.captions();
    assert_eq!((now.len(), now[0].text.as_str(), now[0].y), (1, "new", 0.2));
    assert!(editor.project.texts.iter().any(|t| t.id == title));
    let _ = std::fs::remove_dir_all(&tmp);
}

/// Moving something at another time makes a keyframe; just looking at it
/// changes nothing.
#[test]
fn moving_makes_keyframes() {
    let (shared, backend, tmp) = shared("keys");
    let path = shared.dirs.projects.join("keys.json");
    let mut p = Project::new("p", Settings::new(Resolution::K1, Orientation::Portrait));
    let photo = MediaInfo { duration: 0.0, width: 1200, height: 900, has_video: true, has_audio: false };
    let clip = p.add_clip(PathBuf::from("a.jpg"), ClipKind::Image, &photo, None);
    let shape = p.add_shape(ShapeKind::Star, 0.0);
    std::fs::write(&path, p.to_json()).unwrap();
    let ctx = egui::Context::default();
    widgets::apply_theme(&ctx);
    let size = (412.0, 860.0);
    let mut editor = Editor::open(&path, backend, &ctx, &shared.dirs).unwrap();
    frame(&ctx, &mut editor, &shared, size);

    // A change to the picture as a slider or a finger would make it.
    let change = |editor: &mut Editor, by: &dyn Fn(&mut Project)| {
        editor.hold_keys();
        by(&mut editor.project);
        editor.release_keys();
        frame(&ctx, editor, &shared, size);
    };
    editor.select(Selection::Clip(clip));
    editor.time = 0.5;
    editor.toggle_key(&ctx);
    frame(&ctx, &mut editor, &shared, size);
    editor.time = 2.5;
    change(&mut editor, &|p| p.clips[0].xform.x = 0.4);
    let keys = editor.project.clips[0].keys.list.clone();
    assert_eq!(keys.iter().map(|k| (k.t, k.x)).collect::<Vec<_>>(), vec![(0.5, 0.0), (2.5, 0.4)]);
    assert_eq!(editor.undo.len(), 2);

    // Almost on a keyframe: that one changes, and the playhead goes there.
    editor.time = 2.47;
    change(&mut editor, &|p| p.clips[0].opacity = 0.5);
    assert_eq!(editor.project.clips[0].keys.list.len(), 2);
    assert_eq!((editor.project.clips[0].keys.list[1].opacity, editor.time), (0.5, 2.5));

    // Looking around leaves the project exactly as it is.
    editor.select(Selection::Shape(shape));
    editor.time = 0.0;
    editor.toggle_key(&ctx);
    frame(&ctx, &mut editor, &shared, size);
    editor.time = 1.0;
    change(&mut editor, &|p| (p.shapes[0].w, p.shapes[0].h) = (p.shapes[0].w * 2.0, p.shapes[0].h * 2.0));
    let (before, steps) = (editor.project.clone(), editor.undo.len());
    for i in 0..200 {
        editor.time = i as f64 * 0.013;
        frame(&ctx, &mut editor, &shared, size);
    }
    assert!(editor.project == before, "only looking changed the project");
    assert_eq!(editor.undo.len(), steps);

    // Undoing goes back one keyframe at a time.
    editor.step_history(true);
    assert_eq!(editor.project.shapes[0].keys.list.len(), 1);

    // Removing the last keyframe keeps what is seen.
    editor.select(Selection::Clip(clip));
    editor.time = 0.5;
    editor.toggle_key(&ctx);
    editor.time = 2.5;
    editor.toggle_key(&ctx);
    frame(&ctx, &mut editor, &shared, size);
    let c = &editor.project.clips[0];
    assert!(c.keys.is_empty());
    assert_eq!((c.xform.x, c.opacity), (0.4, 0.5));
    let _ = std::fs::remove_dir_all(&tmp);
}

/// Copying an item and pasting only its look onto another one.
#[test]
fn a_look_is_pasted() {
    use editor_core::alike::Part;
    let (shared, backend, tmp) = shared("paste-look");
    let mut p = project(Orientation::Portrait);
    let photo = MediaInfo { duration: 0.0, width: 1200, height: 900, has_video: true, has_audio: false };
    p.add_clip(PathBuf::from("another.jpg"), ClipKind::Image, &photo, None);
    let (a, b, c) = (p.clips[0].id, p.clips[1].id, p.clips[2].id);
    let first = p.any_clip_mut(a).unwrap();
    (first.adjust.contrast, first.opacity, first.speed) = (0.5, 0.7, 2.0);
    let path = shared.dirs.projects.join("look.json");
    std::fs::write(&path, p.to_json()).unwrap();
    let ctx = egui::Context::default();
    widgets::apply_theme(&ctx);
    let mut editor = Editor::open(&path, backend, &ctx, &shared.dirs).unwrap();
    let size = (412.0, 860.0);
    editor.selection = Selection::Clip(a);
    editor.copy_selection(&ctx, false);
    editor.selection = Selection::Text(editor.project.texts[0].id);
    assert!(!editor.can_paste_look(), "a clip's look is nothing for a text");
    editor.selection = Selection::Clip(b);
    assert!(editor.can_paste_look());
    editor.sheet = Sheet::PasteLook;
    frame(&ctx, &mut editor, &shared, size);
    let look = |e: &Editor, id: u64| e.project.clip(id).map(|c| (c.adjust.contrast, c.opacity, c.speed)).unwrap();
    assert_eq!(look(&editor, b), (0.5, 0.7, 1.0), "a photo has no speed");
    // Another clip is not changed just because the page is open.
    editor.selection = Selection::Clip(c);
    frame(&ctx, &mut editor, &shared, size);
    assert_eq!((look(&editor, c), editor.sheet), ((0.0, 1.0, 1.0), Sheet::None));
    // One setting for all.
    let others = editor.project.others_like(a);
    assert_eq!(others, [b, c]);
    editor.project.give(a, Part::Opacity, &others);
    assert_eq!(look(&editor, c), (0.0, 0.7, 1.0));
    let _ = std::fs::remove_dir_all(tmp);
}

/// Everything the app writes on the screen can be translated, and is.
#[test]
fn every_word_can_be_translated() {
    use crate::lang::tests::{known, mark, MARK};
    let (nothing, _, empty) = shared("no-words");
    let (shared, backend, tmp) = shared("words");
    let path = shared.dirs.projects.join("words.json");
    std::fs::write(&path, project(Orientation::Portrait).to_json()).unwrap();
    mark(true);
    let mut plain: BTreeMap<String, String> = BTreeMap::new();
    let mut look = |texts: Vec<String>, place: &str| {
        for t in texts {
            if !t.contains(MARK) && t.split(|c: char| !c.is_alphabetic()).any(|w| w.len() > 2) {
                plain.entry(t).or_insert_with(|| place.to_owned());
            }
        }
    };
    for size in [(412.0, 860.0), (1280.0, 800.0)] {
        let ctx = egui::Context::default();
        widgets::apply_theme(&ctx);
        // Without any project, and with one.
        for _ in 0..3 {
            let mut home = crate::home::Home::new(&nothing);
            look(draw(&ctx, size, |ui| { home.ui(ui, &nothing); }), "home");
        }
        let mut home = crate::home::Home::new(&shared);
        for _ in 0..3 {
            look(draw(&ctx, size, |ui| { home.ui(ui, &shared); }), "home");
        }
        home.show_about();
        for _ in 0..3 {
            look(draw(&ctx, size, |ui| { home.ui(ui, &shared); }), "about");
        }
        for pick in [Pick::Media, Pick::Overlay, Pick::Audio] {
            let mut thumbs = crate::thumbs::Thumbs::new(backend.clone(), ctx.clone());
            let mut browser = Browser::new(pick, &shared);
            for _ in 0..3 {
                look(draw(&ctx, size, |ui| { browser.ui(ui, &shared, &mut thumbs); }), "picker");
            }
        }
        let mut editor = Editor::open(&path, backend.clone(), &ctx, &shared.dirs).unwrap();
        frame(&ctx, &mut editor, &shared, size);
        for tab in super::library::Tab::ALL {
            editor.library_tab = tab;
            look(frame(&ctx, &mut editor, &shared, size), "library");
            look(frame(&ctx, &mut editor, &shared, size), "library");
        }
        for selection in selections(&editor.project) {
            editor.select(selection);
            let mut all = sheets(&mut editor);
            all.insert(0, Sheet::None);
            for (sheet, tab) in all.into_iter().flat_map(|s| (0..parts(s)).map(move |t| (s, t))) {
                (editor.sheet, editor.text_tab, editor.background_tab) = (sheet, tab, tab);
                for _ in 0..3 {
                    look(frame(&ctx, &mut editor, &shared, size), &format!("{sheet:?}"));
                }
            }
        }
        editor.show_keys = true;
        draw(&ctx, size, |_| editor.keys_ui(&ctx));
        look(draw(&ctx, size, |_| editor.keys_ui(&ctx)), "keys");
        editor.open_export(&shared);
        for _ in 0..3 {
            look(frame(&ctx, &mut editor, &shared, size), "export");
        }
    }
    let asked = mark(false);
    let _ = std::fs::remove_dir_all(&tmp);
    let _ = std::fs::remove_dir_all(&empty);
    if let Ok(list) = std::env::var("WORDS_LIST") {
        std::fs::write(list, asked.iter().copied().collect::<Vec<_>>().join("\u{1e}")).unwrap();
    }
    // Names of files and people's own words stay as they are.
    let own = |t: &str| {
        let p = project(Orientation::Portrait);
        t.contains(&p.name[..20])
            || editor_speech::LANGUAGES.iter().any(|l| l.1 == t)
            || crate::lang::LANGUAGES.iter().any(|l| l.name == t)
            || crate::home::LICENCES.contains(t)
            // Sizes, speeds, times, and what is put together from more words.
            || (t.starts_with(|c: char| c.is_ascii_digit()) && t.chars().filter(|c| c.is_alphabetic()).count() < 5)
            || t.contains(MARK)
            // What is on the keys is put in its place by `shortcut`.
            || (t != "Ctrl + wheel" && ["Ctrl", "Del", "Esc"].iter().any(|k| t.starts_with(k)))
            || t.starts_with("Background music with")
            || t.contains("Abc") || t.contains(crate::APP_NAME) || t.contains(&*tmp.to_string_lossy()) || [".mp4", ".jpg", ".png", ".mp3", ".json"].iter().any(|e| t.contains(e)) || p.texts.iter().any(|x| x.text.contains(t.trim_end_matches('…').trim()))
    };
    plain.retain(|t, _| !own(t));
    let missing: Vec<_> = asked.iter().filter(|a| !own(a) && !known(a)).collect();
    assert!(plain.is_empty(), "{} texts are never translated:\n{plain:#?}", plain.len());
    assert!(missing.is_empty(), "{} texts have no translations:\n{missing:#?}", missing.len());
}

/// Who watched the video to its end and adds something then sees and hears
/// it: it goes into the video, not after it.
#[test]
fn nothing_new_goes_after_the_end() {
    let (shared, backend, tmp) = shared("at-the-end");
    let path = shared.dirs.projects.join("end.json");
    let mut p = Project::new("p", Settings::new(Resolution::K1, Orientation::Portrait));
    let video = MediaInfo { duration: 8.0, width: 1080, height: 1920, has_video: true, has_audio: true };
    p.add_clip(PathBuf::from("one.mp4"), ClipKind::Video, &video, None);
    std::fs::write(&path, p.to_json()).unwrap();
    let ctx = egui::Context::default();
    widgets::apply_theme(&ctx);
    type Add = fn(&mut Editor, &egui::Context, &Shared);
    let adds: [(&str, Add); 7] = [
        ("text", |e, _, _| e.add_text()),
        ("styled text", |e, _, _| e.add_styled_text(super::text_ui::TextStyle::Title)),
        ("sticker", |e, _, _| e.add_sticker("😍")),
        ("shape", |e, _, _| e.add_shape(editor_core::ShapeKind::Arrow)),
        ("filter", |e, c, s| e.run_act(c, s, super::tools::Act::AddFilter)),
        ("effect", |e, c, s| e.run_act(c, s, super::tools::Act::AddEffect)),
        ("copy", |e, c, _| {
            e.clipboard = Some(super::Clipboard::Text(editor_core::TextOverlay { duration: 2.0, ..Default::default() }));
            e.paste(c);
        }),
    ];
    for (what, add) in adds {
        // Where the video ended; and elsewhere it goes where the playhead is.
        for (from, to) in [(8.0, if what == "copy" { 6.0 } else { 5.0 }), (7.9, if what == "copy" { 6.0 } else { 5.0 }), (7.5, 7.5), (0.0, 0.0), (2.25, 2.25)] {
            let mut editor = Editor::open(&path, backend.clone(), &ctx, &shared.dirs).unwrap();
            editor.time = from;
            add(&mut editor, &ctx, &shared);
            let p = &editor.project;
            let starts: Vec<f64> = p.texts.iter().map(|t| t.start).chain(p.shapes.iter().map(|s| s.start)).chain(p.filters.iter().map(|f| f.start)).collect();
            assert_eq!((starts, editor.time), (vec![to], to), "{what} added at {from}");
        }
    }
    let _ = std::fs::remove_dir_all(&tmp);
}

/// Where playback is stopped, the picture that is seen stays: neither it nor
/// the playhead goes back, and the decoder need not start again.
#[test]
fn stopping_keeps_the_picture() {
    let (shared, backend, tmp) = shared("stopping");
    let path = shared.dirs.projects.join("stopping.json");
    std::fs::write(&path, project(Orientation::Portrait).to_json()).unwrap();
    let ctx = egui::Context::default();
    widgets::apply_theme(&ctx);
    let mut editor = Editor::open(&path, backend.clone(), &ctx, &shared.dirs).unwrap();
    let mut finger = Finger { ctx: &ctx, shared: &shared, size: (412.0, 915.0), now: 1.0 };
    finger.step(&mut editor, 0.02, Vec::new());
    editor.time = 0.4321;
    editor.playing = true;
    let mut asked = Vec::new();
    // The sound device, if there is one, takes a moment.
    for _ in 0..400 {
        std::thread::sleep(std::time::Duration::from_millis(5));
        finger.step(&mut editor, 1.0 / 120.0, Vec::new());
        let t = editor.requested.as_ref().unwrap().1;
        if asked.last() != Some(&t) {
            asked.push(t);
        }
        if editor.time > 1.0 {
            break;
        }
    }
    assert!(editor.time > 1.0 && asked.len() > 10, "{} {}", editor.time, asked.len());
    // One for each picture of the video, whatever the screen does.
    assert!(asked.windows(2).all(|t| t[1] - t[0] > 0.03), "{asked:?}");
    assert!(asked.iter().all(|t| (t * 30.0 - (t * 30.0).round()).abs() < 1e-6), "{asked:?}");
    editor.playing = false;
    for _ in 0..3 {
        finger.step(&mut editor, 0.02, Vec::new());
        assert_eq!((editor.time, editor.requested.as_ref().unwrap().1), (asked[asked.len() - 1], asked[asked.len() - 1]));
    }
    let _ = std::fs::remove_dir_all(&tmp);
}

/// A finger on the screen, as phones report it.
struct Finger<'a> {
    ctx: &'a egui::Context,
    shared: &'a Shared,
    size: (f32, f32),
    now: f64,
}

impl Finger<'_> {
    /// Lets time pass, with what the finger did at its start.
    fn step(&mut self, editor: &mut Editor, seconds: f64, events: Vec<egui::Event>) {
        self.now += seconds;
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(self.size.0, self.size.1))), time: Some(self.now), events, ..Default::default() };
        let mut shown = self.ctx.run_ui(input, |ui| {
            egui::CentralPanel::default().frame(egui::Frame::new()).show(ui, |ui| {
                editor.ui(ui, self.shared);
            });
        });
        shown.textures_delta.clear();
    }

    /// Two fingers, each `apart` from the middle, go to another place.
    fn pinch(&mut self, editor: &mut Editor, from: egui::Pos2, apart: egui::Vec2, to: egui::Pos2, apart_then: egui::Vec2) {
        let touch = |n: u64, phase, pos| egui::Event::Touch { device_id: egui::TouchDeviceId(1), id: egui::TouchId(n), phase, pos, force: None };
        let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        // Only the first finger is the pointer.
        self.step(editor, 0.02, vec![touch(1, egui::TouchPhase::Start, from - apart), egui::Event::PointerMoved(from - apart), button(from - apart, true)]);
        self.step(editor, 0.02, vec![touch(2, egui::TouchPhase::Start, from + apart)]);
        let (length, angle) = ((apart.length(), apart_then.length()), (apart.angle(), apart_then.angle()));
        for k in 1..=20 {
            let k = k as f32 / 20.0;
            let middle = from + (to - from) * k;
            let apart = egui::Vec2::angled(egui::lerp(angle.0..=angle.1, k)) * egui::lerp(length.0..=length.1, k);
            self.step(editor, 0.02, vec![touch(1, egui::TouchPhase::Move, middle - apart), egui::Event::PointerMoved(middle - apart), touch(2, egui::TouchPhase::Move, middle + apart)]);
        }
        self.step(editor, 0.02, vec![touch(2, egui::TouchPhase::End, to + apart_then)]);
        self.step(editor, 0.02, vec![touch(1, egui::TouchPhase::End, to - apart_then), button(to - apart_then, false), egui::Event::PointerGone]);
        self.step(editor, 0.3, Vec::new());
    }

    /// Goes down at the first place, rests there, then goes on to the others.
    fn draw(&mut self, editor: &mut Editor, rest: f64, way: &[egui::Pos2]) {
        let touch = |phase, pos| egui::Event::Touch { device_id: egui::TouchDeviceId(1), id: egui::TouchId(1), phase, pos, force: None };
        let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        let (first, last) = (way[0], way[way.len() - 1]);
        self.step(editor, 0.02, vec![touch(egui::TouchPhase::Start, first), egui::Event::PointerMoved(first), button(first, true)]);
        let mut left = rest;
        while left > 0.0 {
            self.step(editor, 0.02, Vec::new());
            left -= 0.02;
        }
        for pair in way.windows(2) {
            for k in 1..=8 {
                let at = pair[0] + (pair[1] - pair[0]) * k as f32 / 8.0;
                self.step(editor, 0.02, vec![touch(egui::TouchPhase::Move, at), egui::Event::PointerMoved(at)]);
            }
        }
        self.step(editor, 0.02, vec![touch(egui::TouchPhase::End, last), button(last, false), egui::Event::PointerGone]);
        self.step(editor, 0.3, Vec::new());
    }
}

/// On the page with all clips a tap chooses, a swipe scrolls, and resting on
/// a clip picks it up.
#[test]
fn clips_are_arranged_with_a_finger() {
    let (shared, backend, tmp) = shared("arrange");
    let mut p = Project::new("p", Settings::new(Resolution::K1, Orientation::Portrait));
    let photo = MediaInfo { duration: 0.0, width: 1200, height: 900, has_video: true, has_audio: false };
    let ids: Vec<u64> = (0..24).map(|i| p.add_clip(PathBuf::from(format!("{i}.jpg")), ClipKind::Image, &photo, None)).collect();
    let path = shared.dirs.projects.join("arrange.json");
    std::fs::write(&path, p.to_json()).unwrap();
    let ctx = egui::Context::default();
    widgets::apply_theme(&ctx);
    ctx.data_mut(|d| d.insert_temp(egui::Id::NULL.with("touch screen"), true));
    let mut editor = Editor::open(&path, backend, &ctx, &shared.dirs).unwrap();
    editor.sheet = Sheet::Arrange;
    let mut finger = Finger { ctx: &ctx, shared: &shared, size: (412.0, 915.0), now: 1.0 };
    for _ in 0..4 {
        finger.step(&mut editor, 0.02, Vec::new());
    }
    assert!(widgets::touch(&ctx));
    let order = |e: &Editor| e.project.clips.iter().map(|c| c.id).collect::<Vec<_>>();
    let at = |e: &Editor, i: usize| e.arrange.places[i].center();

    // Taps choose, and the preview goes to the clip.
    let place = at(&editor, 1);
    finger.draw(&mut editor, 0.0, &[place]);
    assert_eq!(editor.arrange.chosen, [ids[1]]);
    assert!((editor.time - editor_core::IMAGE_DURATION).abs() < 1e-6);
    let place = at(&editor, 2);
    finger.draw(&mut editor, 0.0, &[place]);
    assert_eq!(editor.arrange.chosen, [ids[1], ids[2]]);

    // A swipe over the clips scrolls and changes nothing.
    let (from, top) = (at(&editor, 4), at(&editor, 0).y);
    finger.draw(&mut editor, 0.0, &[from, from - vec2(0.0, 90.0)]);
    assert_eq!((order(&editor), editor.arrange.chosen.len()), (ids.clone(), 2));
    let moved = top - at(&editor, 0).y;
    assert!(moved > 60.0, "the page scrolled by {moved}");

    let settle = |finger: &mut Finger, editor: &mut Editor| (0..150).for_each(|_| finger.step(editor, 0.02, Vec::new()));
    settle(&mut finger, &mut editor);
    // And back to the first ones.
    finger.draw(&mut editor, 0.0, &[pos2(200.0, 700.0), pos2(200.0, 880.0)]);
    settle(&mut finger, &mut editor);

    // Resting picks up both chosen ones; the page stays where it is.
    let top = at(&editor, 4).y;
    let (from, to) = (at(&editor, 2), at(&editor, 6));
    finger.draw(&mut editor, 0.4, &[from, to + vec2(20.0, 0.0)]);
    assert_eq!(at(&editor, 4).y, top);
    let mut wanted = ids.clone();
    let both: Vec<u64> = wanted.drain(1..3).collect();
    wanted.splice(5..5, both);
    assert_eq!(order(&editor), wanted);
    // One step back is all it takes.
    assert_eq!(editor.undo.len(), 1);
    let _ = std::fs::remove_dir_all(&tmp);
}

/// The gestures of both timelines, as a finger does them: on a phone, and on
/// a computer with a touch screen.
#[test]
fn timelines_follow_a_finger() {
    use crate::timeline::Item;
    let (shared, backend, tmp) = shared("fingers");
    let mut p = Project::new("p", Settings::new(Resolution::K1, Orientation::Portrait));
    let photo = MediaInfo { duration: 0.0, width: 1200, height: 900, has_video: true, has_audio: false };
    let ids: Vec<u64> = (0..4).map(|i| p.add_clip(PathBuf::from(format!("{i}.jpg")), ClipKind::Image, &photo, None)).collect();
    let text = p.add_text("Hello", 0.5);
    let path = shared.dirs.projects.join("fingers.json");
    for phone in [true, false] {
        std::fs::write(&path, p.to_json()).unwrap();
        let ctx = egui::Context::default();
        widgets::apply_theme(&ctx);
        ctx.data_mut(|d| d.insert_temp(egui::Id::NULL.with("touch screen"), phone));
        let mut editor = Editor::open(&path, backend.clone(), &ctx, &shared.dirs).unwrap();
        let mut finger = Finger { ctx: &ctx, shared: &shared, size: if phone { (412.0, 915.0) } else { (1400.0, 860.0) }, now: 1.0 };
        let settle = |finger: &mut Finger, editor: &mut Editor| (0..60).for_each(|_| finger.step(editor, 0.02, Vec::new()));
        settle(&mut finger, &mut editor);
        let rect = |e: &Editor, item: Item| e.seen.iter().find(|(i, _)| *i == item).unwrap().1;
        let zoom = editor.zoom;

        // A text goes where it is dropped: a second later.
        let from = rect(&editor, Item::Text(text)).center();
        finger.draw(&mut editor, 0.6, &[from, from + vec2(zoom, 0.0)]);
        let start = editor.project.texts[0].start;
        assert!((1.3..1.7).contains(&start), "phone {phone}: the text starts at {start}");
        settle(&mut finger, &mut editor);

        // Picked up and put down again, a clip stays where it was.
        let first = rect(&editor, Item::Clip(ids[0]));
        let from = pos2(first.left() + 60.0, first.center().y);
        finger.draw(&mut editor, 0.8, &[from]);
        let order: Vec<u64> = editor.project.clips.iter().map(|c| c.id).collect();
        assert_eq!(order, ids, "phone {phone}: nothing was moved");
        settle(&mut finger, &mut editor);

        // The first clip goes behind the second one.
        let first = rect(&editor, Item::Clip(ids[0]));
        let from = pos2(first.left() + 60.0, first.center().y);
        let to = if phone { from + vec2(75.0, 0.0) } else { rect(&editor, Item::Clip(ids[1])).right_center() - vec2(10.0, 0.0) };
        finger.draw(&mut editor, 0.6, &[from, to]);
        let order: Vec<u64> = editor.project.clips.iter().map(|c| c.id).collect();
        assert_eq!(order, [ids[1], ids[0], ids[2], ids[3]], "phone {phone}");
        settle(&mut finger, &mut editor);

        // The end of the text is pulled in by half a second.
        editor.time = editor.project.texts[0].start + editor.project.texts[0].duration - 1.0;
        editor.select(Selection::Text(text));
        settle(&mut finger, &mut editor);
        let before = editor.project.texts[0].duration;
        let zoom = editor.zoom;
        let bar = rect(&editor, Item::Text(text));
        let edge = bar.right_center() + vec2(if phone { 8.0 } else { -2.0 }, 0.0);
        finger.draw(&mut editor, 0.0, &[edge, edge - vec2(zoom * 0.5, 0.0)]);
        let shorter = before - editor.project.texts[0].duration;
        assert!((0.3..0.7).contains(&shorter), "phone {phone}: shorter by {shorter}");
        settle(&mut finger, &mut editor);

        // Two fingers going apart make everything wider and move nothing.
        let (before, zoom) = (editor.project.clone(), editor.zoom);
        let from = rect(&editor, Item::Clip(ids[0])).center();
        finger.pinch(&mut editor, from, vec2(25.0, 0.0), from, vec2(50.0, 0.0));
        assert!((editor.zoom / zoom - 2.0).abs() < 0.2, "phone {phone}: {} times as wide", editor.zoom / zoom);
        assert!(editor.project == before, "phone {phone}: the pinch changed the video");
    }
    let _ = std::fs::remove_dir_all(&tmp);
}

/// What makes a phone's timeline safe and quick: going along it never moves
/// anything, long items can be trimmed, and every part of the video is a tap
/// away.
#[test]
fn a_phone_timeline_is_easy_to_use() {
    use crate::timeline::Item;
    let (shared, backend, tmp) = shared("easy");
    let mut p = Project::new("p", Settings::new(Resolution::K1, Orientation::Portrait));
    let photo = MediaInfo { duration: 0.0, width: 1200, height: 900, has_video: true, has_audio: false };
    let ids: Vec<u64> = (0..10).map(|i| p.add_clip(PathBuf::from(format!("{i}.jpg")), ClipKind::Image, &photo, None)).collect();
    let layers = [p.add_overlay(PathBuf::from("a.jpg"), ClipKind::Image, &photo, 0.0), p.add_overlay(PathBuf::from("b.jpg"), ClipKind::Image, &photo, 6.0)];
    let text = p.add_text("Hello", 0.5);
    let music = p.add_audio(PathBuf::from("music.mp3"), 25.0, 0.0);
    let path = shared.dirs.projects.join("easy.json");
    std::fs::write(&path, p.to_json()).unwrap();
    let ctx = egui::Context::default();
    widgets::apply_theme(&ctx);
    ctx.data_mut(|d| d.insert_temp(egui::Id::NULL.with("touch screen"), true));
    let mut editor = Editor::open(&path, backend, &ctx, &shared.dirs).unwrap();
    let mut finger = Finger { ctx: &ctx, shared: &shared, size: (412.0, 915.0), now: 1.0 };
    let settle = |finger: &mut Finger, editor: &mut Editor| (0..60).for_each(|_| finger.step(editor, 0.02, Vec::new()));
    let rect = |e: &Editor, item: Item| e.seen.iter().find(|(i, _)| *i == item).unwrap().1;
    settle(&mut finger, &mut editor);

    // A swipe over anything, selected or not, only goes along.
    for selection in [Selection::None, Selection::Audio(music), Selection::Text(text), Selection::Overlay(layers[0]), Selection::Clip(ids[0])] {
        editor.select(selection);
        editor.time = 1.0;
        settle(&mut finger, &mut editor);
        for item in [Item::Audio(music), Item::Text(text), Item::Overlay(layers[0]), Item::Clip(ids[0])] {
            editor.time = 1.0;
            settle(&mut finger, &mut editor);
            let before = editor.project.clone();
            let from = pos2(230.0, rect(&editor, item).center().y);
            finger.draw(&mut editor, 0.0, &[from, from - vec2(90.0, 6.0)]);
            settle(&mut finger, &mut editor);
            assert!(editor.time > 1.8, "{selection:?}, swiped over {item:?}: still at {}", editor.time);
            assert!(editor.project == before, "{selection:?}: a swipe over {item:?} changed the video");
            assert_eq!(editor.selection, selection, "a swipe over {item:?} selected it");
        }
    }

    // Music longer than the screen: the arrow goes to its end, where the
    // handle is.
    editor.select(Selection::Audio(music));
    editor.time = 1.0;
    settle(&mut finger, &mut editor);
    let row = rect(&editor, Item::Audio(music));
    assert!(row.right() > 412.0 + 100.0, "the music is too short to test this");
    finger.draw(&mut editor, 0.0, &[pos2(400.0, row.center().y)]);
    settle(&mut finger, &mut editor);
    assert!((editor.time - 25.0).abs() < 0.1, "the arrow went to {}", editor.time);
    let handle = rect(&editor, Item::Audio(music)).right_center() + vec2(8.0, 0.0);
    finger.draw(&mut editor, 0.0, &[handle, handle - vec2(120.0, 0.0)]);
    let left = editor.project.audio[0].duration();
    assert!((22.0..24.0).contains(&left), "the music is {left} s long");
    settle(&mut finger, &mut editor);

    // A tap on a handle goes there and keeps what is selected.
    editor.select(Selection::Clip(ids[1]));
    editor.time = 5.0;
    settle(&mut finger, &mut editor);
    let clip = rect(&editor, Item::Clip(ids[1]));
    finger.draw(&mut editor, 0.0, &[clip.left_center() - vec2(9.0, 0.0)]);
    settle(&mut finger, &mut editor);
    assert_eq!(editor.selection, Selection::Clip(ids[1]));
    assert!((editor.time - 3.0).abs() < 0.05, "the handle went to {}", editor.time);

    // Shortened, a clip's new end is what one sees, also after letting go.
    editor.time = 5.99;
    settle(&mut finger, &mut editor);
    let handle = rect(&editor, Item::Clip(ids[1])).right_center() + vec2(8.0, 0.0);
    finger.draw(&mut editor, 0.0, &[handle, handle - vec2(60.0, 0.0)]);
    settle(&mut finger, &mut editor);
    let (start, end) = editor.span_of(Item::Clip(ids[1])).unwrap();
    assert!((1.5..2.5).contains(&(end - start)), "the clip is {} s long", end - start);
    assert!(editor.time > end - 0.1 && editor.time < end, "at {} after a cut at {end}", editor.time);

    // Held and lifted up or down, a layer changes places.
    editor.select(Selection::None);
    editor.time = 7.0;
    settle(&mut finger, &mut editor);
    let from = rect(&editor, Item::Overlay(layers[1])).center();
    finger.draw(&mut editor, 0.6, &[from, from + vec2(0.0, 48.0)]);
    settle(&mut finger, &mut editor);
    let layer = |e: &Editor, id| e.project.overlay(id).unwrap().layer;
    assert_eq!((layer(&editor, layers[0]), layer(&editor, layers[1])), (0, 1), "the layer has not changed places");

    // The whole video in small goes anywhere, and splits.
    let map = 915.0 - 64.0 - 24.0;
    finger.draw(&mut editor, 0.0, &[pos2(120.0, map), pos2(275.0, map)]);
    settle(&mut finger, &mut editor);
    assert!(editor.time > 24.0, "the small video went to {}", editor.time);
    let clips = editor.project.clips.len();
    editor.select(Selection::None);
    editor.time = 10.0;
    settle(&mut finger, &mut editor);
    finger.draw(&mut editor, 0.0, &[pos2(385.0, map)]);
    assert_eq!(editor.project.clips.len(), clips + 1, "nothing was split");

    // Two fingers look closer, also on the row with the whole video, and
    // that neither goes elsewhere nor changes anything.
    for y in [915.0 - 64.0 - editor.timeline_height() * 0.6, map] {
        let (zoom, time, before) = (editor.zoom, editor.time, editor.project.clone());
        finger.pinch(&mut editor, pos2(180.0, y), vec2(30.0, 4.0), pos2(180.0, y), vec2(60.0, 8.0));
        assert!((editor.zoom / zoom - 2.0).abs() < 0.25, "{} times as wide at {y}", editor.zoom / zoom);
        assert!((editor.time - time).abs() < 0.05 && editor.project == before, "went from {time} to {} at {y}", editor.time);
        finger.pinch(&mut editor, pos2(180.0, y), vec2(60.0, 8.0), pos2(180.0, y), vec2(30.0, 4.0));
    }

    // The bar over the timeline gives it more room.
    let (before, bar) = (editor.timeline_height(), 915.0 - 64.0 - editor.timeline_height() - 24.0);
    finger.draw(&mut editor, 0.0, &[pos2(130.0, bar), pos2(130.0, bar - 120.0)]);
    settle(&mut finger, &mut editor);
    let after = editor.timeline_height();
    assert!((60.0..130.0).contains(&(after - before)), "from {before} to {after}");
    let _ = std::fs::remove_dir_all(&tmp);
}

/// Two fingers on the picture size, turn and move what is selected, about
/// the middle between them.
#[test]
fn two_fingers_size_and_turn() {
    let (shared, backend, tmp) = shared("pinch");
    let mut p = Project::new("p", Settings::new(Resolution::K1, Orientation::Portrait));
    let photo = MediaInfo { duration: 0.0, width: 1200, height: 900, has_video: true, has_audio: false };
    p.add_clip(PathBuf::from("0.jpg"), ClipKind::Image, &photo, None);
    let text = p.add_text("Hello", 0.0);
    let path = shared.dirs.projects.join("pinch.json");
    std::fs::write(&path, p.to_json()).unwrap();
    let ctx = egui::Context::default();
    widgets::apply_theme(&ctx);
    ctx.data_mut(|d| d.insert_temp(egui::Id::NULL.with("touch screen"), true));
    let mut editor = Editor::open(&path, backend, &ctx, &shared.dirs).unwrap();
    editor.select(Selection::Text(text));
    let mut finger = Finger { ctx: &ctx, shared: &shared, size: (412.0, 915.0), now: 1.0 };
    (0..30).for_each(|_| finger.step(&mut editor, 0.02, Vec::new()));
    let before = editor.project.texts[0].clone();
    let picture = editor.picture;
    let middle = pos2(picture.left() + picture.width() * before.x as f32, picture.top() + picture.height() * before.y as f32);

    // Both fingers go apart by the same way, a quarter turn on.
    finger.pinch(&mut editor, middle, vec2(30.0, 0.0), middle, vec2(0.0, 60.0));
    let after = editor.project.texts[0].clone();
    assert!((after.size / before.size - 2.0).abs() < 0.1, "{} times as large", after.size / before.size);
    assert!((after.rotation - before.rotation - 90.0).abs() < 4.0, "turned by {}", after.rotation - before.rotation);
    assert!((after.x - before.x).abs() < 0.02 && (after.y - before.y).abs() < 0.02, "from {} {} to {} {}", before.x, before.y, after.x, after.y);

    // Both go up together.
    let before = after;
    finger.pinch(&mut editor, middle, vec2(40.0, 0.0), middle - vec2(0.0, 80.0), vec2(40.0, 0.0));
    let after = editor.project.texts[0].clone();
    let up = (before.y - after.y) as f32 * picture.height();
    assert!((after.size / before.size - 1.0).abs() < 0.05 && (up - 80.0).abs() < 12.0, "went up by {up}");
    let _ = std::fs::remove_dir_all(&tmp);
}

/// Going through the tools' pages with a finger never changes the video,
/// whatever the swipe starts on.
#[test]
fn a_swipe_only_scrolls() {
    let (shared, backend, tmp) = shared("swipe");
    let path = shared.dirs.projects.join("swipe.json");
    std::fs::write(&path, project(Orientation::Portrait).to_json()).unwrap();
    let ctx = egui::Context::default();
    widgets::apply_theme(&ctx);
    ctx.data_mut(|d| d.insert_temp(egui::Id::NULL.with("touch screen"), true));
    let size = (360.0, 640.0);
    let mut editor = Editor::open(&path, backend, &ctx, &shared.dirs).unwrap();
    let mut finger = Finger { ctx: &ctx, shared: &shared, size, now: 1.0 };
    finger.step(&mut editor, 0.02, Vec::new());
    let mut changed = std::collections::BTreeSet::new();
    let mut pages = 0;
    for selection in selections(&editor.project) {
        editor.select(selection);
        let mut all = sheets(&mut editor);
        all.insert(0, Sheet::None);
        for (sheet, tab) in all.into_iter().flat_map(|s| (0..parts(s)).map(move |t| (s, t))) {
            pages += 1;
            for x in [30.0, 180.0, 330.0] {
                for y in [400.0, 450.0, 500.0, 550.0, 600.0] {
                    editor.select(selection);
                    (editor.sheet, editor.text_tab, editor.background_tab) = (sheet, tab, tab);
                    (0..3).for_each(|_| finger.step(&mut editor, 0.02, Vec::new()));
                    let before = editor.project.clone();
                    let from = pos2(x, y);
                    finger.draw(&mut editor, 0.0, &[from, from - vec2(3.0, 130.0)]);
                    if editor.project != before {
                        changed.insert(format!("{} / {sheet:?} {tab} at {x} {y}", editor.selection_title().0));
                        editor.project = before;
                    }
                }
            }
        }
    }
    let _ = std::fs::remove_dir_all(&tmp);
    assert!(pages > 60, "only {pages} pages");
    assert!(changed.is_empty(), "swiping changed something:\n{}", changed.into_iter().collect::<Vec<_>>().join("\n"));
}

/// In a split screen a finger moves the picture inside its place, two bring
/// it closer, and all keep their places.
#[test]
fn split_screens_keep_their_places() {
    use editor_core::Split;
    let (shared, backend, tmp) = shared("split");
    let mut p = Project::new("p", Settings::new(Resolution::K1, Orientation::Portrait));
    let photo = MediaInfo { duration: 0.0, width: 1200, height: 900, has_video: true, has_audio: false };
    let main = p.add_clip(PathBuf::from("0.jpg"), ClipKind::Image, &photo, None);
    let other = p.add_overlay(PathBuf::from("1.jpg"), ClipKind::Image, &photo, 0.0);
    p.split(&[main, other], Split::Rows, 0.0);
    let path = shared.dirs.projects.join("split.json");
    std::fs::write(&path, p.to_json()).unwrap();
    let ctx = egui::Context::default();
    widgets::apply_theme(&ctx);
    ctx.data_mut(|d| d.insert_temp(egui::Id::NULL.with("touch screen"), true));
    let mut editor = Editor::open(&path, backend, &ctx, &shared.dirs).unwrap();
    editor.sheet = Sheet::Split;
    let mut finger = Finger { ctx: &ctx, shared: &shared, size: (412.0, 915.0), now: 1.0 };
    (0..4).for_each(|_| finger.step(&mut editor, 0.02, Vec::new()));
    let picture = editor.picture;
    let crop = |e: &Editor, id: u64| e.project.any_clip(id).unwrap().crop.unwrap();
    let lower = picture.center() + vec2(0.0, picture.height() / 4.0);
    let (first, second) = (crop(&editor, main), crop(&editor, other));

    // To the left shows as much more of the right, less what a finger moves
    // before it is a drag.
    let way = picture.width() / 10.0;
    finger.draw(&mut editor, 0.0, &[lower, lower - vec2(way, 0.0)]);
    let now = crop(&editor, other);
    let moved = (now.x - second.x) / second.w * picture.width();
    assert!((way - 8.0..way + 0.5).contains(&moved), "{moved} for {way}");
    assert_eq!((crop(&editor, main), editor.sheet), (first, Sheet::Split));
    finger.pinch(&mut editor, lower, vec2(20.0, 0.0), lower, vec2(30.0, 0.0));
    assert!((now.w / crop(&editor, other).w - 1.5).abs() < 0.1);
    assert_eq!(editor.project.split_of(&[main, other], None).unwrap().0, Split::Rows);

    // A tap chooses one, for the other tools.
    finger.draw(&mut editor, 0.0, &[lower]);
    assert_eq!((editor.selection, editor.sheet), (Selection::Overlay(other), Sheet::Split));
    let _ = std::fs::remove_dir_all(&tmp);
}

/// A small, repeatable source of chance.
struct Dice(u64);

impl Dice {
    /// A number below `n`.
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 33) as usize) % n.max(1)
    }

    fn part(&mut self) -> f32 {
        self.below(10_000) as f32 / 10_000.0
    }
}

/// Everything there is to tap at the moment.
fn tappable(ctx: &egui::Context) -> Vec<Rect> {
    ctx.viewport(|v| v.prev_pass.widgets.layers().flat_map(|(_, all)| all.iter().filter(|w| w.enabled && w.visible && w.sense.interactive()).map(|w| w.interact_rect)).filter(|r| r.is_positive()).collect())
}

/// Whatever is tapped, held, dragged and pinched, in whatever order and on
/// whatever phone, the app goes on. `MONKEY=<rounds>` looks for longer. When
/// it stands still, what was done before that is told, and the test ends.
#[test]
fn nothing_one_does_ends_the_app() {
    let rounds: u64 = std::env::var("MONKEY").ok().and_then(|n| n.parse().ok()).unwrap_or(24);
    let first: u64 = std::env::var("MONKEY_FROM").ok().and_then(|n| n.parse().ok()).unwrap_or(0);
    let next = std::sync::atomic::AtomicU64::new(first);
    let failed = std::sync::Mutex::new(Vec::new());
    // What each worker does, and since when.
    let logs = [(); 4].map(|_| std::sync::Mutex::new((std::time::Instant::now(), Vec::new())));
    let last = |log: &[String]| log[log.len().saturating_sub(6)..].join(" > ");
    std::thread::scope(|s| {
        let workers = [0, 1, 2, 3].map(|worker| {
            let (next, failed, log) = (&next, &failed, &logs[worker]);
            s.spawn(move || {
                let (shared, backend, tmp) = shared(&format!("monkey{worker}"));
                loop {
                    let round = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    if round >= first + rounds {
                        break;
                    }
                    *log.lock().unwrap() = (std::time::Instant::now(), vec![format!("round {round}")]);
                    let tell = |what: String| log.lock().unwrap().1.push(what);
                    let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| monkey(round, &shared, &backend, &tell)));
                    if done.is_err() {
                        failed.lock().unwrap().push(format!("round {round}: {}", last(&log.lock().unwrap().1)));
                    }
                }
                let _ = std::fs::remove_dir_all(&tmp);
            })
        });
        while !workers.iter().all(|w| w.is_finished()) {
            std::thread::sleep(std::time::Duration::from_millis(50));
            for (w, log) in workers.iter().zip(&logs) {
                let log = log.lock().unwrap();
                if !w.is_finished() && log.0.elapsed().as_secs() > 90 {
                    use std::io::Write;
                    // Past the test's own output, which is lost with it.
                    let _ = writeln!(std::io::stderr(), "\nthe app stands still in {} > {}", log.1[0], last(&log.1));
                    std::process::exit(1);
                }
            }
        }
    });
    let failed = failed.into_inner().unwrap();
    assert!(failed.is_empty(), "{} rounds ended the app:\n{}", failed.len(), failed.join("\n"));
}

fn monkey(round: u64, shared: &Shared, backend: &Arc<dyn MediaBackend>, tell: &dyn Fn(String)) {
    let mut dice = Dice(round.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x5DEECE66D);
    let size = ((320 + dice.below(130)) as f32 + dice.part(), (520 + dice.below(440)) as f32 + dice.part());
    let mut p = match dice.below(4) {
        0 => Project::new("p", Settings::new(Resolution::K1, Orientation::Portrait)),
        1 => {
            let mut p = Project::new("p", Settings::new(Resolution::K1, Orientation::Portrait));
            let length = [0.04, 0.5, 6.0, 900.0][dice.below(4)];
            let video = MediaInfo { duration: length, width: 1080, height: 1920, has_video: true, has_audio: true };
            p.add_clip(PathBuf::from("one.mp4"), ClipKind::Video, &video, None);
            p
        }
        2 => project(Orientation::Landscape),
        _ => project(Orientation::Portrait),
    };
    if dice.below(3) == 0 {
        p.add_text("😍", p.duration());
    }
    tell(format!("{}x{}, {:.2} s", size.0, size.1, p.duration()));
    let path = shared.dirs.projects.join("monkey.json");
    std::fs::write(&path, p.to_json()).unwrap();
    let ctx = egui::Context::default();
    widgets::apply_theme(&ctx);
    ctx.data_mut(|d| d.insert_temp(egui::Id::NULL.with("touch screen"), true));
    let mut editor = Editor::open(&path, backend.clone(), &ctx, &shared.dirs).unwrap();
    editor.time = [0.0, editor.project.duration(), editor.project.duration() * 0.5][dice.below(3)];
    let mut finger = Finger { ctx: &ctx, shared, size, now: 1.0 };
    (0..4).for_each(|_| finger.step(&mut editor, 0.02, Vec::new()));
    for _ in 0..60 {
        // Now and then straight to some page: many are far to scroll to.
        if dice.below(6) == 0 {
            let all = selections(&editor.project);
            let one = all[dice.below(all.len())];
            editor.select(one);
            let pages = sheets(&mut editor);
            if !pages.is_empty() {
                editor.sheet = pages[dice.below(pages.len())];
                tell(format!("{:?} {:?}", editor.selection_title().0, editor.sheet));
                finger.step(&mut editor, 0.02, Vec::new());
            }
        }
        let all = tappable(&ctx);
        let at = if all.is_empty() || dice.below(8) == 0 {
            pos2(dice.part() * size.0, dice.part() * size.1)
        } else {
            let r = all[dice.below(all.len())];
            r.lerp_inside(vec2(0.1 + 0.8 * dice.part(), 0.1 + 0.8 * dice.part()))
        };
        let to = pos2(dice.part() * size.0, dice.part() * size.1);
        let what = dice.below(20);
        tell(format!("{:?} at {:.0},{:.0} to {:.0},{:.0} in {:?}", ["tap", "hold", "swipe", "hold and drag", "pinch"][match what { 0..=11 => 0, 12 => 1, 13..=15 => 2, 16..=17 => 3, _ => 4 }], at.x, at.y, to.x, to.y, editor.sheet));
        match what {
            0..=11 => finger.draw(&mut editor, 0.0, &[at]),
            12 => finger.draw(&mut editor, 0.6, &[at]),
            13..=15 => finger.draw(&mut editor, 0.0, &[at, to]),
            16..=17 => finger.draw(&mut editor, 0.5, &[at, to]),
            _ => finger.pinch(&mut editor, at, vec2(20.0 + 40.0 * dice.part(), 5.0), at, vec2(10.0 + 90.0 * dice.part(), 40.0 * dice.part())),
        }
    }
}
