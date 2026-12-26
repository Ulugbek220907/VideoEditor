#!/bin/bash
# Uses the app on a connected phone or emulator like a person would: picks a
# video with the system's picker, adds text, makes captions from speech,
# records a voice, exports, checks the exported file, and saves the project as
# a file and opens it again. CI runs it on an emulator.
#
#   android/smoke.sh path/to/app.apk [folder for the pictures]
#
# Needs adb and ffmpeg. It puts two files named "smoke-…" into the camera
# folder of the device.
set -euo pipefail
apk=$1
out=${2:-smoke}
id=$(sed -n 's/^applicationId=//p' "$(dirname "$0")/gradle.properties")
mkdir -p "$out"

density=$(adb shell wm density | grep -o '[0-9]*' | tail -1)
read -r W H < <(adb shell wm size | tail -1 | grep -o '[0-9]*x[0-9]*' | tr x ' ')
px() { echo $(($1 * density / 160)); }
# The system's bar at the bottom: three buttons, or the line to swipe.
sdk=$(adb shell getprop ro.build.version.sdk | tr -d '\r')
if [ "$sdk" -lt 30 ]; then bar=48; else bar=24; fi
# Taps at a place given in dp. A negative one counts from the right edge, or
# from the bottom of the app, above the system's bar.
tap() {
  local x y
  x=$(px "$1") y=$(px "$2")
  ((x < 0)) && x=$((W + x))
  ((y < 0)) && y=$((H + y - $(px "$bar")))
  adb shell input tap "$x" "$y"
  sleep "${3:-1.5}"
}
shot() { adb exec-out screencap -p > "$out/$1.png"; echo "picture: $1"; }
fail() {
  echo "FAILED: $1"
  shot failed || true
  local pid
  pid=$(adb shell pidof "$id" || true)
  if [ -n "$pid" ]; then
    echo "Its threads:"
    adb shell top -H -b -n 1 -q -m 25 -p "$pid" -o TID,S,%CPU,TIME+,CMD | head -30 || true
    # Where they are; only the emulator's system lets one look.
    adb root > /dev/null 2>&1 && sleep 3
    adb shell debuggerd -b "$pid" > "$out/threads.txt" 2>&1 || true
    grep -vE "^ *$|libart|memory near" "$out/threads.txt" | cut -c1-170 | head -260 || true
  fi
  adb logcat -d > "$out/logcat.txt" || true
  echo "What the system ended, and why:"
  grep -iE "lowmemorykiller|lmkd|ActivityManager: (Killing|Process)|has died|avc: .*$id" "$out/logcat.txt" | cut -c1-260 | tail -25 || true
  adb shell cat /proc/meminfo | head -3 || true
  grep -E " editor *:|panicked|FATAL|Fatal signal|DEBUG *:|ANR in|Input dispatching" "$out/logcat.txt" | cut -c1-300 | tail -80 || true
  if [ -f "$out/ui.txt" ]; then
    echo "On the screen:"
    grep -oE '(text|content-desc)="[^"]+"' "$out/ui.txt" | sort -u | head -40 || true
  fi
  exit 1
}
# What the app takes, and what the device has left, in MB.
memory() {
  local own left
  own=$(adb shell dumpsys meminfo "$id" | grep -oE "TOTAL( PSS)?: *[0-9]+" | head -1 | grep -oE "[0-9]+$" || true)
  left=$(adb shell cat /proc/meminfo | awk '/MemAvailable/ { print int($2 / 1024) }' || true)
  echo "memory $1: the app has $((${own:-0} / 1024)) MB, $left MB are left"
}
# The app is there, in front, and answers.
alive() {
  adb shell pidof "$id" > /dev/null || fail "the app is gone after: $1"
  adb shell dumpsys activity activities | grep -E "ResumedActivity|topResumedActivity" | grep -q "$id" || fail "the app is not in front after: $1"
  if adb logcat -d | grep -q "ANR in $id"; then fail "the app hangs after: $1"; fi
}
# What the app last said about how playing went, which it does when it stops.
last_play() { adb logcat -d | tr -d '\r' | grep "player: played " | tail -1 || true; }
# Waits for it to say so again after the line it is given.
wait_for_play() {
  local line
  for _ in $(seq 40); do
    line=$(last_play)
    if [ -n "$line" ] && [ "$line" != "$1" ]; then
      echo "${line#*player: }"
      return 0
    fi
    sleep 1
  done
  fail "it does not stop playing"
}
# Waits for something of the system's own screens and taps it. Takes a regular
# expression for its text or description, and "second" for the second one that
# fits instead of the first.
find_node() {
  adb shell uiautomator dump /sdcard/smoke-ui.xml > /dev/null 2>&1 || return 1
  adb shell cat /sdcard/smoke-ui.xml | tr '>' '\n' > "$out/ui.txt"
  python3 - "$out/ui.txt" "$1" "${2:-first}" <<'P'
import re, sys
found = False
for line in open(sys.argv[1], encoding="utf-8", errors="replace"):
    words = re.findall(r'(?:text|content-desc|resource-id)="([^"]*)"', line)
    b = re.search(r'bounds="\[(\d+),(\d+)\]\[(\d+),(\d+)\]"', line)
    if b and any(re.search(sys.argv[2], w) for w in words):
        x1, y1, x2, y2 = map(int, b.groups())
        if x2 > x1 and y2 > y1:
            if found or sys.argv[3] == "first":
                print((x1 + x2) // 2, (y1 + y2) // 2)
                sys.exit(0)
            found = True
sys.exit(1)
P
}
tap_node() {
  local at
  for _ in $(seq "${2:-10}"); do
    if at=$(find_node "$1" "${3:-first}"); then
      # shellcheck disable=SC2086
      adb shell input tap $at
      sleep 1.5
      return 0
    fi
    # The message about a hanging home screen can be there before the setting
    # that hides it.
    if grep -q "isn't responding" "$out/ui.txt" && at=$(find_node "^Wait$"); then
      echo "something of the system hangs, waiting for it"
      # shellcheck disable=SC2086
      adb shell input tap $at
    fi
    sleep 1
  done
  return 1
}

# The emulator's own home screen sometimes hangs, and its message would cover
# the app. Whether this app hangs is read from the log.
adb shell settings put global hide_error_dialogs 1

# A video in which somebody speaks, upright like phones film, and a photo.
ffmpeg -y -v error -f lavfi -i testsrc2=size=720x1280:rate=30:duration=6 -i "$(dirname "$0")/../crates/speech/tests/kitchen.wav" \
  -af apad=whole_dur=6 -c:v libx264 -pix_fmt yuv420p -c:a aac -ar 48000 -ac 2 -t 6 "$out/smoke-video.mp4"
ffmpeg -y -v error -f lavfi -i testsrc=size=1200x900 -frames:v 1 "$out/smoke-photo.jpg"
# Just after starting, the shared storage takes a moment to accept files.
for n in $(seq 20); do
  adb shell mkdir -p /sdcard/DCIM/Camera || true
  adb push "$out/smoke-photo.jpg" "$out/smoke-video.mp4" /sdcard/DCIM/Camera/ > /dev/null 2>&1 && break
  [ "$n" = 20 ] && fail "the device takes no files"
  sleep 3
done
# The first way is for newer systems; Android 9 and 10 accept it without doing
# anything, so always ask the older way too.
adb shell content call --uri content://media --method scan_volume --arg external_primary > /dev/null 2>&1 || true
for f in smoke-photo.jpg smoke-video.mp4; do
  adb shell am broadcast -a android.intent.action.MEDIA_SCANNER_SCAN_FILE -d "file:///storage/emulated/0/DCIM/Camera/$f" > /dev/null || true
done
in_library() {
  for _ in $(seq 20); do
    adb shell content query --uri content://media/external/video/media --projection _display_name 2> /dev/null | grep -q smoke-video && return 0
    sleep 2
  done
  echo "the video is still not in the media library"
}
in_library
if [ "$sdk" -lt 30 ]; then
  # The file picker of older systems remembers from before that there were no
  # videos, and files copied like this do not tell it otherwise. Phones start
  # up with the videos already on them.
  adb reboot
  adb wait-for-device
  for _ in $(seq 60); do
    [ "$(adb shell getprop sys.boot_completed 2> /dev/null | tr -d '\r')" = 1 ] && break
    sleep 3
  done
  sleep 10
  adb shell input keyevent KEYCODE_MENU
  in_library
fi

adb uninstall "$id" > /dev/null 2>&1 || true
adb install "$apk" > /dev/null
adb logcat -c
adb shell am start -W -n "$id/videoeditor.app.MainActivity" | grep -E "Status|TotalTime"
sleep 6
alive "starting"
shot 1-home

# The emulator's own home screen sometimes hangs just now, and the message
# about it would get the next tap.
for _ in 1 2 3; do
  find_node "isn't responding" > /dev/null || break
  echo "something of the system hangs, waiting for it"
  tap_node "^Wait$" 2 || true
  sleep 3
done

echo "--- picking a video"
tap 206 150 4
shot 2-picker
video="^(Video([^s]|$)|smoke-video)"
no_video() {
  echo "What the picker could know:"
  adb shell content query --uri content://media/external/file --projection _id:_data:media_type:date_modified 2>&1 | grep smoke || true
  adb shell content query --uri content://com.android.providers.media.documents/root 2>&1 | head -8 || true
  adb shell content query --uri content://com.android.providers.media.documents/root/videos_root/recent 2>&1 | head -4 || true
  adb logcat -d | grep -iE "documentsui|MediaDocumentsProvider|MediaProvider" | tail -30 | cut -c1-220 || true
  fail "the picker shows no video"
}
if ! tap_node "$video" 8; then
  # Older systems open their file picker, which may start at an empty list of
  # recent files. All videos are in its side menu, by folder.
  tap_node "^Show roots$" 2 || no_video
  shot 2-picker-menu
  # The first one is the button above the list.
  tap_node "^Videos$" 3 second || no_video
  shot 2-picker-videos
  tap_node "^Camera$" 3 || true
  tap_node "$video" 5 || no_video
fi
shot 3-picked
add="^(Add|Done|Select|Open|ADD|OPEN)( \(\d+\))?$"
tap_node "$add" 4 || true
sleep 4
# A picker that finds new files meanwhile forgets what was chosen in it.
for _ in 1 2; do
  adb shell dumpsys activity activities | grep -E "ResumedActivity" | grep -q "$id/" && break
  echo "The picker is still there: choosing again"
  tap_node "$video" 3 || break
  tap_node "$add" 4 || true
  sleep 4
done
alive "picking"
shot 4-editor

echo "--- playing"
# Stopped again before anything is looked at, which takes seconds on a slow
# emulator: the video is short, and a tap after its end would start it anew.
tap 206 -282 2
tap 206 -282
wait_for_play ""
alive "playing"
shot 5-played

echo "--- text"
# Into the middle of the video, on the bar that shows all of it. Where playing
# stopped depends on how fast the emulator is, and with it where the text would
# be when it is looked for later.
tap 145 -88 2
tap 158 -32 3
shot 6-typing
adb shell input text "Hello%sphone"
sleep 1
shot 7-typed
tap_node "^Done$" 5 || fail "no field for typing"
alive "typing"
shot 8-text
adb shell input keyevent KEYCODE_BACK
sleep 1
adb shell input keyevent KEYCODE_BACK
sleep 1

memory "with a video and a text"
echo "--- captions from speech"
tap 284 -32 2
shot 8-captions
tap 206 -166 2
shot 8-captions-speech
tap 206 -86 1
shot 8-captions-listening
memory "while listening"
heard=""
for _ in $(seq 60); do
  heard=$(adb logcat -d | grep -oE "captions: [0-9]+ lines .*" | tail -1 || true)
  [ -n "$heard" ] && break
  adb shell pidof "$id" > /dev/null || fail "the app is gone while listening"
  sleep 2
done
echo "$heard"
echo "$heard" | grep -qE "captions: [3-6] lines" || fail "no captions from what is said"
sleep 1
alive "captions"
memory "after listening"
shot 8-captions-written
adb shell input keyevent KEYCODE_BACK
sleep 1
adb shell input keyevent KEYCODE_BACK
sleep 1

echo "--- voice"
# From the beginning: a recording stops by itself where the video ends.
clips=$((H - $(px "$bar") - $(px 290)))
adb shell input swipe "$(px 40)" "$clips" "$((W - $(px 20)))" "$clips" 500
sleep 2
tap 222 -32 2
shot 9-voice
tap 206 -156 2
if tap_node "(?i)^(while using the app|allow)$" 3; then
  tap 206 -156 1
fi
sleep 2
shot 10-recording
tap 206 -156 2
alive "recording"
shot 11-voice-added

echo "--- exporting"
before=$(adb shell ls /sdcard/DCIM/Camera | tr -d '\r' | sort)
tap -47 63 3
shot 12-export
tap 206 -42 3
# Android 9 asks about the gallery before it starts, newer versions about
# notifications while it runs.
if tap_node "(?i)^allow$" 2 && [ "$sdk" -lt 29 ]; then
  tap 206 -42 3
fi
shot 13-exporting
# Waits for a video that was not there before.
wait_for_export() {
  made=""
  for _ in $(seq 60); do
    made=$(comm -13 <(echo "$before") <(adb shell ls /sdcard/DCIM/Camera | tr -d '\r' | sort) | grep '\.mp4$' | head -1 || true)
    [ -n "$made" ] && break
    adb shell pidof "$id" > /dev/null || fail "the app is gone while exporting"
    sleep 2
  done
  [ -n "$made" ] || fail "no exported video appeared"
  sleep 3
}
wait_for_export
shot 14-exported
adb pull "/sdcard/DCIM/Camera/$made" "$out/exported.mp4" > /dev/null
ffprobe -v error -show_entries stream=codec_name,width,height,avg_frame_rate:format=duration -of compact "$out/exported.mp4"
seconds=$(ffprobe -v error -show_entries format=duration -of csv=p=0 "$out/exported.mp4")
python3 -c "import sys; sys.exit(not 5.5 < float('$seconds') < 6.6)" || fail "the export is $seconds s long, not 6"
ffmpeg -y -v error -ss 2 -i "$out/exported.mp4" -frames:v 1 "$out/15-frame.png"

echo "--- exporting behind another app"
adb shell input keyevent KEYCODE_BACK
sleep 1
before=$(adb shell ls /sdcard/DCIM/Camera | tr -d '\r' | sort)
tap -47 63 3
tap 206 -42 1
adb shell input keyevent KEYCODE_HOME
sleep 2
adb shell dumpsys activity services "$id" > "$out/services.txt"
grep -q "isForeground=true" "$out/services.txt" || { cat "$out/services.txt"; fail "the export does not go on behind other apps"; }
adb shell cmd statusbar expand-notifications
sleep 2
shot 15-behind
adb shell cmd statusbar collapse
wait_for_export
adb shell dumpsys activity services "$id" > "$out/services.txt"
if grep -q "isForeground=true" "$out/services.txt"; then fail "the notification stays after the export"; fi
adb shell cmd statusbar expand-notifications
sleep 1
shot 15-behind-done
tap_node "^Your video is ready$" 5 || fail "nobody is told that the video is ready"
sleep 3
alive "opening it from the notification"
shot 15-behind-back
adb shell input keyevent KEYCODE_BACK
sleep 1

echo "--- leaving and coming back"
start() { adb shell am start -W -n "$id/videoeditor.app.MainActivity" | grep -E "Status|LaunchState"; sleep 4; }
adb shell input keyevent KEYCODE_HOME
sleep 2
start
alive "coming back"
shot 16-back-again
# Swiped away from the list of recent apps, then opened again.
# "am stack list" names a task on the line under its stack, and Android 10 and
# older want the number of the stack.
stack=$(adb shell am stack list | tr -d '\r' | awk -v app="$id/" -v old="$sdk" '
  match($0, /[sS]tack id=[0-9]+/) || match($0, /RootTask id=[0-9]+/) { split(substr($0, RSTART, RLENGTH), n, "="); root = n[2] }
  !found && index($0, app) && match($0, /taskId=[0-9]+/) { split(substr($0, RSTART, RLENGTH), n, "="); print (old < 30) ? root : n[2]; found = 1 }')
[ -n "$stack" ] || { adb shell am stack list; fail "the app is not in the list of recent apps"; }
adb shell am stack remove "$stack" || true
sleep 2
start
alive "opening it again"
shot 17-reopened

echo "--- a project as a file"
in_log() {
  local line=""
  for _ in $(seq 20); do
    line=$(adb logcat -d | grep -oE "$1.*" | tail -1 || true)
    [ -n "$line" ] && break
    sleep 1
  done
  echo "$line"
}
tap -42 425 2
shot 17-menu
tap -100 578 3
shot 17-where
tap_node "(?i)^save$" 8 || fail "nobody asks where the project should go"
said=$(in_log "project saved: ")
echo "$said"
echo "$said" | grep -q " 0 missing" || fail "the project was not saved with its files"
alive "saving the project"
shot 17-saved
tap -67 351 3
shot 17-which
# Not the button for a closer look, which has the name in it, too.
if find_node "^0 B$" > /dev/null; then fail "the saved project is empty for other apps"; fi
tap_node "^Video 1\.videoproject$" 8 || fail "the saved project cannot be picked"
said=$(in_log "project opened: ")
echo "$said"
echo "$said" | grep -qE "[1-9][0-9]* files, 0 missing" || fail "the project did not come back with its files"
sleep 3
alive "opening the project"
shot 17-opened
adb shell input keyevent KEYCODE_BACK
sleep 2

echo "--- a wide video in full screen"
before=$(last_play)
held() { adb shell dumpsys window displays | grep -oE "cur=[0-9]+x[0-9]+" | head -1 | tr -c '0-9\n' ' ' | awk '{ print ($1 > $2) ? "sideways" : "upright" }'; }
tap 206 400 5
tap -138 63 2
tap 130 -214 2
shot 18-wide
adb shell input keyevent KEYCODE_BACK
sleep 1
# There are three rows under the clips: captions, the text and the voice.
tap -28 -378 5
alive "turning sideways"
shot 19-full-screen
[ "$(held)" = sideways ] || fail "a wide video does not turn the phone sideways"
adb shell input keyevent KEYCODE_BACK
sleep 5
alive "turning back"
shot 20-upright
# It plays in full screen, and on to its end after that. Until then the
# timeline moves.
wait_for_play "$before"
[ "$(held)" = upright ] || fail "the phone stays sideways after the full screen"

echo "--- reading the text aloud"
tap 120 -187 2
tap 190 -32 6
voices=$(in_log "voices: ")
echo "$voices"
shot 21-voices
if [[ "$voices" == *": 0" ]]; then
  echo "This system has no voices"
else
  tap 300 -62 4
  [ -n "$(in_log "read aloud: 1")" ] || fail "the text is not read aloud"
fi
alive "reading aloud"
shot 22-read

echo "--- a sticker"
adb shell input keyevent KEYCODE_BACK
sleep 1
row=$((H - $(px "$bar") - $(px 32)))
# Slowly: after a quick swipe the tools slide on, and how far depends on how
# many pictures a second the emulator shows.
adb shell input swipe "$(px 380)" "$row" "$(px 180)" "$row" 6000
sleep 1
tap 206 -32 3
shot 22-stickers
tap 43 -203 2
[ -n "$(in_log "sticker: ")" ] || fail "no sticker was added"
alive "adding a sticker"
shot 22-sticker

if [ "$sdk" -ge 33 ]; then
  echo "--- another language, chosen in the system's settings"
  adb shell cmd locale set-app-locales "$id" --user current --locales ru
  sleep 3
  tap 206 400 3
  [ -n "$(in_log "language: ru")" ] || fail "the app does not speak the chosen language"
  alive "changing the language"
  shot 23-russian
  adb shell cmd locale set-app-locales "$id" --user current --locales ""
fi

echo "--- large texts, chosen in the system's settings"
adb shell settings put system font_scale 1.3
sleep 4
in_log "size of texts: "
# As far as the screen has room: 1.29 of 1.3 where it is 412 wide.
[ -n "$(in_log "size of texts: 1.2")" ] || fail "the texts do not grow"
alive "large texts"
shot 24-large-texts
adb shell settings put system font_scale 1.0

adb logcat -d > "$out/logcat.txt"
if grep -E "panicked|FATAL EXCEPTION|Fatal signal" "$out/logcat.txt"; then
  fail "the log has a crash in it"
fi
echo "All good."
