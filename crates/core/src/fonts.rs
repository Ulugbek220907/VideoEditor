//! The fonts texts are written in: those inside the app, those people bring
//! themselves, and the system's, which fill in for letters the others do
//! not have.

use crate::model::TextFont;
use ab_glyph::{Font, FontRef, GlyphId, VariableFont};
use harfrust::{Direction, ShaperData, ShaperInstance, UnicodeBuffer};
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{OnceLock, RwLock};

/// How tall capitals are compared to the text's size, for every font (what
/// the first font has).
pub(crate) const CAPS: f32 = 0.626;
/// How heavy fonts are that come in every weight.
const WEIGHT: f32 = 700.0;

/// A font ready to write with.
pub(crate) struct Face {
    pub font: FontRef<'static>,
    /// From the text's size to this font's own, so all look equally big.
    pub scale: f32,
    pub bytes: &'static [u8],
    pub index: u32,
    raw: harfrust::FontRef<'static>,
    shaping: ShaperData,
    instance: ShaperInstance,
}

/// A letter as the font wants it: which one, where the pen goes from there
/// and how far beside the pen it stands, in the font's units.
pub(crate) struct Shaped {
    pub id: GlyphId,
    /// Where in the string it comes from.
    pub at: usize,
    pub advance: f32,
    pub dx: f32,
    pub dy: f32,
}

impl Face {
    fn new(bytes: &'static [u8], index: u32) -> Option<Face> {
        let mut font = FontRef::try_from_slice_and_index(bytes, index).ok()?;
        font.set_variation(b"wght", WEIGHT);
        let raw = harfrust::FontRef::from_index(bytes, index).ok()?;
        let shaping = ShaperData::new(&raw);
        let instance = ShaperInstance::from_variations(&raw, [("wght", WEIGHT)]);
        let height = font.height_unscaled();
        if height <= 0.0 {
            return None;
        }
        let caps = match font.outline(font.glyph_id('H')) {
            Some(o) if font.glyph_id('H').0 != 0 => (o.bounds.max.y - o.bounds.min.y).abs() / height,
            _ => 0.71 * font.units_per_em().unwrap_or(1000.0) / height,
        };
        Some(Face { font, scale: CAPS / caps.max(0.2), bytes, index, raw, shaping, instance })
    }

    pub fn has(&self, c: char) -> bool {
        self.font.glyph_id(c).0 != 0
    }

    /// Pixels to one of the font's units, for a text `px` big.
    pub fn unit(&self, px: f32) -> f32 {
        px * self.scale / self.font.height_unscaled()
    }

    /// Joins letters, puts marks in their places and so on, whatever the
    /// script needs. The result runs from left to right.
    pub fn shape(&self, text: &str, rtl: bool) -> Vec<Shaped> {
        let mut buffer = UnicodeBuffer::new();
        buffer.push_str(text);
        buffer.guess_segment_properties();
        buffer.set_direction(if rtl { Direction::RightToLeft } else { Direction::LeftToRight });
        let shaper = self.shaping.shaper(&self.raw).instance(Some(&self.instance)).build();
        let out = shaper.shape(buffer, harfrust::ShapeOptions::new());
        out.glyph_infos()
            .iter()
            .zip(out.glyph_positions())
            .map(|(g, p)| Shaped { id: GlyphId(g.glyph_id as u16), at: g.cluster as usize, advance: p.x_advance as f32, dx: p.x_offset as f32, dy: p.y_offset as f32 })
            .collect()
    }
}

/// The file of a font a text can have.
pub fn font_file(font: TextFont) -> &'static [u8] {
    match font {
        TextFont::Classic => include_bytes!("../assets/DejaVuSans-Bold.ttf"),
        TextFont::Clean => include_bytes!("../assets/fonts/Inter-Bold.ttf"),
        TextFont::Bold => include_bytes!("../assets/fonts/Montserrat-ExtraBold.ttf"),
        TextFont::Tall => include_bytes!("../assets/fonts/Oswald-SemiBold.ttf"),
        TextFont::Elegant => include_bytes!("../assets/fonts/PlayfairDisplay.ttf"),
        TextFont::Hand => include_bytes!("../assets/fonts/Caveat-Bold.ttf"),
        TextFont::Script => include_bytes!("../assets/fonts/Pacifico-Regular.ttf"),
        TextFont::Wide => include_bytes!("../assets/fonts/Unbounded-ExtraBold.ttf"),
        TextFont::Heavy => include_bytes!("../assets/fonts/RubikMonoOne-Regular.ttf"),
        TextFont::Pixel => include_bytes!("../assets/fonts/PressStart2P-Regular.ttf"),
    }
}

