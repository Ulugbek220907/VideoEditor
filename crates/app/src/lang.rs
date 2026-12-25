//! The app's words in the languages it speaks.
//!
//! The code holds the English words, and [`t`] looks them up in the file of
//! the language in use (`assets/languages`). Whatever is missing there stays
//! English. Most widgets translate what they are given by themselves.

use std::collections::HashMap;
use std::sync::OnceLock;

pub struct Language {
    pub code: &'static str,
    /// In the language itself, for the list to choose from.
    pub name: &'static str,
    file: &'static str,
    /// Which form of a word goes with a number: "1 clip", "2 clips".
    form: fn(usize) -> usize,
    /// What is printed on its keyboards, where that is not English.
    keys: &'static [(&'static str, &'static str)],
}

fn one_or_many(n: usize) -> usize {
    (n != 1) as usize
}

fn zero_too(n: usize) -> usize {
    (n > 1) as usize
}

fn always(_: usize) -> usize {
    0
}

fn russian(n: usize) -> usize {
    match (n % 10, n % 100) {
        (1, r) if r != 11 => 0,
        (2..=4, r) if !(12..=14).contains(&r) => 1,
        _ => 2,
    }
}

macro_rules! language {
    ($code:literal, $name:literal, $form:expr, $keys:expr) => {
        Language { code: $code, name: $name, file: include_str!(concat!("../assets/languages/", $code, ".json")), form: $form, keys: $keys }
    };
}

pub const LANGUAGES: [Language; 9] = [
    Language { code: "en", name: "English", file: "{}", form: one_or_many, keys: &[] },
    language!("de", "Deutsch", one_or_many, &[("Ctrl", "Strg"), ("Shift", "Umschalt"), ("Del", "Entf")]),
    language!("es", "Español", one_or_many, &[("Shift", "Mayús"), ("Del", "Supr")]),
    language!("fr", "Français", zero_too, &[("Shift", "Maj"), ("Del", "Suppr"), ("Esc", "Échap")]),
    language!("id", "Bahasa Indonesia", always, &[]),
    language!("pt", "Português", zero_too, &[]),
    language!("tr", "Türkçe", always, &[]),
    language!("uz", "Oʻzbekcha", always, &[]),
    language!("ru", "Русский", russian, &[]),
];

#[cfg(not(test))]
static NOW: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Which of [`LANGUAGES`] is in use.
#[cfg(not(test))]
fn index() -> usize {
    NOW.load(std::sync::atomic::Ordering::Relaxed)
}

#[cfg(not(test))]
fn set_index(i: usize) {
    NOW.store(i, std::sync::atomic::Ordering::Relaxed);
}

#[cfg(test)]
use tests::{index, set_index};

/// The language in use.
pub fn now() -> &'static Language {
    &LANGUAGES[index()]
}

/// Uses the chosen language, or else the first of the device's that the app
/// speaks.
pub fn choose(chosen: Option<&str>, device: impl IntoIterator<Item = String>) {
    let find = |code: &str| {
        let short = code.split(['-', '_', '.']).next().unwrap_or("").to_lowercase();
        // Indonesian used to be "in", and Android still says so.
        let short = if short == "in" { "id" } else { &short };
        LANGUAGES.iter().position(|l| l.code == short)
    };
    let i = chosen.and_then(find).or_else(|| device.into_iter().find_map(|d| find(&d))).unwrap_or(0);
    set_index(i);
    log::info!("language: {}", LANGUAGES[i].code);
    crate::platform::tell_language(LANGUAGES[i].code);
}

fn table(i: usize) -> &'static HashMap<String, String> {
    static TABLES: [OnceLock<HashMap<String, String>>; LANGUAGES.len()] = [const { OnceLock::new() }; LANGUAGES.len()];
    TABLES[i].get_or_init(|| {
        serde_json::from_str(LANGUAGES[i].file).unwrap_or_else(|e| {
            log::error!("{}: {e}", LANGUAGES[i].code);
            HashMap::new()
        })
    })
}

/// These words in the language in use.
pub fn t(english: &str) -> &str {
    #[cfg(test)]
    if let Some(marked) = tests::marked(english) {
        return marked;
    }
    let i = index();
    if i == 0 {
        return english;
    }
    table(i).get(english).map_or(english, |s| s)
}

