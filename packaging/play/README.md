# Putting the app on Google Play

## Before the first upload

1. **Package id.** `applicationId` in `android/gradle.properties`. Google Play
   ties the app to it for good: it can never be changed after the first upload.
2. **Name.** `app_name` in `android/app/src/main/res/values/strings.xml` and
   `APP_NAME` in `crates/app/src/lib.rs`: "Kadr", which is a frame of a
   film in Uzbek and Russian. Do not use "CapCut" in the name, the text or
   the pictures: Google removes apps for that.
3. **Signing key.** Make it once, keep it safe and keep a copy elsewhere. It is
   never committed (git ignores `*.jks`):

   ```sh
   keytool -genkeypair -v -keystore upload.jks -alias upload -keyalg RSA -keysize 4096 -validity 10000
   ```

   Then either write `android/signing.properties`:

   ```properties
   KEYSTORE=/full/path/to/upload.jks
   KEYSTORE_PASSWORD=...
   KEY_ALIAS=upload
   ```

   or let GitHub sign it: *Settings → Secrets and variables → Actions*, with
   `ANDROID_KEYSTORE_BASE64` (from `base64 -w0 upload.jks`),
   `ANDROID_KEYSTORE_PASSWORD` and `ANDROID_KEY_ALIAS`.
4. **Bundle.** `cd android && ./gradlew bundleRelease` makes
   `app/build/outputs/bundle/release/app-release.aab`. CI makes it on every
   push too: `video-editor.aab` on the release page. Google Play refuses it
   as long as it has the test signature, so without the secrets above give it
   your own:

   ```sh
   zip -qd video-editor.aab 'META-INF/*'
   jarsigner -keystore upload.jks -sigalg SHA256withRSA -digestalg SHA-256 video-editor.aab upload
   ```

For every later upload raise `versionCode` in `android/gradle.properties`, and
`version` in the workspace's `Cargo.toml` for the number people see.

## In the Play Console

New personal developer accounts must first run a **closed test with at least 12
people for 14 days in a row** before the app can go public. Start it early.

| Page | Answer |
| --- | --- |
| Category | Video Players & Editors |
| Privacy policy | the address of `PRIVACY.md` on GitHub |
| Ads | No |
| App access | Everything works without signing in |
| Data safety | Collects no data, shares no data |
| Content rating | Utility; every question "No" |
| Target audience | 13 and over (choosing children brings extra rules) |
| Government, financial, health | No |
| Photo and video permissions | Nothing to declare: the app uses Android's picker |
| Foreground service permissions | *Media processing* and *Data sync* (the same thing before Android 15). See below |

**Pictures and the recording.** `pictures/pictures.sh` makes them on an
emulator: eight screens of the app with a project of our own, and a recording
of an export that goes on behind other apps. The workflow "Pictures for Google
Play" runs it when something in that folder changes, or by hand (*Actions →
Run workflow*), and puts `kadr-pictures.zip` on the release page.

**Foreground services.** Google asks what they are for and wants a link to a
short recording of it, which is `export.mp4` in that zip. Describe it like
this:

> The user taps Export to turn an edited project into a video file. That takes
> minutes and happens on the phone, without the internet. The service lets it
> finish while the user is in another app or the screen is off. A notification
> shows the progress and has a Cancel button. It stops when the file is saved.

## Store text

Google does not want prices ("Free"), rankings ("Best") or "Install now" in the
name, the short description or the pictures.

**Name** (up to 30 characters)

> Kadr: Video Editor & Captions

**Short description** (up to 80 characters)

> Cut clips, add captions, music, text and effects. No watermark, no account.

**Full description**

> Make videos on your phone with nothing in the way: no watermark, no ads, no
> account, and no feature that turns out to cost money when you export.
>
> CUT AND ARRANGE
> • A finished video from your photos and clips in one tap, cut to the beat of your music
> • Trim, split, freeze and reorder clips with your thumb
> • Move, copy or delete many clips at once on one page
> • Shaky videos made steady
> • Speed from 0.1x to 10x, or changing along a curve
> • Play clips backwards
> • Keyframes for position, size, turn and opacity
> • Texts and stickers that go along with what moves, and a picture that stays on the person
> • Crop, turn, mirror, blurred background
> • 9:16, 16:9, 1:1, 4:5 and more
>
> CAPTIONS
> • Written from speech, right on your phone and without internet
> • 99 languages, or translated into English
> • Words that light up as they are said
> • Pauses in what is said, cut out in one tap
> • Open and save subtitle files
>
> SOUND
> • Your own music and sounds, on as many tracks as you need
> • Record your voice while the video plays
> • Built-in sound effects
> • Texts and captions read aloud by your phone's own voices
> • Remove noise, and turn music down while somebody speaks
> • Find the beat and cut to it
> • Volume curves, fades, equaliser, echo and voice effects
> • Take the sound out of any video
>
> TEXT, STICKERS AND LAYERS
> • Styles, your own fonts, outlines, glow and animations
> • Change one colour at a time, and see which parts the buttons of social apps will cover
> • Stickers, emoji, shapes and animated GIFs
> • Split screens with up to four videos, in one tap
> • Pictures and videos on top of each other, with masks and green screen
> • Text and stickers behind the people in the video
>
> BACKGROUND
> • Remove, blur or recolour what is behind people, without a green screen
> • An outline around them
>
> LOOK
> • Filters with adjustable strength, and your own saved looks
> • Light and colours set in one tap, for one clip or all of them
> • Brightness, contrast, warmth, sharpness and more by hand
> • Transitions, clip animations and effects like glitch, film and shake
>
> EXPORT
> • Up to 4K and 60 frames a second, as far as your phone can
> • As a video, a GIF, a single picture or only the sound
> • Straight to your gallery, never with a watermark
>
> PRIVATE
> Everything happens on your phone. The app cannot even reach the internet.

## Pictures

- `icon-512.png`: the store icon (drawn by `icon.svg`).
- `feature.png`: the wide picture at the top of the store page (1024 × 500).
- **Screenshots: take them on your phone** with a good video of your own open
  (at least 2, better 4 to 8): the editor, text, stickers, filters, export.
