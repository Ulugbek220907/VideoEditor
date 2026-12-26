//! Where things live on each platform, and handing finished videos to the
//! rest of the system (the phone's gallery, other apps).

#[cfg(not(target_os = "android"))]
use crate::lang::{t, tf};
use crate::prefs::SaveTo;
#[cfg(not(target_os = "android"))]
use std::path::Path;
use std::path::PathBuf;

#[cfg(target_os = "android")]
mod android;
#[cfg(target_os = "android")]
pub use android::*;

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

/// Whether people use their fingers here: phones and tablets of any size.
/// `EDITOR_TOUCH=1` shows a computer what they look like.
pub fn touch_screen(ctx: &egui::Context) -> bool {
    static TOUCH: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *TOUCH.get_or_init(|| cfg!(target_os = "android") || std::env::var_os("EDITOR_TOUCH").is_some())
        || cfg!(test) && ctx.data(|d| d.get_temp(egui::Id::NULL.with("touch screen"))).unwrap_or(false)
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

    /// Phones pick media with the system's own picker, so there are no
    /// folders to look through.
    #[cfg(target_os = "android")]
    fn platform() -> Self {
        let data = android::data_folder();
        Dirs { projects: data.join("projects"), tmp: data.join("tmp"), exports: PathBuf::new(), data, roots: Vec::new(), media_roots: Vec::new(), audio_roots: Vec::new() }
    }
}

/// Space at the sides of the window, in points, that is covered by system
/// bars (status bar, navigation bar) or the camera.
#[cfg(not(target_os = "android"))]
pub fn safe_insets(_ctx: &egui::Context) -> egui::epaint::MarginF32 {
    egui::epaint::MarginF32::ZERO
}

/// Turns a phone sideways, or upright again. Computers have no need to.
#[cfg(not(target_os = "android"))]
pub fn sideways(_on: bool) {}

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

/// Whether the system's window for typing is open for `key`.
#[cfg(not(target_os = "android"))]
pub fn typing(_key: &str) -> bool {
    false
}

/// Whether media is picked with the system's own picker instead of the app's.
pub const OWN_PICKER: bool = cfg!(target_os = "android");

/// What the system's picker is asked for. The numbers are known to the Java
/// side too.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Files {
    Media = 0,
    Sounds = 1,
    Fonts = 2,
    Subtitles = 3,
    Projects = 4,
}

/// Computers wait for their windows that ask for a file. In tests nobody is
/// there to answer: they are closed at once, without a choice.
#[cfg(not(target_os = "android"))]
const NOBODY_THERE: bool = cfg!(test);

/// Opens the system's picker. What was picked comes from [`picked`].
/// Computers use it for saved projects only.
#[cfg(not(target_os = "android"))]
pub fn pick(files: Files, _many: bool) {
    if files == Files::Projects {
        let ask = || rfd::FileDialog::new().set_title(t("Open a saved project")).add_filter(t("Projects with their files"), &[editor_core::bundle::ENDING]).pick_file();
        let file = if NOBODY_THERE { None } else { ask() };
        *PICKED.lock().unwrap() = Some(file.into_iter().collect());
    }
}

#[cfg(not(target_os = "android"))]
static PICKED: std::sync::Mutex<Option<Vec<PathBuf>>> = std::sync::Mutex::new(None);

/// All of a (small) file, wherever it is.
#[cfg(not(target_os = "android"))]
pub fn read_file(path: &Path) -> std::io::Result<Vec<u8>> {
    std::fs::read(path)
}

/// Lends the model that recognises speech.
#[cfg(not(target_os = "android"))]
pub fn with_speech_model<T>(work: impl FnOnce(&[u8]) -> T) -> Result<T, String> {
    Ok(work(include_bytes!("../../speech/model/whisper-base.bin")))
}

/// A voice of the device, which reads texts aloud.
#[derive(Clone, PartialEq, Debug)]
pub struct Voice {
    pub id: String,
    /// The language's tag, like "en-US".
    pub tag: String,
    /// The language's name.
    pub language: String,
    /// The voice's own name, if it has one people can read.
    pub name: String,
}

/// Voices from lines of their name, language tag and language name, with
/// tabs between them.
#[allow(dead_code)]
pub(crate) fn voices_in(lines: &str) -> Vec<Voice> {
    let mut list: Vec<Voice> = lines
        .lines()
        .filter_map(|l| {
            let mut parts = l.trim_end().split('\t');
            let (id, tag, language) = (parts.next()?, parts.next()?, parts.next()?);
            // "English (United States)"
            let language = language.split(" (").next().unwrap_or(language);
            let name = id.strip_prefix("Microsoft ").map(|n| n.split(" - ").next().unwrap_or(n).replace(" Desktop", ""));
            Some(Voice { id: id.to_owned(), tag: tag.to_owned(), language: language.to_owned(), name: name.unwrap_or_default() })
        })
        .filter(|v| !v.id.is_empty() && !v.tag.is_empty())
        .collect();
    // Android's reader also has a name for "any voice of this language".
    let alone = |v: &Voice, all: &[Voice]| !all.iter().any(|o| o.tag == v.tag && o.id != v.id);
    let all = list.clone();
    list.retain(|v| !v.id.ends_with("-language") || alone(v, &all));
    list.sort_by(|a, b| (&a.tag, &a.id).cmp(&(&b.tag, &b.id)));
    list
}

