#!/bin/bash
# Makes the pictures for Google Play, and the recording it wants to see of an
# export going on behind other apps. Needs adb, ffmpeg and an emulator (or a
# phone with "adb root") with Android 11 or newer.
#
#   packaging/play/pictures/pictures.sh path/to/app.apk [folder]
#
# The videos in this folder are drawn and the tune is computed, by us, so they
# may be shown anywhere.
set -euo pipefail
apk=$1
out=${2:-pictures}
here=$(dirname "$0")
top=$here/../../..
id=$(sed -n 's/^applicationId=//p' "$top/android/gradle.properties")
mkdir -p "$out"
# shellcheck source=android/device.sh
source "$top/android/device.sh"

adb shell settings put global hide_error_dialogs 1
adb root > /dev/null
adb wait-for-device
adb uninstall "$id" > /dev/null 2>&1 || true
adb install "$apk" > /dev/null
adb shell pm grant "$id" android.permission.POST_NOTIFICATIONS || true

echo "--- the projects"
# Started once, the app has made its folders.
adb shell am start -W -n "$id/videoeditor.app.MainActivity" | grep -E "Status"
sleep 6
adb shell am force-stop "$id"
data=/data/user/0/$id/files
python3 "$here/demo.py" "$data/demo" "$out/projects"
adb shell mkdir -p "$data/demo" "$data/projects"
adb push "$here"/*.mp4 "$here/tune.m4a" "$data/demo/" > /dev/null
adb push "$out"/projects/*.json "$data/projects/" > /dev/null
now=$(adb shell date +%s | tr -d '\r')
for n in 1 2 3 4; do
  adb shell touch -d "@$((now - (40 - n * 9) * 3600))" "$data/projects/$n.json"
done
adb shell chown -R "$(adb shell stat -c %u:%g "/data/user/0/$id" | tr -d '\r')" "$data"
adb shell restorecon -R "$data"

# A tidy bar at the top, as pictures in the store have.
demo() { adb shell am broadcast -a com.android.systemui.demo "$@" > /dev/null; }
adb shell settings put global sysui_demo_allowed 1
demo -e command enter
demo -e command clock -e hhmm 1000
demo -e command battery -e level 100 -e plugged false
demo -e command network -e wifi show -e level 4 -e fully true
demo -e command network -e mobile show -e datatype none -e level 4
demo -e command notifications -e visible false

back() { adb shell input keyevent KEYCODE_BACK; sleep 1.5; }
# Once more a second later: what is on the screen had time to become sharp.
picture() { sleep 2; shot "$1"; alive "$1"; }

echo "--- pictures"
adb shell am start -W -n "$id/videoeditor.app.MainActivity" | grep -E "Status"
sleep 7
alive "starting"
picture 1-home
tap 100 -452 6
alive "opening a project"
tap 45 -88 3
picture 2-editor
tap 160 -248 2
tap 82 -32 4
picture 3-filters
back
back
tap 115 -88 3
tap 284 -32 3
picture 4-captions
back
back
tap 158 -32 3
adb shell input text "so%sworth%sit"
tap_node "^Done$" 5 || fail "no field for typing"
sleep 1
tap 334 -131 3
picture 5-text
back
tap 379 -32 2
# Slowly, or the tools slide on. See android/smoke.sh.
row=$((H - $(px "$bar") - $(px 32)))
adb shell input swipe "$(px 380)" "$row" "$(px 180)" "$row" 6000
sleep 1
tap 206 -32 4
picture 6-stickers
back
tap 240 -306 2
tap 214 -32 3
tap 133 -163 2
# It plays what it does to the clip.
tap 197 -230 10
picture 7-speed
back
back
tap -47 63 4
picture 8-export
back
back
sleep 2
shot 9-home-again

echo "--- the recording"
demo -e command exit
tap 100 -360 5
alive "opening the second project"
film=/sdcard/kadr-export.mp4
adb shell screenrecord --bit-rate 8000000 --time-limit 150 "$film" &
recorder=$!
from=$(date +%s.%N)
# What happens when, for the words under the recording.
says() { echo "$(python3 -c "import time; print(round(time.time() - $from, 1))") $1" | tee -a "$out/steps.txt"; }
rm -f "$out/steps.txt"
says "The user has edited a video"
sleep 4
says "The user opens Export"
tap -47 63 4
says "The user taps Export: the service starts"
tap 206 -42 3
says "The user leaves the app while the video is made"
adb shell input keyevent KEYCODE_HOME
sleep 3
adb shell dumpsys activity services "$id" > "$out/services.txt"
grep -q "isForeground=true" "$out/services.txt" || fail "the export does not go on behind other apps"
says "A notification shows the progress and can cancel it"
adb shell cmd statusbar expand-notifications
sleep 2
shot 10-behind
for _ in $(seq 60); do
  adb shell dumpsys notification --noredact | grep -q "Your video is ready" && break
  sleep 1
done
says "The video is saved: the service has stopped"
sleep 4
shot 11-ready
adb shell dumpsys activity services "$id" > "$out/services.txt"
if grep -q "isForeground=true" "$out/services.txt"; then fail "the service goes on after the export"; fi
says "Back in the app"
tap_node "^Your video is ready$" 5 || fail "nobody is told that the video is ready"
sleep 4
shot 12-back
says "end"
adb shell pkill -INT screenrecord || true
wait "$recorder" || true
sleep 3
adb pull "$film" "$out/export.mp4" > /dev/null
ffprobe -v error -show_entries stream=codec_name,width,height,nb_frames:format=duration -of compact "$out/export.mp4"
cat "$out/steps.txt"
