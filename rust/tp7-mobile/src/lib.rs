//! Streaming-first TP-7 engine for mobile.
//!
//! Design goals:
//! - **Low RAM**: ~18 s sliding window of **i16** PCM (~3–4 MB stereo @ 44.1 kHz), not the whole file
//! - **Fast**: no heap alloc in the audio render path; parking_lot mutex; short critical sections
//! - **Full features**: speed, reverse, pitch (simple rate-coupled), MOTOR wind, loop modes, cues

mod stream;

use parking_lot::Mutex;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use thiserror::Error;

pub use stream::{start_stream, StreamHandle};

/// Keep only this many seconds of decoded audio around the playhead.
pub const WINDOW_SECS: f64 = 18.0;
/// Decode ahead of the playhead so scrubbing / wind-up never underruns.
pub const PREFETCH_SECS: f64 = 6.0;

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
    /// Interleaved PCM, i16 — half the RAM of f32, plenty for phone speakers.
    pub samples: Vec<i16>,
}

impl Chunk {
    pub fn frames(&self) -> usize {
        self.samples.len() / self.channels.max(1) as usize
    }
    pub fn end_frame(&self) -> u64 {
        self.start_frame + self.frames() as u64
    }
    #[inline]
    fn sample_f32(&self, frame: usize, ch: usize) -> f32 {
        let i = frame * self.channels as usize + ch;
        if i < self.samples.len() {
            self.samples[i] as f32 * (1.0 / 32768.0)
        } else {
            0.0
        }
    }
}

#[derive(Debug, Default)]
pub struct WindowBuffer {
    pub chunks: VecDeque<Chunk>,
    pub max_frames: u64,
}

impl WindowBuffer {
    pub fn new(sample_rate: u32) -> Self {
        let max_frames = (WINDOW_SECS * sample_rate as f64) as u64;
        Self {
            chunks: VecDeque::new(),
            max_frames: max_frames.max(1),
        }
    }

