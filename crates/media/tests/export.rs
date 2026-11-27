//! End to end: generate media with ffmpeg, edit it, export, check the file.
#![cfg(not(target_os = "android"))]

use editor_core::export::{export, CANCELLED};
use editor_core::media::{EncodeParams, Frame};
use editor_core::*;
use editor_media::ffmpeg::FfmpegBackend;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

fn ffmpeg(args: &[&str], out: &Path) {
    let status = Command::new("ffmpeg").args(["-y", "-v", "error"]).args(args).arg(out).status().unwrap();
    assert!(status.success());
}

struct Media {
    dir: PathBuf,
    landscape: PathBuf,
    portrait: PathBuf,
    music: PathBuf,
    image: PathBuf,
    logo: PathBuf,
}

fn media(name: &str) -> Media {
    let dir = std::env::temp_dir().join(format!("editor-test-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let m = Media {
        landscape: dir.join("landscape.mp4"),
        portrait: dir.join("portrait.mp4"),
        music: dir.join("music.wav"),
        image: dir.join("still.png"),
        logo: dir.join("logo.png"),
        dir,
    };
    let av = ["-f", "lavfi", "-i", "sine=frequency=440:duration=3", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-shortest"];
    ffmpeg(&[&["-f", "lavfi", "-i", "testsrc2=size=640x360:rate=25:duration=3"], &av[..]].concat(), &m.landscape);
    // A phone style portrait video: landscape pixels plus a rotation flag.
    ffmpeg(&["-f", "lavfi", "-i", "color=c=red:size=640x360:rate=30:duration=2", "-pix_fmt", "yuv420p"], &dir_tmp(&m.dir));
    ffmpeg(&["-display_rotation", "90", "-i", dir_tmp(&m.dir).to_str().unwrap(), "-c", "copy"], &m.portrait);
    ffmpeg(&["-f", "lavfi", "-i", "sine=frequency=220:duration=10"], &m.music);
    ffmpeg(&["-f", "lavfi", "-i", "color=c=blue:size=400x400", "-frames:v", "1"], &m.image);
    // Pure green with a white square in the middle.
    ffmpeg(&["-f", "lavfi", "-i", "color=c=0x00ff00:size=200x200", "-vf", "drawbox=x=50:y=50:w=100:h=100:color=white:t=fill", "-frames:v", "1"], &m.logo);
    m
}

fn dir_tmp(dir: &Path) -> PathBuf {
    dir.join("tmp.mp4")
}

#[test]
fn probe_reports_display_size() {
    let m = media("probe");
    let b = FfmpegBackend::new().unwrap();
    let l = b.probe(&m.landscape).unwrap();
    assert_eq!((l.width, l.height, l.has_video, l.has_audio), (640, 360, true, true));
    assert!((l.duration - 3.0).abs() < 0.2);
    let p = b.probe(&m.portrait).unwrap();
    assert_eq!((p.width, p.height, p.has_audio), (360, 640, false));
    let a = b.probe(&m.music).unwrap();
    assert!(!a.has_video && a.has_audio);
    let i = b.probe(&m.image).unwrap();
    assert_eq!((i.width, i.height), (400, 400));
    assert!(b.probe(&m.dir.join("missing.mp4")).is_err());
    std::fs::remove_dir_all(&m.dir).unwrap();
}

#[test]
fn decode_steps_and_scales() {
    let m = media("decode");
    let b = FfmpegBackend::new().unwrap();
    // 1 fps for 3 seconds of video: 3 frames, scaled to fit 320x320.
    let mut r = b.open_video(&m.landscape, 0.0, 1.0, 320, 320).unwrap();
    let mut n = 0;
    while let Some(f) = r.next_frame() {
        assert_eq!((f.width, f.height), (320, 180));
        n += 1;
    }
    assert!((3..=5).contains(&n), "{n}");
    // Seeking to just before the end still gives a picture.
    assert!(b.open_video(&m.landscape, 2.95, 1.0, 320, 320).unwrap().next_frame().is_some());
    // Rotated video comes out upright and red.
    let f = b.open_video(&m.portrait, 0.5, 1.0 / 30.0, 4000, 4000).unwrap().next_frame().unwrap();
    assert_eq!((f.width, f.height), (360, 640));
    let px = f.pixel(180, 320);
    assert!(px[0] > 200 && px[1] < 40 && px[2] < 40, "{px:?}");
    // One second of audio is 48000 stereo frames.
    let mut a = b.open_audio(&m.landscape, 2.0).unwrap();
    let mut buf = vec![0f32; 4096];
    let mut total = 0;
    let mut peak = 0f32;
    loop {
        let n = a.read(&mut buf);
        if n == 0 {
            break;
        }
        peak = buf[..n].iter().fold(peak, |p, s| p.max(s.abs()));
        total += n;
    }
    assert!((total as i64 - 96_000).abs() < 6_000, "{total}");
    assert!(peak > 0.05);
    std::fs::remove_dir_all(&m.dir).unwrap();
}

fn edited_project(m: &Media, backend: &FfmpegBackend, resolution: Resolution, orientation: Orientation) -> Project {
    let mut p = Project::new("test", Settings::new(resolution, orientation));
    let a = p.add_clip(m.landscape.clone(), ClipKind::Video, &backend.probe(&m.landscape).unwrap(), None);
    let b = p.add_clip(m.portrait.clone(), ClipKind::Video, &backend.probe(&m.portrait).unwrap(), None);
    let c = p.add_clip(m.image.clone(), ClipKind::Image, &backend.probe(&m.image).unwrap(), None);
    p.trim_clip(a, 0.5, 2.5); // 2 s
    p.set_speed(a, 2.0); // 1 s
    p.clip_mut(a).unwrap().fit = Fit::Blur;
    p.clip_mut(a).unwrap().filter = Filter::Vivid;
    p.trim_clip(b, 0.0, 1.5);
    p.clip_mut(b).unwrap().transition = Transition { kind: TransitionKind::CrossFade, duration: 0.5 };
    p.trim_clip(c, 0.0, 1.0);
    p.clip_mut(c).unwrap().fit = Fit::Fill;
    p.clip_mut(c).unwrap().transition = Transition { kind: TransitionKind::Slide, duration: 0.4 };
    let t = p.add_text("Hello\nworld", 0.2);
    p.text_mut(t).unwrap().background = true;
    p.text_mut(t).unwrap().y = 0.85;
    // A logo layer on a green background, keyed out, plus a video layer.
    let logo = p.add_overlay(m.logo.clone(), ClipKind::Image, &backend.probe(&m.logo).unwrap(), 0.0);
    p.overlay_mut(logo).unwrap().clip.end = 2.6;
    p.any_clip_mut(logo).unwrap().key = Some(ChromaKey { color: [0, 255, 0], tolerance: 0.25 });
    let pip = p.add_overlay(m.landscape.clone(), ClipKind::Video, &backend.probe(&m.landscape).unwrap(), 0.5);
    p.trim_clip(pip, 0.0, 1.0);
    p.any_clip_mut(pip).unwrap().xform = Transform { x: 0.3, y: 0.3, scale: 0.2, ..Default::default() };
    let music = p.add_audio(m.music.clone(), 10.0, 0.0);
    p.audio_mut(music).unwrap().fade_out = 0.5;
    // 1.0 + 1.5 - 0.5 + 1.0 - 0.4
    assert!((p.duration() - 2.6).abs() < 1e-9);
    p
}

#[test]
fn exports_every_resolution_and_orientation() {
    let m = media("export");
    let backend = FfmpegBackend::new().unwrap();
    let shared: Arc<dyn MediaBackend> = Arc::new(FfmpegBackend::new().unwrap());
    let cases = [
        (Resolution::K1, Orientation::Portrait, (1080, 1920)),
        (Resolution::K1, Orientation::Landscape, (1920, 1080)),
        (Resolution::K2, Orientation::Portrait, (1440, 2560)),
        (Resolution::K2, Orientation::Landscape, (2560, 1440)),
        (Resolution::K4, Orientation::Portrait, (2160, 3840)),
        (Resolution::K4, Orientation::Landscape, (3840, 2160)),
    ];
    for (resolution, orientation, size) in cases {
        let project = edited_project(&m, &backend, resolution, orientation);
        let out = m.dir.join(format!("out-{}-{}.mp4", size.0, size.1));
        let last = std::sync::Mutex::new(0f32);
        export(&project, &shared, &out, &m.dir, &|p| *last.lock().unwrap() = p, &AtomicBool::new(false)).unwrap();
        assert_eq!(*last.lock().unwrap(), 1.0);

        let info = FfmpegBackend::new().unwrap().probe(&out).unwrap();
        assert_eq!((info.width, info.height), size);
        assert!(info.has_video && info.has_audio);
        assert!((info.duration - 2.6).abs() < 0.15, "duration {}", info.duration);

        // Codec, frame rate and pixel format of the result.
        let probe = Command::new("ffprobe")
            .args(["-v", "error", "-show_entries", "stream=codec_name,r_frame_rate,pix_fmt", "-of", "csv=p=0"])
            .arg(&out)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&probe.stdout);
        assert!(text.contains("h264,yuv420p,30/1"), "{text}");
        assert!(text.contains("aac"), "{text}");

        // The last second is the blue image filling the frame, with the
        // logo's white square in the middle and no green around it.
        let f = shared.open_video(&out, 2.3, 1.0, 8000, 8000).unwrap().next_frame().unwrap();
        let px = f.pixel(size.0 / 2, size.1 / 8);
        assert!(px[2] > 200 && px[0] < 40, "{px:?}");
        let mid = f.pixel(size.0 / 2, size.1 / 2);
        assert!(mid.iter().take(3).all(|c| *c > 220), "logo centre {mid:?}");
        let short = size.0.min(size.1);
        let edge = f.pixel(size.0 / 2, size.1 / 2 - short * 3 / 16);
        assert!(edge[1] < 100 && edge[2] > 180, "keyed edge {edge:?}");
    }
    std::fs::remove_dir_all(&m.dir).unwrap();
}

#[test]
fn cancel_removes_partial_file() {
    let m = media("cancel");
    let backend = FfmpegBackend::new().unwrap();
    let shared: Arc<dyn MediaBackend> = Arc::new(FfmpegBackend::new().unwrap());
    let project = edited_project(&m, &backend, Resolution::K1, Orientation::Portrait);
    let out = m.dir.join("cancelled.mp4");
    let cancel = AtomicBool::new(false);
    let result = export(&project, &shared, &out, &m.dir, &|p| cancel.store(p > 0.3, std::sync::atomic::Ordering::Relaxed), &cancel);
    assert_eq!(result.unwrap_err(), CANCELLED);
    assert!(!out.exists());
    std::fs::remove_dir_all(&m.dir).unwrap();
}

#[test]
fn encoder_reports_ffmpeg_errors() {
    let b = FfmpegBackend::new().unwrap();
    let out = Path::new("/nonexistent-dir/out.mp4");
    let mut enc = b.create_encoder(&EncodeParams { output: out, width: 64, height: 64, fps: 30, audio_pcm: None }).unwrap();
    let frame = Frame::new(64, 64);
    let mut result = Ok(());
    for _ in 0..200 {
        result = enc.write_frame(&frame);
        if result.is_err() {
            break;
        }
    }
    let err = result.and_then(|_| enc.finish()).unwrap_err();
    assert!(err.contains("Encoding failed"), "{err}");
}
