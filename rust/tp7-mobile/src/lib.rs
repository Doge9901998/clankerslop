//! Streaming-first audio engine for mobile.
//!
//! Design goals (match the web/Android memory model):
//! - Never hold a full decoded PCM buffer for a long track.
//! - Keep a sliding ~30 s window for reverse / scrub / scratch.
//! - Call [`MobileEngine::release_window`] when paused ~20 s or backgrounded.
//! - MOTOR (tape-stop factor), speed, reverse, volume are first-class.
//! - C ABI (`tp7m_*`) for Android JNI / iOS bridging.
//!
//! Desktop UI + Lyric Link stay in `tp7-app` / `tp7-core`.

use parking_lot::Mutex;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use thiserror::Error;

pub const REVERSE_WINDOW_SECS: f64 = 30.0;
pub const CHUNK_SECS: f64 = 2.5;

#[derive(Debug, Error)]
pub enum MobileError {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Msg(String),
}

#[derive(Debug, Clone)]
pub struct Chunk {
    pub start_frame: u64,
    pub sample_rate: u32,
    pub channels: u16,
    /// interleaved f32, -1..1
    pub samples: Vec<f32>,
}

impl Chunk {
    pub fn frames(&self) -> usize {
        self.samples.len() / self.channels.max(1) as usize
    }
    pub fn end_frame(&self) -> u64 {
        self.start_frame + self.frames() as u64
    }
}

#[derive(Debug, Default)]
pub struct WindowBuffer {
    pub chunks: VecDeque<Chunk>,
    pub max_frames: u64,
}

impl WindowBuffer {
    pub fn new(sample_rate: u32) -> Self {
        let max_frames = (REVERSE_WINDOW_SECS * sample_rate as f64) as u64;
        Self {
            chunks: VecDeque::new(),
            max_frames: max_frames.max(1),
        }
    }

    pub fn push(&mut self, chunk: Chunk) {
        if self.max_frames == 0 && chunk.sample_rate > 0 {
            self.max_frames = (REVERSE_WINDOW_SECS * chunk.sample_rate as f64) as u64;
        }
        self.chunks.push_back(chunk);
        self.trim();
    }

    fn trim(&mut self) {
        if self.chunks.is_empty() || self.max_frames == 0 {
            return;
        }
        let end = self.chunks.back().map(|c| c.end_frame()).unwrap_or(0);
        while let Some(front) = self.chunks.front() {
            if end.saturating_sub(front.start_frame) > self.max_frames {
                self.chunks.pop_front();
            } else {
                break;
            }
        }
    }

    pub fn sample(&self, frame: u64, ch: usize) -> Option<f32> {
        for c in &self.chunks {
            if frame >= c.start_frame && frame < c.end_frame() {
                let i = (frame - c.start_frame) as usize;
                let channels = c.channels as usize;
                if channels == 0 {
                    return Some(0.0);
                }
                let idx = i * channels + ch.min(channels - 1);
                return c.samples.get(idx).copied();
            }
        }
        None
    }

    /// Linear interpolate between frames for varispeed.
    pub fn sample_interp(&self, x: f64, ch: usize) -> f32 {
        if x < 0.0 {
            return 0.0;
        }
        let i0 = x.floor() as u64;
        let i1 = i0 + 1;
        let t = (x - i0 as f64) as f32;
        let a = self.sample(i0, ch).unwrap_or(0.0);
        let b = self.sample(i1, ch).unwrap_or(a);
        a + (b - a) * t
    }

    pub fn clear(&mut self) {
        self.chunks.clear();
    }

    pub fn frame_span(&self) -> (u64, u64) {
        let start = self.chunks.front().map(|c| c.start_frame).unwrap_or(0);
        let end = self.chunks.back().map(|c| c.end_frame()).unwrap_or(0);
        (start, end)
    }

    pub fn approx_bytes(&self) -> usize {
        self.chunks.iter().map(|c| c.samples.len() * 4).sum()
    }
}

pub struct MobileEngine {
    inner: Mutex<MobileInner>,
}

struct MobileInner {
    path: Option<PathBuf>,
    window: WindowBuffer,
    sample_rate: u32,
    channels: u16,
    /// fractional playhead in source frames
    pos: f64,
    total_frames: Option<u64>,
    playing: bool,
    speed: f64,
    reverse: bool,
    volume: f32,
    /// tape-stop motor factor 0..1
    motor: f64,
    /// peak meters last block
    level: [f32; 2],
    ended: bool,
    out_rate: f64,
}

impl Default for MobileEngine {
    fn default() -> Self {
        Self::new(44100)
    }
}