    pub fn push(&mut self, chunk: Chunk) {
        if self.max_frames == 0 && chunk.sample_rate > 0 {
            self.max_frames = (WINDOW_SECS * chunk.sample_rate as f64) as u64;
        }
        while self
            .chunks
            .back()
            .map(|c| c.start_frame >= chunk.start_frame)
            .unwrap_or(false)
        {
            self.chunks.pop_back();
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

    pub fn trim_to_pos(&mut self, pos: u64, behind: u64, ahead_max: u64) {
        let lo = pos.saturating_sub(behind);
        let hi = pos.saturating_add(ahead_max);
        while self.chunks.front().map(|c| c.end_frame() < lo).unwrap_or(false) {
            self.chunks.pop_front();
        }
        while self.chunks.back().map(|c| c.start_frame > hi).unwrap_or(false) {
            self.chunks.pop_back();
        }
    }

    #[inline]
    pub fn sample(&self, frame: u64, ch: usize) -> Option<f32> {
        for c in &self.chunks {
            if frame >= c.start_frame && frame < c.end_frame() {
                let rel = (frame - c.start_frame) as usize;
                let ch = ch.min(c.channels.saturating_sub(1) as usize);
                return Some(c.sample_f32(rel, ch));
            }
        }
        None
    }

    #[inline]
    pub fn sample_interp(&self, x: f64, ch: usize) -> f32 {
        if x < 0.0 {
            return 0.0;
        }
        let i0 = x.floor() as u64;
        let t = (x - i0 as f64) as f32;
        let a = self.sample(i0, ch).unwrap_or(0.0);
        let b = self.sample(i0 + 1, ch).unwrap_or(a);
        a + (b - a) * t
    }

    pub fn clear(&mut self) {
        self.chunks.clear();
    }

    pub fn approx_bytes(&self) -> usize {
        self.chunks.iter().map(|c| c.samples.len() * 2 + 64).sum()
    }

    pub fn coverage(&self) -> Option<(u64, u64)> {
        let a = self.chunks.front()?.start_frame;
        let b = self.chunks.back()?.end_frame();
        Some((a, b))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoopMode {
    Off,
    All,
    One,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WheelMode {
    Seek,
    Speed,
    Scratch,
}
impl WheelMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Seek => "SEEK",
            Self::Speed => "SPEED",
            Self::Scratch => "SCRATCH",
        }
    }
}

struct MotorAnim {
    from: f64,
    to: f64,
    t: f64,
    dur: f64,
    pause_after: bool,
}

pub struct MobileEngine {
    inner: Mutex<MobileInner>,
}

struct MobileInner {
    path: Option<PathBuf>,
    window: WindowBuffer,
    sample_rate: u32,
    channels: u16,
    pos: f64,
    total_frames: Option<u64>,
    playing: bool,
    speed: f64,
    pitch_semis: f64,
    reverse: bool,
    volume: f32,
    motor: f64,
    motor_anim: Option<MotorAnim>,
    tape_stop: bool,
    loop_mode: LoopMode,
    wheel: WheelMode,
    cues: Vec<f64>,
    level: [f32; 2],
    ended: bool,
    out_rate: f64,
    title: String,
    seek_request: Option<f64>,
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
                pitch_semis: 0.0,
                reverse: false,
                volume: 0.85,
                motor: 1.0,
                motor_anim: None,
                tape_stop: false,
                loop_mode: LoopMode::Off,
                wheel: WheelMode::Seek,
                cues: vec![],
                level: [0.0; 2],
                ended: false,
                out_rate: out_rate.max(1) as f64,
                title: String::new(),
                seek_request: None,
            }),
        }
    }

    pub fn open(&self, path: &Path) -> Result<(), MobileError> {
        let mut g = self.inner.lock();
        g.path = Some(path.to_path_buf());
        g.title = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        g.window.clear();
        g.pos = 0.0;
        g.total_frames = None;
        g.playing = false;
        g.ended = false;
        g.motor = 1.0;
        g.motor_anim = None;
        g.cues.clear();
        g.seek_request = Some(0.0);
        Ok(())
    }

    pub fn set_title(&self, t: impl Into<String>) {
        self.inner.lock().title = t.into();
    }
    pub fn title(&self) -> String {
        self.inner.lock().title.clone()
    }

    pub fn feed_chunk(&self, chunk: Chunk) {
        let mut g = self.inner.lock();
        if chunk.sample_rate > 0 {
            g.sample_rate = chunk.sample_rate;
            g.window.max_frames = (WINDOW_SECS * chunk.sample_rate as f64) as u64;
        }
        if chunk.channels > 0 {
            g.channels = chunk.channels;
        }
        g.window.push(chunk);
    }

    pub fn set_total_frames(&self, n: u64) {
        self.inner.lock().total_frames = if n == 0 { None } else { Some(n) };
    }

    pub fn play(&self) {
        let mut g = self.inner.lock();
        g.playing = true;
        g.ended = false;
    }
    pub fn pause(&self) {
        let mut g = self.inner.lock();
        g.playing = false;
        g.motor_anim = None;
        g.motor = 1.0;
    }

    pub fn toggle(&self, imm: bool) {
        let mut g = self.inner.lock();
        if g.tape_stop && !imm {
            if let Some(ref a) = g.motor_anim {
                if a.to == 0.0 {
                    let from = g.motor;
                    g.motor_anim = Some(MotorAnim {
                        from,
                        to: 1.0,
                        t: 0.0,
                        dur: 0.7 * (1.0 - from).max(0.05),
                        pause_after: false,
                    });
                    g.playing = true;
                    return;
                }
            }
            if g.playing {
                let from = g.motor;
                g.motor_anim = Some(MotorAnim {
                    from,
                    to: 0.0,
                    t: 0.0,
                    dur: 1.0 * from.max(0.05),
                    pause_after: true,
                });
                return;
            }
            g.motor = 0.0;
            g.playing = true;
            g.ended = false;
            g.motor_anim = Some(MotorAnim {
                from: 0.0,
                to: 1.0,
                t: 0.0,
                dur: 0.7,
                pause_after: false,
            });
            return;
        }
        g.motor_anim = None;
        g.motor = 1.0;
        g.playing = !g.playing;
        if g.playing {
            g.ended = false;
        }
    }

    pub fn stop(&self) {
        let mut g = self.inner.lock();
        g.playing = false;
        g.pos = 0.0;
        g.motor = 1.0;
        g.motor_anim = None;
        g.seek_request = Some(0.0);
    }

    pub fn seek_secs(&self, t: f64) {
        let mut g = self.inner.lock();
        let dur = g
            .total_frames
            .map(|n| n as f64 / g.sample_rate.max(1) as f64)
            .unwrap_or(0.0);
        let t = t.clamp(0.0, if dur > 0.0 { dur } else { t.max(0.0) });
        g.pos = t * g.sample_rate as f64;
        g.ended = false;
        g.seek_request = Some(t);
        g.window.clear();
    }

    pub fn take_seek_request(&self) -> Option<f64> {
        self.inner.lock().seek_request.take()
    }

    /// Non-consuming check so the stream thread does not drop seek targets.
    pub fn has_seek_request(&self) -> bool {
        self.inner.lock().seek_request.is_some()
    }

    /// Move playhead. Reloads the decoder only when the target is outside the
    /// buffered window (keeps seek/scratch responsive while dragging).
    pub fn scrub_secs(&self, t: f64) {
        let mut g = self.inner.lock();
        let rate = g.sample_rate.max(1) as f64;
        let dur = g
            .total_frames
            .map(|n| n as f64 / rate)
            .unwrap_or(0.0);
        let t = t.clamp(0.0, if dur > 0.0 { dur } else { t.max(0.0) });
        let frame = (t * rate) as u64;
        g.pos = t * rate;
        g.ended = false;
        let outside = match g.window.coverage() {
            Some((a, b)) => frame < a.saturating_sub(rate as u64 / 4) || frame + 1 > b,
            None => true,
        };
        if outside {
            g.seek_request = Some(t);
            g.window.clear();
        }
    }

    /// Degrees of platter rotation → seconds of audio for seek/scratch.
    pub fn wheel_nudge(&self, degrees: f64) {
        let mode = self.inner.lock().wheel;
        match mode {
            WheelMode::Seek => {
                let t = self.position_secs() + degrees / 12.0;
                self.scrub_secs(t);
            }
            WheelMode::Scratch => {
                let t = self.position_secs() + degrees / 200.0;
                self.scrub_secs(t);
            }
            WheelMode::Speed => {
                let mut g = self.inner.lock();
                g.speed = (g.speed * 2f64.powf(degrees / 360.0)).clamp(0.25, 4.0);
            }
        }
    }

    pub fn set_speed(&self, s: f64) {
        self.inner.lock().speed = s.clamp(0.001, 16.0);
    }
    pub fn speed(&self) -> f64 {
        self.inner.lock().speed
    }
    pub fn nudge_speed_semis(&self, semis: f64) {
        let mut g = self.inner.lock();
        g.speed = (g.speed * 2f64.powf(semis / 12.0)).clamp(0.001, 16.0);
    }

    pub fn set_pitch_semis(&self, s: f64) {
        self.inner.lock().pitch_semis = s.clamp(-24.0, 24.0);
    }
    pub fn pitch_semis(&self) -> f64 {
        self.inner.lock().pitch_semis
    }

    pub fn set_reverse(&self, r: bool) {
        self.inner.lock().reverse = r;
    }
    pub fn reverse(&self) -> bool {
        self.inner.lock().reverse
    }

    pub fn set_volume(&self, v: f32) {
        self.inner.lock().volume = v.clamp(0.0, 1.0);
    }
    pub fn volume(&self) -> f32 {
        self.inner.lock().volume
    }

    pub fn set_motor(&self, m: f64) {
        self.inner.lock().motor = m.clamp(0.0, 1.0);
    }
    pub fn motor(&self) -> f64 {
        self.inner.lock().motor
    }

    pub fn set_tape_stop(&self, on: bool) {
        let mut g = self.inner.lock();
        g.tape_stop = on;
        g.motor_anim = None;
        g.motor = 1.0;
    }
    pub fn tape_stop(&self) -> bool {
        self.inner.lock().tape_stop
    }
    pub fn toggle_tape_stop(&self) -> bool {
        let mut g = self.inner.lock();
        g.tape_stop = !g.tape_stop;
        g.motor_anim = None;
        g.motor = 1.0;
        g.tape_stop
    }

    pub fn cycle_loop(&self) -> LoopMode {
        let mut g = self.inner.lock();
        g.loop_mode = match g.loop_mode {
            LoopMode::Off => LoopMode::All,
            LoopMode::All => LoopMode::One,
            LoopMode::One => LoopMode::Off,
        };
        g.loop_mode
    }
    pub fn loop_mode(&self) -> LoopMode {
        self.inner.lock().loop_mode
    }

    pub fn cycle_wheel(&self) -> WheelMode {
        let mut g = self.inner.lock();
        g.wheel = match g.wheel {
            WheelMode::Seek => WheelMode::Speed,
            WheelMode::Speed => WheelMode::Scratch,
            WheelMode::Scratch => WheelMode::Seek,
        };
        g.wheel
    }
    pub fn wheel_mode(&self) -> WheelMode {
        self.inner.lock().wheel
    }

    pub fn add_cue(&self) {
        let mut g = self.inner.lock();
        let t = g.pos / g.sample_rate.max(1) as f64;
        if !g.cues.iter().any(|c| (c - t).abs() < 0.25) {
            g.cues.push(t);
            g.cues.sort_by(|a, b| a.partial_cmp(b).unwrap());
        }
    }
    pub fn cues(&self) -> Vec<f64> {
        self.inner.lock().cues.clone()
    }
    pub fn jump_cue(&self, dir: i32) {
        let mut g = self.inner.lock();
        if g.cues.is_empty() {
            return;
        }
        let t = g.pos / g.sample_rate.max(1) as f64;
        let idx = if dir >= 0 {
            g.cues.iter().position(|c| *c > t + 0.3).unwrap_or(0)
        } else {
            let mut i = -1i64;
            for (k, c) in g.cues.iter().enumerate() {
                if *c < t - 0.5 {
                    i = k as i64;
                }
            }
            if i < 0 {
                g.cues.len() - 1
            } else {
                i as usize
            }
        };
        let to = g.cues[idx];
        drop(g);
        self.seek_secs(to);
    }

    pub fn release_window(&self) {
        let mut g = self.inner.lock();
        g.window.clear();
    }

    pub fn position_secs(&self) -> f64 {
        let g = self.inner.lock();
        g.pos / g.sample_rate.max(1) as f64
    }

    pub fn duration_secs(&self) -> f64 {
        let g = self.inner.lock();
        g.total_frames
            .map(|n| n as f64 / g.sample_rate.max(1) as f64)
            .unwrap_or(0.0)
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

    pub fn channels(&self) -> u16 {
        self.inner.lock().channels
    }

    pub fn took_ended(&self) -> bool {
        let mut g = self.inner.lock();
        let e = g.ended;
        if e {
            g.ended = false;
        }
        e
    }

    /// Advance MOTOR animation — copy fields first to avoid E0499 double-borrow.
    pub fn tick_motor(&self, dt: f64) {
        let mut g = self.inner.lock();
        let Some(a) = g.motor_anim.as_ref() else {
            return;
        };
        let from = a.from;
        let to = a.to;
        let dur = a.dur;
        let pause_after = a.pause_after;
        let t = a.t + dt;
        let u = if dur > 0.0 {
            (t / dur).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let mm = if to == 0.0 {
            from * (1.0 - u)
        } else {
            from + (to - from) * (1.0 - (1.0 - u) * (1.0 - u))
        };
        g.motor = mm;
        if u >= 1.0 {
            g.motor_anim = None;
            if pause_after {
                g.playing = false;
            }
            g.motor = 1.0;
        } else if let Some(ref mut a) = g.motor_anim {
            a.t = t;
        }
    }

    /// Fill interleaved float output. Preserves stereo (L/R) when channels >= 2.
    pub fn render(&self, out: &mut [f32], ch: usize) {
        let ch = ch.max(1);
        let mut g = self.inner.lock();
        out.fill(0.0);
        if !g.playing {
            g.level = [0.0; 2];
            return;
        }
        let nfr = out.len() / ch;
        let src_rate = g.sample_rate.max(1) as f64;
        let step_base = src_rate / g.out_rate;
        let pitch = 2f64.powf(g.pitch_semis / 12.0);
        let rate = (g.speed * g.motor.max(0.0) * pitch).clamp(0.0, 16.0);
        if rate < 1e-9 {
            g.level = [0.0; 2];
            return;
        }
        let dir = if g.reverse { -1.0 } else { 1.0 };
        let total = g.total_frames.map(|n| n as f64);
        let vol = g.volume;
        let src_ch = g.channels.max(1) as usize;
        let mut pk0 = 0f32;
        let mut pk1 = 0f32;

        for i in 0..nfr {
            if let Some(t) = total {
                if g.pos >= t && dir > 0.0 {
                    match g.loop_mode {
                        LoopMode::One => g.pos = 0.0,
                        LoopMode::All | LoopMode::Off => {
                            g.playing = false;
                            g.ended = true;
                            g.pos = t;
                            break;
                        }
                    }
                }
                if g.pos <= 0.0 && dir < 0.0 {
                    g.playing = false;
                    g.ended = true;
                    g.pos = 0.0;
                    break;
                }
            }
            let l = g.window.sample_interp(g.pos, 0);
            let r = if src_ch > 1 {
                g.window.sample_interp(g.pos, 1)
            } else {
                l
            };
            g.pos += dir * rate * step_base;
            if let Some(t) = total {
                g.pos = g.pos.clamp(0.0, t);
            }
            pk0 = pk0.max(l.abs());
            pk1 = pk1.max(r.abs());
            let o = &mut out[i * ch..i * ch + ch];
            if ch == 1 {
                o[0] = 0.5 * (l + r) * vol;
            } else {
                o[0] = l * vol;
                o[1] = r * vol;
                for k in 2..ch {
                    o[k] = 0.0;
                }
            }
        }
        g.level = [pk0.min(1.0), pk1.min(1.0)];

        let behind = (8.0 * src_rate) as u64;
        let ahead = (WINDOW_SECS * src_rate) as u64;
        let pos_u = g.pos.max(0.0) as u64;
        g.window.trim_to_pos(pos_u, behind, ahead);
    }
}
