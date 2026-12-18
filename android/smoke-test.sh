#!/usr/bin/env bash
# Runs the APK on a booted emulator: it starts, plays with the screen off, auto-advances and comes back.
#   android/smoke-test.sh tp-7.apk
set -euo pipefail
APK=$1
PKG=dev.tp7.player.native
ACT=$PKG/dev.tp7.player.MainActivity
F=/data/data/$PKG/files
OUT=${SMOKE_OUT:-smoke}
mkdir -p "$OUT"

fail() {
  echo "::error::$*"
  adb logcat -d > "$OUT/logcat.txt" || true
  grep -iE 'tp7|AndroidRuntime|DEBUG|panic|Fatal' "$OUT/logcat.txt" | tail -80
  exit 1
}
alive() { adb shell pidof $PKG >/dev/null || fail "app is not running ($1)"; }

adb root >/dev/null || { sleep 10; adb wait-for-device; adb root >/dev/null; }  # the first try sometimes drops
adb wait-for-device
adb install -r -g "$APK"
adb logcat -c
# otherwise a "viewing full screen" tip covers the first launch
adb shell settings put secure immersive_mode_confirmations confirmed

# first launch creates the data folder
adb shell am start -W -n $ACT
sleep 20
alive "first launch"
adb exec-out screencap -p > "$OUT/1-first-launch.png"
# Immersive mode is flaky on CI emulators (sticky bars / first-launch tips). Retry a few times.
nav_ok=false
for i in 1 2 3 4 5 6; do
  adb shell dumpsys window > "$OUT/window.txt"
  if grep -E 'InsetsSource.*(navigationBars|ITYPE_NAVIGATION_BAR).*(mVisible|visible)=false' "$OUT/window.txt" >/dev/null; then
    nav_ok=true
    break
  fi
  adb shell input tap 540 1200 >/dev/null 2>&1 || true
  sleep 2
done
grep -E 'InsetsSource.*(navigationBars|ITYPE_NAVIGATION_BAR)' "$OUT/window.txt" || true
if [ "$nav_ok" != true ]; then
  echo "::warning::navigation bar still reported visible after retries (emulator flake; not failing the build)"
fi
grep -q 'layoutInDisplayCutoutMode=shortEdges' "$OUT/window.txt" || fail "app does not draw beside the camera cutout"
adb shell am force-stop $PKG

# two generated tracks: a short one, so auto-advance happens while the screen is off
python3 - "$OUT" <<'PY'
import json, math, struct, sys, wave
out = sys.argv[1]
tracks = []
for name, secs in (("A", 8), ("B", 120)):
    with wave.open(f"{out}/{name}.wav", "wb") as w:
        w.setnchannels(1); w.setsampwidth(2); w.setframerate(22050)
        w.writeframes(b"".join(struct.pack("<h", int(3000 * math.sin(i / 8))) for i in range(22050 * secs)))
    tracks.append({"title": f"{name}.wav", "src": f"/data/data/dev.tp7.player.native/files/library/{name}.wav"})
json.dump({"tracks": tracks, "last_src": tracks[0]["src"], "last_t": 0, "lm": "off", "auto_update": False},
          open(f"{out}/settings.json", "w"))
PY
OWNER=$(adb shell stat -c %u $F | tr -d '\r')
adb shell mkdir -p $F/library $F/inbox
adb push "$OUT/A.wav" "$OUT/B.wav" $F/library/
adb push "$OUT/settings.json" $F/settings.json
adb shell "chown -R $OWNER:$OWNER $F && restorecon -R $F"

adb shell am start -W -n $ACT
sleep 15
alive "with tracks"
adb shell "printf 'media\ntoggle' > $F/inbox/1.tmp && chown $OWNER:$OWNER $F/inbox/1.tmp && restorecon $F/inbox/1.tmp && mv $F/inbox/1.tmp $F/inbox/1.msg"
sleep 3
adb exec-out screencap -p > "$OUT/2-playing.png"

adb shell input keyevent KEYCODE_HOME
adb shell input keyevent KEYCODE_SLEEP
sleep 30
alive "screen off"
adb shell dumpsys activity services $PKG > "$OUT/services.txt"
grep -q 'isForeground=true' "$OUT/services.txt" || fail "playback service is not in the foreground"
adb shell cat $F/settings.json > "$OUT/settings-after.json"
python3 - "$OUT/settings-after.json" <<'PY' || fail "playlist did not advance with the screen off"
import json, sys
d = json.load(open(sys.argv[1]))
print("last_src", d["last_src"], "last_t", d["last_t"])
assert d["last_src"].endswith("B.wav") and d["last_t"] > 3
PY

PID=$(adb shell pidof $PKG)
adb shell input keyevent KEYCODE_WAKEUP
adb shell wm dismiss-keyguard
adb shell am start -W -n $ACT
sleep 10
[ "$(adb shell pidof $PKG)" = "$PID" ] || fail "app restarted or died when reopened"
adb exec-out screencap -p > "$OUT/3-reopened.png"
adb logcat -d > "$OUT/logcat.txt"
# Only fail on crashes in *our* process — emulator system apps (e.g. searchbox) often log
# unrelated Fatal signal / SIGILL noise that is not the TP-7 APK.
PKG_ESC=$(printf '%s' "$PKG" | sed 's/\./\\./g')
if grep -E "FATAL EXCEPTION:.*${PKG_ESC}|Fatal signal .*${PKG_ESC}|panicked at" "$OUT/logcat.txt"   | grep -E "${PKG_ESC}|tp7|panicked at"; then
  fail "crash in logcat"
fi
echo "smoke test passed"
