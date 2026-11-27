# Video Editor

A small, touch-first video editor written entirely in Rust. Android first; the
same code also runs as a desktop window.

It is deliberately much simpler than a full editor: one video track, text on
top, music underneath.

## What it does

- **Project format** chosen up front and changeable later:
  - orientation **9:16** or **16:9**
  - resolution **1K** (1080p), **2K** (1440p) or **4K** (2160p)
- **Media picker**: a gallery grid ("Recent" gathers videos and photos from
  the usual folders, newest first; or browse folders), filter by videos /
  photos, video lengths on the thumbnails. Tap to select several: each gets a
  numbered tick in the order it will be added, and a place in a tray at the
  bottom where it can be removed again; "Add (n)" adds them all.
- **Clips**: add videos and photos, trim (drag the clip edges), split at the
  playhead, copy and paste, duplicate, delete, change speed (0.25x to 4x)
- **Layers**: any clip can sit in the main track or on a layer above it, and
  there can be any number of layers (picture in picture, logos, stickers,
  split screens). Each layer covers the ones below it; a clip dropped where
  its layer is taken gets a new layer just above. "To layer" / "To main
  track", "Layer up" / "Layer down", or (on a computer) drag clips between
  the rows. The picker adds into the main track or onto a new layer.
- **Desktop timeline** (landscape windows): time runs from the left edge and
  the playhead moves across it, with named rows for texts, layers, the main
  track and sounds. Click to select, drag to move (also between rows), drag
  edges to trim; click or drag the ruler to move the playhead; the wheel
  scrolls, Ctrl + wheel zooms, "Fit to view" shows everything, and a right
  click opens the item's menu. Drag the timeline's top edge to resize it.
- **Phone timeline**: the playhead stays in the middle and the clips scroll
  under it. Press and hold any clip to pick it up and drag it to a new place
  (clips shrink to tiles while you do, and the timeline scrolls when you drag
  to an end); layers, text and sounds can be held and dragged to a new time.
  A flick keeps the timeline gliding.
- **Magnet** (transport bar): moved and trimmed edges snap to the playhead,
  the cuts between clips and the ends of other items, with a guide line.
  Turn it off to place things exactly where you drop them.
- **Lanes**: overlapping texts and sounds get rows of their own, so nothing
  hides behind anything else; the rows scroll when there are many
- **Fit per clip** when the clip's shape differs from the project's:
  fit (black bars), fill (crop) or blurred background
- **Position by hand**: select a picture on the preview, then drag it to
  move it, drag a corner to resize it, drag the knob under it to turn it, or
  pinch / twist (snaps to centre, upright, original size and flush with the
  frame's edges); mirror and reset; drag a selected text's corner (or pinch)
  to resize it
- **Visible frame**: the frame has a clear border on a grey backdrop. When a
  clip that filled the frame is moved or shrunk so black edges would show,
  they are striped while you drag and a "Black edges · Fill" button puts the
  picture back to cover the frame
- **Opacity and background removal** (colour key) for clips on layers:
  green, blue, white, black or a colour picked from the picture, with
  adjustable strength. Transparent PNG logos keep their transparency.
- **Grid and coordinates**: thirds grid with percentages, live X / Y in
  output pixels, size and angle while positioning; items snap to the grid
  lines, and a 3 × 3 alignment pad puts a text or layer in any corner, edge or
  the centre with one tap
- **Colour grading** per clip: brightness, contrast, saturation, warmth, tint,
  highlights, shadows
- **Filters**: mono, sepia, warm, cool, vivid, faded
- **Transitions** between clips: fade, dip to black, slide, wipe. Tap the
  square on the cut between two clips; "Apply to all" sets every cut
- **Text**: type, drag it on the preview, size, colour, background box, timing
- **Audio**: clip volume / mute, background music with volume, fades, split.
  The preview plays the sound, in step with the picture
- **Undo / redo**, projects saved automatically
- **Export**: MP4, H.264 + AAC, 30 fps. On Android the video goes straight
  into the phone's gallery (the camera roll, or an album of the app's own),
  with Open and Share buttons when it is done

| Setting | 16:9 | 9:16 |
| --- | --- | --- |
| 1K | 1920 × 1080 | 1080 × 1920 |
| 2K | 2560 × 1440 | 1440 × 2560 |
| 4K | 3840 × 2160 | 2160 × 3840 |

## Layout

