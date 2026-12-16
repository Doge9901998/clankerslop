//! Buffer engine: varispeed playback (any speed 0.001x..10000x, forwards or backwards, read straight from
//! the decoded buffer: no reversed copy needed), then the pitch shifter, then volume. Runs on the audio thread.
use crate::shifter::Shifter;
use std::sync::Arc;

pub const SMIN: f64 = 0.001;
pub const SMAX: f64 = 1.0e4;
pub const PMAX: f64 = 240.0;

/// Decoded audio, interleaved 16-bit (half the memory of f32; plenty for playback).
pub struct Audio {
    pub channels: usize,
    pub rate: u32,
    pub data: Vec<i16>,
}

impl Audio {
    pub fn from_f32(channels: usize, rate: u32, s: &[f32]) -> Self {
        Audio {
            channels,
            rate,
            data: s
                .iter()
                .map(|v| (v.clamp(-1.0, 1.0) * 32767.0).round() as i16)
                .collect(),
        }
    }
    pub fn frames(&self) -> usize {
        if self.channels == 0 {
            0
        } else {
            self.data.len() / self.channels
        }
    }
    pub fn duration(&self) -> f64 {
        self.frames() as f64 / self.rate.max(1) as f64
    }
    #[inline]
    fn at(&self, i: i64, c: usize) -> f32 {
        let n = self.frames() as i64;
        if n <= 0 || self.channels == 0 {
            return 0.0;
        }
        let i = i.clamp(0, n - 1) as usize;
        self.data[i * self.channels + c] as f32 * (1.0 / 32768.0)
    }
    /// Catmull-Rom interpolation at fractional frame x.
    #[inline]
    fn cubic(&self, x: f64, c: usize) -> f32 {
        let i = x.floor();
        let t = (x - i) as f32;
        let i = i as i64;
        let (a, b, cc, d) = (
            self.at(i - 1, c),
            self.at(i, c),
            self.at(i + 1, c),
            self.at(i + 2, c),
        );
        b + 0.5
            * t
            * (cc - a
                + t * (2.0 * a - 5.0 * b + 4.0 * cc - d
                    + t * (3.0 * (b - cc) + d - a)))
    }
}

/// What the engine is asked to do right now (derived from the controls).
#[derive(Clone, Copy, Debug)]
pub struct Plan {
    pub s: f64, // playback rate (always >= 0)
    pub d: f64, // direction +1 / -1
    pub q: f64, // pitch ratio the shifter has to apply on top of the varispeed
}

pub struct Engine {
    pub audio: Option<Arc<Audio>>,
    /// playhead in source frames
    pub pos: f64,
    pub on: bool,
    pub speed: f64,
    pub pst: f64,
    pub tape: bool,
    pub rev: bool,
    /// shuttle override: signed rate (lever, scratch, tape scrub)
    pub ov: Option<f64>,
    /// tape-stop motor factor, 1 = full speed, 0 = stopped (MOTOR secret)
    pub mm: f64,
    pub scratching: bool,
    pub vol: f32,
    /// set when playback ran off an end by itself: Some(true) = end reached going forwards
    pub ended: Option<bool>,
    /// peak level of the last block, per channel, 0..1 (before volume)
    pub level: [f32; 2],
    out_rate: f64,
    s_cur: f64,
    wet: f32,
    shifter: Shifter,
}

impl Engine {
    pub fn new(out_rate: u32) -> Self {
        Engine {
            audio: None,
            pos: 0.0,
            on: false,
            speed: 1.0,
            pst: 0.0,
            tape: false,
            rev: false,
            ov: None,
            mm: 1.0,
            scratching: false,
            vol: 0.8,
            ended: None,
            level: [0.0; 2],
            out_rate: out_rate.max(1) as f64,
            s_cur: 1.0,
            wet: 0.0,
            shifter: Shifter::new(out_rate as f64),
        }
    }

    pub fn set_audio(&mut self, a: Option<Arc<Audio>>) {
        self.audio = a;
        self.pos = 0.0;
        self.on = false;
        self.ended = None;
        self.shifter.clear();
    }
    pub fn out_rate(&self) -> f64 {
        self.out_rate
    }
    pub fn src_rate(&self) -> f64 {
        self.audio
            .as_ref()
            .map(|a| a.rate as f64)
            .unwrap_or(self.out_rate)
    }
    pub fn dur(&self) -> f64 {
        self.audio.as_ref().map(|a| a.duration()).unwrap_or(0.0)
    }
    /// playhead in seconds
    pub fn time(&self) -> f64 {
        self.pos / self.src_rate()
    }
    pub fn set_time(&mut self, t: f64) {
        self.pos = (t.max(0.0) * self.src_rate())
            .min(self.audio.as_ref().map(|a| a.frames() as f64).unwrap_or(0.0));
    }

