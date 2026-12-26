//! Desktop backend that drives the `ffmpeg` and `ffprobe` executables over
//! pipes. They are taken from the `EDITOR_FFMPEG` / `EDITOR_FFPROBE`
//! environment variables, found next to the app (the Windows download ships
//! them there), or looked up on `PATH`.

use editor_core::media::{
    image_info, is_image, AudioReader, EncodeParams, Frame, MediaBackend, Result, VideoEncoder, VideoReader,
    picture_slack, seen_between, CHANNELS, SAMPLE_RATE,
};
use editor_core::MediaInfo;
use std::collections::HashMap;
use std::io::{BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::Mutex;

pub struct FfmpegBackend {
    ffmpeg: PathBuf,
    ffprobe: PathBuf,
    probes: Mutex<HashMap<PathBuf, MediaInfo>>,
}

fn command(program: &Path) -> Command {
    let mut c = Command::new(program);
    c.stdin(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    c
}

/// Where to run an FFmpeg program from: the environment variable `var` if
/// set, else a copy next to the app (or in an `ffmpeg` / `ffmpeg/bin` folder
/// beside it), else plain `name`, found on `PATH`.
fn locate(var: &str, name: &str, app_dir: Option<&Path>) -> PathBuf {
    if let Some(path) = std::env::var_os(var) {
        return PathBuf::from(path);
    }
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    let bundled = app_dir.into_iter().flat_map(|d| [d.join(&file), d.join("ffmpeg").join(&file), d.join("ffmpeg").join("bin").join(&file)]);
    bundled.into_iter().find(|p| p.is_file()).unwrap_or_else(|| PathBuf::from(name))
}

impl FfmpegBackend {
    pub fn new() -> Result<Self> {
        let exe = std::env::current_exe().ok();
        let app_dir = exe.as_deref().and_then(Path::parent);
        let backend = FfmpegBackend {
            ffmpeg: locate("EDITOR_FFMPEG", "ffmpeg", app_dir),
            ffprobe: locate("EDITOR_FFPROBE", "ffprobe", app_dir),
            probes: Mutex::default(),
        };
        for program in [&backend.ffmpeg, &backend.ffprobe] {
            let ok = command(program).arg("-version").stdout(Stdio::null()).status().is_ok_and(|s| s.success());
            if !ok {
                let name = program.file_name().map_or_else(|| program.display().to_string(), |n| n.to_string_lossy().into_owned());
                return Err(if cfg!(windows) {
                    format!("Could not run {name}. Keep ffmpeg.exe and ffprobe.exe next to the app (as in the download), or install FFmpeg and add it to PATH.")
                } else {
                    format!("Could not run `{}`. Install FFmpeg and make sure it is on your PATH.", program.display())
                });
            }
        }
        Ok(backend)
    }
}

impl MediaBackend for FfmpegBackend {
    fn probe(&self, path: &Path) -> Result<MediaInfo> {
        if let Some(info) = self.probes.lock().unwrap().get(path) {
            return Ok(info.clone());
        }
        let info = if is_image(path) { image_info(path)? } else { self.ffprobe(path)? };
        self.probes.lock().unwrap().insert(path.to_owned(), info.clone());
        Ok(info)
    }

    fn open_video(&self, path: &Path, start: f64, step: f64, max_w: u32, max_h: u32) -> Result<Box<dyn VideoReader>> {
        let info = self.probe(path)?;
        if !info.has_video {
            return Err(format!("{} has no video", path.display()));
        }
        let scale = (max_w as f64 / info.width as f64).min(max_h as f64 / info.height as f64).min(1.0);
        let width = ((info.width as f64 * scale).round() as u32).max(2);
        let height = ((info.height as f64 * scale).round() as u32).max(2);
        // Seeking starts at the first picture *after* the wanted time. So it
        // starts a little early, and `fps` picks the one on screen then.
        let early = start.clamp(0.0, 0.5);
        // Holding the final picture a little longer makes sure the `fps`
        // filter still emits a frame when less than one step of video is left.
        let filter = format!(
            "tpad=stop_mode=clone:stop_duration={:.6},setpts=PTS-{:.6}/TB,fps={:.6}:round=up:start_time=0,scale={width}:{height}",
            step * 2.0,
            early + picture_slack(step),
            1.0 / step,
        );
        let mut child = command(&self.ffmpeg)
            .args(["-v", "error", "-ss", &format!("{:.6}", start.max(0.0) - early), "-i"])
            .arg(path)
            .args(["-an", "-sn", "-dn", "-vf", &filter, "-f", "rawvideo", "-pix_fmt", "rgba", "pipe:1"])
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|e| format!("Could not start ffmpeg: {e}"))?;
        let stdout = BufReader::with_capacity(1 << 20, child.stdout.take().unwrap());
        Ok(Box::new(PipeVideo { child, stdout, width, height }))
    }

    fn picture_times(&self, path: &Path, from: f64, to: f64) -> Option<Vec<f64>> {
        let out = command(&self.ffprobe)
            .args(["-v", "error", "-select_streams", "v:0", "-show_entries", "format=start_time:packet=pts_time,flags", "-of", "compact"])
            .arg(path)
            .output()
            .ok()?;
        let text = String::from_utf8_lossy(&out.stdout);
        let number = |line: &str, key: &str| line.split('|').find_map(|p| p.strip_prefix(key)).and_then(|v| v.trim().parse::<f64>().ok());
        // Seeking counts from where the file starts.
        let zero = text.lines().find_map(|l| number(l, "start_time=")).unwrap_or(0.0);
        // Some are there only to decode others.
        let seen = |l: &&str| !l.split('|').any(|p| p.starts_with("flags=") && p.contains('D'));
        let times = text.lines().filter(|l| l.starts_with("packet")).filter(seen).filter_map(|l| number(l, "pts_time="));
        Some(seen_between(times.map(|t| t - zero).collect(), from, to))
    }

    fn open_audio(&self, path: &Path, start: f64) -> Result<Box<dyn AudioReader>> {
        let mut child = command(&self.ffmpeg)
            .args(["-v", "error", "-ss", &format!("{:.6}", start.max(0.0)), "-i"])
            .arg(path)
            .args(["-vn", "-sn", "-dn", "-f", "f32le", "-ac", &CHANNELS.to_string()])
            .args(["-ar", &SAMPLE_RATE.to_string(), "pipe:1"])
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|e| format!("Could not start ffmpeg: {e}"))?;
        let stdout = BufReader::with_capacity(1 << 16, child.stdout.take().unwrap());
        Ok(Box::new(PipeAudio { child, stdout, bytes: Vec::new() }))
    }

    fn thumbnail(&self, path: &Path, time: f64, max_w: u32, max_h: u32) -> Result<Frame> {
        let info = self.probe(path)?;
        if !info.has_video {
            return Err(format!("{} has no video", path.display()));
        }
        let scale = (max_w as f64 / info.width as f64).min(max_h as f64 / info.height as f64).min(1.0);
        let width = ((info.width as f64 * scale).round() as u32).max(2);
        let height = ((info.height as f64 * scale).round() as u32).max(2);
        // Without accurate seeking ffmpeg starts at the key frame before
        // `time`, so only one frame needs decoding.
        let out = command(&self.ffmpeg)
            .args(["-v", "error", "-noaccurate_seek", "-ss", &format!("{:.3}", time.max(0.0)), "-i"])
            .arg(path)
            .args(["-frames:v", "1", "-an", "-sn", "-dn", "-vf", &format!("scale={width}:{height}")])
            .args(["-f", "rawvideo", "-pix_fmt", "rgba", "pipe:1"])
            .stdout(Stdio::piped())
            .output()
            .map_err(|e| format!("Could not start ffmpeg: {e}"))?;
        let len = width as usize * height as usize * 4;
        if out.stdout.len() >= len {
            let mut data = out.stdout;
            data.truncate(len);
            return Ok(Frame { width, height, data });
        }
        // Past the last key frame, for example: decode the exact frame.
        self.open_video(path, time, 1.0, max_w, max_h)?.next_frame().ok_or_else(|| format!("{}: no picture", path.display()))
    }

    fn create_encoder(&self, p: &EncodeParams) -> Result<Box<dyn VideoEncoder>> {
        let mut c = command(&self.ffmpeg);
        c.args(["-y", "-v", "error", "-f", "rawvideo", "-pix_fmt", "rgba"])
            .args(["-s", &format!("{}x{}", p.width, p.height), "-r", &p.fps.to_string(), "-i", "pipe:0"]);
        if let Some(pcm) = p.audio_pcm {
            c.args(["-f", "f32le", "-ar", &SAMPLE_RATE.to_string(), "-ac", &CHANNELS.to_string(), "-i"])
                .arg(pcm)
                .args(["-map", "0:v", "-map", "1:a", "-c:a", "aac", "-b:a", "192k", "-shortest"]);
        }
        c.args(["-vf", "scale=out_color_matrix=bt709:out_range=tv,format=yuv420p"])
            .args(["-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709"])
            .args(["-c:v", "libx264", "-preset", "veryfast", "-crf", &p.quality.crf().to_string(), "-profile:v", "high"])
            .args(["-movflags", "+faststart"])
            .arg(p.output)
            .stdin(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = c.spawn().map_err(|e| format!("Could not start ffmpeg: {e}"))?;
        let stdin = child.stdin.take();
        Ok(Box::new(PipeEncoder { child, stdin, len: p.width as usize * p.height as usize * 4 }))
    }

    fn encode_audio(&self, pcm: &Path, output: &Path) -> Result<()> {
        let out = command(&self.ffmpeg)
            .args(["-y", "-v", "error", "-f", "f32le", "-ar", &SAMPLE_RATE.to_string(), "-ac", &CHANNELS.to_string(), "-i"])
            .arg(pcm)
            .args(["-c:a", "aac", "-b:a", &editor_core::export::AUDIO_BITRATE.to_string(), "-movflags", "+faststart"])
            .arg(output)
            .stderr(Stdio::piped())
            .output()
            .map_err(|e| format!("Could not start ffmpeg: {e}"))?;
        if out.status.success() {
            Ok(())
        } else {
            let message = String::from_utf8_lossy(&out.stderr);
            Err(format!("Encoding failed: {}", message.trim().lines().last().unwrap_or("ffmpeg exited")))
        }
    }
}

impl FfmpegBackend {
    fn ffprobe(&self, path: &Path) -> Result<MediaInfo> {
        let out = command(&self.ffprobe)
            .args(["-v", "error", "-print_format", "json", "-show_format", "-show_streams"])
            .arg(path)
            .output()
            .map_err(|e| format!("Could not start ffprobe: {e}"))?;
        let unreadable = || format!("{} is not a readable media file", path.display());
        if !out.status.success() {
            return Err(unreadable());
        }
        let json: serde_json::Value = serde_json::from_slice(&out.stdout).map_err(|_| unreadable())?;
        let number = |v: &serde_json::Value| v.as_f64().or_else(|| v.as_str()?.parse().ok());
        let mut info = MediaInfo {
            duration: number(&json["format"]["duration"]).unwrap_or(0.0),
            width: 0,
            height: 0,
            has_video: false,
            has_audio: false,
        };
        for s in json["streams"].as_array().map(Vec::as_slice).unwrap_or_default() {
            match s["codec_type"].as_str() {
                Some("audio") => info.has_audio = true,
                // Cover art in music files is not a video track.
                Some("video") if !info.has_video && s["disposition"]["attached_pic"] != 1 => {
                    let (w, h) = (s["width"].as_u64().unwrap_or(0) as u32, s["height"].as_u64().unwrap_or(0) as u32);
                    if w == 0 || h == 0 {
                        continue;
                    }
                    let rotation = s["side_data_list"]
                        .as_array()
                        .and_then(|l| l.iter().find_map(|d| number(&d["rotation"])))
                        .or_else(|| number(&s["tags"]["rotate"]))
                        .unwrap_or(0.0);
                    let sideways = (rotation.abs().round() as i64) % 180 == 90;
                    (info.width, info.height) = if sideways { (h, w) } else { (w, h) };
                    info.has_video = true;
                }
                _ => {}
            }
        }
        if !info.has_video && !info.has_audio {
            return Err(unreadable());
        }
        Ok(info)
    }
}

struct PipeVideo {
    child: Child,
    stdout: BufReader<ChildStdout>,
    width: u32,
    height: u32,
}

impl VideoReader for PipeVideo {
    fn next_frame(&mut self) -> Option<Frame> {
        let mut data = vec![0u8; self.width as usize * self.height as usize * 4];
        self.stdout.read_exact(&mut data).ok()?;
        Some(Frame { width: self.width, height: self.height, data })
    }

    fn skip(&mut self, n: usize) {
        let bytes = self.width as u64 * self.height as u64 * 4 * n as u64;
        let _ = std::io::copy(&mut self.stdout.by_ref().take(bytes), &mut std::io::sink());
    }
}

impl Drop for PipeVideo {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct PipeAudio {
    child: Child,
    stdout: BufReader<ChildStdout>,
    bytes: Vec<u8>,
}

impl AudioReader for PipeAudio {
    fn read(&mut self, out: &mut [f32]) -> usize {
        self.bytes.resize(out.len() * 4, 0);
        // Fill as much as possible so a short read only happens at the end.
        let mut got = 0;
        while got < self.bytes.len() {
            match self.stdout.read(&mut self.bytes[got..]) {
                Ok(0) | Err(_) => break,
                Ok(n) => got += n,
            }
        }
        let samples = got / 4;
        for (o, b) in out.iter_mut().zip(self.bytes.chunks_exact(4)).take(samples) {
            *o = f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
        }
        samples
    }
}

impl Drop for PipeAudio {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct PipeEncoder {
    child: Child,
    stdin: Option<ChildStdin>,
    len: usize,
}

impl PipeEncoder {
    /// Waits for ffmpeg and turns a failure into its error output.
    fn close(&mut self) -> Result<()> {
        self.stdin = None;
        let mut message = String::new();
        if let Some(mut stderr) = self.child.stderr.take() {
            let _ = stderr.read_to_string(&mut message);
        }
        match self.child.wait() {
            Ok(status) if status.success() => Ok(()),
            _ => Err(format!("Encoding failed: {}", message.trim().lines().last().unwrap_or("ffmpeg exited"))),
        }
    }
}

impl VideoEncoder for PipeEncoder {
    fn write_frame(&mut self, frame: &Frame) -> Result<()> {
        if frame.data.len() != self.len {
            return Err("Frame size does not match the encoder".into());
        }
        let written = self.stdin.as_mut().map(|s| s.write_all(&frame.data));
        match written {
            Some(Ok(())) => Ok(()),
            // A broken pipe means ffmpeg died; report why.
            _ => self.close().and(Err("Encoding failed".into())),
        }
    }

    fn finish(mut self: Box<Self>) -> Result<()> {
        self.close()
    }
}

impl Drop for PipeEncoder {
    fn drop(&mut self) {
        if self.stdin.is_some() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_ffmpeg_next_to_the_app_first() {
        let dir = std::env::temp_dir().join(format!("locate-{}", std::process::id()));
        let file = |name: &str| format!("{name}{}", std::env::consts::EXE_SUFFIX);
        std::fs::create_dir_all(dir.join("ffmpeg").join("bin")).unwrap();
        // Nothing bundled: run it from PATH.
        assert_eq!(locate("EDITOR_TEST_UNSET_VAR", "ffprobe", Some(&dir)), PathBuf::from("ffprobe"));
        assert_eq!(locate("EDITOR_TEST_UNSET_VAR", "ffprobe", None), PathBuf::from("ffprobe"));
        // In an ffmpeg/bin folder beside the app.
        std::fs::write(dir.join("ffmpeg").join("bin").join(file("ffprobe")), b"").unwrap();
        assert_eq!(locate("EDITOR_TEST_UNSET_VAR", "ffprobe", Some(&dir)), dir.join("ffmpeg").join("bin").join(file("ffprobe")));
        // Right next to the app wins.
        std::fs::write(dir.join(file("ffprobe")), b"").unwrap();
        assert_eq!(locate("EDITOR_TEST_UNSET_VAR", "ffprobe", Some(&dir)), dir.join(file("ffprobe")));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
