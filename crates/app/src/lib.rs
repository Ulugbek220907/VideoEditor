//! Touch-first video editor UI built with egui. The same code runs as an
//! Android app (`android_main`) and as a desktop window (`run_desktop`).

mod browser;
mod editor;
mod home;
mod jobs;
mod lang;
mod looks;
mod platform;
mod player;
mod prefs;
mod record;
mod sound;
mod thumbs;
mod timeline;
mod tracks;
mod transfer;
mod waveform;
mod widgets;

use editor_core::MediaBackend;
use std::sync::Arc;

pub const APP_NAME: &str = "Video Editor";

static LOGO_PNG: &[u8] = include_bytes!("../assets/logo-256.png");

/// The app logo as RGBA pixels: `(width, height, pixels)`.
pub fn logo_rgba() -> (u32, u32, Vec<u8>) {
    let img = image::load_from_memory_with_format(LOGO_PNG, image::ImageFormat::Png).expect("bundled logo is valid").into_rgba8();
    (img.width(), img.height(), img.into_raw())
}

/// Things every screen needs.
pub struct Shared {
    pub backend: Result<Arc<dyn MediaBackend>, String>,
    pub dirs: platform::Dirs,
}

enum Screen {
    Home(home::Home),
    Editor(Box<editor::Editor>),
}

pub struct EditorApp {
    shared: Shared,
    screen: Screen,
    /// The phone's languages, which can change while the app is open.
    #[cfg(target_os = "android")]
    languages: Vec<String>,
    /// When something last went wrong while a page was drawn.
    failed: Option<std::time::Instant>,
}

/// How much larger everything gets on a phone set to large texts, `short`
/// points along its shorter side. The pages are made for 320 and more.
#[cfg(any(target_os = "android", test))]
fn zoom_for(text_scale: f32, short: f32) -> f32 {
    text_scale.clamp(1.0, (short / 320.0).clamp(1.0, 1.35))
}

#[test]
fn large_texts_fit_the_screen() {
    assert_eq!(zoom_for(1.0, 412.0), 1.0);
    assert_eq!(zoom_for(0.85, 412.0), 1.0);
    assert_eq!(zoom_for(1.15, 412.0), 1.15);
    assert_eq!(zoom_for(2.0, 360.0), 1.125);
    assert_eq!(zoom_for(2.0, 800.0), 1.35);
    assert_eq!(zoom_for(1.3, 300.0), 1.0);
}

impl EditorApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        widgets::apply_theme(&cc.egui_ctx);
        // Android's own buttons take a tap however long it lasts; on a slow
        // phone even a short one can seem long.
        #[cfg(target_os = "android")]
        cc.egui_ctx.options_mut(|o| o.input_options.max_click_duration = 5.0);
        editor_core::text::set_emoji_source(Box::new(editor::emoji_picture));
        let shared = Shared { backend: editor_media::default_backend(), dirs: platform::Dirs::detect() };
        editor_core::fonts::set_font_folder(shared.dirs.data.join("fonts"));
        let chosen = prefs::Prefs::load(&shared.dirs.data.join("prefs.json")).language;
        lang::choose(chosen.as_deref(), platform::languages());
        let mut screen = Screen::Home(home::Home::new(&shared));
        // `EDITOR_OPEN=<project.json>` jumps straight into a project.
        if let (Some(path), Ok(backend)) = (std::env::var_os("EDITOR_OPEN"), &shared.backend) {
            match editor::Editor::open(path.as_ref(), backend.clone(), &cc.egui_ctx, &shared.dirs) {
                Ok(e) => screen = Screen::Editor(Box::new(e)),
                Err(e) => log::error!("EDITOR_OPEN: {e}"),
            }
        }
        EditorApp {
            shared,
            screen,
            #[cfg(target_os = "android")]
            languages: platform::languages(),
            failed: None,
        }
    }

    /// The page of the moment.
    fn page(&mut self, ui: &mut egui::Ui) {
        match &mut self.screen {
            Screen::Home(home) => {
                let mut open = home.ui(ui, &self.shared);
                // Files dropped on the start screen (or picked with "Start
                // with media") begin a new video.
                let mut dropped = widgets::dropped_files(ui.ctx(), "Drop to start a new video with these files").unwrap_or_default();
                dropped.extend(std::mem::take(&mut home.files));
                if let Some(i) = dropped.iter().position(|f| transfer::is_project(f)) {
                    home.open_file(ui.ctx(), &self.shared, dropped.swap_remove(i));
                    dropped.clear();
                }
                if open.is_none() && !dropped.is_empty() && self.shared.backend.is_ok() {
                    open = home.create(&self.shared);
                }
                if let (Some(path), Ok(backend)) = (open, &self.shared.backend) {
                    match editor::Editor::open(&path, backend.clone(), ui.ctx(), &self.shared.dirs) {
                        Ok(mut e) => {
                            if std::mem::take(&mut home.created) {
                                // Phones go straight to picking videos.
                                let pick = dropped.is_empty() && widgets::touch(ui.ctx());
                                e.begin(&self.shared, pick, !home.shape_chosen, home.goal.take());
                            }
                            if !dropped.is_empty() {
                                e.add_files(ui.ctx(), dropped);
                            }
                            self.screen = Screen::Editor(Box::new(e));
                        }
                        Err(e) => home.error = Some(e),
                    }
                }
            }
            Screen::Editor(editor) => {
                if editor.ui(ui, &self.shared) {
                    // A new project nothing was put into leaves no trace.
                    if editor.unused() {
                        let _ = std::fs::remove_file(editor.file());
                    }
                    platform::keep_awake(false);
                    self.screen = Screen::Home(home::Home::new(&self.shared));
                }
            }
        }
    }

    /// After a mistake in a page: the video goes on without what was open.
    /// When that does not help, it is closed; it is saved after every change.
    fn recover(&mut self) {
        let again = self.failed.replace(std::time::Instant::now()).is_some_and(|at| at.elapsed().as_secs_f32() < 3.0);
        match &mut self.screen {
            Screen::Editor(editor) if !again => editor.settle(),
            _ => {
                platform::keep_awake(false);
                let mut home = home::Home::new(&self.shared);
                home.error = Some(lang::t("Something went wrong. Your video is saved.").to_owned());
                self.screen = Screen::Home(home);
            }
        }
    }
}

