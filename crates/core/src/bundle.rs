//! A project with everything it uses in one file, to keep or to move to
//! another device. It is a tar archive: `project.json`, then the media under
//! `media/`, each in a numbered folder so that every file keeps its name,
//! and own fonts under `fonts/`.

use crate::media::{display_name, open_file, Result};
use crate::{fonts, Project};
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// How such files end.
pub const ENDING: &str = "videoproject";

const BLOCK: usize = 512;
const PROJECT: &str = "project.json";
/// More than any project's own data takes.
const MOST_JSON: u64 = 64 << 20;
const MOST_FONT: u64 = 64 << 20;

/// What was done, and how many files could not be read and are not in it.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Packed {
    pub files: usize,
    pub missing: usize,
}

/// Every place in a project that names a file.
fn paths(p: &mut Project) -> Vec<&mut PathBuf> {
    let Project { clips, overlays, audio, .. } = p;
    let clips = clips.iter_mut().chain(overlays.iter_mut().map(|o| &mut o.clip));
    let mut all: Vec<&mut PathBuf> = Vec::new();
    for c in clips {
        all.push(&mut c.path);
        if let Some(f) = &mut c.forward {
            all.push(&mut f.path);
        }
    }
    all.extend(audio.iter_mut().map(|a| &mut a.path));
    all
}

/// Writes a project and all its files. `carry_on` is told how far it is and
/// can stop it: then nothing is returned and `out` is of no use.
pub fn pack(project: &Project, out: &mut dyn Write, carry_on: &mut dyn FnMut(f32) -> bool) -> Result<Option<Packed>> {
    let mut p = project.clone();
    // What is only in the library is not taken along.
    p.library.clear();
    let mut files: Vec<(String, File, u64)> = Vec::new();
    let mut places: HashMap<PathBuf, PathBuf> = HashMap::new();
    let mut done = Packed::default();
    for path in paths(&mut p) {
        let place = places.entry(path.clone()).or_insert_with(|| {
            let name = display_name(path);
            let opened = open_file(path).and_then(|f| Ok((f.metadata()?.len(), f)));
            let Ok((size, file)) = opened else {
                done.missing += 1;
                return PathBuf::from(name);
            };
            done.files += 1;
            let place = format!("media/{}/{}", done.files, short(&plain(&name), 80));
            files.push((place.clone(), file, size));
            PathBuf::from(place)
        });
        path.clone_from(place);
    }
    let mut own: Vec<String> = p.texts.iter().filter_map(|t| t.own_font.clone()).collect();
    own.sort();
    own.dedup();
    let own: Vec<(String, Vec<u8>)> = own.into_iter().filter_map(|n| fonts::own_font_bytes(&n).map(|b| (n, b))).collect();

    let json = p.to_json().into_bytes();
    let total = files.iter().map(|f| f.2).sum::<u64>() + own.iter().map(|f| f.1.len() as u64).sum::<u64>() + json.len() as u64;
    let mut written = 0u64;
    let mut step = |n: usize| {
        written += n as u64;
        carry_on(written as f32 / total.max(1) as f32)
    };
    let problem = |e: std::io::Error| match e.kind() {
        std::io::ErrorKind::StorageFull => "There is not enough room to save it".to_owned(),
        _ => format!("It could not be saved: {e}"),
    };
    let small = |out: &mut dyn Write, name: &str, data: &[u8]| {
        out.write_all(&header(name, data.len() as u64)).and_then(|_| out.write_all(data)).and_then(|_| fill(out, data.len() as u64)).map_err(problem)
    };
    small(out, PROJECT, &json)?;
    for (n, (name, data)) in own.iter().enumerate() {
        small(out, &format!("fonts/{n}/{}", short(&plain(name), 80)), data)?;
        if !step(data.len()) {
            return Ok(None);
        }
    }
    let mut part = vec![0u8; 1 << 20];
    for (name, mut file, size) in files {
        out.write_all(&header(&name, size)).map_err(problem)?;
        let mut left = size;
        while left > 0 {
            let want = part.len().min(usize::try_from(left).unwrap_or(usize::MAX));
            let n = file.read(&mut part[..want]).map_err(|e| format!("{}: {e}", display_name(Path::new(&name))))?;
            if n == 0 {
                // It got shorter meanwhile.
                part[..want].fill(0);
            }
            let n = if n == 0 { want } else { n };
            out.write_all(&part[..n]).map_err(problem)?;
            left -= n as u64;
            if !step(n) {
                return Ok(None);
            }
        }
        fill(out, size).map_err(problem)?;
    }
    out.write_all(&[0; 2 * BLOCK]).and_then(|_| out.flush()).map_err(problem)?;
    Ok(Some(done))
}