| Crate | Purpose |
| --- | --- |
| `crates/core` | The engine: project model and timeline edits, CPU compositor, audio mixer, export driver. No platform code. The preview and the export use the same compositor. |
| `crates/media` | Decoding / encoding behind the engine's `MediaBackend` trait: the `ffmpeg` command line tool on desktop, MediaCodec / MediaExtractor / MediaMuxer (NDK) on Android. |
| `crates/app` | The UI (egui / eframe). `android_main` for the APK, `run_desktop` for the desktop binary. |

## Windows

Download `video-editor-windows.zip` from the latest build on the releases
page, extract it and run `Video Editor.exe`. FFmpeg is included, so there is
nothing else to install. The app is not signed: if Windows says it protected
your PC, choose *More info* → *Run anyway*.

CI builds the zip on every push (tests run on Windows too) and adds it to the
same release as the APK.

## Run on desktop

Needs Rust and [FFmpeg](https://ffmpeg.org). `ffmpeg` and `ffprobe` are taken
from `EDITOR_FFMPEG` / `EDITOR_FFPROBE` if set, then from the app's own folder
(or an `ffmpeg` / `ffmpeg/bin` folder beside it, which is how the Windows zip
ships them), then from `PATH`.

```sh
cargo run --release -p editor-app
```

The window opens maximised. In a landscape window the timeline runs along the
bottom, the preview sits in the middle and the tools and their settings are
in a panel on the right; a narrow window gets the phone layout. Drop videos,
photos and music from the file manager onto the window to add them (or onto
the start screen to begin a new video with them).

Keyboard: Space plays / pauses; Ctrl+C, Ctrl+X, Ctrl+V copy, cut and paste
the selected item (pasted at the playhead); Ctrl+D duplicates it; Ctrl+B (or
S) splits at the playhead; Delete / Backspace removes; Ctrl+Z and Ctrl+Shift+Z
(or Ctrl+Y) undo / redo; Left / Right step one frame (with Shift, a second),
Up / Down jump between cuts, Home / End go to the start / end. Ctrl + wheel
zooms the timeline, the mouse wheel scrolls it.

On Windows the window is drawn with Direct3D 12 / Vulkan (wgpu) and falls back
to OpenGL by itself when those are missing; `EDITOR_RENDERER=glow` or `=wgpu`
picks one. Building on Windows needs the MSVC toolchain; the build embeds the
app icon (`crates/app/assets/logo.ico`).

The engine can also be used without the UI:

```sh
cargo run --release -p editor-media --example make_project -- \
    demo.json --portrait --1k --export out.mp4 clip1.mp4 photo.jpg music.mp3
```

## Build the Android app

Needs the Android SDK (platform 34, build-tools) and NDK, plus:

```sh
rustup target add aarch64-linux-android
cargo install cargo-apk

export ANDROID_HOME=/path/to/android-sdk
export ANDROID_NDK_ROOT=$ANDROID_HOME/ndk/<version>
# release builds must be signed; any keystore works for testing
export CARGO_APK_RELEASE_KEYSTORE=/path/to/your.keystore
export CARGO_APK_RELEASE_KEYSTORE_PASSWORD=...

cd crates/app
cargo apk build --release --lib      # -> target/release/apk/video-editor.apk
cargo apk run --release --lib        # build, install and start on a connected phone
```

Requires Android 9 (API 28) or newer, arm64. Exports are added to the
gallery through MediaStore: `DCIM/Camera` (the camera roll) by default, or
`Movies/Video Editor`, chosen in the export dialog. CI builds the APK on every
push (see the workflow's artifacts).

The app name (`APP_NAME` in `crates/app/src/lib.rs`) and the Android package id
(`com.example.videoeditor` in `crates/app/Cargo.toml`) are placeholders.

## Tests

```sh
cargo test --workspace --release
```

The media tests generate clips with FFmpeg, edit them through the engine and
export every resolution / orientation combination, then check the result.

## Known limits

- The preview's sound goes to the system's default output device; without
  one, the preview plays silently.
- Speed changes shift the pitch of the clip's sound.
- The Android media backend compiles and packages, but has not been run on a
  device yet. Expect device-specific codec issues to shake out there first
  (4K encoding in particular depends on the phone).
- On Android media is picked with the app's own gallery-style picker (it
  reads the shared folders directly), not the system photo picker.
- Background removal is colour based (green screen, plain backgrounds). It
  does not cut a person out of an arbitrary scene; that needs a
  segmentation model and is a possible next step.

## Font

Text overlays use DejaVu Sans Bold, bundled in `crates/core/assets` under its
own licence (`DejaVu-LICENSE.txt`).