/// Fonts in the app: their numbers are those of [`TextFont`]'s variants.
const BUILT_IN: usize = 10;

fn built_in() -> &'static [Face; BUILT_IN] {
    static FACES: OnceLock<[Face; BUILT_IN]> = OnceLock::new();
    FACES.get_or_init(|| {
        let mut all = TextFont::ALL;
        all.sort_by_key(|f| *f as usize);
        all.map(|f| Face::new(font_file(f), 0).expect("bundled font is valid"))
    })
}

/// Fonts loaded while the app runs. They stay in memory.
#[derive(Default)]
struct Loaded {
    faces: Vec<&'static Face>,
    own: HashMap<String, Option<usize>>,
    system: HashMap<(PathBuf, u32), Option<usize>>,
    /// Which font of the system has a letter.
    letters: HashMap<(char, East), Option<usize>>,
}

fn loaded() -> &'static RwLock<Loaded> {
    static LOADED: OnceLock<RwLock<Loaded>> = OnceLock::new();
    LOADED.get_or_init(Default::default)
}

impl Loaded {
    fn add(&mut self, path: &Path, index: u32) -> Option<usize> {
        let bytes: &'static [u8] = Box::leak(std::fs::read(path).ok()?.into_boxed_slice());
        self.faces.push(Box::leak(Box::new(Face::new(bytes, index)?)));
        Some(BUILT_IN + self.faces.len() - 1)
    }
}

/// A font by its number.
pub(crate) fn face(n: usize) -> &'static Face {
    if n < BUILT_IN {
        return &built_in()[n];
    }
    let loaded = loaded().read().unwrap_or_else(|e| e.into_inner());
    loaded.faces.get(n - BUILT_IN).copied().unwrap_or(&built_in()[0])
}

static FOLDER: OnceLock<PathBuf> = OnceLock::new();

/// Tells where the fonts are that people brought.
pub fn set_font_folder(folder: PathBuf) {
    let _ = FOLDER.set(folder);
}

/// The files of the fonts people brought, by name.
pub fn own_fonts() -> Vec<String> {
    let Some(files) = FOLDER.get().and_then(|f| std::fs::read_dir(f).ok()) else { return Vec::new() };
    let mut names: Vec<String> = files.flatten().filter_map(|f| f.file_name().into_string().ok()).filter(|n| is_font(Path::new(n))).collect();
    names.sort_by_key(|n| n.to_lowercase());
    names
}

pub const FONT_EXT: [&str; 3] = ["ttf", "otf", "ttc"];

pub fn is_font(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| FONT_EXT.contains(&e.to_lowercase().as_str()))
}

/// The number of a font people brought, if it can be used.
pub(crate) fn own_font(name: &str) -> Option<usize> {
    if let Some(n) = loaded().read().unwrap_or_else(|e| e.into_inner()).own.get(name) {
        return *n;
    }
    let path = FOLDER.get()?.join(Path::new(name).file_name()?);
    let mut loaded = loaded().write().unwrap_or_else(|e| e.into_inner());
    let n = loaded.add(&path, 0);
    loaded.own.insert(name.to_owned(), n);
    n
}

/// What is in the file of a font people brought.
pub fn own_font_bytes(name: &str) -> Option<Vec<u8>> {
    std::fs::read(FOLDER.get()?.join(Path::new(name).file_name()?)).ok()
}

/// Brings a font file (what is in it) into the app. Gives its name there.
pub fn add_font(bytes: &[u8]) -> Result<String, String> {
    let folder = FOLDER.get().ok_or("There is no place for fonts")?;
    let name = font_name(bytes).ok_or("This is not a font that can be used")?;
    let name = format!("{name}.{}", if bytes.starts_with(b"OTTO") { "otf" } else { "ttf" });
    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    std::fs::write(folder.join(&name), bytes).map_err(|e| e.to_string())?;
    // It may have been tried before, or be a newer one.
    loaded().write().unwrap_or_else(|e| e.into_inner()).own.remove(&name);
    Ok(name)
}