/// Reads what [`pack`] wrote (`size` bytes) and puts its files into
/// `folder`, which has to be new. Files are only ever written in there, and
/// the project only ever names files from there, whatever the archive says.
pub fn unpack(input: &mut dyn Read, size: u64, folder: &Path, carry_on: &mut dyn FnMut(f32) -> bool) -> Result<Option<Project>> {
    let broken = || "This is not a saved project, or a part of it is missing".to_owned();
    let mut read = 0u64;
    let mut project: Option<Project> = None;
    let mut places: HashMap<PathBuf, PathBuf> = HashMap::new();
    let mut own: HashMap<String, String> = HashMap::new();
    let mut block = [0u8; BLOCK];
    let mut part = vec![0u8; 1 << 20];
    loop {
        input.read_exact(&mut block).map_err(|_| broken())?;
        read += BLOCK as u64;
        if block.iter().all(|b| *b == 0) {
            break;
        }
        let (name, length) = entry(&block).ok_or_else(broken)?;
        if length > size.saturating_sub(read) {
            return Err(broken());
        }
        let padding = padding(length);
        if name == PROJECT && project.is_none() && length <= MOST_JSON {
            let mut json = vec![0u8; length as usize];
            input.read_exact(&mut json).map_err(|_| broken())?;
            project = Some(Project::from_json(std::str::from_utf8(&json).map_err(|_| broken())?).map_err(|_| broken())?);
        } else if project.is_none() {
            return Err(broken());
        } else if let Some(font) = name.strip_prefix("fonts/").and_then(|n| n.split_once('/')).filter(|_| length <= MOST_FONT) {
            let mut data = vec![0u8; length as usize];
            input.read_exact(&mut data).map_err(|_| broken())?;
            // One that cannot be used is no reason to give up.
            if let Ok(name) = fonts::add_font(&data) {
                own.insert(font.1.to_owned(), name);
            }
        } else {
            let to = name.strip_prefix("media/").and_then(|n| n.split_once('/')).and_then(|(n, file)| Some((n.parse::<u32>().ok()?, plain(file)))).map(|(n, file)| folder.join(n.to_string()).join(file));
            let problem = |e: std::io::Error| match e.kind() {
                std::io::ErrorKind::StorageFull => "There is not enough room for it".to_owned(),
                _ => format!("It could not be opened: {e}"),
            };
            let mut file = match &to {
                Some(to) => {
                    std::fs::create_dir_all(to.parent().unwrap_or(folder)).map_err(problem)?;
                    Some(File::create(to).map_err(problem)?)
                }
                None => None,
            };
            let mut left = length;
            while left > 0 {
                let want = part.len().min(usize::try_from(left).unwrap_or(usize::MAX));
                input.read_exact(&mut part[..want]).map_err(|_| broken())?;
                if let Some(f) = &mut file {
                    f.write_all(&part[..want]).map_err(problem)?;
                }
                left -= want as u64;
                read += want as u64;
                if !carry_on((read as f64 / size.max(1) as f64).min(1.0) as f32) {
                    return Ok(None);
                }
            }
            read -= length;
            if let Some(to) = to {
                places.insert(PathBuf::from(&name), to);
            }
        }
        read += length + padding as u64;
        input.read_exact(&mut block[..padding]).map_err(|_| broken())?;
    }
    let mut p = project.ok_or_else(broken)?;
    for path in paths(&mut p) {
        *path = match places.get(path) {
            Some(to) => to.clone(),
            // It was missing already, and can be replaced in the editor.
            None => folder.join(plain(&display_name(path))),
        };
    }
    for t in &mut p.texts {
        if let Some(name) = &mut t.own_font {
            if let Some(new) = own.get(&short(&plain(name), 80)) {
                name.clone_from(new);
            }
        }
    }
    p.library = p.media_paths();
    Ok(Some(p))
}

