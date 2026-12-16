# TP-7 native (Rust)

Port of clankerslop (baseline commit `0b4537d`).

**Branch:** `rust-native-port` — testing only; not merged to main.

## Features

| Feature | Status |
|--------|--------|
| Lyric Link (key + host) | `tp7-core::LyricLink` |
| Secret MOTOR / tape-stop | `PlayerState::indicator_tap` / `motor` |
| SEEK / SPEED / SCRATCH | `WheelMode` |
| LOOP OFF/ALL/ONE/SHUFFLE | `LoopMode` |
| REEL BOTH/PLAY/OFF | `ReelMode` |
| Independent pitch + TAPE | yes |
| Reverse | yes |
| Playlist, cues, A-B | yes |

## Workspace

```
rust/
  tp7-core/        # player logic and audio engine
  tp7-decode/      # decoding (into RAM, or a disk-mapped cache for phones)
  tp7-app/         # the app: UI, audio, storage. PC binary `tp7`
  tp7-mobile-app/  # phone launcher: the same app in low-memory mode
  tp7-mobile/      # old streaming engine, no longer used by the apps
android/           # manifest, MainActivity (file picker, dialogs, mic) and build-apk.sh
```

## Build

```bash
cd rust
cargo run --release -p tp7              # PC
cargo run --release -p tp7-mobile-app   # phone layout and behaviour, on a PC
../android/build-apk.sh                 # APK (needs ANDROID_HOME, ANDROID_NDK_HOME, icons in tp7-mobile-app/android-res)
```

## Phone differences

The UI and features are the PC app's. Underneath, the phone build:

- decodes to a cache file and maps it, so long tracks don't sit in app memory (cache capped at 600 MB);
- pauses the audio device about 2 s after playback stops, and redraws less often;
- adds files with the system picker (**+ FILES**), which copies them into the app;
- enters the URL and lyric key through system dialogs;
- checks for updates but only downloads when you tap the UPDATE button.

Known limit: there is no background service, so with the screen off the current track can play on but
the next one does not start until you return.