/// Takes a font out of the app again. Texts written in it fall back to the
/// app's own.
pub fn remove_font(name: &str) {
    if let Some(file) = FOLDER.get().zip(Path::new(name).file_name()).map(|(f, n)| f.join(n)) {
        let _ = std::fs::remove_file(file);
    }
    loaded().write().unwrap_or_else(|e| e.into_inner()).own.remove(name);
}

/// What a font calls itself, if it is one that can write.
fn font_name(bytes: &[u8]) -> Option<String> {
    let face = ttf_parser::Face::parse(bytes, 0).ok()?;
    if face.number_of_glyphs() < 2 || face.ascender() <= face.descender() {
        return None;
    }
    harfrust::FontRef::from_index(bytes, 0).ok()?;
    let named = |id: u16| face.names().into_iter().filter(|n| n.name_id == id).find_map(|n| n.to_string()).filter(|n| !n.trim().is_empty());
    let family = named(16).or_else(|| named(1)).unwrap_or_else(|| "Font".into());
    let style = named(17).or_else(|| named(2)).filter(|s| s != "Regular").map_or_else(String::new, |s| format!(" {s}"));
    // Only what every system allows in a file's name.
    let name: String = format!("{family}{style}").chars().filter(|c| c.is_alphanumeric() || " -_".contains(*c)).take(60).collect();
    Some(name.trim().to_owned()).filter(|n| !n.is_empty())
}

/// Chinese, Japanese and Korean share letters but not how they look.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum East {
    Chinese,
    Japanese,
    Korean,
}

impl East {
    pub fn of(text: &str) -> East {
        if text.chars().any(|c| matches!(c as u32, 0x3040..=0x30FF)) {
            East::Japanese
        } else if text.chars().any(|c| matches!(c as u32, 0xAC00..=0xD7AF | 0x1100..=0x11FF)) {
            East::Korean
        } else {
            East::Chinese
        }
    }
}

/// The number of one of the system's fonts that has the letter.
pub(crate) fn system_font(c: char, east: East) -> Option<usize> {
    if let Some(n) = loaded().read().unwrap_or_else(|e| e.into_inner()).letters.get(&(c, east)) {
        return *n;
    }
    let found = system_files().iter().find_map(|f| covers(f, c, east).map(|index| (f.clone(), index)));
    let mut loaded = loaded().write().unwrap_or_else(|e| e.into_inner());
    let n = found.and_then(|(path, index)| match loaded.system.get(&(path.clone(), index)) {
        Some(n) => *n,
        None => {
            let n = loaded.add(&path, index);
            loaded.system.insert((path, index), n);
            n
        }
    });
    loaded.letters.insert((c, east), n);
    n
}

/// One of the system's fonts that has the letter, as a file: its name, what
/// is in it, and which font of that file.
pub fn font_with(c: char, text: &str) -> Option<(String, &'static [u8], u32)> {
    let n = system_font(c, East::of(text))?;
    let face = face(n);
    Some((format!("system-{n}"), face.bytes, face.index))
}

/// The system's font files, the best to write with first.
fn system_files() -> &'static [PathBuf] {
    static FILES: OnceLock<Vec<PathBuf>> = OnceLock::new();
    FILES.get_or_init(|| {
        let mut folders: Vec<PathBuf> = ["/system/fonts", "/product/fonts", "/usr/share/fonts", "/usr/local/share/fonts", "/System/Library/Fonts", "/Library/Fonts"].map(PathBuf::from).to_vec();
        if let Some(windows) = std::env::var_os("WINDIR") {
            folders.push(PathBuf::from(windows).join("Fonts"));
        }
        let mut files = Vec::new();
        let mut depth = 0;
        while !folders.is_empty() && depth < 5 {
            for folder in std::mem::take(&mut folders) {
                for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
                    let path = entry.path();
                    if path.is_dir() {
                        folders.push(path);
                    } else if is_font(&path) {
                        files.push(path);
                    }
                }
            }
            depth += 1;
        }
        files.retain(|f| fitness(f) > -100);
        files.sort_by_key(|f| (-fitness(f), f.clone()));
        files
    })
}