/// A name that is only a name on every system.
fn plain(name: &str) -> String {
    let name = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let name: String = name.chars().map(|c| if c.is_control() || r#"<>:"|?*"#.contains(c) { '_' } else { c }).collect();
    let name = name.trim_matches([' ', '.']);
    if name.is_empty() { "file".to_owned() } else { short(name, 200) }
}

/// At most so many bytes of a name, without losing how it ends.
fn short(name: &str, most: usize) -> String {
    if name.len() <= most {
        return name.to_owned();
    }
    let ending = name.rfind('.').map(|i| &name[i..]).filter(|e| e.len() <= 12).unwrap_or("");
    let cut = (0..=most - ending.len()).rev().find(|i| name.is_char_boundary(*i)).unwrap_or(0);
    format!("{}{ending}", &name[..cut])
}

fn padding(size: u64) -> usize {
    (BLOCK - (size % BLOCK as u64) as usize) % BLOCK
}

fn fill(out: &mut dyn Write, size: u64) -> std::io::Result<()> {
    out.write_all(&[0; BLOCK][..padding(size)])
}

/// The block in front of a file: its name and how long it is.
fn header(name: &str, size: u64) -> [u8; BLOCK] {
    let mut b = [0u8; BLOCK];
    let mut put = |at: usize, text: &[u8]| b[at..at + text.len()].copy_from_slice(text);
    put(0, name.as_bytes());
    put(100, b"0000644\0");
    put(108, b"0000000\0");
    put(116, b"0000000\0");
    if size < 1 << 33 {
        put(124, format!("{size:011o}\0").as_bytes());
    } else {
        // Too long for its digits: as a plain number, marked by the first bit.
        put(124, &[0x80, 0, 0, 0]);
        put(128, &size.to_be_bytes());
    }
    put(136, b"00000000000\0");
    put(148, b"        ");
    put(156, b"0");
    put(257, b"ustar\x0000");
    let sum: u32 = b.iter().map(|v| *v as u32).sum();
    b[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    b
}

/// What such a block says, if it is one.
fn entry(b: &[u8; BLOCK]) -> Option<(String, u64)> {
    let digits = |from: usize, to: usize| {
        let text = std::str::from_utf8(&b[from..to]).ok()?;
        u64::from_str_radix(text.trim_matches(['\0', ' ']), 8).ok()
    };
    let sum: u64 = b.iter().enumerate().map(|(i, v)| if (148..156).contains(&i) { 32 } else { *v as u64 }).sum();
    if digits(148, 156)? != sum {
        return None;
    }
    let name = &b[..b[..100].iter().position(|c| *c == 0).unwrap_or(100)];
    let size = if b[124] & 0x80 != 0 { u64::from_be_bytes(b[128..136].try_into().ok()?) } else { digits(124, 136)? };
    Some((std::str::from_utf8(name).ok()?.to_owned(), size))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ClipKind, MediaInfo, Orientation, Resolution, Settings};

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("bundle-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn project(dir: &Path) -> Project {
        let mut p = Project::new("Trip", Settings::new(Resolution::K1, Orientation::Portrait));
        let info = MediaInfo { duration: 8.0, width: 100, height: 100, has_video: true, has_audio: true };
        let long = format!("{}.mp4", "ю".repeat(70));
        for (n, name) in ["a.mp4", "b.mp4", "a.mp4", long.as_str(), "gone.mp4"].iter().enumerate() {
            let path = dir.join(name);
            if *name != "gone.mp4" {
                std::fs::write(&path, vec![n as u8 + 1; 700 * (n + 1) + usize::from(n == 3) * 3_000_000]).unwrap();
            }
            p.add_clip(path, ClipKind::Video, &info, None);
        }
        p.add_audio(dir.join("music.mp3"), 3.0, 0.0);
        std::fs::write(dir.join("music.mp3"), "la la").unwrap();
        p.library.push(dir.join("not used.mp4"));
        p
    }

    fn packed(p: &Project) -> (Vec<u8>, Packed) {
        let mut out = Vec::new();
        let done = pack(p, &mut out, &mut |_| true).unwrap().unwrap();
        (out, done)
    }

    #[test]
    fn a_project_arrives_with_its_files() {
        let (from, to) = (folder("from"), folder("to"));
        let p = project(&from);
        let (data, done) = packed(&p);
        assert_eq!(done, Packed { files: 4, missing: 1 }, "each file once");
        assert_eq!(data.len() % BLOCK, 0);
        let mut told = Vec::new();
        let q = unpack(&mut &data[..], data.len() as u64, &to, &mut |v| {
            told.push(v);
            true
        });
        let q = q.unwrap().unwrap();
        assert_eq!((q.name.as_str(), q.clips.len(), q.library.len()), ("Trip", 5, 5));
        for (a, b) in p.clips.iter().zip(&q.clips) {
            assert!(b.path.starts_with(&to));
            assert_eq!(std::fs::read(&a.path).ok(), std::fs::read(&b.path).ok());
        }
        assert_eq!(q.clips[0].path, q.clips[2].path);
        assert_eq!(q.clips[1].path.file_name().unwrap(), "b.mp4");
        assert_eq!(q.clips[3].path.extension().unwrap(), "mp4", "a long name is cut, not how it ends");
        assert_eq!(std::fs::read(&q.audio[0].path).unwrap(), b"la la");
        assert!(told.windows(2).all(|w| w[0] <= w[1]) && *told.last().unwrap() > 0.99, "{told:?}");
        for d in [from, to] {
            std::fs::remove_dir_all(d).unwrap();
        }
    }

    #[test]
    fn any_tar_program_can_open_it() {
        let dir = folder("tar");
        let (data, _) = packed(&project(&dir));
        std::fs::write(dir.join("p.tar"), &data).unwrap();
        // Not everybody has one.
        if let Ok(list) = std::process::Command::new("tar").arg("-tf").arg(dir.join("p.tar")).output() {
            let list = String::from_utf8_lossy(&list.stdout).into_owned();
            assert!(list.starts_with("project.json") && list.contains("media/1/a.mp4") && list.contains("media/4/music.mp3"), "{list}");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_archive_reaches_nothing_outside() {
        let dir = folder("evil");
        let p = Project::new("p", Settings::new(Resolution::K1, Orientation::Portrait));
        let mut p = p;
        let info = MediaInfo { duration: 8.0, width: 100, height: 100, has_video: true, has_audio: true };
        p.add_clip("/etc/passwd".into(), ClipKind::Video, &info, None);
        p.add_clip("media/2/../../../evil.mp4".into(), ClipKind::Video, &info, None);
        let json = p.to_json().into_bytes();
        let mut data = Vec::new();
        for (name, body) in [("project.json", &json[..]), ("media/2/../../../evil.mp4", b"x"), ("../evil.mp4", b"x"), ("/tmp/evil.mp4", b"x"), ("media/3/..", b"x")] {
            data.extend(header(name, body.len() as u64));
            data.extend(body);
            data.extend(vec![0; padding(body.len() as u64)]);
        }
        data.extend([0; 1024]);
        let to = dir.join("in/here");
        let q = unpack(&mut &data[..], data.len() as u64, &to, &mut |_| true).unwrap().unwrap();
        assert_eq!(q.clips[0].path, to.join("passwd"));
        assert_eq!(q.clips[1].path, to.join("2/evil.mp4"));
        let mut found: Vec<String> = Vec::new();
        let mut todo = vec![dir.clone()];
        while let Some(d) = todo.pop() {
            for e in std::fs::read_dir(d).unwrap().flatten() {
                if e.path().is_dir() { todo.push(e.path()) } else { found.push(e.path().strip_prefix(&dir).unwrap().to_string_lossy().replace('\\', "/")) }
            }
        }
        found.sort();
        assert_eq!(found, ["in/here/2/evil.mp4", "in/here/3/file"]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn broken_files_are_refused_and_it_can_be_stopped() {
        let dir = folder("broken");
        let (data, _) = packed(&project(&dir));
        let to = dir.join("to");
        let read = |d: &[u8]| unpack(&mut &*d, d.len() as u64, &to, &mut |_| true);
        assert!(read(&data[..data.len() / 2]).is_err());
        assert!(read(b"something else").is_err());
        assert!(read(&vec![7; 5000]).is_err());
        assert_eq!(unpack(&mut &data[..], data.len() as u64, &to, &mut |_| false), Ok(None));
        assert_eq!(pack(&project(&dir), &mut Vec::new(), &mut |_| false), Ok(None));
        assert_eq!(entry(&header("x", 1 << 40)), Some(("x".into(), 1 << 40)), "more than eight gigabytes");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
