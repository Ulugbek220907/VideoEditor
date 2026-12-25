//! Where things live on each platform, and handing finished videos to the
//! rest of the system (the phone's gallery, other apps).

use crate::prefs::SaveTo;
#[cfg(not(target_os = "android"))]
use std::path::Path;
use std::path::PathBuf;

pub struct Dirs {
    /// The app's own data (preferences).
    pub data: PathBuf,
    /// Saved projects (one JSON file each).
    pub projects: PathBuf,
    /// Scratch space for exports.
    pub tmp: PathBuf,
    /// Where exported videos are written (desktop) or published (phone).
    pub exports: PathBuf,
    /// Shortcuts shown in the media browser.
    pub roots: Vec<(String, PathBuf)>,
    /// Folders searched for the picker's "Recent" videos and photos.
    pub media_roots: Vec<PathBuf>,
    /// Folders searched for the picker's "Recent" music.
    pub audio_roots: Vec<PathBuf>,
}

impl Dirs {
    pub fn prefs_file(&self) -> PathBuf {
        self.data.join("prefs.json")
    }

    pub fn detect() -> Self {
        let dirs = Self::platform();
        for d in [&dirs.data, &dirs.projects, &dirs.tmp] {
            if let Err(e) = std::fs::create_dir_all(d) {
                log::error!("create {}: {e}", d.display());
            }
        }
        dirs
    }

