//! Streaming-first audio engine for mobile.
//!
//! Never holds a full decoded PCM buffer. Uses a sliding ~30 s window
//! for reverse/scrub; call release_window() when paused/backgrounded.
//! Lyric Link + MOTOR stay in tp7-core.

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
            max_frames,
        }
    }

    pub fn push(&mut self, chunk: Chunk) {
        self.chunks.push_back(chunk);
        self.trim();
    }

    fn trim(&mut self) {
        if self.chunks.is_empty() {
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
                let idx = i * channels + ch.min(channels - 1);
                return c.samples.get(idx).copied();
            }
        }
        None
    }

    pub fn clear(&mut self) {
        self.chunks.clear();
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
    pos: u64,
    total_frames: Option<u64>,
    playing: bool,
    speed: f64,
    reverse: bool,
    volume: f64,
    motor: f64,
}

impl MobileEngine {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(MobileInner {
                path: None,
                window: WindowBuffer::default(),
                sample_rate: 44100,
                channels: 2,
                pos: 0,
                total_frames: None,
                playing: false,
                speed: 1.0,
                reverse: false,
                volume: 0.85,
                motor: 1.0,
            }),
        }
    }

    pub fn open(&self, path: &Path) -> Result<(), MobileError> {
        let mut g = self.inner.lock();
        g.path = Some(path.to_path_buf());
        g.window.clear();
        g.pos = 0;
        g.total_frames = None;
        g.playing = false;
        Ok(())
    }

    pub fn play(&self) {
        self.inner.lock().playing = true;
    }
    pub fn pause(&self) {
        self.inner.lock().playing = false;
    }
    pub fn stop(&self) {
        let mut g = self.inner.lock();
        g.playing = false;
        g.pos = 0;
    }
    pub fn seek_secs(&self, t: f64) {
        let mut g = self.inner.lock();
        let sr = g.sample_rate as f64;
        g.pos = (t.max(0.0) * sr) as u64;
    }
    pub fn set_speed(&self, s: f64) {
        self.inner.lock().speed = s;
    }
    pub fn set_reverse(&self, r: bool) {
        self.inner.lock().reverse = r;
    }
    pub fn set_volume(&self, v: f64) {
        self.inner.lock().volume = v.clamp(0.0, 1.0);
    }
    pub fn set_motor(&self, m: f64) {
        self.inner.lock().motor = m;
    }

    /// Drop the window (call when backgrounded / paused ~20 s) to free RAM.
    pub fn release_window(&self) {
        self.inner.lock().window.clear();
    }

    pub fn position_secs(&self) -> f64 {
        let g = self.inner.lock();
        g.pos as f64 / g.sample_rate.max(1) as f64
    }
}

pub type SharedMobileEngine = Arc<MobileEngine>;