impl MobileEngine {
    pub fn new(out_rate: u32) -> Self {
        Self {
            inner: Mutex::new(MobileInner {
                path: None,
                window: WindowBuffer::new(44100),
                sample_rate: 44100,
                channels: 2,
                pos: 0.0,
                total_frames: None,
                playing: false,
                speed: 1.0,
                reverse: false,
                volume: 0.85,
                motor: 1.0,
                level: [0.0; 2],
                ended: false,
                out_rate: out_rate.max(1) as f64,
            }),
        }
    }

    pub fn open(&self, path: &Path) -> Result<(), MobileError> {
        let mut g = self.inner.lock();
        g.path = Some(path.to_path_buf());
        g.window.clear();
        g.pos = 0.0;
        g.total_frames = None;
        g.playing = false;
        g.ended = false;
        Ok(())
    }

    /// Host pushes decoded PCM chunks (e.g. from MediaCodec / AVAssetReader / symphonia).
    pub fn feed_chunk(&self, chunk: Chunk) {
        let mut g = self.inner.lock();
        if chunk.sample_rate > 0 {
            g.sample_rate = chunk.sample_rate;
            g.window.max_frames = (REVERSE_WINDOW_SECS * chunk.sample_rate as f64) as u64;
        }
        if chunk.channels > 0 {
            g.channels = chunk.channels;
        }
        g.window.push(chunk);
    }

    /// Optional: set known duration in frames (for end detection / seek clamp).
    pub fn set_total_frames(&self, n: u64) {
        self.inner.lock().total_frames = Some(n);
    }

    pub fn play(&self) {
        let mut g = self.inner.lock();
        g.playing = true;
        g.ended = false;
    }
    pub fn pause(&self) {
        self.inner.lock().playing = false;
    }
    pub fn stop(&self) {
        let mut g = self.inner.lock();
        g.playing = false;
        g.pos = 0.0;
        g.ended = false;
    }
    pub fn seek_secs(&self, t: f64) {
        let mut g = self.inner.lock();
        let sr = g.sample_rate.max(1) as f64;
        let mut p = (t.max(0.0) * sr) as f64;
        if let Some(n) = g.total_frames {
            p = p.min(n as f64);
        }
        g.pos = p;
        g.ended = false;
    }
    pub fn set_speed(&self, s: f64) {
        self.inner.lock().speed = s.clamp(0.001, 16.0);
    }
    pub fn set_reverse(&self, r: bool) {
        self.inner.lock().reverse = r;
    }
    pub fn set_volume(&self, v: f32) {
        self.inner.lock().volume = v.clamp(0.0, 1.0);
    }
    /// MOTOR / tape-stop factor (1 = full, 0 = stopped).
    pub fn set_motor(&self, m: f64) {
        self.inner.lock().motor = m.clamp(0.0, 1.0);
    }

    /// Drop the window (call when backgrounded / paused ~20 s) to free RAM.
    pub fn release_window(&self) {
        let mut g = self.inner.lock();
        g.window.clear();
        log::debug!("tp7-mobile: window released");
    }

    pub fn position_secs(&self) -> f64 {
        let g = self.inner.lock();
        g.pos / g.sample_rate.max(1) as f64
    }

    pub fn duration_secs(&self) -> Option<f64> {
        let g = self.inner.lock();
        g.total_frames
            .map(|n| n as f64 / g.sample_rate.max(1) as f64)
    }

    pub fn is_playing(&self) -> bool {
        self.inner.lock().playing
    }

    pub fn level(&self) -> [f32; 2] {
        self.inner.lock().level
    }

    pub fn window_bytes(&self) -> usize {
        self.inner.lock().window.approx_bytes()
    }

    pub fn took_ended(&self) -> bool {
        let mut g = self.inner.lock();
        let e = g.ended;
        g.ended = false;
        e
    }

    /// Fill interleaved `out` (ch channels) from the sliding window.
    /// Missing samples (outside window) are silence — host should feed ahead.
    pub fn render(&self, out: &mut [f32], ch: usize) {
        let ch = ch.max(1);
        out.fill(0.0);
        let mut g = self.inner.lock();
        if !g.playing {
            g.level = [0.0; 2];
            return;
        }
        let sr = g.sample_rate.max(1) as f64;
        let step = sr / g.out_rate;
        let dir = if g.reverse { -1.0 } else { 1.0 };
        let rate = (g.speed * g.motor.max(0.002)).clamp(0.001, 16.0);
        let vol = g.volume;
        let (mut pk0, mut pk1) = (0f32, 0f32);
        let frames = out.len() / ch;
        let total = g.total_frames.map(|n| n as f64);

        for f in 0..frames {
            if let Some(n) = total {
                if g.pos >= n && dir > 0.0 {
                    g.playing = false;
                    g.pos = n;
                    g.ended = true;
                    break;
                }
                if g.pos <= 0.0 && dir < 0.0 {
                    g.playing = false;
                    g.pos = 0.0;
                    g.ended = true;
                    break;
                }
            }
            let l = g.window.sample_interp(g.pos, 0);
            let r = if g.channels > 1 {
                g.window.sample_interp(g.pos, 1)
            } else {
                l
            };
            g.pos += dir * rate * step;
            if let Some(n) = total {
                g.pos = g.pos.clamp(0.0, n);
            } else {
                g.pos = g.pos.max(0.0);
            }
            pk0 = pk0.max(l.abs());
            pk1 = pk1.max(r.abs());
            let o = &mut out[f * ch..f * ch + ch];
            if ch == 1 {
                o[0] = 0.5 * (l + r) * vol;
            } else {
                o[0] = l * vol;
                o[1] = r * vol;
            }
        }
        g.level = [pk0.min(1.0), pk1.min(1.0)];
    }