/// A keyboard shortcut like "Ctrl+Z", with the names that are on the keys.
pub fn shortcut(english: &str) -> String {
    now().keys.iter().fold(english.to_owned(), |s, (key, name)| s.replace(key, name))
}

/// A number with this many digits after the point, or the comma that all
/// languages here but English have.
pub fn decimal(v: f64, digits: usize) -> String {
    let s = format!("{v:.digits$}");
    if index() == 0 { s } else { s.replace('.', ",") }
}

/// The form that goes with a number, of words like "clip|clips".
pub fn form(english: &str, n: usize) -> &str {
    let words = t(english);
    let which = if std::ptr::eq(words, english) { one_or_many(n) } else { (now().form)(n) };
    words.split('|').nth(which).or_else(|| words.split('|').next_back()).unwrap_or(words)
}

/// Puts values into the `{name}` places of a sentence.
pub fn fill(words: &str, values: &[(&str, &dyn std::fmt::Display)]) -> String {
    let mut out = String::with_capacity(words.len() + 16);
    let mut rest = words;
    while let Some(i) = rest.find('{') {
        let Some(end) = rest[i..].find('}') else { break };
        out.push_str(&rest[..i]);
        let name = &rest[i + 1..i + end];
        match values.iter().find(|(n, _)| *n == name) {
            Some((_, v)) => out.push_str(&v.to_string()),
            None => out.push_str(&rest[i..=i + end]),
        }
        rest = &rest[i + end + 1..];
    }
    out + rest
}

/// `tf!("Added {n} of {total}", n = n, total = total)`: a sentence with values
/// in it, in the language in use.
macro_rules! tf {
    ($english:expr $(, $name:ident = $value:expr)* $(,)?) => {
        $crate::lang::fill($crate::lang::t($english), &[$((stringify!($name), &$value)),*])
    };
}

/// `tn!(count, "{n} clip|{n} clips")`: the same with a number, `{n}`, that the
/// words depend on.
macro_rules! tn {
    ($n:expr, $english:expr $(, $name:ident = $value:expr)* $(,)?) => {{
        let n: usize = $n;
        $crate::lang::fill($crate::lang::form($english, n), &[("n", &n), $((stringify!($name), &$value)),*])
    }};
}

