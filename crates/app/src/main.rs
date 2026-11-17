#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(not(target_os = "android"))]
fn main() -> eframe::Result {
    editor_app::run_desktop()
}

#[cfg(target_os = "android")]
fn main() {}