    /// Load a whole file through tp7-decode, but only keep a 30 s window around the start.
    /// For short clips the whole file fits; for long tracks RAM stays bounded after seek/feed.
    #[cfg(feature = "decode")]
    pub fn load_file_windowed(&self, path: &Path) -> Result<(), MobileError> {
        let audio = tp7_decode::decode_file(&path.to_string_lossy())
            .map_err(MobileError::Msg)?;
        self.open(path)?;
        {
            let mut g = self.inner.lock();
            g.sample_rate = audio.rate;
            g.channels = audio.channels as u16;
            g.total_frames = Some(audio.frames() as u64);
            g.window = WindowBuffer::new(audio.rate);
            // feed first ~30 s as one chunk
            let ch = audio.channels.max(1);
            let max_frames = (REVERSE_WINDOW_SECS * audio.rate as f64) as usize;
            let n = audio.frames().min(max_frames);
            let mut samples = Vec::with_capacity(n * ch);
            for i in 0..n {
                for c in 0..ch {
                    let v = audio.data[i * ch + c] as f32 * (1.0 / 32768.0);
                    samples.push(v);
                }
            }
            g.window.push(Chunk {
                start_frame: 0,
                sample_rate: audio.rate,
                channels: ch as u16,
                samples,
            });
        }
        Ok(())
    }
}

pub type SharedMobileEngine = Arc<MobileEngine>;

// -------------------- C ABI (Android / iOS) --------------------

#[no_mangle]
pub extern "C" fn tp7m_create(out_rate: u32) -> *mut MobileEngine {
    Box::into_raw(Box::new(MobileEngine::new(out_rate)))
}

/// # Safety
/// `ptr` must be null or a value from `tp7m_create`.
#[no_mangle]
pub unsafe extern "C" fn tp7m_destroy(ptr: *mut MobileEngine) {
    if !ptr.is_null() {
        drop(Box::from_raw(ptr));
    }
}

/// # Safety
/// `ptr` valid engine; `path` UTF-8 C string.
#[no_mangle]
pub unsafe extern "C" fn tp7m_open(ptr: *mut MobileEngine, path: *const libc_char) -> i32 {
    if ptr.is_null() || path.is_null() {
        return -1;
    }
    let s = match cstr(path) {
        Some(s) => s,
        None => return -1,
    };
    match (*ptr).open(Path::new(&s)) {
        Ok(()) => 0,
        Err(_) => -1,
    }
}

#[no_mangle]
pub unsafe extern "C" fn tp7m_play(ptr: *mut MobileEngine) {
    if !ptr.is_null() {
        (*ptr).play();
    }
}
#[no_mangle]
pub unsafe extern "C" fn tp7m_pause(ptr: *mut MobileEngine) {
    if !ptr.is_null() {
        (*ptr).pause();
    }
}
#[no_mangle]
pub unsafe extern "C" fn tp7m_stop(ptr: *mut MobileEngine) {
    if !ptr.is_null() {
        (*ptr).stop();
    }
}
#[no_mangle]
pub unsafe extern "C" fn tp7m_seek(ptr: *mut MobileEngine, secs: f64) {
    if !ptr.is_null() {
        (*ptr).seek_secs(secs);
    }
}
#[no_mangle]
pub unsafe extern "C" fn tp7m_set_speed(ptr: *mut MobileEngine, s: f64) {
    if !ptr.is_null() {
        (*ptr).set_speed(s);
    }
}
#[no_mangle]
pub unsafe extern "C" fn tp7m_set_reverse(ptr: *mut MobileEngine, r: i32) {
    if !ptr.is_null() {
        (*ptr).set_reverse(r != 0);
    }
}
#[no_mangle]
pub unsafe extern "C" fn tp7m_set_volume(ptr: *mut MobileEngine, v: f32) {
    if !ptr.is_null() {
        (*ptr).set_volume(v);
    }
}
#[no_mangle]
pub unsafe extern "C" fn tp7m_set_motor(ptr: *mut MobileEngine, m: f64) {
    if !ptr.is_null() {
        (*ptr).set_motor(m);
    }
}
#[no_mangle]
pub unsafe extern "C" fn tp7m_release_window(ptr: *mut MobileEngine) {
    if !ptr.is_null() {
        (*ptr).release_window();
    }
}
#[no_mangle]
pub unsafe extern "C" fn tp7m_position(ptr: *mut MobileEngine) -> f64 {
    if ptr.is_null() {
        0.0
    } else {
        (*ptr).position_secs()
    }
}
#[no_mangle]
pub unsafe extern "C" fn tp7m_window_bytes(ptr: *mut MobileEngine) -> u64 {
    if ptr.is_null() {
        0
    } else {
        (*ptr).window_bytes() as u64
    }
}