impl eframe::App for EditorApp {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let began = std::time::Instant::now();
        // The whole of the last frame, without waiting for the screen.
        let last = frame.info().cpu_usage.unwrap_or(0.0);
        #[cfg(target_os = "android")]
        let languages = platform::languages();
        #[cfg(target_os = "android")]
        if self.languages != languages {
            self.languages = languages;
            let chosen = prefs::Prefs::load(&self.shared.dirs.data.join("prefs.json")).language;
            lang::choose(chosen.as_deref(), self.languages.iter().cloned());
        }
        // Large texts, when the phone is set to them. Everything grows, as far
        // as the pages are made for.
        #[cfg(target_os = "android")]
        {
            let ctx = ui.ctx();
            let short = ctx.content_rect().size().min_elem() * ctx.zoom_factor();
            let zoom = zoom_for(platform::text_scale(), short);
            if (ctx.zoom_factor() - zoom).abs() > 0.005 {
                log::info!("size of texts: {zoom:.2}");
                ctx.set_zoom_factor(zoom);
            }
        }
        // Keep clear of the status bar, the navigation bar and the camera.
        let full = ui.max_rect();
        ui.painter().rect_filled(full, 0, widgets::BG);
        let safe = full - platform::safe_insets(ui.ctx());
        ui.scope_builder(egui::UiBuilder::new().max_rect(safe), |ui| {
            egui::CentralPanel::default().frame(egui::Frame::new().fill(widgets::BG)).show(ui, |ui| {
                // A mistake in one page must not take the whole app with it.
                if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.page(ui))).is_err() {
                    self.recover();
                    ui.ctx().request_repaint();
                }
            });
        });
        let now = began.elapsed().as_secs_f32();
        if now.max(last) > 0.25 {
            log::warn!("slow frame: {now:.2} s for its contents; the last one took {last:.2} s with drawing");
        }
    }
}

#[cfg(not(target_os = "android"))]
pub fn run_desktop() -> eframe::Result {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    // `EDITOR_RENDERER=glow` or `=wgpu` picks how the window is drawn.
    let chosen = std::env::var("EDITOR_RENDERER").ok();
    let renderer = match chosen.as_deref() {
        Some("glow") => eframe::Renderer::Glow,
        #[cfg(windows)]
        Some("wgpu") => eframe::Renderer::Wgpu,
        _ => eframe::Renderer::default(),
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(APP_NAME)
            // Laptops and desktops are landscape: start full screen sized,
            // and at 1280 x 800 when restored. Narrow windows get the phone
            // layout.
            .with_inner_size([1280.0, 800.0])
            .with_maximized(true)
            .with_min_inner_size([340.0, 560.0])
            .with_icon({
                let (width, height, rgba) = logo_rgba();
                egui::IconData { rgba, width, height }
            }),
        renderer,
        ..Default::default()
    };
    let result = eframe::run_native(APP_NAME, options, Box::new(|cc| Ok(Box::new(EditorApp::new(cc)))));
    #[cfg(windows)]
    if let Err(e) = &result {
        // Direct3D / Vulkan can be missing (virtual machines, old drivers):
        // try OpenGL instead, in a fresh process since a window event loop
        // can only be made once per process.
        if chosen.is_none() && renderer == eframe::Renderer::Wgpu {
            let other = std::env::current_exe().and_then(|exe| std::process::Command::new(exe).env("EDITOR_RENDERER", "glow").spawn());
            if other.is_ok() {
                return Ok(());
            }
        }
        error_box(&format!("{APP_NAME} could not open its window:\n\n{e}\n\nUpdating the graphics driver usually fixes this."));
    }
    result
}

/// A Windows message box; the app has no console to print errors to.
#[cfg(windows)]
fn error_box(text: &str) {
    #[link(name = "user32")]
    extern "system" {
        fn MessageBoxW(window: *mut std::ffi::c_void, text: *const u16, caption: *const u16, kind: u32) -> i32;
    }
    const MB_ICONERROR: u32 = 0x10;
    let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    let (text, caption) = (wide(text), wide(APP_NAME));
    unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), caption.as_ptr(), MB_ICONERROR) };
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(app: platform::AndroidApp) {
    android_logger::init_once(android_logger::Config::default().with_max_level(log::LevelFilter::Info).with_tag("editor"));
    std::panic::set_hook(Box::new(|info| log::error!("{info}")));
    platform::init_android(&app);
    let options = eframe::NativeOptions { android_app: Some(app), wgpu_options: platform::graphics(), ..Default::default() };
    if let Err(e) = eframe::run_native(APP_NAME, options, Box::new(|cc| Ok(Box::new(EditorApp::new(cc))))) {
        log::error!("eframe: {e}");
    }
}