    #[cfg(not(target_os = "android"))]
    fn platform() -> Self {
        let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
        let data = std::env::var_os("EDITOR_DATA_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| dirs::data_dir().unwrap_or_else(|| home.join(".local/share")).join("video-editor"));
        // The user's own folders wherever the system keeps them (on Windows
        // OneDrive often holds Desktop and Pictures, on Linux they may have
        // translated names), else the usual names in the home folder.
        let known: [(&str, Option<PathBuf>, &[&str]); 5] = [
            ("Videos", dirs::video_dir(), &["Videos", "Movies"]),
            ("Pictures", dirs::picture_dir(), &["Pictures"]),
            ("Music", dirs::audio_dir(), &["Music"]),
            ("Downloads", dirs::download_dir(), &["Downloads"]),
            ("Desktop", dirs::desktop_dir(), &["Desktop"]),
        ];
        let folder = |name: &str| {
            let (_, found, usual) = known.iter().find(|(n, _, _)| *n == name)?;
            found.clone().into_iter().chain(usual.iter().map(|u| home.join(u))).find(|d| d.is_dir() && *d != home)
        };
        let label = |name: &str, dir: &Path| dir.file_name().map_or_else(|| name.to_owned(), |n| n.to_string_lossy().into_owned());
        let mut roots = vec![("Home".to_owned(), home.clone())];
        roots.extend(known.iter().filter_map(|(name, _, _)| folder(name).map(|d| (label(name, &d), d))));
        let pick = |names: &[&str]| names.iter().filter_map(|n| folder(n)).collect::<Vec<_>>();
        let media_roots = pick(&["Videos", "Pictures", "Downloads", "Desktop"]);
        let audio_roots = pick(&["Music", "Downloads", "Desktop"]);
        let exports = folder("Videos").unwrap_or_else(|| home.clone());
        Dirs { projects: data.join("projects"), data, tmp: std::env::temp_dir(), exports, roots, media_roots, audio_roots }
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
        let existing = |subs: &[&str]| subs.iter().map(|s| storage.join(s)).filter(|p| p.is_dir()).collect::<Vec<_>>();
        let media_roots = existing(&[
            "DCIM",
            "Pictures",
            "Movies",
            "Download",
            "Documents",
            "Telegram",
            "Android/media/com.whatsapp/WhatsApp/Media",
            "Android/media/org.telegram.messenger/Telegram",
        ]);
        let audio_roots = existing(&["Music", "Download", "Recordings", "Documents", "Podcasts", "Audiobooks"]);
        Dirs {
            projects: data.join("projects"),
            tmp: data.join("tmp"),
            exports: storage.join("Movies").join(crate::APP_NAME),
            data,
            roots,
            media_roots,
            audio_roots,
        }
    }
}

/// Space at the top and bottom of the window, in points, that is covered by
/// system bars (status bar, navigation bar) or the on-screen keyboard.
#[cfg(not(target_os = "android"))]
pub fn safe_insets(_ctx: &egui::Context) -> (f32, f32) {
    (0.0, 0.0)
}

/// A light tap felt in the hand, when something snaps into place. Computers
/// have none.
#[cfg(not(target_os = "android"))]
pub fn haptic() {}

/// Keeps the screen from turning off, while a video is being made.
#[cfg(not(target_os = "android"))]
pub fn keep_awake(_on: bool) {}

/// Whether typing happens in a window of the system's own.
pub const OWN_KEYBOARD: bool = cfg!(target_os = "android");

/// Opens the system's window for typing. What is typed comes back from
/// [`edited_text`] under the same `key`, letter by letter. With `select` the
/// first letter typed replaces everything.
#[cfg(not(target_os = "android"))]
pub fn edit_text(_key: &str, _text: &str, _hint: &str, _many_lines: bool, _select: bool) {}

#[cfg(not(target_os = "android"))]
pub fn edited_text(_key: &str) -> Option<String> {
    None
}

/// The picture of an emoji that is not among the stickers.
#[cfg(not(target_os = "android"))]
pub fn emoji(_what: &str, _size: u32) -> Option<editor_core::Frame> {
    None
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

/// A finished export, where people and other apps can find it.
#[derive(Clone, Debug)]
pub struct Saved {
    /// The file's name.
    pub name: String,
    /// Where it ended up, in words.
    pub place: String,
    /// What Open / Share hand to other apps: a content URI on Android, a
    /// file path elsewhere.
    pub target: String,
    /// Whether other apps can be given `target` to open or share.
    pub shareable: bool,
}

/// Whether finished videos can be sent to other apps from here.
pub const CAN_SHARE: bool = cfg!(target_os = "android");

/// Makes a finished export visible: on Android it is added to the phone's
/// gallery (camera roll or the app's album) and the working copy removed.
#[cfg(not(target_os = "android"))]
pub fn publish(file: &Path, _to: SaveTo, _mime: &str) -> Result<Saved, String> {
    let place = file.parent().map_or_else(String::new, |d| d.display().to_string());
    let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    Ok(Saved { name, place, target: file.display().to_string(), shareable: false })
}

/// Opens a finished video in the system's player.
#[cfg(not(target_os = "android"))]
pub fn open(target: &str) -> Result<(), String> {
    let program = if cfg!(target_os = "macos") {
        "open"
    } else if cfg!(windows) {
        "explorer"
    } else {
        "xdg-open"
    };
    let mut child = std::process::Command::new(program).arg(target).spawn().map_err(|e| format!("Could not open it: {e}"))?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// Shows the folder holding a finished video (with the video selected, on
/// Windows).
#[cfg(not(target_os = "android"))]
pub fn reveal(target: &str) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut child = std::process::Command::new("explorer")
            .raw_arg(format!("/select,\"{target}\""))
            .spawn()
            .map_err(|e| format!("Could not open the folder: {e}"))?;
        std::thread::spawn(move || child.wait());
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let dir = Path::new(target).parent().unwrap_or(Path::new(target));
        open(&dir.to_string_lossy())
    }
}

/// The drives of a Windows PC, like `C:\`, without touching them (a
/// disconnected network drive would make that slow).
#[cfg(windows)]
pub fn drives() -> Vec<PathBuf> {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetLogicalDrives() -> u32;
    }
    let mask = unsafe { GetLogicalDrives() };
    (0..26u8).filter(|i| mask & (1 << i) != 0).map(|i| PathBuf::from(format!("{}:\\", (b'A' + i) as char))).collect()
}

#[cfg(not(target_os = "android"))]
pub fn share(_target: &str) -> Result<(), String> {
    Err("Sharing is only available on phones".into())
}

#[cfg(target_os = "android")]
pub use android_media::{open, publish, reveal, share};

/// The gallery side of exports, through the Java APIs: MediaStore on
/// Android 10 and newer, a media scan on Android 9.
#[cfg(target_os = "android")]
mod android_media {
    use super::{Saved, SaveTo, ANDROID_APP};
    use jni::objects::{JObject, JString, JValue};
    use jni::JNIEnv;
    use std::path::Path;

    const FLAG_GRANT_READ_URI_PERMISSION: i32 = 0x0000_0001;

    enum Fail {
        Jni(jni::errors::Error),
        Msg(String),
    }

    impl From<jni::errors::Error> for Fail {
        fn from(e: jni::errors::Error) -> Self {
            Fail::Jni(e)
        }
    }