#[cfg(not(target_os = "android"))]
mod voices;
#[cfg(not(target_os = "android"))]
pub use voices::{read_aloud, voices};

/// Opens the system's settings for its voices.
#[cfg(windows)]
pub fn more_voices() {
    if !NOBODY_THERE {
        let _ = open("ms-settings:speech");
    }
}
#[cfg(not(any(windows, target_os = "android")))]
pub fn more_voices() {}

/// Asks where a file should go and puts a copy there. How that went comes
/// from [`saved`].
#[cfg(not(target_os = "android"))]
pub fn save_file(from: &Path, name: &str, _mime: &str) {
    let ending = Path::new(name).extension().map_or_else(String::new, |e| e.to_string_lossy().into_owned());
    let ask = || rfd::FileDialog::new().set_file_name(name).add_filter(ending.to_uppercase(), &[&ending]).save_file();
    let answer = match if NOBODY_THERE { None } else { ask() } {
        Some(to) => Some(std::fs::copy(from, &to).map(|_| Some(tf!("Saved as {file}", file = to.display()))).map_err(|e| e.to_string())),
        None => Some(Ok(None)),
    };
    *SAVED.lock().unwrap() = answer;
}

/// The languages this computer is set to, the first choice first.
#[cfg(not(target_os = "android"))]
pub fn languages() -> Vec<String> {
    // Set by hand, for this program only, on Linux.
    let told = ["LC_ALL", "LC_MESSAGES", "LANGUAGE"].iter().filter_map(|v| std::env::var(v).ok()).filter(|v| v.len() >= 2);
    told.chain(sys_locale::get_locales()).collect()
}

/// Tells the system's side of the app which language was chosen.
#[cfg(not(target_os = "android"))]
pub fn tell_language(_: &str) {}

/// Asks where a new file should go. The answer comes from
/// [`chosen_place`], for [`create_file`].
#[cfg(not(target_os = "android"))]
pub fn choose_place(name: &str, _mime: &str) {
    let ending = Path::new(name).extension().map_or_else(String::new, |e| e.to_string_lossy().into_owned());
    let ask = || rfd::FileDialog::new().set_file_name(name).add_filter(t("Projects with their files"), &[&ending]).save_file();
    let place = if NOBODY_THERE { None } else { ask() };
    *PLACE.lock().unwrap() = Some(place);
}

#[cfg(not(target_os = "android"))]
static PLACE: std::sync::Mutex<Option<Option<PathBuf>>> = std::sync::Mutex::new(None);

/// Where a new file should go; nothing if nobody wanted it after all.
#[cfg(not(target_os = "android"))]
pub fn chosen_place() -> Option<Result<Option<PathBuf>, String>> {
    PLACE.lock().unwrap().take().map(Ok)
}

#[cfg(not(target_os = "android"))]
pub fn create_file(place: &Path) -> std::io::Result<std::fs::File> {
    std::fs::File::create(place)
}

/// Nobody else has to be told on a computer.
#[cfg(not(target_os = "android"))]
pub fn finish_file() -> std::io::Result<()> {
    Ok(())
}

/// Deletes a file made with [`create_file`] that was not finished.
#[cfg(not(target_os = "android"))]
pub fn discard_file(place: &Path) {
    let _ = std::fs::remove_file(place);
}

#[cfg(not(target_os = "android"))]
type Answer = Option<Result<Option<String>, String>>;
#[cfg(not(target_os = "android"))]
static SAVED: std::sync::Mutex<Answer> = std::sync::Mutex::new(None);

/// How saving went, once it is over: what to say, or nothing if nobody
/// wanted it after all.
#[cfg(not(target_os = "android"))]
pub fn saved() -> Option<Result<Option<String>, String>> {
    SAVED.lock().unwrap().take()
}

/// What was picked; empty when the picker was closed without picking.
#[cfg(not(target_os = "android"))]
pub fn picked() -> Option<Result<Vec<PathBuf>, String>> {
    PICKED.lock().unwrap().take().map(Ok)
}

/// Asks for what saving a video needs. `false`: not allowed yet, the user is
/// being asked.
#[cfg(not(target_os = "android"))]
pub fn may_save() -> bool {
    true
}

/// Whether the microphone may be used. `false`: not allowed yet, the user is
/// being asked.
#[cfg(not(target_os = "android"))]
pub fn may_record() -> bool {
    true
}

/// An export starts. Only phones have to be told to let it finish while other
/// apps are used.
#[cfg(not(target_os = "android"))]
pub fn export_begins() {}

/// Shows how far the export is outside the app. Returns whether it was
/// cancelled there.
#[cfg(not(target_os = "android"))]
pub fn export_goes_on(_percent: i32) -> bool {
    false
}

/// The export is over. `title` is told to someone who is using another app.
#[cfg(not(target_os = "android"))]
pub fn export_ends(_title: Option<&str>) {}

/// Back on the start screen: puts the app away, as on every phone.
#[cfg(not(target_os = "android"))]
pub fn leave() {}

/// The picture of an emoji that is not among the stickers.
#[cfg(not(target_os = "android"))]
pub fn emoji(_what: &str, _size: u32) -> Option<editor_core::Frame> {
    None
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
    let mut child = std::process::Command::new(program).arg(target).spawn().map_err(|e| tf!("Could not open it: {e}", e = e))?;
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
            .map_err(|e| tf!("Could not open the folder: {e}", e = e))?;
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
