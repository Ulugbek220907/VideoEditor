//! The Android side of [`super`]: the system's photo picker and keyboard,
//! files behind content URIs, the gallery and sharing.
//!
//! What needs Java is a method of the app's activity (`MainActivity.java`),
//! called through JNI; the gallery and sharing use the system's classes
//! directly.

use super::{Saved, SaveTo};
use crate::lang::{t, tf};
use eframe::{egui_wgpu, wgpu};
use editor_core::Frame;
use jni::objects::{JIntArray, JObject, JString, JValue};
use jni::JNIEnv;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
pub use winit::platform::android::activity::AndroidApp;

static APP: OnceLock<AndroidApp> = OnceLock::new();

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
    let app = APP.get().ok_or("The app is still starting")?;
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

/// Remembers the app and teaches the engine to open what was picked.
pub fn init_android(app: &AndroidApp) {
    let _ = APP.set(app.clone());
    editor_core::media::set_file_source(Box::new(|path| is_content(path).then(|| open_content(path))));
    editor_core::media::set_image_source(Box::new(decode_photo));
}

/// The languages this phone, or this app in its settings, is set to, the
/// first choice first.
pub fn languages() -> Vec<String> {
    ask_text("languages").unwrap_or_default().split(',').filter(|l| !l.is_empty()).map(str::to_owned).collect()
}

/// How much larger than usual the phone's settings ask texts to be.
pub fn text_scale() -> f32 {
    with_env(|env, activity| Ok(java!(env, env.call_method(activity, "textScale", "()F", &[])).f()?)).unwrap_or(1.0)
}

/// Tells the system's side of the app which language was chosen, for its
/// notifications.
pub fn tell_language(code: &str) {
    let result = with_env(|env, activity| {
        let code = env.new_string(code)?;
        java!(env, env.call_method(activity, "speak", "(Ljava/lang/String;)V", &[JValue::Object(&code)]));
        Ok(())
    });
    if let Err(e) = result {
        log::warn!("speak: {e}");
    }
}

/// The phone's own voices. This waits until its reader is ready.
pub fn voices() -> Vec<super::Voice> {
    super::voices_in(&ask_text("voices").unwrap_or_default())
}

/// Reads `text` aloud into the file `to`, `rate` times as fast as usual.
/// This waits until it is done.
pub fn read_aloud(text: &str, voice: &super::Voice, rate: f32, to: &Path) -> Result<(), String> {
    let done = with_env(|env, activity| {
        let (text, voice, to) = (env.new_string(text)?, env.new_string(&voice.id)?, env.new_string(to.to_string_lossy())?);
        let arguments = [JValue::Object(&text), JValue::Object(&voice), JValue::Float(rate), JValue::Object(&to)];
        Ok(java!(env, env.call_method(activity, "readAloud", "(Ljava/lang/String;Ljava/lang/String;FLjava/lang/String;)Z", &arguments)).z()?)
    })?;
    if done { Ok(()) } else { Err("the voice gave no answer".into()) }
}

/// Opens the system's settings for its voices.
pub fn more_voices() {
    let result = with_env(|env, activity| {
        java!(env, env.call_method(activity, "moreVoices", "()V", &[]));
        Ok(())
    });
    if let Err(e) = result {
        log::warn!("moreVoices: {e}");
    }
}

/// Lends the model that recognises speech. It is in the package once, not in
/// the library for every kind of processor.
pub fn with_speech_model<T>(work: impl FnOnce(&[u8]) -> T) -> Result<T, String> {
    let app = APP.get().ok_or("the app is not ready")?;
    let mut file = app.asset_manager().open(c"whisper-base.bin").ok_or("the app's speech model is missing")?;
    Ok(work(file.buffer().map_err(|e| format!("the app's speech model cannot be read: {e}"))?))
}

pub(super) fn data_folder() -> PathBuf {
    APP.get().and_then(|app| app.internal_data_path()).unwrap_or_else(|| PathBuf::from("/data/local/tmp"))
}

/// Keeps the screen from turning off, while a video is being made.
///
/// Not with `AndroidApp::set_window_flags`: it waits for a lock that the
/// event loop holds while it runs this app.
pub fn keep_awake(on: bool) {
    tell("keepAwake", "(Z)V", &[JValue::Bool(on as u8)]);
}

/// Calls a method of the activity that returns nothing.
fn tell(name: &str, signature: &str, arguments: &[JValue]) {
    let result = with_env(|env, activity| {
        java!(env, env.call_method(activity, name, signature, arguments));
        Ok(())
    });
    if let Err(e) = result {
        log::warn!("{name}: {e}");
    }
}

