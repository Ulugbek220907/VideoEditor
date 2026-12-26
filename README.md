# Video Editor

A small, touch-first video editor written entirely in Rust. Android first; the
same code also runs as a desktop window.

It is deliberately much simpler than a full editor: a main video track,
layers, text and shapes on top, sounds underneath. Phones and computers run
the same code and get the same features; the layout adapts (a phone layout
for tall windows, a desktop layout with menus, a media library and an
inspector for wide ones).

## What it does

- **Project format** chosen up front and changeable later:
  - shape **9:16**, **16:9**, **1:1**, **4:5** or **3:4** and more; on phones a
    new video takes the shape of the first clip put in
  - resolution **1080p**, **2K** (1440p) or **4K** (2160p)
- **Media picker**: on Android the system's own photo picker, so the app needs
  no access to the gallery. On computers a gallery grid ("Recent" gathers videos and photos from
  the usual folders, newest first; or browse folders), filter by videos /
  photos, video lengths on the thumbnails. Tap to select several: each gets a
  numbered tick in the order it will be added, and a place in a tray at the
  bottom where it can be removed again; "Add (n)" adds them all.
- **Clips**: add videos and photos, trim (drag the clip edges), split at the
  playhead, copy and paste, duplicate, delete, change speed (0.1x to 10x)
- **Animated GIFs** play, start again for as long as you like, and stay
  see-through where they are
- **Layers**: any clip can sit in the main track or on a layer above it, and
  there can be any number of layers (picture in picture, logos, stickers,
  split screens). Each layer covers the ones below it; a clip dropped where
  its layer is taken gets a new layer just above. "To layer" / "To main
  track", "Layer up" / "Layer down", or (on a computer) drag clips between
  the rows. The picker adds into the main track or onto a new layer. A layer
  covers what is under it or blends with it in ten ways (screen, multiply,
  soft light…), shown as small pictures of the two
- **Desktop layout** (landscape windows): a start screen with the projects
  as a grid of thumbnails (search, rename, duplicate, delete), and in the
  editor a menu bar (File, Edit, Insert, View, Help), a media library on the
  left (media, audio, text, captions, shapes, filters and effects tabs; drag anything from it
  onto the timeline), and an inspector on the right with the
  selected item's actions and settings as tabs. The timeline grows to show
  all its rows (keeping room for the picture) until you drag its top edge
- **Desktop timeline**: time runs from the left edge and
  the playhead moves across it, with named rows for texts, layers, the main
  track and sounds. Click to select, drag to move (also between rows), drag
  edges to trim; click or drag the ruler to move the playhead; the wheel
  scrolls, Ctrl + wheel zooms, "Fit to view" shows everything, and a right
  click opens the item's menu. Drag the timeline's top edge to resize it.
- **Phone layout**: everything in reach of one thumb. The picture on top, the
  timeline under it, and one row of tools at the bottom that changes with what
  is selected; a tool's settings take the place of the tools. Trim start / end
  to the playhead, freeze, replace, copy to a layer. Back closes the innermost
  open thing first. In full screen a wide video turns the phone sideways
- **Tablets and unfolded phones** use the same layout, held any way: projects
  as a grid, and settings beside the picture when there is room for both
- **One set of layout rules** (`widgets::gap`, `widgets::FINGER`): spaces of 4,
  8, 12, 16, 24 or 32 points, 16 from the edge on phones and 24 on tablets,
  and nothing to tap smaller than 48 points. A test checks the last one on
  every screen
- **Phone timeline**, made for one thumb: the playhead stays in the middle and
  a swipe only ever goes along the video. Press and hold picks something up:
  a clip to put it elsewhere (clips shrink to tiles meanwhile), a layer, text
  or sound to move it in time or onto another row. Handles trim, and the
  picture shows the cut. The row under it has the whole video in small, to go
  anywhere at once, and buttons to look closer, see more, and split. Arrows
  reach the ends of long items, the bar above gives the timeline more room,
  and one switch silences all clips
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
- **People without a green screen**: found in every picture on the device, and
  what is behind them removed, blurred, made one colour or black and white,
  with a line around them if wanted. Texts, stickers and shapes can go behind
  the people too
