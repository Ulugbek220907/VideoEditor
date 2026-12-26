#!/bin/bash
# Helpers to use the app on a connected phone or emulator, for scripts to
# source. They want these set: `id`, the app's id, and `out`, a folder.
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
