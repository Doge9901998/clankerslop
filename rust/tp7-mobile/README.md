# tp7-mobile

Memory-safe **streaming** TP-7 engine for Android / iOS.

## Why this exists

Desktop `tp7-app` decodes whole tracks into RAM (fine on PC, lethal on phones).
This crate never keeps more than ~**30 seconds** of PCM for reverse/scrub, and
exposes `release_window()` so the host can drop that buffer when paused or
backgrounded.

## Build

```bash
cd rust
cargo test -p tp7-mobile
# optional full-file windowed load via decode:
cargo test -p tp7-mobile --features decode
```

### Native libraries

```bash
# Android (example)
cargo ndk -t arm64-v8a -o jniLibs build -p tp7-mobile --release
# iOS staticlib
cargo build -p tp7-mobile --release --target aarch64-apple-ios
```

## C API (JNI / Swift)

| Function | Role |
|----------|------|
| `tp7m_create(out_rate)` | new engine |
| `tp7m_destroy` | free |
| `tp7m_open` | set path (metadata only) |
| `tp7m_feed` | push decoded PCM chunk |
| `tp7m_render` | fill output buffer |
| `tp7m_play` / `pause` / `stop` / `seek` | transport |
| `tp7m_set_speed` / `set_reverse` / `set_volume` / `set_motor` | controls |
| `tp7m_release_window` | **free RAM** |
| `tp7m_window_bytes` | debug memory |

Host responsibilities:
1. Decode ahead of the playhead (MediaCodec / AVAssetReader / symphonia).
2. Call `tp7m_feed` with absolute `start_frame`.
3. On pause ~20s or `onStop`, call `tp7m_release_window`.
4. MOTOR: animate `tp7m_set_motor` 1→0 on pause, 0→1 on play when enabled.

## Branch policy

Kept on `rust-native-port` until explicitly merged to `main`.
