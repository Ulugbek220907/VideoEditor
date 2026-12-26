//! Texts read aloud on a computer: by the voices of Windows, or by eSpeak
//! where that is installed.

use super::Voice;
use std::path::Path;
use std::process::{Command, Output};

/// Runs a program without a window of its own.
fn run(command: &mut Command) -> Result<Output, String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let out = command.stdin(std::process::Stdio::null()).output().map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(out)
    } else {
        Err(String::from_utf8_lossy(&out.stderr).lines().next().unwrap_or("no answer").to_owned())
    }
}

/// PowerShell with our script, which needs no file and no quoting this way.
#[cfg(windows)]
fn script() -> Command {
    let text: Vec<u8> = include_str!("speak.ps1").encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut command = Command::new("powershell");
    command.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-EncodedCommand", &base64(&text)]);
    command
}

#[cfg(any(windows, test))]
fn base64(data: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for part in data.chunks(3) {
        let n = part.iter().fold(0u32, |n, b| n << 8 | *b as u32) << (8 * (3 - part.len()));
        for i in 0..4 {
            out.push(if i <= part.len() { LETTERS[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

/// The voices this computer has.
#[cfg(windows)]
pub fn voices() -> Vec<Voice> {
    match run(&mut script()) {
        Ok(out) => super::voices_in(&String::from_utf8_lossy(&out.stdout)),
        Err(e) => {
            log::warn!("voices: {e}");
            Vec::new()
        }
    }
}

#[cfg(not(windows))]
pub fn voices() -> Vec<Voice> {
    // "Pty Language Age/Gender VoiceName File Other Languages"
    let Ok(out) = run(Command::new("espeak-ng").arg("--voices")) else { return Vec::new() };
    let lines = String::from_utf8_lossy(&out.stdout).into_owned();
    let list = lines.lines().skip(1).filter_map(|l| {
        let mut words = l.split_whitespace().skip(1);
        let (tag, name) = (words.next()?, words.nth(1)?.replace('_', " "));
        let (language, place) = name.split_once(" (").unwrap_or((&name, ""));
        Some(Voice { id: tag.to_owned(), tag: tag.to_owned(), language: language.to_owned(), name: place.trim_end_matches(')').to_owned() })
    });
    list.collect()
}

/// Reads `text` aloud into the file `to`, `rate` times as fast as usual.
/// This waits until it is done.
#[cfg(windows)]
pub fn read_aloud(text: &str, voice: &Voice, rate: f32, to: &Path) -> Result<(), String> {
    // Windows counts from -10 (a third as fast) to 10 (three times).
    let steps = (rate.log(3.0) * 10.0).round().clamp(-10.0, 10.0) as i32;
    let mut command = script();
    command.env("SPEAK_TEXT", text).env("SPEAK_VOICE", &voice.id).env("SPEAK_RATE", steps.to_string()).env("SPEAK_FILE", to);
    run(&mut command).map(|_| ())
}

#[cfg(not(windows))]
pub fn read_aloud(text: &str, voice: &Voice, rate: f32, to: &Path) -> Result<(), String> {
    let speed = (165.0 * rate).round().to_string();
    run(Command::new("espeak-ng").args(["-v", &voice.id, "-s", &speed, "-w"]).arg(to).arg("--").arg(text)).map(|_| ())
}

#[cfg(test)]
mod tests {
    #[test]
    fn base64_as_everywhere() {
        let all = ["", "f", "fo", "foo", "foob", "fooba", "foobar"].map(|s| super::base64(s.as_bytes()));
        assert_eq!(all, ["", "Zg==", "Zm8=", "Zm9v", "Zm9vYg==", "Zm9vYmE=", "Zm9vYmFy"]);
    }

    /// Every Windows has a voice; elsewhere there may be none.
    #[test]
    fn a_text_becomes_a_sound() {
        let voices = super::voices();
        println!("{} voices, the first is {:?}", voices.len(), voices.first());
        assert!(!cfg!(windows) || !voices.is_empty());
        let Some(voice) = voices.iter().find(|v| v.tag.starts_with("en")) else { return };
        let file = std::env::temp_dir().join(format!("read \u{430}loud {}.wav", std::process::id()));
        super::read_aloud("-v \"Hello\" & it's $me; 100%", voice, 1.2, &file).unwrap();
        let sound = std::fs::read(&file).unwrap();
        std::fs::remove_file(&file).unwrap();
        assert!(sound.starts_with(b"RIFF") && sound.len() > 20_000, "{} bytes", sound.len());
    }
}