/// How well a font would go with the others, judging by its name.
fn fitness(file: &Path) -> i32 {
    let name = file.file_name().map_or_else(String::new, |n| n.to_string_lossy().to_lowercase());
    let points = [("emoji", -200), ("sans", 4), ("bold", 2), ("regular", 1), ("vf", 1), ("serif", -3), ("mono", -3), ("italic", -6), ("oblique", -6), ("light", -2), ("thin", -3), ("ui", -1), ("symbol", -2), ("condensed", -2), ("extra", -1), ("noto", 2), ("unifont", -20)];
    points.iter().filter(|(word, _)| name.contains(word)).map(|(_, p)| p).sum()
}

/// Whether a font file has a letter, and which font in it. Reads only the
/// table that tells.
fn covers(file: &Path, c: char, east: East) -> Option<u32> {
    let mut f = std::fs::File::open(file).ok()?;
    let mut read = |at: u64, n: usize| -> Option<Vec<u8>> {
        f.seek(SeekFrom::Start(at)).ok()?;
        let mut bytes = vec![0; n];
        f.read_exact(&mut bytes).ok()?;
        Some(bytes)
    };
    let long = |b: &[u8], at: usize| u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
    let head = read(0, 12)?;
    let (mut start, mut index) = (0u64, 0);
    if head.starts_with(b"ttcf") {
        let fonts = long(&head, 8).min(64);
        // Such files have them in the order Japanese, Korean, Chinese.
        index = if fonts < 4 { 0 } else { [2, 0, 1][east as usize] };
        start = long(&read(12 + index as u64 * 4, 4)?, 0) as u64;
    }
    let tables = read(start, 12)?;
    let tables = u16::from_be_bytes([tables[4], tables[5]]) as usize;
    let list = read(start + 12, tables * 16)?;
    let cmap = list.chunks_exact(16).find(|t| t.starts_with(b"cmap"))?;
    let (at, size) = (long(cmap, 8), long(cmap, 12) as usize);
    let cmap = read(at as u64, size.min(4 << 20))?;
    let table = ttf_parser::cmap::Table::parse(&cmap)?;
    let has = table.subtables.into_iter().filter(|t| t.is_unicode()).any(|t| t.glyph_index(c as u32).is_some_and(|g| g.0 != 0));
    has.then_some(index)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fonts_keep_their_numbers() {
        for f in TextFont::ALL {
            assert!(built_in()[f as usize].bytes == font_file(f), "{f:?}");
        }
    }

    #[test]
    fn bringing_a_font() {
        let folder = std::env::temp_dir().join(format!("fonts-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        set_font_folder(folder.join("own"));
        let name = add_font(font_file(TextFont::Hand)).unwrap();
        assert!(name.starts_with("Caveat") && name.ends_with(".ttf"), "{name}");
        assert_eq!(own_fonts(), [name.clone()]);
        let n = own_font(&name).unwrap();
        assert!(n >= BUILT_IN && face(n).has('A'));
        assert_eq!(own_font(&name), Some(n), "loaded once");
        assert!(add_font(b"just some words").is_err());
        assert_eq!(own_font("nothing.ttf"), None);
        // Names cannot lead out of the folder.
        std::fs::write(folder.join("outside.ttf"), font_file(TextFont::Hand)).unwrap();
        assert_eq!(own_font("../outside.ttf"), None);
        remove_font(&name);
        assert!(own_fonts().is_empty() && own_font(&name).is_none());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn letters_are_joined_and_ordered() {
        // Arabic letters change with their neighbours and run to the left.
        let dejavu = face(0);
        let word = "سلام";
        let joined = dejavu.shape(word, true);
        let alone: Vec<GlyphId> = word.chars().map(|c| dejavu.font.glyph_id(c)).collect();
        assert!(joined.iter().any(|g| !alone.contains(&g.id)), "letters are joined");
        assert!(joined.first().unwrap().at > joined.last().unwrap().at, "the last letter is on the left");
        // Kerning.
        let clean = face(TextFont::Clean as usize);
        let wide = |s: &str| clean.shape(s, false).iter().map(|g| g.advance).sum::<f32>();
        assert!(wide("AV") < wide("A") + wide("V"));
    }
}