    /// Same maths as the web version's plan(): rate, direction and the pitch ratio left for the shifter.
    ///
    /// `mm` (MOTOR / tape-stop) scales speed and pitch together so the motor winds down/up
    /// like a real deck. `mm` may be 0 (fully stopped while still "on" during the animation).
    pub fn plan(&self) -> Plan {
        let (s, d, m);
        if let Some(v) = self.ov {
            s = v.abs();
            d = if v < 0.0 { -1.0 } else { 1.0 };
            m = 1.0;
        } else {
            // Allow true 0 so the tape motor can stop completely.
            m = self.mm.clamp(0.0, 1.0);
            s = self.speed * m;
            d = if self.rev { -1.0 } else { 1.0 };
        }
        // When the motor is fully down, keep direction but zero rate (silence, playhead holds).
        if s < 1e-12 {
            return Plan {
                s: 0.0,
                d,
                q: 1.0,
            };
        }
        let s = s.clamp(SMIN, SMAX);
        // Pitch: scale with motor factor so wind-down drops pitch (tape style).
        // Pitch-shifter ratio q stays independent of mm (both numerator and rate scale).
        let p = (if self.tape || self.scratching { s } else { m }) * 2f64.powf(self.pst / 12.0);
        Plan {
            s,
            d,
            q: (p / s).clamp(1e-6, 1e6),
        }
    }

    /// Fill `out` (interleaved, `ch` channels per frame) with audio.
    pub fn render(&mut self, out: &mut [f32], ch: usize) {
        let ch = ch.max(1);
        out.fill(0.0);
        let audio = match (&self.audio, self.on) {
            (Some(a), true) if a.frames() > 0 => a.clone(),
            _ => {
                self.level = [0.0; 2];
                return;
            }
        };
        let plan = self.plan();
        // Rate zero: hold playhead. While scratching, emit the still sample under the
        // needle so scrub/scratch is audible; pure motor-stop stays silent.
        if plan.s <= 0.0 {
            self.s_cur = 0.0;
            if self.scratching {
                let vol = self.vol;
                let l = audio.cubic(self.pos, 0) * vol;
                let r = if audio.channels > 1 {
                    audio.cubic(self.pos, 1) * vol
                } else {
                    l
                };
                self.level = [l.abs(), r.abs()];
                let frames = out.len() / ch;
                for f in 0..frames {
                    let o = &mut out[f * ch..f * ch + ch];
                    if ch == 1 {
                        o[0] = (l + r) * 0.5;
                    } else {
                        o[0] = l;
                        o[1] = r;
                        for x in o.iter_mut().skip(2) {
                            *x = 0.0;
                        }
                    }
                }
            } else {
                self.level = [0.0; 2];
            }
            return;
        }
        let nfr = audio.frames() as f64;
        let step_base = audio.rate as f64 / self.out_rate;
        let shift_on = plan.q.log2().abs() > 0.002;
        let wet_target = if shift_on { 1.0f32 } else { 0.0 };
        // one-pole smoothing, ~12 ms: no zipper noise when the rate changes (motor, scratch chase)
        let a_s = 1.0 - (-1.0 / (0.012 * self.out_rate)).exp();
        let a_w = 1.0 - (-1.0 / (0.010 * self.out_rate)).exp() as f32;
        let vol = self.vol;
        let (mut pk0, mut pk1) = (0f32, 0f32);
        let frames = out.len() / ch;
        for f in 0..frames {
            if self.pos >= nfr && plan.d > 0.0 || self.pos <= 0.0 && plan.d < 0.0 {
                self.on = false;
                self.pos = if plan.d > 0.0 { nfr } else { 0.0 };
                self.ended = Some(plan.d > 0.0);
                break;
            }
            self.s_cur += (plan.s - self.s_cur) * a_s;
            let l = audio.cubic(self.pos, 0);
            let r = if audio.channels > 1 {
                audio.cubic(self.pos, 1)
            } else {
                l
            };
            self.pos += plan.d * self.s_cur * step_base;
            self.pos = self.pos.clamp(0.0, nfr);
            self.wet += (wet_target - self.wet) * a_w;
            let (sl, sr) = self.shifter.process(l, r, plan.q);
            let (ol, or) = (
                l * (1.0 - self.wet) + sl * self.wet,
                r * (1.0 - self.wet) + sr * self.wet,
            );
            pk0 = pk0.max(ol.abs());
            pk1 = pk1.max(or.abs());
            let o = &mut out[f * ch..f * ch + ch];
            if ch == 1 {
                o[0] = 0.5 * (ol + or) * vol;
            } else {
                o[0] = ol * vol;
                o[1] = or * vol;
            }
        }
        self.level = [pk0.min(1.0), pk1.min(1.0)];
    }
}