- **Split screens** in nine patterns (rows, columns, one in the corner, up to
  four pictures): tap one, fill the empty places, drag a picture in its place
  to choose the part that shows, pinch to bring it closer, set the gap
- **Arrange**: all clips of the main track as pictures on one page: choose
  several, move them together by holding and dragging, duplicate, delete or
  shuffle them, and set how long photos stay
- **Grid and coordinates**: thirds grid with percentages, live X / Y in
  output pixels, size and angle while positioning; items snap to the grid
  lines, and a 3 × 3 alignment pad puts a text or layer in any corner, edge or
  the centre with one tap
- **Stabilising**: the app measures how the camera trembled and moves every
  picture back onto a smooth way, as strong as you like and without edges
  showing
- **Colour grading** per clip: brightness, contrast, saturation, warmth, tint,
  highlights, shadows, sharpness, matte, vignette and grain; or all of it in one
  tap with *Auto*, for one clip or for every clip as it needs it
- **Single colours**: hue, saturation and lightness of eight colours on their
  own, for a deeper sky or greener grass with the skin left as it is
- **Compare**: hold the button on the colour pages to see the picture without
- **Safe zones**: shows on upright videos about what the buttons of TikTok,
  Reels and Shorts will cover
- **Filters**: 21 looks in four groups, shown as live previews of the clip:
  *Basic* (mono, sepia, warm, cool, vivid, faded), *Film* (film, vintage,
  retro, matte, bleach), *Cinema* (cinematic, moody, dramatic, noir) and
  *Mood* (golden, summer, pastel, arctic, sunset, neon). A strength slider
  blends each one in, and "Apply to all clips" copies it everywhere
- **Filters on the timeline**: drag a filter from the library onto a clip
  to give that clip the filter, or onto empty timeline (or press *Filter*)
  for a filter item on a "Filters" row of its own. Like an adjustment layer
  it colours everything under it (the main track and the layers, not the
  texts and shapes) for its stretch of time; move it, drag its ends, split,
  copy or delete it like any other item, and set its filter, strength and
  colour adjustments
- **My looks**: save the current filter, its strength and the colour
  adjustments under a name, then put that look on any clip with one tap
  (long press or right click one to delete it). Looks are kept between
  projects
- **Shapes**: rectangle, rounded box, circle, triangle, star, heart, arrow
  and line, filled or as an outline, with colour, size, rotation, opacity and
  timing. Drag, resize and turn them on the preview like texts; they sit on
  the timeline with the texts
- **Masks**: show a clip only inside a circle, box, rounded box, heart, star,
  one side of a line (split screens) or a band, with soft edges and invert.
  Drag the mask on the preview to place it
- **Crop** by hand or to a shape, and **freeze** the picture under the playhead
- **Effects**: 38 of them on rows of their own on the timeline (glitch, VHS,
  old TV, shake, pulse, flash, glow, light leak, blur, miniature, mosaic, old
  film, sketch, comic, mirror, kaleidoscope, snow, rain, confetti and more),
  picked from moving previews, with their amount and speed. One switch lets an
  effect hit on every beat of the music. Flashing light stays under three
  times a second, whatever is set
- **Speed**: 0.1x to 10x, or a **speed curve** (Montage, Hero, Bullet, Jump,
  Flash in / out, or your own points on a graph). The sound keeps its pitch
  unless you switch that off
- **Reverse**: plays a clip backwards, with its sound
- **Beats**: finds the beat of the music and marks it on the timeline; clips
  snap to the marks, and one button moves every cut onto the beat. Beats can
  also be tapped in by hand while the music plays
- **Keyframes** for clips, layers, texts, stickers and shapes: tap the diamond
  next to Play, move the playhead, then drag, resize, turn or fade. It moves
  by itself in between: smoothly, evenly or in jumps
- **Follow**: put a box around something that moves, and a text, sticker, shape or
  layer goes along with it. In a clip the picture itself follows: a person is
  found by the app and kept in the middle, which turns a wide video into an
  upright one without cutting anybody off
- **Animations** for clips, texts, shapes and stickers coming in and going out
- **Stickers and emoji**, resized, turned and animated like texts
- **The same look everywhere**: a button on every page gives its setting to all
  clips, texts or sounds; *Copy* and *Paste look* carry a clip's or text's
  settings over to another one