pub(crate) use {tf, tn};

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use std::sync::Mutex;

    /// Set while a test looks for words that nobody translates.
    static MARKING: Mutex<Option<BTreeSet<&'static str>>> = Mutex::new(None);
    pub const MARK: char = '¤';

    // Tests run side by side, each with its own language.
    thread_local! {
        static HERE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
        static NOW: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    pub fn index() -> usize {
        NOW.get()
    }

    pub fn set_index(i: usize) {
        NOW.set(i);
    }

    /// Marks everything that goes through [`t`] on this thread, and collects it.
    pub fn mark(on: bool) -> BTreeSet<&'static str> {
        HERE.set(on);
        MARKING.lock().unwrap().replace(BTreeSet::new()).unwrap_or_default()
    }

    pub fn marked(english: &str) -> Option<&'static str> {
        if !HERE.get() || english.starts_with(MARK) || !english.contains(char::is_alphabetic) {
            return None;
        }
        static KNOWN: Mutex<Option<HashMap<String, &'static str>>> = Mutex::new(None);
        let mut known = KNOWN.lock().unwrap();
        let marked = *known.get_or_insert_default().entry(english.to_owned()).or_insert_with(|| {
            let all: String = english.split('|').map(|p| format!("{MARK}{p}")).collect::<Vec<_>>().join("|");
            Box::leak(all.into_boxed_str())
        });
        let list = &mut *MARKING.lock().unwrap();
        let list = list.get_or_insert_default();
        if !list.contains(english) {
            list.insert(Box::leak(english.to_owned().into_boxed_str()));
        }
        Some(marked)
    }

    #[test]
    fn languages_are_found() {
        let pick = |chosen: Option<&str>, device: &[&str]| {
            choose(chosen, device.iter().map(|s| s.to_string()));
            let code = now().code;
            choose(None, []);
            code
        };
        assert_eq!(pick(None, &["ru-RU"]), "ru");
        assert_eq!(pick(None, &["ja_JP.UTF-8", "pt-BR"]), "pt");
        assert_eq!(pick(None, &["in"]), "id");
        assert_eq!(pick(None, &["xx"]), "en");
        assert_eq!(pick(Some("uz"), &["ru"]), "uz");
        choose(Some("de"), []);
        assert_eq!(shortcut("Ctrl+Shift+Z"), "Strg+Umschalt+Z");
        assert_eq!(decimal(1.25, 1), "1,2");
        choose(None, []);
    }

    #[test]
    fn numbers_and_places() {
        assert_eq!([1, 2, 5, 11, 12, 21, 22, 111, 0].map(russian), [0, 1, 2, 2, 2, 0, 1, 2, 2]);
        assert_eq!(tn!(1, "{n} clip|{n} clips"), "1 clip");
        assert_eq!(tn!(3, "{n} clip|{n} clips"), "3 clips");
        assert_eq!(tf!("Added {n} of {total}. {e}", n = 2, total = 3, e = "No {n}"), "Added 2 of 3. No {n}");
        assert_eq!(fill("a {b", &[("b", &1)]), "a {b");
    }

    /// Every language has the same words, with the same places for values and
    /// the forms its numbers need, and none that the app does not use.
    #[test]
    fn translations_are_complete() {
        let places = |s: &str| {
            let mut all: Vec<String> = s.split('{').skip(1).filter_map(|p| p.split_once('}')).map(|(n, _)| n.to_owned()).collect();
            all.sort();
            all.dedup();
            all
        };
        let keys: BTreeSet<&String> = table(1).keys().collect();
        let source = source();
        for k in &keys {
            assert!(source.contains(&format!("\"{}\"", k.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n"))), "“{k}” is not in the app");
        }
        // And the other way round: what the code hands over is known.
        for how in ["t(", "tf!(", "tn!("] {
            for (i, _) in source.match_indices(how) {
                if source[..i].ends_with(|c: char| c.is_alphanumeric() || c == '_') {
                    continue;
                }
                let rest = &source[i + how.len()..];
                let rest = if how == "tn!(" { rest.split_once(", ").map_or("", |r| r.1) } else { rest };
                let Some(words) = rest.strip_prefix('"').and_then(|r| r.split_once('"')) else { continue };
                assert!(keys.iter().any(|k| *k == words.0) || words.0.contains('\\') || words.0 == "Added {n} of {total}", "“{}” has no translations", words.0);
            }
        }
        for (i, l) in LANGUAGES.iter().enumerate().skip(1) {
            let other: BTreeSet<&String> = table(i).keys().collect();
            assert_eq!(keys.symmetric_difference(&other).collect::<Vec<_>>(), Vec::<&&String>::new(), "{}", l.code);
            for (english, words) in table(i) {
                assert!(!words.trim().is_empty(), "{}: {english}", l.code);
                assert_eq!(places(english), places(words), "{}: {english} → {words}", l.code);
                if english.contains('|') {
                    let forms = 1 + (0..200).map(l.form).max().unwrap();
                    assert_eq!(words.split('|').count(), forms, "{}: {english} → {words}", l.code);
                }
            }
        }
    }

    /// All the code that has words for people in it.
    fn source() -> String {
        /// Without tests, which have words of their own.
        fn read(dir: &std::path::Path, out: &mut String) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    read(&p, out);
                } else if p.extension().is_some_and(|x| x == "rs") {
                    let all = std::fs::read_to_string(&p).unwrap();
                    out.push_str(all.split("mod tests {").next().unwrap_or(""));
                }
            }
        }
        let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut all = String::new();
        read(&here.join("src"), &mut all);
        read(&here.join("../core/src"), &mut all);
        read(&here.join("../media/src"), &mut all);
        // The groups of stickers are named in their list.
        for group in include_str!("../assets/stickers/stickers.txt").lines().filter_map(|l| l.split(' ').next()) {
            all.push_str(&format!("\"{group}\"\n"));
        }
        all
    }

    pub fn known(english: &str) -> bool {
        table(1).contains_key(english)
    }
}