/// Calls a method of the activity that returns text or null.
fn ask_text(name: &str) -> Option<String> {
    with_env(|env, activity| {
        let text = java!(env, env.call_method(activity, name, "()Ljava/lang/String;", &[])).l()?;
        Ok(if text.is_null() { None } else { Some(env.get_string(&JString::from(text))?.into()) })
    })
    .unwrap_or_else(|e| {
        log::warn!("{name}: {e}");
        None
    })
}

/// A light tap felt in the hand, when something snaps into place.
pub fn haptic() {
    tell("haptic", "()V", &[]);
}

/// An export starts: Android is told to leave the app running behind others.
pub fn export_begins() {
    tell("exportBegins", "()V", &[]);
}

/// Shows how far the export is in the notifications. Returns whether it was
/// cancelled there.
pub fn export_goes_on(percent: i32) -> bool {
    with_env(|env, activity| Ok(java!(env, env.call_method(activity, "exportGoesOn", "(I)Z", &[JValue::Int(percent)])).z()?)).unwrap_or_else(|e| {
        log::warn!("exportGoesOn: {e}");
        false
    })
}

/// The export is over. `title` is told to someone who is using another app.
pub fn export_ends(title: Option<&str>) {
    let result = with_env(|env, activity| {
        let title = match title {
            Some(title) => JObject::from(env.new_string(t(title))?),
            None => JObject::null(),
        };
        java!(env, env.call_method(activity, "exportEnds", "(Ljava/lang/String;)V", &[JValue::Object(&title)]));
        Ok(())
    });
    if let Err(e) = result {
        log::warn!("exportEnds: {e}");
    }
}

/// Back on the start screen: puts the app away, as on every phone.
pub fn leave() {
    tell("leave", "()V", &[]);
}

/// Opens the system's picker. What was picked comes from [`picked`].
pub fn pick(files: super::Files, many: bool) {
    tell("pick", "(IZ)V", &[JValue::Int(files as i32), JValue::Bool(many as u8)]);
}

/// All of a (small) file, wherever it is.
pub fn read_file(path: &Path) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    if !is_content(path) {
        return std::fs::read(path);
    }
    let mut bytes = Vec::new();
    // Nothing that is read like this is anywhere near as big.
    open_content(path)?.take(200 << 20).read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Asks where a file should go and puts a copy there. How that went comes
/// from [`saved`].
pub fn save_file(from: &Path, name: &str, mime: &str) {
    let result = with_env(|env, activity| {
        let texts = [env.new_string(from.to_string_lossy())?, env.new_string(name)?, env.new_string(mime)?];
        let arguments = [JValue::Object(&texts[0]), JValue::Object(&texts[1]), JValue::Object(&texts[2])];
        java!(env, env.call_method(activity, "saveFile", "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V", &arguments));
        Ok(())
    });
    if let Err(e) = result {
        log::warn!("saveFile: {e}");
    }
}

/// Asks where a new file should go.
pub fn choose_place(name: &str, mime: &str) {
    save_file(Path::new(""), name, mime);
}

/// Where a new file should go; nothing if nobody wanted it after all.
pub fn chosen_place() -> Option<Result<Option<PathBuf>, String>> {
    Some(saved()?.map(|place| place.map(PathBuf::from)))
}

pub fn create_file(place: &Path) -> std::io::Result<std::fs::File> {
    descriptor("createFile", &place.to_string_lossy())
}

/// Tells whoever keeps the file made with [`create_file`] that it is whole.
/// The file itself has to be closed by then.
pub fn finish_file() -> std::io::Result<()> {
    let done = with_env(|env, activity| Ok(java!(env, env.call_method(activity, "finishFile", "()Z", &[])).z()?)).map_err(std::io::Error::other)?;
    if done { Ok(()) } else { Err(std::io::Error::other("The file did not arrive")) }
}

/// Deletes a file made with [`create_file`] that was not finished.
pub fn discard_file(place: &Path) {
    let result = with_env(|env, activity| {
        let uri = env.new_string(place.to_string_lossy())?;
        java!(env, env.call_method(activity, "discardFile", "(Ljava/lang/String;)V", &[JValue::Object(&uri)]));
        Ok(())
    });
    if let Err(e) = result {
        log::warn!("discardFile: {e}");
    }
}

/// How saving went, once it is over: what to say, or nothing if nobody
/// wanted it after all.
pub fn saved() -> Option<Result<Option<String>, String>> {
    let answer = ask_text("takeSaved")?;
    Some(match answer.strip_prefix('!') {
        Some(problem) => Err(problem.to_owned()),
        None => Ok(Some(answer).filter(|a| !a.is_empty())),
    })
}