- **Transitions** between clips. Tap the
  square on the cut between two clips; "Apply to all" sets every cut
- **Text**: 22 ready-made styles, ten fonts and your own (.ttf / .otf), colour
  or a blend of two, outline, shadow, depth, glow, background box, bending into
  an arch or a circle, spacing, and words that light up one after another.
  Written correctly in every script: Arabic and Hebrew from right to left,
  Hindi, Thai and others with their joined letters, Chinese and Japanese broken
  into lines where they should be
- **Auto edit**: photos and clips become a finished video in one tap, cut to
  the beat of the music, in one of four styles
- **Read aloud**: a text, or all the captions, spoken by a voice that is on the
  device, each line in its time and never over the next one
- **Captions from speech**: the app listens to the video and writes down what is
  said, in 99 languages or translated into English, each word timed. All of it
  happens on the device, without internet
- **Captions**: a page with every line said in the video, to correct, write,
  split, join and time; one look for all of them; subtitle files (.srt, .vtt) open and
  save, so captions made elsewhere can be used here and the other way round
- **Projects as files**: a project with all its videos, sounds and fonts in one
  file, to keep it safe or go on with it on another phone or computer
- **Cut out pauses**: finds the moments in which nobody speaks, shows them on
  the timeline and takes them out in one go. Captions, texts and layers stay
  with their pictures, music goes on through the cuts
- **Voice-over**: record your voice while the video plays, lined up with the
  picture. The video's sound can be heard meanwhile (use earphones)
- **Audio**: clip volume / mute, split, speed (0.1x to 10x). Sounds keep the
  rows you put them on: drag one in time or onto another sound row (on a
  computer), or below the last row for a new one; a sound dropped where its
  row is taken gets a new row just below. The preview plays the sound, in
  step with the picture
  - **Extract audio** from a video clip: its sound becomes a sound item of
    its own (and the clip goes quiet), to move, cut or treat separately
  - **Waveforms** on the timeline and behind the volume curve
  - **Volume curve**: tap the graph to add points, drag them to shape the
    loudness over time, double tap to remove; fade in, fade out and "dip in
    the middle" (for voice overs) presets; normalize
  - **Sound effects**: a 5-band equaliser you drag on a frequency graph
    (presets: bass boost, clear voice, bright, warm, lo-fi), voice effects
    (telephone, radio, megaphone, underwater, robot), echo and reverb. All of
    it is heard in the preview and in the export
  - **Remove noise**: takes hiss, wind and traffic out from behind a voice
  - **Quieter while someone speaks**: music makes room for the voices in the
    video and comes back after them
  - **Sounds**: 49 sound effects (whooshes, pops, drums, rain, applause…)
    made by the app itself, so they need no internet, licence or credits. Tap
    one to hear it, + adds it
- **Nine languages**: English, German, Spanish, French, Indonesian, Portuguese,
  Turkish, Uzbek and Russian, chosen by the device or in the app. The words are
  in `crates/app/assets/languages`, and a test finds every one that is missing
- **Large texts**: everything grows with the size of texts set on the phone, as
  far as the screen has room. All pages are tested down to 320 points wide
- **Undo / redo**, projects saved automatically
- **Export settings**: the file's name; video (MP4, H.264 + AAC), a GIF, the
  picture at the playhead (JPG) or sound only (M4A or WAV); resolution 720p, 1080p, 2K or 4K; 24, 25, 30, 50 or 60
  fps; quality (smaller file, standard, high, best); with or without sound;
  and where it goes, with the expected file size. On Android videos go
  straight into the phone's gallery (the camera roll, or an album of the
  app's own) and sounds into Music, with Open and Share buttons when done;
  on a computer into the folder you choose, with Open and Show folder

| Setting | 16:9 | 9:16 |
| --- | --- | --- |
| 1080p | 1920 × 1080 | 1080 × 1920 |
| 2K | 2560 × 1440 | 1440 × 2560 |
| 4K | 3840 × 2160 | 2160 × 3840 |

## Layout

