//! Touch-first video editor UI built with egui. The same code runs as an
//! Android app (`android_main`) and as a desktop window (`run_desktop`).

mod browser;
mod editor;
mod home;
mod platform;
mod player;
mod prefs;
mod thumbs;
mod timeline;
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
}

impl EditorApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        widgets::apply_theme(&cc.egui_ctx);
        let shared = Shared { backend: editor_media::default_backend(), dirs: platform::Dirs::detect() };
        let mut screen = Screen::Home(home::Home::new(&shared));
        // `EDITOR_OPEN=<project.json>` jumps straight into a project.
        if let (Some(path), Ok(backend)) = (std::env::var_os("EDITOR_OPEN"), &shared.backend) {
            match editor::Editor::open(path.as_ref(), backend.clone(), &cc.egui_ctx, shared.dirs.prefs_file()) {
                Ok(e) => screen = Screen::Editor(Box::new(e)),
                Err(e) => log::error!("EDITOR_OPEN: {e}"),
            }
        }
        EditorApp { shared, screen }
    }
}

impl eframe::App for EditorApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // Keep clear of the status bar, navigation bar and keyboard.
        let full = ui.max_rect();
        ui.painter().rect_filled(full, 0, widgets::BG);
        let (top, bottom) = platform::safe_insets(ui.ctx());
        let safe = egui::Rect::from_min_max(full.min + egui::vec2(0.0, top), full.max - egui::vec2(0.0, bottom));
        ui.scope_builder(egui::UiBuilder::new().max_rect(safe), |ui| {
            egui::CentralPanel::default().frame(egui::Frame::new().fill(widgets::BG)).show(ui, |ui| match &mut self.screen {
                Screen::Home(home) => {
                    if let Some(path) = home.ui(ui, &self.shared) {
                        if let Ok(backend) = &self.shared.backend {
                            match editor::Editor::open(&path, backend.clone(), ui.ctx(), self.shared.dirs.prefs_file()) {
                                Ok(e) => self.screen = Screen::Editor(Box::new(e)),
                                Err(e) => home.error = Some(e),
                            }
                        }
                    }
                }
                Screen::Editor(editor) => {
                    if editor.ui(ui, &self.shared) {
                        self.screen = Screen::Home(home::Home::new(&self.shared));
                    }
                }
            });
        });
    }
}

#[cfg(not(target_os = "android"))]
pub fn run_desktop() -> eframe::Result {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(APP_NAME)
            .with_inner_size([430.0, 880.0])
            .with_min_inner_size([340.0, 560.0])
            .with_icon({
                let (width, height, rgba) = logo_rgba();
                egui::IconData { rgba, width, height }
            }),
        ..Default::default()
    };
    eframe::run_native(APP_NAME, options, Box::new(|cc| Ok(Box::new(EditorApp::new(cc)))))
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(app: platform::AndroidApp) {
    android_logger::init_once(android_logger::Config::default().with_max_level(log::LevelFilter::Info).with_tag("editor"));
    platform::init_android(&app);
    let options = eframe::NativeOptions { android_app: Some(app), ..Default::default() };
    if let Err(e) = eframe::run_native(APP_NAME, options, Box::new(|cc| Ok(Box::new(EditorApp::new(cc))))) {
        log::error!("eframe: {e}");
    }
}