    /// Turns a failed call into an error, taking the message out of a
    /// thrown Java exception (which must be cleared before any other call).
    fn check<T>(env: &mut JNIEnv, result: jni::errors::Result<T>) -> Result<T, Fail> {
        result.map_err(|e| {
            if matches!(e, jni::errors::Error::JavaException) {
                let message = (|| -> Option<String> {
                    let thrown = env.exception_occurred().ok()?;
                    env.exception_clear().ok()?;
                    let text = env.call_method(&thrown, "toString", "()Ljava/lang/String;", &[]).ok()?.l().ok()?;
                    env.get_string(&JString::from(text)).ok().map(Into::into)
                })();
                let _ = env.exception_clear();
                Fail::Msg(message.unwrap_or_else(|| "Android reported an error".into()))
            } else {
                Fail::Jni(e)
            }
        })
    }

    macro_rules! java {
        ($env:ident, $call:expr) => {{
            let result = $call;
            check($env, result)?
        }};
    }

    /// Runs `f` with the JNI environment and the activity, freeing every
    /// local reference it made.
    fn with_env<T>(f: impl FnOnce(&mut JNIEnv, &JObject) -> Result<T, Fail>) -> Result<T, String> {
        let app = ANDROID_APP.get().ok_or("The app is still starting")?;
        let vm = unsafe { jni::JavaVM::from_raw(app.vm_as_ptr().cast()) }.map_err(|e| e.to_string())?;
        let mut env = vm.attach_current_thread().map_err(|e| e.to_string())?;
        let activity = unsafe { JObject::from_raw(app.activity_as_ptr().cast()) };
        let result = env.with_local_frame(64, |env| f(env, &activity));
        let _ = env.exception_clear();
        result.map_err(|e| match e {
            Fail::Msg(m) => m,
            Fail::Jni(e) => format!("Android call failed: {e}"),
        })
    }