| Crate | Purpose |
| --- | --- |
| `crates/core` | The engine: project model and timeline edits, CPU compositor, audio mixer, export driver. No platform code. The preview and the export use the same compositor. |
| `crates/media` | Decoding / encoding behind the engine's `MediaBackend` trait: the `ffmpeg` command line tool on desktop, MediaCodec / MediaExtractor / MediaMuxer (NDK) on Android. |
| `crates/speech` | Speech recognition for captions: runs the Whisper model (`model/whisper-base.bin`) on the CPU. Knows nothing about projects or the UI. |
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
Up / Down jump between cuts, Home / End go to the start / end; Ctrl+I imports
media, Ctrl+E exports, Ctrl+T adds text; Ctrl+= / Ctrl+- zoom the timeline
and Ctrl+0 fits it; G toggles the grid, M the magnet. Ctrl + wheel zooms the
timeline, the mouse wheel scrolls it. *Help → Keyboard shortcuts* lists them
all.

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

Needs Rust, Java 17 or newer and the Android SDK with an NDK (Android Studio
installs both; the versions are in `android/app/build.gradle`), plus:

```sh
rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android
```

```sh
cd android
./gradlew installRelease     # build and install on a connected phone
./gradlew bundleRelease      # the bundle for Google Play
```

`-Pabis=arm64-v8a` builds only for 64 bit phones, which is quicker. Android
Studio opens the `android` folder too.

Without a key of your own the builds are signed with Android's debug key: fine
for trying out, refused by Google Play. `packaging/play/README.md` explains the
key, the store page and everything else about publishing.

- Android 9 (API 28) or newer; targets API 36; 64 and 32 bit; 16 KB pages.
- **Permissions**: the microphone, asked for when a voice is first recorded;
  notifications, asked for once when a video is first exported; and on
  Android 9 only, saving to the gallery. No internet access.
- An export goes on while other apps are used or the screen is off
  (`ExportService.java`). A notification shows how far it is and can cancel
  it. Swiping the app away stops it.
- What needs Java (picker, keyboard, decoding HEIC) is in
  `android/app/src/main/java/…/MainActivity.java`; the Rust side of it is
  `crates/app/src/platform/android.rs`.
- Exports go to the gallery through MediaStore: `DCIM/Camera` (the camera
  roll) by default, or `Movies/Video Editor` (`Pictures/Video Editor` for
  GIFs and pictures); sound-only exports go to
  `Music/Video Editor`.

CI builds the app on every push, checks the package, and uses it on emulators
with Android 10 and 15 (`android/smoke.sh`: pick a video, add text, record a
voice, export, check the file, export again behind another app).

## Tests

```sh
cargo test --workspace --release
```

The media tests generate clips with FFmpeg, edit them through the engine and
export every resolution / orientation combination, then check the result.

## Known limits

- The preview's sound goes to the system's default output device; without
  one, the preview plays silently.
- Voice effects, echo and reverb are simple built-in effects, not studio
  quality processing.
- On Android, 4K editing and encoding depend on the phone.
- Captions from speech are good in the big languages and weaker in small ones
  (Uzbek among them); names and mumbled words come out wrong anywhere. The
  small Whisper model is used because it fits into the app and runs on phones.
- *Remove noise* is made for speech; it takes music away as well.
- Android's file apps may lend a file only for a while. If a clip can no longer
  be opened, use *Replace*.
- Background removal is colour based (green screen, plain backgrounds). It
  does not cut a person out of an arbitrary scene; that needs a
  segmentation model and is a possible next step.

## Licences of what is inside

The bundled fonts are under the SIL Open Font License
(`crates/core/assets/fonts/OFL.txt`) and DejaVu's own licence
(`crates/core/assets/DejaVu-LICENSE.txt`). Noise removal uses RNNoise's trained
network (BSD licence). Captions from speech use OpenAI's Whisper *base* model
(MIT licence); `tools/speech_model.py` makes the file in `crates/speech/model`
from its published weights. `python3 tools/licences.py` lists all the open source
software in the app in `crates/app/assets/licences.txt`, which the app shows on
its About page; run it after changing dependencies.

## Privacy

Nothing is collected or sent anywhere: see [PRIVACY.md](PRIVACY.md).