/// What was picked; empty when the picker was closed without picking.
pub fn picked() -> Option<Result<Vec<PathBuf>, String>> {
    let answer = ask_text("takePicked")?;
    Some(match answer.strip_prefix('!') {
        Some(problem) => Err(problem.to_owned()),
        None => Ok(answer.lines().filter(|l| !l.is_empty()).map(PathBuf::from).collect()),
    })
}

/// Android 9 wants to be asked before files are written to the gallery;
/// newer versions do not.
pub fn may_save() -> bool {
    may("maySave")
}

/// Whether the microphone may be used; asks for it the first time.
pub fn may_record() -> bool {
    may("mayRecord")
}

fn may(what: &str) -> bool {
    with_env(|env, activity| Ok(java!(env, env.call_method(activity, what, "()Z", &[])).z()?)).unwrap_or(true)
}

/// The key of the text being typed in the system's window.
static TYPING: Mutex<Option<String>> = Mutex::new(None);

/// Opens the system's window for typing. What is typed comes back from
/// [`edited_text`] under the same `key`, letter by letter. With `select` the
/// first letter typed replaces everything.
pub fn edit_text(key: &str, text: &str, hint: &str, many_lines: bool, select: bool) {
    *TYPING.lock().unwrap() = Some(key.to_owned());
    let result = with_env(|env, activity| {
        let (text, hint) = (env.new_string(text)?, env.new_string(hint)?);
        let arguments = [JValue::Object(&text), JValue::Object(&hint), JValue::Bool(many_lines as u8), JValue::Bool(select as u8)];
        java!(env, env.call_method(activity, "editText", "(Ljava/lang/String;Ljava/lang/String;ZZ)V", &arguments));
        Ok(())
    });
    if let Err(e) = result {
        log::warn!("editText: {e}");
    }
}

/// The text typed since the last call, if any.
pub fn edited_text(key: &str) -> Option<String> {
    if TYPING.lock().unwrap().as_deref() != Some(key) {
        return None;
    }
    // Asked first, so that nothing typed at the very end is lost.
    let open = with_env(|env, activity| Ok(java!(env, env.call_method(activity, "isTyping", "()Z", &[])).z()?)).unwrap_or(false);
    let text = ask_text("takeTyped");
    if !open {
        *TYPING.lock().unwrap() = None;
    }
    text
}

/// Whether the system's window for typing is open for `key`.
pub fn typing(key: &str) -> bool {
    TYPING.lock().unwrap().as_deref() == Some(key)
}

/// The system's picture of an emoji.
pub fn emoji(what: &str, size: u32) -> Option<Frame> {
    let pixels = with_env(|env, activity| {
        let what = env.new_string(what)?;
        let array = java!(env, env.call_method(activity, "drawEmoji", "(Ljava/lang/String;I)[I", &[JValue::Object(&what), JValue::Int(size as i32)])).l()?;
        ints(env, array)
    })
    .ok()??;
    (pixels.len() == (size * size) as usize).then(|| Frame { width: size, height: size, data: rgba(&pixels) })
}

/// Copies an `int[]` out of Java; `None` for null.
fn ints(env: &mut JNIEnv, array: JObject) -> Result<Option<Vec<i32>>, Fail> {
    if array.is_null() {
        return Ok(None);
    }
    let array = JIntArray::from(array);
    let mut out = vec![0; env.get_array_length(&array)? as usize];
    env.get_int_array_region(&array, 0, &mut out)?;
    Ok(Some(out))
}

/// Java's 0xAARRGGBB colours as bytes.
fn rgba(pixels: &[i32]) -> Vec<u8> {
    pixels.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8, (p >> 24) as u8]).collect()
}

fn is_content(path: &Path) -> bool {
    path.to_str().is_some_and(|p| p.starts_with("content:"))
}

/// The URI without the name behind its `#`.
fn address(path: &Path) -> String {
    let text = path.to_string_lossy();
    if is_content(path) { text.split('#').next().unwrap_or_default().to_owned() } else { text.into_owned() }
}

fn open_content(path: &Path) -> std::io::Result<std::fs::File> {
    descriptor("openFile", &address(path))
}

