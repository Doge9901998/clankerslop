//! Player logic: playlist, loop / shuffle, cues, A-B loop, wheel, lever, scratch, tape-stop motor.
//! A port of the controls in the web version. The UI feeds events in and calls `tick(dt)` every frame.
use crate::engine::{Engine, PMAX, SMAX, SMIN};
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoopMode {
    Off,
    All,
    One,
    Shuffle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WheelMode {
    Seek,
    Speed,
    Scratch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ab {
    Off,
    SetA,
    On,
}

#[derive(Clone, Debug)]
pub struct Track {
    pub title: String,
    pub src: String,
}

struct Motor {
    from: f64,
    to: f64,
    t: f64,
    dur: f64,
    pause_after: bool,
}

const TSD: f64 = 1.0; // seconds to spin down from full speed
const TSU: f64 = 0.7; // seconds to wind up from standstill

pub struct Player {
    eng: Arc<Mutex<Engine>>,
    pub tracks: Vec<Track>,
    pub cur: Option<usize>,
    pub lm: LoopMode,
    pub wm: WheelMode,
    pub cues: Vec<f64>,
    pub ab: Ab,
    pub loop_a: f64,
    pub loop_b: f64,
    pub tape_stop: bool,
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
    cue_dur: f64,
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
        Player {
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
            cue_dur: 0.0,
            ov_was_on: false,
            has_audio: false,
        }
    }

    fn e(&self) -> std::sync::MutexGuard<'_, Engine> {
        self.eng.lock().unwrap_or_else(|p| p.into_inner())
    }
    pub fn engine(&self) -> Arc<Mutex<Engine>> {
        self.eng.clone()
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
    pub fn running_back(&self) -> bool {
        self.e().plan().d < 0.0
    }
    pub fn is_scratching(&self) -> bool {
        self.scr
    }
    pub fn level(&self) -> [f32; 2] {
        self.e().level
    }

    pub fn add(&mut self, t: Track, autoplay: bool) {
        self.tracks.push(t);
        if autoplay || self.cur.is_none() {
            let i = self.tracks.len() - 1;
            self.load(i, autoplay || self.cur.is_none());
        }
    }
    pub fn add_many(&mut self, list: Vec<Track>, autoplay: bool) {
        if list.is_empty() {
            return;
        }
        let start = self.tracks.len();
        self.tracks.extend(list);
        if autoplay || self.cur.is_none() {
            self.load(start, true);
        }
    }
    pub fn remove(&mut self, i: usize) {
        if i >= self.tracks.len() {
            return;
        }
        self.tracks.remove(i);
        self.bag.retain(|&x| x != i);
        for b in &mut self.bag {
            if *b > i {
                *b -= 1;
            }
        }
        self.hist.retain(|&x| x != i);
        for h in &mut self.hist {
            if *h > i {
                *h -= 1;
            }
        }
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
            self.play();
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
        let mut e = self.e();
        e.on = false;
        e.mm = 1.0;
    }
    /// PLAY / PAUSE. With MOTOR on: pause winds down, play winds up.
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
        let t = if self.tape_stop {
            "MOTOR ON"
        } else {
            "MOTOR OFF"
        };
        self.say(t);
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
        self.e().rev = v;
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
        self.lm = match self.lm {
            LoopMode::Off => LoopMode::All,
            LoopMode::All => LoopMode::One,
            LoopMode::One => LoopMode::Shuffle,
            LoopMode::Shuffle => LoopMode::Off,
        };
        self.say(match self.lm {
            LoopMode::Off => "LOOP OFF",
            LoopMode::All => "LOOP ALL",
            LoopMode::One => "LOOP ONE",
            LoopMode::Shuffle => "SHUFFLE",
        });
    }
    pub fn cycle_wheel_mode(&mut self) {
        self.wm = match self.wm {
            WheelMode::Seek => WheelMode::Speed,
            WheelMode::Speed => WheelMode::Scratch,
            WheelMode::Scratch => WheelMode::Seek,
        };
        self.say(match self.wm {
            WheelMode::Seek => "WHEEL: SEEK",
            WheelMode::Speed => "WHEEL: SPEED",
            WheelMode::Scratch => "WHEEL: SCRATCH",
        });
    }
    pub fn add_cue(&mut self) {
        let t = self.time();
        self.cues.push(t);
        self.say(&format!("CUE {}", self.cues.len()));
    }
    pub fn step(&mut self, dir: i32) {
        if self.tracks.is_empty() {
            return;
        }
        let n = self.tracks.len();
        let cur = self.cur.unwrap_or(0);
        if self.lm == LoopMode::Shuffle {
            if dir < 0 {
                if let Some(p) = self.hist.pop() {
                    self.load(p, true);
                    return;
                }
            }
            let mut next = (rnd(&mut self.rng) as usize) % n;
            if n > 1 && next == cur {
                next = (next + 1) % n;
            }
            if let Some(c) = self.cur {
                self.hist.push(c);
            }
            self.load(next, true);
            return;
        }
        let mut i = cur as i32 + dir;
        if self.lm == LoopMode::All {
            i = ((i % n as i32) + n as i32) % n as i32;
            self.load(i as usize, true);
        } else if i >= 0 && (i as usize) < n {
            self.load(i as usize, true);
        }
    }
    fn auto(&mut self) {
        match self.lm {
            LoopMode::One => {
                self.seek(0.0);
                self.play();
            }
            LoopMode::All | LoopMode::Shuffle => self.step(1),
            LoopMode::Off => {
                self.pause();
            }
        }
    }

    pub fn wheel_move(&mut self, d: f64, dt: f64) {
        let _ = dt;
        match self.wm {
            WheelMode::Seek => {
                self.seek(self.time() + d * 0.05);
            }
            WheelMode::Speed => {
                self.set_speed(self.speed() * 2f64.powf(d * 0.02));
            }
            WheelMode::Scratch => {
                self.scr = true;
                self.wheel_v = d;
            }
        }
        self.platter_deg += d;
    }
    pub fn wheel_end(&mut self) {
        self.scr = false;
        self.wheel_v = 0.0;
        self.e().scratching = false;
        self.e().ov = None;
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
            let one = self.lm == LoopMode::One;
            if !ov {
                if fwd {
                    self.auto();
                } else if one {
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
                let to = if bk { self.loop_b } else { self.loop_a };
                self.seek(to);
            }
        }
        if self.has_audio {
            let scrub = self.dragging && self.wm == WheelMode::Seek;
            if scrub && self.wheel_v.abs() > 0.0 {
                // handled via wheel_move seeks
            }
            if self.scr {
                let mut e = self.e();
                e.scratching = true;
                e.ov = Some(self.wheel_v * 0.5);
            }
            if self.lever.abs() > 0.06 {
                let lp = self.lever;
                let r = if lp < 0.0 {
                    self.speed() * 2f64.powf(-lp * 4.0)
                } else {
                    -2f64.powf(lp * 4.0)
                };
                self.e().ov = Some(r);
            } else if !self.scr {
                self.e().ov = None;
            }
        }
    }
}