/// Feed interleaved f32 samples. `start_frame` is absolute source frame index.
/// # Safety
/// `samples` must have `n_frames * channels` floats.
#[no_mangle]
pub unsafe extern "C" fn tp7m_feed(
    ptr: *mut MobileEngine,
    start_frame: u64,
    sample_rate: u32,
    channels: u16,
    samples: *const f32,
    n_frames: u32,
) -> i32 {
    if ptr.is_null() || samples.is_null() || channels == 0 {
        return -1;
    }
    let n = n_frames as usize * channels as usize;
    let slice = std::slice::from_raw_parts(samples, n);
    (*ptr).feed_chunk(Chunk {
        start_frame,
        sample_rate,
        channels,
        samples: slice.to_vec(),
    });
    0
}

/// Render into interleaved f32 buffer.
/// # Safety
/// `out` length >= n_frames * channels.
#[no_mangle]
pub unsafe extern "C" fn tp7m_render(
    ptr: *mut MobileEngine,
    out: *mut f32,
    n_frames: u32,
    channels: u32,
) {
    if ptr.is_null() || out.is_null() {
        return;
    }
    let ch = channels.max(1) as usize;
    let slice = std::slice::from_raw_parts_mut(out, n_frames as usize * ch);
    (*ptr).render(slice, ch);
}

// minimal C str without libc dep
type libc_char = i8;
unsafe fn cstr(p: *const libc_char) -> Option<String> {
    if p.is_null() {
        return None;
    }
    let mut len = 0usize;
    while *p.add(len) != 0 {
        len += 1;
        if len > 4096 {
            return None;
        }
    }
    let bytes = std::slice::from_raw_parts(p as *const u8, len);
    String::from_utf8(bytes.to_vec()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine_chunk(start: u64, frames: usize, sr: u32) -> Chunk {
        let mut samples = Vec::with_capacity(frames * 2);
        for i in 0..frames {
            let t = (start + i as u64) as f32 / sr as f32;
            let v = (t * 440.0 * std::f32::consts::TAU).sin() * 0.25;
            samples.push(v);
            samples.push(v);
        }
        Chunk {
            start_frame: start,
            sample_rate: sr,
            channels: 2,
            samples,
        }
    }

    #[test]
    fn window_trims_to_30s() {
        let eng = MobileEngine::new(48000);
        eng.set_total_frames(48000 * 120);
        // feed 60 seconds of audio in 2.5 s chunks
        let sr = 48000u32;
        let chunk_frames = (CHUNK_SECS * sr as f64) as u64;
        for i in 0..24 {
            eng.feed_chunk(sine_chunk(i * chunk_frames, chunk_frames as usize, sr));
        }
        let bytes = eng.window_bytes();
        // ~30 s stereo f32 = 30 * 48000 * 2 * 4 ≈ 11.5 MB, allow some slack
        assert!(bytes < 14 * 1024 * 1024, "window too big: {bytes}");
        assert!(bytes > 1_000_000, "window unexpectedly empty");
    }

    #[test]
    fn release_frees_ram() {
        let eng = MobileEngine::new(44100);
        eng.feed_chunk(sine_chunk(0, 44100 * 10, 44100));
        assert!(eng.window_bytes() > 0);
        eng.release_window();
        assert_eq!(eng.window_bytes(), 0);
    }

    #[test]
    fn render_advances() {
        let eng = MobileEngine::new(44100);
        eng.feed_chunk(sine_chunk(0, 44100 * 5, 44100));
        eng.set_total_frames(44100 * 5);
        eng.play();
        let mut buf = vec![0f32; 44100 * 2]; // 1 s stereo
        eng.render(&mut buf, 2);
        assert!(eng.position_secs() > 0.5);
        assert!(buf.iter().any(|s| s.abs() > 0.01));
    }
}
