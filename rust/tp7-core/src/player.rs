//! Player: playlist, loop/shuffle, cues, wheel, lever, scratch, MOTOR tape-stop.
use crate::engine::{Engine, PMAX, SMAX, SMIN};
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    pub title: String,
    pub src: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LoopMode {
    Off,
    All,
    One,
    Shuffle,
}
impl LoopMode {
    pub fn next(self) -> Self {
        match self {
            Self::Off => Self::All,
            Self::All => Self::One,
            Self::One => Self::Shuffle,
            Self::Shuffle => Self::Off,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "LOOP: OFF",
            Self::All => "LOOP: ALL",
            Self::One => "LOOP: ONE",
            Self::Shuffle => "SHUFFLE",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WheelMode {
    Seek,
    Speed,
    Scratch,
}
impl WheelMode {
    pub fn next(self) -> Self {
        match self {
            Self::Seek => Self::Speed,
            Self::Speed => Self::Scratch,
            Self::Scratch => Self::Seek,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Seek => "SEEK",
            Self::Speed => "SPEED",
            Self::Scratch => "SCRATCH",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ab {
    Off,
    In,
    On,
}

struct Motor {
    from: f64,
    to: f64,
    t: f64,
    dur: f64,
    pause_after: bool,
}
const TSD: f64 = 1.0;
const TSU: f64 = 0.7;
const SCR: f64 = 200.0; // degrees of platter per second of audio while scratching

pub struct Player {
    pub eng: Arc<Mutex<Engine>>,
    pub tracks: Vec<Track>,
    pub cur: Option<usize>,
    pub lm: LoopMode,
    pub wm: WheelMode,
    pub cues: Vec<f64>,
    pub ab: Ab,
    pub loop_a: f64,
    pub loop_b: f64,
    pub tape_stop: bool,
    /// Lever/scratch temporarily forced transport while paused.
    shuttle_from_pause: bool,
    pub want_load: Option<usize>,
    pub autoplay_on_load: bool,
    pub resume_at: f64,
    pub flash: Option<(String, f64)>,
    pub msg: String,
    pub lever: f64,
    pub dragging: bool,
    pub platter_deg: f64,
    acc: f64,
    scr: bool,
    scr_a: f64,
    scr_a0: f64,
    scr_p: f64,
    wheel_v: f64,
    tape_scrub: bool,
    motor: Option<Motor>,
    bag: Vec<usize>,
    hist: Vec<usize>,
    rng: u64,
    ov_was_on: bool,
    pub has_audio: bool,
}

fn rnd(s: &mut u64) -> u64 {
    *s ^= *s << 13;
    *s ^= *s >> 7;
    *s ^= *s << 17;
    *s
}

impl Player {
    pub fn new(out_rate: u32) -> Self {
        Self {
            eng: Arc::new(Mutex::new(Engine::new(out_rate))),
            tracks: vec![],
            cur: None,
            lm: LoopMode::Off,
            wm: WheelMode::Seek,
            cues: vec![],
            ab: Ab::Off,
            loop_a: 0.0,
            loop_b: 0.0,
            tape_stop: false,
            shuttle_from_pause: false,
            want_load: None,
            autoplay_on_load: true,
            resume_at: 0.0,
            flash: None,
            msg: String::new(),
            lever: 0.0,
            dragging: false,
            platter_deg: 0.0,
            acc: 1.0,
            scr: false,
            scr_a: 0.0,
            scr_a0: 0.0,
            scr_p: 0.0,
            wheel_v: 0.0,
            tape_scrub: false,
            motor: None,
            bag: vec![],
            hist: vec![],
            rng: 0x9E3779B97F4A7C15,
            ov_was_on: false,
            has_audio: false,
        }
    }
    fn e(&self) -> std::sync::MutexGuard<'_, Engine> {
        self.eng.lock().unwrap_or_else(|p| p.into_inner())
    }
    pub fn seed(&mut self, s: u64) {
        self.rng = s | 1;
    }
    pub fn say(&mut self, s: &str) {
        self.flash = Some((s.to_string(), 0.9));
    }
    pub fn playing(&self) -> bool {
        let e = self.e();
        e.on && e.audio.is_some()
    }
    pub fn time(&self) -> f64 {
        self.e().time()
    }
    pub fn dur(&self) -> f64 {
        self.e().dur()
    }
    pub fn speed(&self) -> f64 {
        self.e().speed
    }
    /// MOTOR / tape-stop factor (1 = full, 0 = stopped).
    pub fn motor_factor(&self) -> f64 {
        self.e().mm.clamp(0.0, 1.0)
    }

    pub fn pitch(&self) -> f64 {
        self.e().pst
    }
    pub fn volume(&self) -> f32 {
        self.e().vol
    }
    pub fn reversed(&self) -> bool {
        self.e().rev
    }
    pub fn tape(&self) -> bool {
        self.e().tape
    }
    pub fn level(&self) -> [f32; 2] {
        self.e().level
    }
    pub fn running_back(&self) -> bool {
        let e = self.e();
        e.on && e.plan().d < 0.0
    }
    pub fn is_scratching(&self) -> bool {
        self.dragging && self.scr
    }
    pub fn title(&self) -> String {
        if let Some((f, _)) = &self.flash {
            return f.clone();
        }
        match self.cur {
            Some(i) if i < self.tracks.len() => self.tracks[i].title.clone(),
            _ => "NO TAPE".into(),
        }
    }
    pub fn status(&self) -> &'static str {
        let (on, back) = {
            let e = self.e();
            (e.on, e.plan().d < 0.0)
        };
        if on {
            if back {
                "REV"
            } else {
                "PLAY"
            }
        } else if self.cur.is_none() {
            "STOP"
        } else {
            "PAUSE"
        }
    }
    pub fn add(&mut self, t: Track, play: bool) {
        self.add_many(vec![t], play)
    }
    pub fn add_many(&mut self, list: Vec<Track>, play: bool) {
        if list.is_empty() {
            return;
        }
        let first = self.tracks.len();
        self.tracks.extend(list);
        if play || self.cur.is_none() {
            self.load(first, true);
        }
    }
    pub fn remove(&mut self, i: usize) {
        if i >= self.tracks.len() {
            return;
        }
        self.tracks.remove(i);
        self.bag.clear();
        self.hist.clear();
        match self.cur {
            Some(c) if c == i => {
                self.cur = None;
                self.stop_all();
            }
            Some(c) if i < c => self.cur = Some(c - 1),
            _ => {}
        }
    }
    fn stop_all(&mut self) {
        self.motor = None;
        self.want_load = None;
        self.has_audio = false;
        let mut e = self.e();
        e.on = false;
        e.ov = None;
        e.mm = 1.0;
        e.set_audio(None);
    }
    pub fn load(&mut self, i: usize, autoplay: bool) {
        if i >= self.tracks.len() {
            return;
        }
        self.cur = Some(i);
        if !self.bag.contains(&i) {
            self.bag.push(i);
        }
        self.stop_all();
        self.cues.clear();
        self.ab = Ab::Off;
        self.autoplay_on_load = autoplay;
        self.want_load = Some(i);
        self.msg = "Loading…".into();
    }
    pub fn audio_ready(&mut self, i: usize, a: Arc<crate::Audio>) {
        if self.cur != Some(i) {
            return;
        }
        self.msg.clear();
        self.has_audio = true;
        let at = std::mem::take(&mut self.resume_at);
        {
            let mut e = self.e();
            e.set_audio(Some(a));
            if at > 0.05 {
                let t = at.min((e.dur() - 0.05).max(0.0));
                e.set_time(t);
            }
        }
        if self.autoplay_on_load {
            if self.tape_stop {
                {
                    let mut e = self.e();
                    e.mm = 0.0;
                }
                self.play();
                self.motor_go(1.0, false);
            } else {
                self.play();
            }
        }
    }
    pub fn load_failed(&mut self, i: usize, why: &str) {
        if self.cur == Some(i) {
            self.msg = why.to_string();
            self.want_load = None;
        }
    }
    pub fn play(&mut self) {
        let mut e = self.e();
        if e.audio.is_none() {
            return;
        }
        let d = e.dur();
        if e.rev && e.time() <= 0.05 {
            e.set_time(d);
        }
        if !e.rev && e.time() >= d - 0.01 {
            e.set_time(0.0);
        }
        e.ended = None;
        e.on = true;
    }
    pub fn pause(&mut self) {
        self.motor = None;
        self.shuttle_from_pause = false;
        let mut e = self.e();
        e.on = false;
        e.mm = 1.0;
    }
    /// PLAY/PAUSE. MOTOR on: pause winds down (~1s), play winds up (~0.7s).
    pub fn toggle(&mut self, imm: bool) {
        if self.cur.is_none() {
            if !self.tracks.is_empty() {
                self.load(0, true);
            }
            return;
        }
        if !self.has_audio {
            return;
        }
        if self.tape_stop && !imm {
            if let Some(m) = &self.motor {
                if m.to == 0.0 {
                    self.motor_go(1.0, false);
                    return;
                }
                if m.to == 1.0 {
                    self.motor_go(0.0, true);
                    return;
                }
            }
            if self.playing() {
                self.motor_go(0.0, true);
                return;
            }
            {
                let mut e = self.e();
                e.mm = 0.0;
            }
            self.play();
            self.motor_go(1.0, false);
            return;
        }
        if self.motor.is_some() {
            self.motor_finish();
        }
        if self.playing() {
            self.pause()
        } else {
            self.play()
        }
    }
    pub fn stop_key(&mut self) {
        if self.cur.is_none() {
            return;
        }
        if self.motor.is_some() {
            self.motor_finish();
        }
        if self.playing() {
            self.toggle(true)
        } else {
            self.seek(0.0)
        }
    }
    pub fn seek(&mut self, t: f64) {
        let mut e = self.e();
        let d = e.dur();
        e.set_time(t.clamp(0.0, if d > 0.0 { d } else { t }));
        e.ended = None;
    }
    pub fn prev_key(&mut self) {
        if self.time() > 3.0 {
            self.seek(0.0)
        } else {
            self.step(-1)
        }
    }
    fn motor_go(&mut self, to: f64, pause_after: bool) {
        let from = self.e().mm.clamp(0.0, 1.0);
        let to = to.clamp(0.0, 1.0);
        if (to - from).abs() < 0.001 {
            self.motor = Some(Motor {
                from,
                to,
                t: 0.0,
                dur: 0.0,
                pause_after,
            });
            self.motor_finish();
            return;
        }
        let dur = if to < from {
            TSD * (from - to)
        } else {
            TSU * (to - from)
        };
        self.motor = Some(Motor {
            from,
            to,
            t: 0.0,
            dur: dur.max(0.05),
            pause_after,
        });
        if to > from || pause_after {
            let mut e = self.e();
            if e.audio.is_some() {
                e.on = true;
            }
        }
    }
    fn motor_finish(&mut self) {
        if let Some(m) = self.motor.take() {
            {
                let mut e = self.e();
                e.mm = m.to;
            }
            if m.pause_after {
                let mut e = self.e();
                e.on = false;
                e.mm = 1.0;
            }
        }
    }
    pub fn toggle_motor_feature(&mut self) {
        self.tape_stop = !self.tape_stop;
        if self.motor.is_some() {
            self.motor_finish();
        }
        self.say(if self.tape_stop {
            "MOTOR ON"
        } else {
            "MOTOR OFF"
        });
    }
    pub fn set_speed(&mut self, v: f64) {
        self.e().speed = ((v.clamp(SMIN, SMAX)) * 1e4).round() / 1e4;
    }
    pub fn nudge(&mut self, semis: f64) {
        let s = self.speed();
        self.set_speed(s * 2f64.powf(semis / 12.0));
    }
    pub fn set_pitch(&mut self, v: f64) {
        self.e().pst = (v.clamp(-PMAX, PMAX) * 100.0).round() / 100.0;
    }
    pub fn set_rev(&mut self, v: bool) {
        let mut e = self.e();
        e.rev = v;
        if e.on && v && e.time() <= 0.05 {
            let d = e.dur();
            e.set_time(d);
        }
        drop(e);
        self.say(if v { "REVERSE" } else { "FORWARD" });
    }
    pub fn toggle_tape(&mut self) {
        let mut e = self.e();
        e.tape = !e.tape;
    }
    pub fn set_volume(&mut self, v: f32) {
        let v = v.clamp(0.0, 1.0);
        self.e().vol = v;
        self.say(&format!("VOL {}", (v * 100.0).round() as i32));
    }
    pub fn cycle_loop(&mut self) {
        self.lm = self.lm.next();
        self.bag.clear();
        self.hist.clear();
        if let Some(c) = self.cur {
            self.bag.push(c);
        }
        self.say(self.lm.label());
    }
    fn pick(&mut self) -> usize {
        let c = self.cur;
        let n = self.tracks.len();
        let mut pool: Vec<usize> = (0..n).filter(|i| !self.bag.contains(i)).collect();
        if pool.is_empty() {
            self.bag.clear();
            if let Some(c) = c {
                self.bag.push(c);
            }
            pool = (0..n).filter(|i| Some(*i) != c).collect();
        }
        if pool.is_empty() {
            return 0;
        }
        pool[(rnd(&mut self.rng) % pool.len() as u64) as usize]
    }
    pub fn auto(&mut self) {
        if self.tracks.is_empty() {
            return;
        }
        if self.lm == LoopMode::One && self.cur.is_some() {
            self.seek(0.0);
            self.play();
            return;
        }
        self.step(1);
    }
    pub fn step(&mut self, d: i32) {
        let len = self.tracks.len() as i32;
        if len == 0 {
            return;
        }
        if self.lm == LoopMode::Shuffle && len > 1 {
            if d < 0 {
                while let Some(i) = self.hist.pop() {
                    if (i as i32) < len && Some(i) != self.cur {
                        return self.load(i, true);
                    }
                }
                return self.seek(0.0);
            }
            if let Some(c) = self.cur {
                self.hist.push(c);
                if self.hist.len() > 200 {
                    self.hist.remove(0);
                }
            }
            let p = self.pick();
            return self.load(p, true);
        }
        let c = self.cur.map(|c| c as i32).unwrap_or(-1);
        let n = c + d;
        if (0..len).contains(&n) {
            self.load(n as usize, true);
        } else if self.lm != LoopMode::Off {
            self.load(n.rem_euclid(len) as usize, true);
        } else if d > 0 {
            self.cur = None;
            self.stop_all();
        }
    }
    pub fn add_cue(&mut self) {
        if self.cur.is_none() {
            return;
        }
        let t = (self.time() * 100.0).round() / 100.0;
        if !self.cues.iter().any(|c| (c - t).abs() < 0.25) {
            self.cues.push(t);
            self.cues.sort_by(|a, b| a.partial_cmp(b).unwrap());
        }
        let i = self
            .cues
            .iter()
            .position(|c| (c - t).abs() < 0.25)
            .unwrap_or(0)
            + 1;
        self.say(&format!("CUE {}/{}", i, self.cues.len()));
    }
    pub fn clear_cues(&mut self) {
        self.cues.clear();
        self.say("CUES CLEARED");
    }
    pub fn jump_cue(&mut self, d: i32) {
        if self.cur.is_none() {
            return;
        }
        if self.cues.is_empty() {
            return self.say("NO CUES");
        }
        let t = self.time();
        let i = if d > 0 {
            self.cues.iter().position(|c| *c > t + 0.3).unwrap_or(0)
        } else {
            let mut i: i64 = -1;
            for (k, c) in self.cues.iter().enumerate() {
                if *c < t - 0.6 {
                    i = k as i64;
                }
            }
            if i < 0 {
                self.cues.len() - 1
            } else {
                i as usize
            }
        };
        self.seek(self.cues[i]);
        self.say(&format!("CUE {}/{}", i + 1, self.cues.len()));
    }
    pub fn ab_label(&self) -> String {
        match self.ab {
            Ab::Off => "A–B: OFF".into(),
            Ab::In => format!("A–B: IN {}", fmt_time(self.loop_a)),
            Ab::On => "A–B: ON".into(),
        }
    }
    pub fn ab_click(&mut self) {
        if self.cur.is_none() {
            return;
        }
        match self.ab {
            Ab::Off => {
                self.loop_a = self.time();
                self.ab = Ab::In;
                self.say("LOOP IN");
            }
            Ab::In => {
                let t = self.time();
                if t > self.loop_a + 0.1 {
                    self.loop_b = t;
                    self.ab = Ab::On;
                    self.say("LOOP ON");
                } else {
                    self.say("PLAY ON, SET OUT");
                }
            }
            Ab::On => {
                self.ab = Ab::Off;
                self.say("LOOP OFF");
            }
        }
    }
    pub fn cycle_wheel_mode(&mut self) {
        self.wm = self.wm.next();
        self.say(&format!("WHEEL: {}", self.wm.label()));
    }
    pub fn wheel_down(&mut self) {
        self.dragging = true;
        self.wheel_v = 0.0;
        self.acc = self.speed();
        self.scr = self.wm == WheelMode::Scratch && self.has_audio;
        if self.scr {
            self.scr_p = self.time();
            self.scr_a = self.scr_p * 30.0 + self.platter_deg;
            self.scr_a0 = self.scr_a;
        }
    }
    /// angle change in degrees, `dt` = seconds since the last move event
    pub fn wheel_move(&mut self, d: f64, dt: f64) {
        if dt > 0.0 {
            self.wheel_v = self.wheel_v * 0.5 + (d / dt.max(0.008)) * 0.5;
        }
        if self.scr {
            // Accumulate platter angle; tick chases position via velocity override.
            self.scr_a += d;
        } else {
            self.wheel_by(d);
        }
    }
    fn wheel_by(&mut self, d: f64) {
        if self.wm == WheelMode::Speed {
            self.platter_deg += d;
            self.acc = (self.acc * 2f64.powf(d / 360.0)).clamp(SMIN, SMAX);
            let a = self.acc;
            self.set_speed(a);
        } else if self.tape() && self.has_audio {
            // Tape + Seek: velocity scrub is applied in tick (tape_scrub).
            // Keep wheel_v from wheel_move; do not hard-seek.
        } else {
            // Digital seek: jump playhead.
            let t = self.time();
            self.seek(t + d / 12.0);
        }
    }
    pub fn wheel_up(&mut self) {
        if self.scr {
            self.platter_deg = self.scr_a - self.time() * 30.0;
            self.scr = false;
        }
        self.dragging = false;
        self.wheel_v = 0.0;
        self.tape_scrub = false;
    }
    pub fn wheel_scroll(&mut self, dy: f64) {
        if self.wm != WheelMode::Speed {
            let t = self.time();
            self.seek(t + dy / 40.0);
        } else {
            self.acc = self.speed();
            self.nudge(if dy < 0.0 { 1.0 } else { -1.0 });
            self.platter_deg -= dy / 4.0;
        }
    }
    pub fn platter_angle(&self) -> f64 {
        if self.scr && self.dragging {
            self.scr_a
        } else {
            self.time() * 30.0 + self.platter_deg
        }
    }
    pub fn tick(&mut self, dt: f64) {
        if let Some((_, ref mut t)) = self.flash {
            *t -= dt;
            if *t <= 0.0 {
                self.flash = None;
            }
        }
        let ended = self.e().ended.take();
        if let Some(fwd) = ended {
            let ov = self.e().ov.is_some();
            if !ov {
                if fwd {
                    self.auto();
                } else if self.lm == LoopMode::One {
                    let d = self.dur();
                    self.seek(d);
                    self.play();
                }
            }
        }
        if let Some(m) = &mut self.motor {
            m.t += dt;
            let u = if m.dur > 0.0 {
                (m.t / m.dur).clamp(0.0, 1.0)
            } else {
                1.0
            };
            let mm = if m.to == 0.0 {
                m.from * (1.0 - u)
            } else {
                m.from + (m.to - m.from) * (1.0 - (1.0 - u) * (1.0 - u))
            };
            let done = u >= 1.0;
            self.e().mm = mm;
            if done {
                self.motor_finish();
            }
        }
        if self.ab == Ab::On && !self.dragging && self.playing() {
            let (bk, t) = {
                let e = self.e();
                (e.plan().d < 0.0, e.time())
            };
            if if bk {
                t <= self.loop_a
            } else {
                t >= self.loop_b
            } {
                let to = if bk {
                    self.loop_b
                } else {
                    self.loop_a
                };
                self.seek(to);
            }
        }
        // shuttle: scratch / tape scrub / lever (matches main / older builds)
        if self.has_audio {
            let scrub = self.dragging && self.wm == WheelMode::Seek;
            if scrub && self.wheel_v.abs() > 0.0 {
                self.wheel_v *= 0.75f64.powf(dt * 60.0 / 4.0);
            }
            let scr = self.dragging && self.scr;
            self.e().scratching = scr;
            self.tape_scrub = scrub && self.tape();
            let mut r: Option<f64> = None;
            if scr {
                let dur = self.dur();
                let tgt = (self.scr_p + (self.scr_a - self.scr_a0) / SCR).clamp(0.0, dur);
                let mut v = ((tgt - self.time()) / 0.06).clamp(-16.0, 16.0);
                if v.abs() < 0.04 {
                    v = 0.0;
                }
                r = Some(v);
            } else if self.tape_scrub {
                // Tape mode seek: platter velocity drives rate (pitch follows).
                let mut v = self.wheel_v / 30.0;
                if v.abs() < 0.03 {
                    v = 0.0;
                }
                r = Some(v);
            } else if self.lever.abs() > 0.06 {
                let lp = self.lever;
                r = Some(if lp < 0.0 {
                    self.speed() * 2f64.powf(-lp * 4.0)
                } else {
                    -(2f64.powf(lp * 4.0))
                });
            }
            self.set_ov(r);
        }
    }

    fn set_ov(&mut self, v: Option<f64>) {
        let (cur_ov, was_on, pos, dur, rev) = {
            let e = self.e();
            (e.ov, e.on, e.time(), e.dur(), e.rev)
        };
        let mut v = v;
        if let Some(x) = v {
            if x > 0.0 && pos >= dur - 0.01 {
                v = Some(0.0);
            }
            if x < 0.0 && pos <= 0.01 {
                v = Some(0.0);
            }
        }
        if v == cur_ov {
            return;
        }
        if let (Some(a), Some(b)) = (v, cur_ov) {
            if a != 0.0 && b != 0.0 && a.signum() == b.signum() && (a - b).abs() < b.abs() * 0.01 {
                return;
            }
        }
        if cur_ov.is_none() && v.is_some() {
            self.ov_was_on = was_on;
        }
        self.e().ov = v;
        match v {
            None => {
                if self.ov_was_on {
                    let p = self.time();
                    if !rev && p >= dur - 0.01 {
                        self.e().on = false;
                        self.step(1);
                    } else if rev && p <= 0.01 {
                        self.pause();
                    } else {
                        self.e().on = true;
                    }
                } else {
                    self.pause();
                }
            }
            Some(x) if x == 0.0 => {
                // Hold needle (rate 0). Match main: transport off while frozen.
                self.e().on = false;
            }
            Some(_) => {
                self.e().on = true;
            }
        }
    }
}

pub fn fmt_time(t: f64) -> String {
    let t = t.max(0.0);
    let m = (t / 60.0).floor() as u32;
    let s = (t % 60.0).floor() as u32;
    format!("{m:02}:{s:02}")
}

pub fn fmt_counter(t: f64) -> String {
    let t = t.max(0.0);
    let h = (t / 3600.0).floor() as u32;
    let m = ((t % 3600.0) / 60.0).floor() as u32;
    let s = (t % 60.0).floor() as u32;
    if h > 0 {
        format!("{h}.{m:02}.{s:02}")
    } else {
        format!("{m:02}.{s:02}")
    }
}
