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

/// Space at the top and bottom of the window, in points, that is covered by
/// system bars (status bar, navigation bar) or the on-screen keyboard.
#[cfg(not(target_os = "android"))]
pub fn safe_insets(_ctx: &egui::Context) -> (f32, f32) {
    (0.0, 0.0)
}

#[cfg(target_os = "android")]
pub use winit::platform::android::activity::AndroidApp;

#[cfg(target_os = "android")]
static ANDROID_DATA: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
#[cfg(target_os = "android")]
static ANDROID_APP: std::sync::OnceLock<AndroidApp> = std::sync::OnceLock::new();

/// Records the app's private data folder and asks for media access.
#[cfg(target_os = "android")]
pub fn init_android(app: &AndroidApp) {
    if let Some(path) = app.internal_data_path() {
        let _ = ANDROID_DATA.set(path);
    }
    let _ = ANDROID_APP.set(app.clone());
    if let Err(e) = request_media_permissions(app) {
        log::error!("permission request failed: {e}");
    }
}

#[cfg(target_os = "android")]
pub fn safe_insets(ctx: &egui::Context) -> (f32, f32) {
    use std::sync::Mutex;
    use std::time::{Duration, Instant};
    static CACHE: Mutex<Option<(Instant, (f32, f32))>> = Mutex::new(None);
    // The keyboard changes the bottom inset, so look more often while typing.
    let typing = ctx.egui_wants_keyboard_input();
    let max_age = Duration::from_millis(if typing { 200 } else { 1000 });
    let mut cache = CACHE.lock().unwrap();
    let pixels = match *cache {
        Some((at, value)) if at.elapsed() < max_age => value,
        _ => {
            let value = ANDROID_APP.get().map_or((0.0, 0.0), insets_px);
            *cache = Some((Instant::now(), value));
            value
        }
    };
    ctx.request_repaint_after(max_age);
    let ppp = ctx.pixels_per_point();
    (pixels.0 / ppp, pixels.1 / ppp)
}

/// Window insets in pixels: asks the window itself, falls back to the
/// activity's content rectangle, then to a typical status bar height.
#[cfg(target_os = "android")]
fn insets_px(app: &AndroidApp) -> (f32, f32) {
    match window_insets(app) {
        Ok(Some(insets)) => return insets,
        Ok(None) => {}
        Err(e) => log::warn!("window insets: {e}"),
    }
    let content = app.content_rect();
    let height = app.native_window().map_or(0, |w| w.height());
    if content.bottom > content.top && height > 0 && (content.top > 0 || content.bottom < height) {
        return (content.top as f32, (height - content.bottom).max(0) as f32);
    }
    let density = app.config().density().unwrap_or(160) as f32 / 160.0;
    (28.0 * density, 0.0)
}

#[cfg(target_os = "android")]
fn window_insets(app: &AndroidApp) -> Result<Option<(f32, f32)>, jni::errors::Error> {
    use jni::objects::{JObject, JValue};
    let vm = unsafe { jni::JavaVM::from_raw(app.vm_as_ptr().cast())? };
    let mut env = vm.attach_current_thread()?;
    let activity = unsafe { JObject::from_raw(app.activity_as_ptr().cast()) };
    let result = (|| {
        let window = env.call_method(&activity, "getWindow", "()Landroid/view/Window;", &[])?.l()?;
        let decor = env.call_method(&window, "getDecorView", "()Landroid/view/View;", &[])?.l()?;
        let insets = env.call_method(&decor, "getRootWindowInsets", "()Landroid/view/WindowInsets;", &[])?.l()?;
        if insets.is_null() {
            return Ok(None);
        }
        let top = env.call_method(&insets, "getSystemWindowInsetTop", "()I", &[])?.i()?;
        let mut bottom = env.call_method(&insets, "getSystemWindowInsetBottom", "()I", &[])?.i()?;
        // Android 11+: make room for the on-screen keyboard too.
        let ime = (|| -> Result<i32, jni::errors::Error> {
            let kind = env.call_static_method("android/view/WindowInsets$Type", "ime", "()I", &[])?.i()?;
            let area = env.call_method(&insets, "getInsets", "(I)Landroid/graphics/Insets;", &[JValue::Int(kind)])?.l()?;
            env.get_field(&area, "bottom", "I")?.i()
        })();
        match ime {
            Ok(keyboard) => bottom = bottom.max(keyboard),
            Err(_) => {
                let _ = env.exception_clear();
            }
        }
        Ok(Some((top.max(0) as f32, bottom.max(0) as f32)))
    })();
    if result.is_err() {
        let _ = env.exception_clear();
    }
    result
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