/// A file that Java opens for us.
fn descriptor(how: &str, uri: &str) -> std::io::Result<std::fs::File> {
    use std::os::fd::FromRawFd;
    let fd = with_env(|env, activity| {
        let uri = env.new_string(uri)?;
        Ok(java!(env, env.call_method(activity, how, "(Ljava/lang/String;)I", &[JValue::Object(&uri)])).i()?)
    })
    .map_err(std::io::Error::other)?;
    if fd < 0 {
        return Err(std::io::Error::new(std::io::ErrorKind::NotFound, "The file is gone, or access to it ended"));
    }
    // Java handed the descriptor over: it is ours to close.
    Ok(unsafe { std::fs::File::from_raw_fd(fd) })
}

/// Photos the engine cannot read itself (HEIC, AVIF…), by the system.
fn decode_photo(path: &Path, max_w: u32, max_h: u32) -> Result<(Frame, (u32, u32)), String> {
    let data = with_env(|env, activity| {
        let uri = env.new_string(address(path))?;
        let arguments = [JValue::Object(&uri), JValue::Int(max_w.min(16_384) as i32), JValue::Int(max_h.min(16_384) as i32)];
        let array = java!(env, env.call_method(activity, "decodePhoto", "(Ljava/lang/String;II)[I", &arguments)).l()?;
        ints(env, array)
    })?;
    // The photo's size, the picture's size, then its pixels.
    match data.as_deref() {
        Some([full_w, full_h, w, h, pixels @ ..]) if pixels.len() as i64 == *w as i64 * *h as i64 => {
            Ok((Frame { width: *w as u32, height: *h as u32, data: rgba(pixels) }, (*full_w as u32, *full_h as u32)))
        }
        _ => Err(format!("{} can't be read", editor_core::media::display_name(path))),
    }
}

/// Turns a phone sideways, or upright again. Tablets stay as they are held.
pub fn sideways(on: bool) {
    tell("sideways", "(Z)V", &[JValue::Bool(on as u8)]);
}

/// Space at the sides of the window, in points, that is covered by system
/// bars or the camera.
pub fn safe_insets(ctx: &egui::Context) -> egui::epaint::MarginF32 {
    use std::time::{Duration, Instant};
    struct Known {
        at: Instant,
        pixels: egui::epaint::MarginF32,
        /// The window's size, and since when it has been that.
        window: egui::Vec2,
        since: Instant,
    }
    static KNOWN: Mutex<Option<Known>> = Mutex::new(None);
    let window = ctx.viewport_rect().size();
    let now = Instant::now();
    let mut known = KNOWN.lock().unwrap();
    let since = known.as_ref().filter(|k| k.window == window).map_or(now, |k| k.since);
    // They settle a moment after the app opens or the screen is turned.
    // Later, when something is drawn is soon enough: an idle app must not
    // keep the phone busy.
    let settling = now - since < Duration::from_secs(5);
    let max_age = Duration::from_millis(if settling { 250 } else { 1000 });
    let pixels = match &*known {
        Some(k) if k.window == window && k.at.elapsed() < max_age => k.pixels,
        _ => {
            let pixels = APP.get().map_or(egui::epaint::MarginF32::ZERO, insets_px);
            *known = Some(Known { at: now, pixels, window, since });
            pixels
        }
    };
    if settling {
        ctx.request_repaint_after(max_age);
    }
    pixels / ctx.pixels_per_point()
}

/// Window insets in pixels: asks the window itself, falls back to the
/// activity's content rectangle, then to a typical status bar height.
fn insets_px(app: &AndroidApp) -> egui::epaint::MarginF32 {
    let upright = |top: f32, bottom: f32| egui::epaint::MarginF32 { left: 0.0, right: 0.0, top, bottom };
    match window_insets(app) {
        Ok(Some(insets)) => return insets,
        Ok(None) => {}
        Err(e) => log::warn!("window insets: {e}"),
    }
    let content = app.content_rect();
    let height = app.native_window().map_or(0, |w| w.height());
    if content.bottom > content.top && height > 0 && (content.top > 0 || content.bottom < height) {
        return upright(content.top as f32, (height - content.bottom).max(0) as f32);
    }
    let density = app.config().density().unwrap_or(160) as f32 / 160.0;
    upright(28.0 * density, 0.0)
}

fn window_insets(app: &AndroidApp) -> Result<Option<egui::epaint::MarginF32>, jni::errors::Error> {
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
        // The stable ones are the system's bars alone, without the keyboard:
        // typing has a field of its own above that, and the picture stays as
        // it is behind them.
        let camera = env.call_method(&insets, "getDisplayCutout", "()Landroid/view/DisplayCutout;", &[])?.l()?;
        let mut side = |name: &str| -> Result<f32, jni::errors::Error> {
            let bar = env.call_method(&insets, format!("getStableInset{name}"), "()I", &[])?.i()?;
            let camera = if camera.is_null() { 0 } else { env.call_method(&camera, format!("getSafeInset{name}"), "()I", &[])?.i()? };
            Ok(bar.max(camera).max(0) as f32)
        };
        Ok(Some(egui::epaint::MarginF32 { left: side("Left")?, right: side("Right")?, top: side("Top")?, bottom: side("Bottom")? }))
    })();
    if result.is_err() {
        let _ = env.exception_clear();
    }
    result
}

