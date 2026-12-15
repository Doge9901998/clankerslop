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
  tp7-core/     # pure state
  tp7-decode/   # desktop decode + engine
  tp7-mobile/   # streaming low-RAM engine
  tp7-app/      # CLI (+ egui device UI sources)
```

## Build

Needs Rust **1.80+**.

```bash
cd rust
cargo build --release -p tp7-app
./target/release/tp7
```

CLI: `add <path>` `play` `pause` `stop` `motor` `lyric` `key <secret>` `wheel` `loop` `list` `quit`

## Mobile

`tp7-mobile` streams ~2.5 s chunks into a ~30 s window (never full-track PCM).
Call `release_window()` when paused/backgrounded.