    fn put<'a>(env: &mut JNIEnv<'a>, values: &JObject, key: &str, value: JObject<'a>, class: &str) -> Result<(), Fail> {
        let key = env.new_string(key)?;
        let sig = format!("(Ljava/lang/String;L{class};)V");
        java!(env, env.call_method(values, "put", &sig, &[JValue::Object(&key), JValue::Object(&value)]));
        Ok(())
    }

    fn put_str(env: &mut JNIEnv, values: &JObject, key: &str, value: &str) -> Result<(), Fail> {
        let value = env.new_string(value)?;
        put(env, values, key, value.into(), "java/lang/String")
    }

    fn put_int(env: &mut JNIEnv, values: &JObject, key: &str, value: i32) -> Result<(), Fail> {
        let boxed = java!(env, env.call_static_method("java/lang/Integer", "valueOf", "(I)Ljava/lang/Integer;", &[JValue::Int(value)])).l()?;
        put(env, values, key, boxed, "java/lang/Integer")
    }

    fn put_long(env: &mut JNIEnv, values: &JObject, key: &str, value: i64) -> Result<(), Fail> {
        let boxed = java!(env, env.call_static_method("java/lang/Long", "valueOf", "(J)Ljava/lang/Long;", &[JValue::Long(value)])).l()?;
        put(env, values, key, boxed, "java/lang/Long")
    }

    fn uri<'a>(env: &mut JNIEnv<'a>, text: &str) -> Result<JObject<'a>, Fail> {
        let text = env.new_string(text)?;
        Ok(java!(env, env.call_static_method("android/net/Uri", "parse", "(Ljava/lang/String;)Landroid/net/Uri;", &[JValue::Object(&text)])).l()?)
    }

    fn intent<'a>(env: &mut JNIEnv<'a>, action: &str) -> Result<JObject<'a>, Fail> {
        let action = env.new_string(action)?;
        Ok(java!(env, env.new_object("android/content/Intent", "(Ljava/lang/String;)V", &[JValue::Object(&action)])))
    }

    fn folder(to: SaveTo, sound: bool) -> String {
        match (sound, to) {
            (true, _) => format!("Music/{}", crate::APP_NAME),
            (false, SaveTo::CameraRoll) => "DCIM/Camera".to_owned(),
            (false, SaveTo::Album) => format!("Movies/{}", crate::APP_NAME),
        }
    }

    fn place(to: SaveTo, folder: &str, sound: bool) -> String {
        match (sound, to) {
            (true, _) => format!("Music · {} ({folder})", crate::APP_NAME),
            (false, SaveTo::CameraRoll) => format!("Gallery · Camera ({folder})"),
            (false, SaveTo::Album) => format!("Gallery · {} album ({folder})", crate::APP_NAME),
        }
    }

    pub fn publish(file: &Path, to: SaveTo, mime: &str) -> Result<Saved, String> {
        let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "video.mp4".into());
        let sound = mime.starts_with("audio/");
        let folder = folder(to, sound);
        let result = with_env(|env, activity| {
            let sdk = env.get_static_field("android/os/Build$VERSION", "SDK_INT", "I")?.i()?;
            if sdk >= 29 {
                let uri = insert(env, activity, file, &name, &folder, mime)?;
                Ok(Saved { name: name.clone(), place: place(to, &folder, sound), target: format!("{mime} {uri}"), shareable: true })
            } else {
                let path = copy_and_scan(env, activity, file, &name, &folder, mime)?;
                Ok(Saved { name: name.clone(), place: place(to, &folder, sound), target: format!("{mime} {path}"), shareable: false })
            }
        });
        let _ = std::fs::remove_file(file);
        result
    }

    /// `target` is the MIME type, a space, then the URI or path.
    fn split_target(target: &str) -> (&str, &str) {
        target.split_once(' ').unwrap_or(("video/mp4", target))
    }

    /// Adds the video to MediaStore (no permission needed for our own
    /// files), copies it in and marks it finished. Returns its content URI.
    fn insert(env: &mut JNIEnv, activity: &JObject, file: &Path, name: &str, folder: &str, mime: &str) -> Result<String, Fail> {
        let resolver = java!(env, env.call_method(activity, "getContentResolver", "()Landroid/content/ContentResolver;", &[])).l()?;
        let values = java!(env, env.new_object("android/content/ContentValues", "()V", &[]));
        put_str(env, &values, "_display_name", name)?;
        put_str(env, &values, "mime_type", mime)?;
        put_str(env, &values, "relative_path", folder)?;
        put_int(env, &values, "is_pending", 1)?;
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
        put_long(env, &values, "datetaken", now)?;
        let volume = env.new_string("external_primary")?;
        let class = if mime.starts_with("audio/") { "android/provider/MediaStore$Audio$Media" } else { "android/provider/MediaStore$Video$Media" };
        let collection = java!(
            env,
            env.call_static_method(
                class,
                "getContentUri",
                "(Ljava/lang/String;)Landroid/net/Uri;",
                &[JValue::Object(&volume)]
            )
        )
        .l()?;
        let item = java!(
            env,
            env.call_method(
                &resolver,
                "insert",
                "(Landroid/net/Uri;Landroid/content/ContentValues;)Landroid/net/Uri;",
                &[JValue::Object(&collection), JValue::Object(&values)]
            )
        )
        .l()?;
        if item.is_null() {
            return Err(Fail::Msg("The gallery did not accept the video".into()));
        }
        if let Err(e) = copy_into(env, &resolver, &item, file) {
            // Do not leave a broken entry behind.
            let null = JObject::null();
            let _ = env.call_method(
                &resolver,
                "delete",
                "(Landroid/net/Uri;Ljava/lang/String;[Ljava/lang/String;)I",
                &[JValue::Object(&item), JValue::Object(&null), JValue::Object(&null)],
            );
            let _ = env.exception_clear();
            return Err(e);
        }
        let done = java!(env, env.new_object("android/content/ContentValues", "()V", &[]));
        put_int(env, &done, "is_pending", 0)?;
        let null = JObject::null();
        java!(
            env,
            env.call_method(
                &resolver,
                "update",
                "(Landroid/net/Uri;Landroid/content/ContentValues;Ljava/lang/String;[Ljava/lang/String;)I",
                &[JValue::Object(&item), JValue::Object(&done), JValue::Object(&null), JValue::Object(&null)]
            )
        );
        let text = java!(env, env.call_method(&item, "toString", "()Ljava/lang/String;", &[])).l()?;
        Ok(env.get_string(&JString::from(text))?.into())
    }

    fn copy_into(env: &mut JNIEnv, resolver: &JObject, item: &JObject, file: &Path) -> Result<(), Fail> {
        use std::os::fd::FromRawFd;
        let mode = env.new_string("w")?;
        let pfd = java!(
            env,
            env.call_method(
                resolver,
                "openFileDescriptor",
                "(Landroid/net/Uri;Ljava/lang/String;)Landroid/os/ParcelFileDescriptor;",
                &[JValue::Object(item), JValue::Object(&mode)]
            )
        )
        .l()?;
        if pfd.is_null() {
            return Err(Fail::Msg("Could not write into the gallery".into()));
        }
        let fd = java!(env, env.call_method(&pfd, "getFd", "()I", &[])).i()?;
        let copied = (|| -> std::io::Result<u64> {
            // The descriptor stays owned by the ParcelFileDescriptor.
            let mut out = std::mem::ManuallyDrop::new(unsafe { std::fs::File::from_raw_fd(fd) });
            let mut src = std::fs::File::open(file)?;
            let n = std::io::copy(&mut src, &mut *out)?;
            let _ = out.sync_all();
            Ok(n)
        })();
        java!(env, env.call_method(&pfd, "close", "()V", &[]));
        copied.map(|_| ()).map_err(|e| Fail::Msg(format!("Could not save the video: {e}")))
    }

    /// Android 9: copy into the shared folder and ask the media scanner to
    /// add it to the gallery.
    fn copy_and_scan(env: &mut JNIEnv, activity: &JObject, file: &Path, name: &str, folder: &str, mime: &str) -> Result<String, Fail> {
        let dir = Path::new("/storage/emulated/0").join(folder);
        let dest = dir.join(name);
        std::fs::create_dir_all(&dir)
            .and_then(|_| std::fs::copy(file, &dest))
            .map_err(|e| Fail::Msg(format!("Could not save to {}: {e}", dir.display())))?;
        let path = env.new_string(dest.to_string_lossy())?;
        let paths = env.new_object_array(1, "java/lang/String", &path)?;
        let mime = env.new_string(mime)?;
        let mimes = env.new_object_array(1, "java/lang/String", &mime)?;
        let null = JObject::null();
        java!(
            env,
            env.call_static_method(
                "android/media/MediaScannerConnection",
                "scanFile",
                "(Landroid/content/Context;[Ljava/lang/String;[Ljava/lang/String;Landroid/media/MediaScannerConnection$OnScanCompletedListener;)V",
                &[JValue::Object(activity), JValue::Object(&paths), JValue::Object(&mimes), JValue::Object(&null)]
            )
        );
        Ok(dest.to_string_lossy().into_owned())
    }

    /// Opens a published video in the phone's player / gallery.
    pub fn open(target: &str) -> Result<(), String> {
        let (mime, target) = split_target(target);
        with_env(|env, activity| {
            let view = intent(env, "android.intent.action.VIEW")?;
            let item = uri(env, target)?;
            let mime = env.new_string(mime)?;
            java!(
                env,
                env.call_method(
                    &view,
                    "setDataAndType",
                    "(Landroid/net/Uri;Ljava/lang/String;)Landroid/content/Intent;",
                    &[JValue::Object(&item), JValue::Object(&mime)]
                )
            );
            java!(env, env.call_method(&view, "addFlags", "(I)Landroid/content/Intent;", &[JValue::Int(FLAG_GRANT_READ_URI_PERMISSION)]));
            java!(env, env.call_method(activity, "startActivity", "(Landroid/content/Intent;)V", &[JValue::Object(&view)]));
            Ok(())
        })
    }

    /// Offers a published video to other apps (messengers, social apps...).
    pub fn share(target: &str) -> Result<(), String> {
        let (mime, target) = split_target(target);
        with_env(|env, activity| {
            let send = intent(env, "android.intent.action.SEND")?;
            let mime = env.new_string(mime)?;
            java!(env, env.call_method(&send, "setType", "(Ljava/lang/String;)Landroid/content/Intent;", &[JValue::Object(&mime)]));
            let item = uri(env, target)?;
            let key = env.new_string("android.intent.extra.STREAM")?;
            java!(
                env,
                env.call_method(
                    &send,
                    "putExtra",
                    "(Ljava/lang/String;Landroid/os/Parcelable;)Landroid/content/Intent;",
                    &[JValue::Object(&key), JValue::Object(&item)]
                )
            );
            java!(env, env.call_method(&send, "addFlags", "(I)Landroid/content/Intent;", &[JValue::Int(FLAG_GRANT_READ_URI_PERMISSION)]));
            let null = JObject::null();
            let chooser = java!(
                env,
                env.call_static_method(
                    "android/content/Intent",
                    "createChooser",
                    "(Landroid/content/Intent;Ljava/lang/CharSequence;)Landroid/content/Intent;",
                    &[JValue::Object(&send), JValue::Object(&null)]
                )
            )
            .l()?;
            java!(env, env.call_method(activity, "startActivity", "(Landroid/content/Intent;)V", &[JValue::Object(&chooser)]));
            Ok(())
        })
    }

    /// The gallery shows where it is; opening it there is the closest thing
    /// to "show in folder" on a phone.
    pub fn reveal(target: &str) -> Result<(), String> {
        open(target)
    }
}