const FLAG_GRANT_READ_URI_PERMISSION: i32 = 0x0000_0001;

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

fn folder(to: SaveTo, mime: &str) -> String {
    match (mime.split('/').next(), to) {
        (Some("audio"), _) => format!("Music/{}", crate::APP_NAME),
        (_, SaveTo::CameraRoll) => "DCIM/Camera".to_owned(),
        (Some("image"), SaveTo::Album) => format!("Pictures/{}", crate::APP_NAME),
        (_, SaveTo::Album) => format!("Movies/{}", crate::APP_NAME),
    }
}

fn place(to: SaveTo, folder: &str, sound: bool) -> String {
    match (sound, to) {
        (true, _) => format!("{} · {} ({folder})", t("Music"), crate::APP_NAME),
        (false, SaveTo::CameraRoll) => tf!("Gallery · Camera ({folder})", folder = folder),
        (false, SaveTo::Album) => tf!("Gallery · {app} album ({folder})", app = crate::APP_NAME, folder = folder),
    }
}

pub fn publish(file: &Path, to: SaveTo, mime: &str) -> Result<Saved, String> {
    let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "video.mp4".into());
    let sound = mime.starts_with("audio/");
    let folder = folder(to, mime);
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
    let class = match mime.split('/').next() {
        Some("audio") => "android/provider/MediaStore$Audio$Media",
        Some("image") => "android/provider/MediaStore$Images$Media",
        _ => "android/provider/MediaStore$Video$Media",
    };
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
    copied.map(|_| ()).map_err(|e| Fail::Msg(tf!("Could not save the video: {e}", e = e)))
}

/// Android 9: copy into the shared folder and ask the media scanner to
/// add it to the gallery.
fn copy_and_scan(env: &mut JNIEnv, activity: &JObject, file: &Path, name: &str, folder: &str, mime: &str) -> Result<String, Fail> {
    let dir = Path::new("/storage/emulated/0").join(folder);
    let dest = dir.join(name);
    std::fs::create_dir_all(&dir)
        .and_then(|_| std::fs::copy(file, &dest))
        .map_err(|e| Fail::Msg(tf!("Can't write to {folder}: {e}", folder = dir.display(), e = e)))?;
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

/// The graphics the window is drawn with: Vulkan where the phone has it, else
/// OpenGL ES.
///
/// It is settled before there is a window. With both to choose from, wgpu
/// ties both to the window, and Android lets a window have only one: the app
/// would end at the start on every phone without a good Vulkan.
pub fn graphics() -> egui_wgpu::WgpuConfiguration {
    // Vulkan that is only emulated by the processor is much slower than
    // OpenGL there.
    let ready = match graphics_with(wgpu::Backends::VULKAN) {
        Some(slow) if slow.adapter.get_info().device_type == wgpu::DeviceType::Cpu => graphics_with(wgpu::Backends::GL).or(Some(slow)),
        None => graphics_with(wgpu::Backends::GL),
        good => good,
    };
    let mut config = egui_wgpu::WgpuConfiguration::default();
    if let Some(ready) = ready {
        config.wgpu_setup = ready.into();
    }
    config
}

fn graphics_with(backends: wgpu::Backends) -> Option<egui_wgpu::WgpuSetupExisting> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    for adapter in pollster::block_on(instance.enumerate_adapters(backends)) {
        let has = adapter.limits();
        let asked = wgpu::DeviceDescriptor {
            label: Some("editor"),
            // Little is needed to draw the app; asking for more than that
            // would shut out cheaper phones.
            required_limits: wgpu::Limits::downlevel_webgl2_defaults().using_resolution(has.clone()).or_worse_values_from(&has),
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            ..Default::default()
        };
        let info = adapter.get_info();
        match pollster::block_on(adapter.request_device(&asked)) {
            Ok((device, queue)) => {
                log::info!("drawing with {:?} on {}", info.backend, info.name);
                return Some(egui_wgpu::WgpuSetupExisting { instance, adapter, device, queue });
            }
            Err(e) => log::warn!("{:?} on {} cannot be used: {e}", info.backend, info.name),
        }
    }
    None
}
