//! Where things live on each platform.

use std::path::PathBuf;

pub struct Dirs {
    /// Saved projects (one JSON file each).
    pub projects: PathBuf,
    /// Scratch space for exports.
    pub tmp: PathBuf,
    /// Where exported videos are written.
    pub exports: PathBuf,
    /// Shortcuts shown in the media browser.
    pub roots: Vec<(String, PathBuf)>,
}

impl Dirs {
    pub fn detect() -> Self {
        let dirs = Self::platform();
        for d in [&dirs.projects, &dirs.tmp] {
            if let Err(e) = std::fs::create_dir_all(d) {
                log::error!("create {}: {e}", d.display());
            }
        }
        dirs
    }

    #[cfg(not(target_os = "android"))]
    fn platform() -> Self {
        let env = |k: &str| std::env::var_os(k).map(PathBuf::from);
        let home = env("HOME").or_else(|| env("USERPROFILE")).unwrap_or_else(|| PathBuf::from("."));
        let data = env("EDITOR_DATA_DIR").unwrap_or_else(|| {
            let base = if cfg!(windows) {
                env("APPDATA")
            } else if cfg!(target_os = "macos") {
                Some(home.join("Library/Application Support"))
            } else {
                env("XDG_DATA_HOME")
            };
            base.unwrap_or_else(|| home.join(".local/share")).join("video-editor")
        });
        let mut roots = vec![("Home".to_owned(), home.clone())];
        for name in ["Videos", "Movies", "Pictures", "Music", "Downloads", "Desktop"] {
            let p = home.join(name);
            if p.is_dir() {
                roots.push((name.to_owned(), p));
            }
        }
        let exports = ["Videos", "Movies"].iter().map(|n| home.join(n)).find(|p| p.is_dir()).unwrap_or(home);
        Dirs { projects: data.join("projects"), tmp: std::env::temp_dir(), exports, roots }
    }

    #[cfg(target_os = "android")]
    fn platform() -> Self {
        let data = ANDROID_DATA.get().cloned().unwrap_or_else(|| PathBuf::from("/data/local/tmp"));
        let storage = PathBuf::from("/storage/emulated/0");
        let roots = [("Camera", "DCIM/Camera"), ("DCIM", "DCIM"), ("Movies", "Movies"), ("Pictures", "Pictures"), ("Download", "Download"), ("Music", "Music"), ("Storage", "")]
            .iter()
            .map(|(name, sub)| (name.to_string(), storage.join(sub)))
            .filter(|(_, p)| p.is_dir())
            .collect();
        Dirs {
            projects: data.join("projects"),
            tmp: data.join("tmp"),
            exports: storage.join("Movies/VideoEditor"),
            roots,
        }
    }
}

/// Extra padding around the whole UI.
pub fn safe_margin() -> egui::Margin {
    egui::Margin::ZERO
}

#[cfg(target_os = "android")]
pub use eframe::winit::platform::android::activity::AndroidApp;

#[cfg(target_os = "android")]
static ANDROID_DATA: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// Records the app's private data folder and asks for media access.
#[cfg(target_os = "android")]
pub fn init_android(app: &AndroidApp) {
    if let Some(path) = app.internal_data_path() {
        let _ = ANDROID_DATA.set(path);
    }
    if let Err(e) = request_media_permissions(app) {
        log::error!("permission request failed: {e}");
    }
}

/// Shows the system permission dialog for reading the user's videos, photos
/// and music (the names differ before and after Android 13; asking for an
/// unknown one is harmless).
#[cfg(target_os = "android")]
fn request_media_permissions(app: &AndroidApp) -> Result<(), jni::errors::Error> {
    use jni::objects::{JObject, JValue};
    let vm = unsafe { jni::JavaVM::from_raw(app.vm_as_ptr().cast())? };
    let mut env = vm.attach_current_thread()?;
    let activity = unsafe { JObject::from_raw(app.activity_as_ptr().cast()) };
    let names = [
        "android.permission.READ_MEDIA_VIDEO",
        "android.permission.READ_MEDIA_IMAGES",
        "android.permission.READ_MEDIA_AUDIO",
        "android.permission.READ_EXTERNAL_STORAGE",
        "android.permission.WRITE_EXTERNAL_STORAGE",
    ];
    let array = env.new_object_array(names.len() as i32, "java/lang/String", JObject::null())?;
    for (i, name) in names.iter().enumerate() {
        let s = env.new_string(name)?;
        env.set_object_array_element(&array, i as i32, s)?;
    }
    env.call_method(&activity, "requestPermissions", "([Ljava/lang/String;I)V", &[JValue::Object(&array), JValue::Int(1)])?;
    Ok(())
}
