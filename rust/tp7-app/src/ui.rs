//! The TP-7 window: device (OLED, meters, wheel, lever, keys, knob) and the panel below it.
use crate::{audio, lyric, rec, store, update};
use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Pos2, Rect, CornerRadius, Sense, Shape, Stroke, Ui};
use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tp7_core::player::{fmt_counter, fmt_time, Ab, LoopMode, WheelMode};
use tp7_core::{Audio, Player, Track};

const ORANGE: Color32 = Color32::from_rgb(0xff, 0x4f, 0x12);
type Loaded = (usize, Result<Arc<Audio>, String>);

#[derive(PartialEq, Clone, Copy)]
enum Hold {
    None,
    Tap,
    Held,
}

pub struct App {
    p: Player,
    _out: audio::Out,
    st: store::Settings,
    dirty: bool,
    last_save: Instant,
    ltx: Sender<Loaded>,
    lrx: Receiver<Loaded>,
    ftx: Sender<Vec<std::path::PathBuf>>,
    frx: Receiver<Vec<std::path::PathBuf>>,
    url: String,
    reel: String,
    // press tracking
    prev_down: HashMap<&'static str, bool>,
    hold_t: HashMap<&'static str, (Instant, bool)>,
    rep_t: HashMap<&'static str, Instant>,
    // wheel
    wheel_on: bool,
    wheel_last: f64,
    wheel_trav: f64,
    wheel_moved: bool,
    wheel_hub: bool,
    wheel_t0: Instant,
    wheel_pause: bool,
    wheel_fired: bool,
    lever_y0: f32,
    lever_on: bool,
    knob_x: Option<f32>,
    dot_taps: Vec<Instant>,
    // recording
    rec: Option<rec::Recorder>,
    armed: bool,
    memo: bool,
    rec_hold_pause: bool,
    // meters
    lvl: f32,
    // lyric link
    link: lyric::Link,
    np_asked: bool,
    key_box: Option<String>,
    np_last: (String, bool, i64, f64, Instant, f64),
    engaged: bool,
    // updater
    urx: Receiver<Result<Option<update::Found>, String>>,
    utx: Sender<Result<Option<update::Found>, String>>,
    found: Option<update::Found>,
    manual_check: bool,
    msg: String,
}

fn spawn_load(tx: Sender<Loaded>, ctx: egui::Context, i: usize, src: String) {
    std::thread::spawn(move || {
        let r = std::panic::catch_unwind(|| {
            if src.starts_with("http://") || src.starts_with("https://") {
                let resp = ureq::get(&src).timeout(Duration::from_secs(120)).call().map_err(|e| format!("download failed: {e}"))?;
                let mut b = Vec::new();
                std::io::Read::read_to_end(&mut resp.into_reader(), &mut b).map_err(|e| e.to_string())?;
                let ext = src.split(['?', '#']).next().unwrap_or("").rsplit('.').next().map(|s| s.to_ascii_lowercase());
                tp7_decode::decode_bytes(b, ext.as_deref())
            } else {
                tp7_decode::decode_file(&src)
            }
        })
        .unwrap_or_else(|_| Err("the decoder failed on this file".into()));
        let _ = tx.send((i, r.map(Arc::new)));
        ctx.request_repaint();
    });
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let st = store::load();
        let mut out = audio::open();
        let mut p = Player::new(out.rate);
        p.seed(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1));
        if let Err(e) = out.start(p.eng.clone()) {
            p.msg = format!("No audio output: {e}");
        }
        p.set_volume(st.volume);
        p.flash = None;
        p.lm = match st.lm.as_str() {
            "all" => LoopMode::All,
            "one" => LoopMode::One,
            "shuffle" => LoopMode::Shuffle,
            _ => LoopMode::Off,
        };
        p.wm = match st.wm.as_str() {
            "speed" => WheelMode::Speed,
            "scratch" => WheelMode::Scratch,
            _ => WheelMode::Seek,
        };
        p.tape_stop = st.tape_stop;
        p.tracks = st.tracks.iter().map(|t| Track { title: t.title.clone(), src: t.src.clone() }).collect();
        let (ltx, lrx) = channel();
        let (ftx, frx) = channel();
        let (utx, urx) = channel();
        let mut app = App {
            reel: st.reel.clone(),
            st,
            p,
            _out: out,
            dirty: false,
            last_save: Instant::now(),
            ltx,
            lrx,
            ftx,
            frx,
            url: String::new(),
            prev_down: HashMap::new(),
            hold_t: HashMap::new(),
            rep_t: HashMap::new(),
            wheel_on: false,
            wheel_last: 0.0,
            wheel_trav: 0.0,
            wheel_moved: false,
            wheel_hub: false,
            wheel_t0: Instant::now(),
            wheel_pause: false,
            wheel_fired: false,
            lever_y0: 0.0,
            lever_on: false,
            knob_x: None,
            dot_taps: vec![],
            rec: None,
            armed: false,
            memo: false,
            rec_hold_pause: false,
            lvl: 0.0,
            link: lyric::spawn(lyric::NP_HOST),
            np_asked: false,
            key_box: None,
            np_last: (String::new(), false, 0, 1.0, Instant::now(), 0.0),
            engaged: false,
            urx,
            utx,
            found: None,
            manual_check: false,
            msg: String::new(),
        };
        // reopen where we were
        if let Some(i) = app.p.tracks.iter().position(|t| t.src == app.st.last_src) {
            app.p.resume_at = app.st.last_t;
            app.p.load(i, false);
        }
        if update::enabled() && app.st.auto_update {
            app.start_check();
        }
        app.apply_theme(&cc.egui_ctx);
        app
    }

    fn start_check(&self) {
        let tx = self.utx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(update::check());
        });
    }
    fn apply_theme(&self, ctx: &egui::Context) {
        ctx.set_visuals(if self.st.dark { egui::Visuals::dark() } else { egui::Visuals::light() });
    }
    fn mark(&mut self) {
        self.dirty = true;
    }
    fn say(&mut self, s: &str) {
        self.msg = s.to_string();
    }

    fn add_paths(&mut self, ps: Vec<std::path::PathBuf>) {
        let list: Vec<Track> = ps
            .into_iter()
            .map(|p| Track { title: p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(), src: p.to_string_lossy().to_string() })
            .collect();
        self.p.add_many(list, true);
        self.sync_tracks();
    }
    fn add_url(&mut self) {
        let u = self.url.trim().to_string();
        if u.is_empty() {
            return;
        }
        let l = u.to_ascii_lowercase();
        if l.contains("youtube.com") || l.contains("youtu.be") {
            return self.say("YouTube links aren't supported. Use a direct audio link or add files.");
        }
        if !(l.starts_with("http://") || l.starts_with("https://")) {
            return self.say("That does not look like a valid URL.");
        }
        let name = u.split(['?', '#']).next().unwrap_or(&u).rsplit('/').next().unwrap_or(&u).to_string();
        self.p.add(Track { title: if name.is_empty() { u.clone() } else { name }, src: u }, true);
        self.url.clear();
        self.sync_tracks();
    }
    fn sync_tracks(&mut self) {
        self.st.tracks = self.p.tracks.iter().map(|t| store::TrackS { title: t.title.clone(), src: t.src.clone() }).collect();
        self.mark();
    }

    // ----- press helpers -----
    /// edge detection for a pressable rect: (pressed, released, down)
    fn edges(&mut self, id: &'static str, down: bool) -> (bool, bool, bool) {
        let prev = self.prev_down.insert(id, down).unwrap_or(false);
        (down && !prev, !down && prev, down)
    }
    fn hold_ev(&mut self, id: &'static str, down: bool, thr: f32) -> Hold {
        let (pr, rel, _) = self.edges(id, down);
        if pr {
            self.hold_t.insert(id, (Instant::now(), false));
        }
        if down {
            if let Some((t, fired)) = self.hold_t.get_mut(id) {
                if !*fired && t.elapsed().as_secs_f32() >= thr {
                    *fired = true;
                    return Hold::Held;
                }
            }
        }
        if rel {
            if let Some((_, fired)) = self.hold_t.remove(id) {
                if !fired {
                    return Hold::Tap;
                }
            }
        }
        Hold::None
    }
    /// fires on press, then repeats while held
    fn repeat(&mut self, id: &'static str, down: bool) -> bool {
        let (pr, _, _) = self.edges(id, down);
        if pr {
            self.rep_t.insert(id, Instant::now() + Duration::from_millis(350));
            return true;
        }
        if down {
            if let Some(t) = self.rep_t.get_mut(id) {
                if Instant::now() >= *t {
                    *t = Instant::now() + Duration::from_millis(110);
                    return true;
                }
            } 
        } else {
            self.rep_t.remove(id);
        }
        false
    }

    // ----- recording -----
    fn start_rec(&mut self) {
        if self.rec.is_some() {
            return;
        }
        if self.p.playing() {
            self.p.toggle(true);
        }
        match rec::Recorder::start() {
            Ok(r) => {
                self.rec = Some(r);
                self.armed = false;
            }
            Err(e) => self.say(&format!("Cannot record: {e}")),
        }
    }
    fn stop_rec(&mut self) {
        if let Some(r) = self.rec.take() {
            let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
            let (h, m, s) = ((secs / 3600) % 24, (secs / 60) % 60, secs % 60);
            let title = format!("REC {:02}-{:02}-{:02}", h, m, s);
            let dir = store::dir().join("recordings");
            let _ = std::fs::create_dir_all(&dir);
            let path = dir.join(format!("{title} {secs}.wav"));
            match r.finish(&path) {
                Ok(()) => {
                    self.p.add(Track { title, src: path.to_string_lossy().to_string() }, true);
                    self.sync_tracks();
                }
                Err(e) => self.say(&format!("Could not save the recording: {e}")),
            }
        }
        self.rec_hold_pause = false;
    }
    fn set_armed(&mut self, v: bool) {
        if v && self.p.playing() {
            self.p.toggle(true);
        }
        self.armed = v;
        if v {
            self.p.say("ARMED");
        }
    }
    fn play_key(&mut self) {
        if self.armed {
            self.armed = false;
            self.start_rec();
        } else {
            self.p.toggle(false);
        }
    }
    fn stop_key(&mut self) {
        if self.rec.is_some() {
            self.stop_rec();
        } else if self.armed {
            self.armed = false;
        } else {
            self.p.stop_key();
        }
    }

    // ----- lyric link -----
    fn lyric_tick(&mut self) {
        while let Ok(true) = self.link.bad_key.try_recv() {
            self.st.np_key.clear();
            self.np_asked = false;
            self.mark();
        }
        if !self.st.lyric {
            return;
        }
        let cur = self.p.cur.and_then(|c| self.p.tracks.get(c).cloned());
        let pl = self.p.playing();
        if pl {
            self.engaged = true;
        }
        let st_playing = cur.is_some() && pl;
        let name = cur.as_ref().map(|t| lyric::clean_title(&t.title)).unwrap_or_default();
        let dur = self.p.dur();
        let pos = self.p.time().min(if dur > 0.0 { dur } else { f64::MAX });
        let mut r = self.p.speed().clamp(0.05, 16.0);
        if self.p.running_back() {
            r = -r;
        }
        let r = (r * 1000.0).round() / 1000.0;
        let mk = format!("{}|{}|{}", self.p.cur.map(|c| c as i64).unwrap_or(-1), name, self.p.tracks.len());
        let dd = dur.round() as i64;
        let (lmk, lst, ldd, lr, ln, lp) = self.np_last.clone();
        if mk == lmk && st_playing == lst && dd == ldd && r == lr {
            let exp = lp + if lst { ln.elapsed().as_secs_f64() * lr } else { 0.0 };
            if (pos - exp).abs() < 1.5 && ln.elapsed().as_secs() < 10 {
                return;
            }
        }
        if self.st.np_key.is_empty() {
            if !st_playing || self.np_asked {
                return;
            }
            self.np_asked = true;
            self.key_box = Some(String::new());
            self.msg = "Lyric link: type your key (PHONE_KEY on your server) in the box and press Enter. Empty + Enter turns the link off.".into();
            return;
        }
        self.np_last = (mk, st_playing, dd, r, Instant::now(), pos);
        self.link.send(lyric::Send { key: self.st.np_key.clone(), title: if st_playing || name.is_empty() { name } else { name }, playing: st_playing, pos, rate: r });
    }
    fn lyric_off(&mut self) {
        if !self.st.np_key.is_empty() {
            self.link.send(lyric::Send { key: self.st.np_key.clone(), title: String::new(), playing: false, pos: 0.0, rate: 1.0 });
        }
        self.st.lyric = false;
        self.key_box = None;
        self.mark();
    }

    fn keys(&mut self, ctx: &egui::Context) {
        if ctx.wants_keyboard_input() {
            return;
        }
        let (space, lb, rb, comma, period, r, l, c, m, right, left) = ctx.input(|i| {
            (
                i.key_pressed(egui::Key::Space),
                i.key_pressed(egui::Key::OpenBracket),
                i.key_pressed(egui::Key::CloseBracket),
                i.key_pressed(egui::Key::Comma),
                i.key_pressed(egui::Key::Period),
                i.key_pressed(egui::Key::R),
                i.key_pressed(egui::Key::L),
                i.key_pressed(egui::Key::C),
                i.key_pressed(egui::Key::M),
                i.key_pressed(egui::Key::ArrowRight),
                i.key_pressed(egui::Key::ArrowLeft),
            )
        });
        if space {
            self.play_key();
        }
        if lb {
            self.p.nudge(-1.0);
        }
        if rb {
            self.p.nudge(1.0);
        }
        let ps = self.p.pitch();
        if comma {
            self.p.set_pitch(ps - 1.0);
        }
        if period {
            self.p.set_pitch(ps + 1.0);
        }
        if r {
            let v = !self.p.reversed();
            self.p.set_rev(v);
        }
        if l {
            self.p.cycle_loop();
            self.st.lm = format!("{:?}", self.p.lm).to_lowercase();
            self.mark();
        }
        if c {
            self.p.add_cue();
        }
        if m {
            self.p.cycle_wheel_mode();
        }
        let t = self.p.time();
        if right {
            self.p.seek(t + 5.0);
        }
        if left {
            self.p.seek(t - 5.0);
        }
    }
}

// ---------- drawing helpers ----------
fn tri(p: &egui::Painter, c: Pos2, s: f32, dir: f32, col: Color32) {
    let pts = vec![pos2(c.x + dir * s, c.y), pos2(c.x - dir * s * 0.7, c.y - s), pos2(c.x - dir * s * 0.7, c.y + s)];
    p.add(Shape::convex_polygon(pts, col, Stroke::NONE));
}

impl App {
    fn tbtn(&self, ui: &mut Ui, label: &str, on: bool) -> egui::Response {
        let mut b = egui::Button::new(egui::RichText::new(label).size(12.0).color(if on { Color32::WHITE } else { ui.visuals().text_color() }));
        if on {
            b = b.fill(ORANGE);
        }
        ui.add(b)
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _f: &mut eframe::Frame) {
        let dt = ctx.input(|i| i.unstable_dt) as f64;
        // loader / pickers / updater
        if let Some(i) = self.p.want_load.take() {
            let src = self.p.tracks.get(i).map(|t| t.src.clone()).unwrap_or_default();
            self.p.cues = self.st.cues.get(&src).cloned().unwrap_or_default();
            spawn_load(self.ltx.clone(), ctx.clone(), i, src);
        }
        while let Ok((i, r)) = self.lrx.try_recv() {
            match r {
                Ok(a) => self.p.audio_ready(i, a),
                Err(e) => self.p.load_failed(i, &format!("Could not load that audio: {e}")),
            }
        }
        while let Ok(ps) = self.frx.try_recv() {
            self.add_paths(ps);
        }
        let dropped: Vec<_> = ctx.input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect());
        if !dropped.is_empty() {
            self.add_paths(dropped);
        }
        while let Ok(r) = self.urx.try_recv() {
            match r {
                Ok(f) => {
                    if self.manual_check {
                        self.msg = match &f {
                            Some(f) => format!("Update available: {}", f.tag),
                            None => "You have the latest version.".into(),
                        };
                    }
                    self.found = f;
                }
                Err(_) => {
                    if self.manual_check {
                        self.msg = "Could not check for updates.".into();
                    }
                }
            }
            self.manual_check = false;
        }
        self.keys(ctx);
        self.p.tick(dt);
        // cues persist per track
        if let Some(c) = self.p.cur.and_then(|c| self.p.tracks.get(c)) {
            let src = c.src.clone();
            if self.st.cues.get(&src).cloned().unwrap_or_default() != self.p.cues {
                if self.p.cues.is_empty() {
                    self.st.cues.remove(&src);
                } else {
                    self.st.cues.insert(src, self.p.cues.clone());
                }
                self.mark();
            }
        }
        if !self.p.msg.is_empty() {
            self.msg = self.p.msg.clone();
        } else if self.msg.starts_with("Loading") {
            self.msg.clear();
        }
        self.lyric_tick();
        if self.p.playing() {
            if let Some(c) = self.p.cur.and_then(|c| self.p.tracks.get(c)) {
                if self.dirty || self.last_save.elapsed().as_secs() >= 3 {
                    self.st.last_src = c.src.clone();
                    self.st.last_t = self.p.time();
                    self.dirty = true;
                }
            }
        }
        if self.dirty && self.last_save.elapsed().as_secs() >= 3 {
            self.save_now();
        }
        // meters
        let target = if let Some(r) = &self.rec {
            (r.level() * 1.4).min(1.0)
        } else if self.p.playing() {
            let l = self.p.level();
            l[0].max(l[1])
        } else {
            0.0
        };
        self.lvl += (target - self.lvl) * 0.3;

        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.set_max_width(380.0);
                    self.device(ui, ctx);
                    self.panel(ui);
                });
            });
        });
        let busy = self.p.playing() || self.wheel_on || self.lever_on || self.rec.is_some() || self.lvl > 0.01 || self.p.flash.is_some();
        ctx.request_repaint_after(Duration::from_millis(if busy { 16 } else { 80 }));
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if self.rec.is_some() {
            self.stop_rec();
        }
        self.save_now();
    }
}

impl App {
    fn save_now(&mut self) {
        self.st.volume = self.p.volume();
        self.st.lm = match self.p.lm {
            LoopMode::Off => "off",
            LoopMode::All => "all",
            LoopMode::One => "one",
            LoopMode::Shuffle => "shuffle",
        }
        .into();
        self.st.wm = match self.p.wm {
            WheelMode::Seek => "seek",
            WheelMode::Speed => "speed",
            WheelMode::Scratch => "scratch",
        }
        .into();
        self.st.tape_stop = self.p.tape_stop;
        self.st.reel = self.reel.clone();
        store::save(&self.st);
        self.dirty = false;
        self.last_save = Instant::now();
    }

    fn device(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        let w = 360.0f32;
        let (resp, painter) = ui.allocate_painter(vec2(w, 520.0), Sense::hover());
        let o = resp.rect.min;
        let black = self.st.black;
        let (body, edge, ink) = if black { (Color32::from_rgb(0x20, 0x21, 0x24), Color32::from_rgb(0x0b, 0x0b, 0x0c), Color32::from_gray(0xd8)) } else { (Color32::from_rgb(0xcf, 0xd2, 0xd6), Color32::from_rgb(0x8d, 0x90, 0x95), Color32::from_gray(0x25)) };
        let R = |x: f32, y: f32, w: f32, h: f32| Rect::from_min_size(o + vec2(x, y), vec2(w, h));
        painter.rect(resp.rect, CornerRadius::same(18), body, Stroke::new(2.0_f32, edge), egui::StrokeKind::Middle);
        // ---- OLED ----
        let oled = R(20.0, 18.0, 320.0, 96.0);
        painter.rect_filled(oled, CornerRadius::same(6), Color32::from_rgb(4, 4, 5));
        let pc = painter.with_clip_rect(oled.shrink(2.0));
        let amber = Color32::from_rgb(0xff, 0x7a, 0x2a);
        let dim = Color32::from_rgb(0x9a, 0x4a, 0x20);
        let trk = self.p.cur.map(|c| c + 1).unwrap_or(0);
        pc.text(oled.min + vec2(10.0, 8.0), Align2::LEFT_TOP, format!("TRK {:02}", trk), FontId::monospace(11.0), dim);
        let status = if let Some(r) = &self.rec {
            if r.paused.load(std::sync::atomic::Ordering::Relaxed) { "PAUSE" } else { "REC" }
        } else if self.armed {
            "ARMED"
        } else {
            self.p.status()
        };
        pc.text(oled.max - vec2(10.0, 88.0), Align2::RIGHT_TOP, status, FontId::monospace(11.0), amber);
        let mut title = self.p.title();
        if title.chars().count() > 30 {
            title = title.chars().take(29).collect::<String>() + "…";
        }
        pc.text(oled.min + vec2(10.0, 24.0), Align2::LEFT_TOP, title, FontId::monospace(14.0), amber);
        let t = if let Some(r) = &self.rec { r.secs() } else { self.p.time() };
        pc.text(oled.center() + vec2(0.0, 14.0), Align2::CENTER_CENTER, fmt_counter(t), FontId::monospace(32.0), amber);
        let d = self.p.dur();
        pc.text(oled.max - vec2(10.0, 8.0), Align2::RIGHT_BOTTOM, if d > 0.0 { fmt_time(d) } else { "--:--".into() }, FontId::monospace(11.0), dim);
        let sp = self.p.speed();
        let sps = if sp >= 100.0 { format!("{}x", sp.round()) } else { format!("{}x", (sp * 1000.0).round() / 1000.0) };
        let ps = self.p.pitch();
        pc.text(oled.min + vec2(10.0, 88.0), Align2::LEFT_BOTTOM, format!("{} {} {:+}st", self.p.wm.label(), sps, ps), FontId::monospace(10.0), dim);
        // ---- level meters ----
        let n1 = ((self.lvl * 1.6 * 16.0).ceil() as i32).min(16);
        let n2 = ((self.lvl * 0.93 * 1.6 * 16.0).ceil() as i32).min(16);
        let (lit, unlit) = if black { (Color32::from_gray(0xe6), Color32::from_gray(0x35)) } else { (Color32::from_gray(0x30), Color32::from_gray(0xaa)) };
        for (col, n) in [(0, n1), (1, n2)] {
            for i in 0..16 {
                let r = R(30.0 + col as f32 * 32.0, 126.0 + (15 - i) as f32 * 8.5, 22.0, 6.0);
                painter.rect_filled(r, CornerRadius::same(1), if i < n { if i > 12 { ORANGE } else { lit } } else { unlit });
            }
        }
        // ---- indicator dot ----
        let dot_c = o + vec2(112.0, 140.0);
        let dot_r = Rect::from_center_size(dot_c, vec2(36.0, 36.0));
        let blink = (ctx.input(|i| i.time) * 1.2).fract() < 0.5;
        let dcol = if self.rec.is_some() {
            Color32::from_rgb(0xe0, 0x20, 0x20)
        } else if self.armed {
            if blink { Color32::from_rgb(0xe0, 0x20, 0x20) } else { Color32::from_rgb(0x50, 0x10, 0x10) }
        } else if self.p.wm == WheelMode::Speed {
            Color32::from_rgb(0x30, 0x90, 0xff)
        } else if self.p.playing() {
            Color32::from_rgb(0x40, 0xd0, 0x60)
        } else {
            Color32::from_gray(0x55)
        };
        painter.circle_filled(dot_c, 9.0, dcol);
        painter.circle_stroke(dot_c, 12.0, Stroke::new(2.0_f32, edge));
        let r = ui.interact(dot_r, ui.id().with("dot"), Sense::click());
        if r.clicked() {
            self.dot_taps.retain(|t| t.elapsed().as_millis() < 1600);
            self.dot_taps.push(Instant::now());
            if self.dot_taps.len() >= 5 {
                self.dot_taps.clear();
                self.p.toggle_motor_feature();
                self.mark();
            } else {
                self.p.cycle_wheel_mode();
            }
        }
        // ---- volume knob ----
        let kc = o + vec2(196.0, 164.0);
        let kr = Rect::from_center_size(kc, vec2(64.0, 64.0));
        painter.circle_filled(kc, 26.0, if black { Color32::from_gray(0x12) } else { Color32::from_gray(0x2a) });
        painter.circle_stroke(kc, 26.0, Stroke::new(2.0_f32, edge));
        let ka = -2.4 + self.p.volume() as f64 * 4.8;
        let (s, c) = (ka.sin() as f32, ka.cos() as f32);
        painter.line_segment([kc + vec2(s * 8.0, -c * 8.0), kc + vec2(s * 22.0, -c * 22.0)], Stroke::new(3.0_f32, ORANGE));
        painter.text(kc + vec2(0.0, 40.0), Align2::CENTER_CENTER, "VOL", FontId::monospace(10.0), ink);
        let kresp = ui.interact(kr, ui.id().with("knob"), Sense::drag());
        if kresp.dragged() {
            let dx = kresp.drag_delta().x;
            let v = self.p.volume() + dx / 200.0;
            self.p.set_volume(v);
            self.mark();
        }
        if kresp.hovered() {
            let sc = ctx.input(|i| i.smooth_scroll_delta.y);
            if sc != 0.0 {
                let v = self.p.volume() + sc / 1500.0 * 4.0;
                self.p.set_volume(v);
                self.mark();
            }
        }
        // ---- lever ----
        let lr = R(276.0, 122.0, 64.0, 122.0);
        painter.rect(lr, CornerRadius::same(10), if black { Color32::from_gray(0x15) } else { Color32::from_gray(0xb2) }, Stroke::new(1.5_f32, edge), egui::StrokeKind::Middle);
        painter.text(lr.center_top() + vec2(0.0, 12.0), Align2::CENTER_CENTER, ">>", FontId::monospace(11.0), ink);
        painter.text(lr.center_bottom() - vec2(0.0, 12.0), Align2::CENTER_CENTER, "<<", FontId::monospace(11.0), ink);
        let lresp = ui.interact(lr, ui.id().with("lever"), Sense::drag());
        let down = lresp.is_pointer_button_down_on();
        if down && !self.lever_on {
            self.lever_on = true;
            self.lever_y0 = ctx.input(|i| i.pointer.interact_pos()).map(|p| p.y).unwrap_or(0.0);
        }
        if self.lever_on {
            if down {
                if let Some(p) = ctx.input(|i| i.pointer.interact_pos()) {
                    self.p.lever = ((p.y - self.lever_y0) / (lr.height() * 0.28)).clamp(-1.0, 1.0) as f64;
                }
            } else {
                self.lever_on = false;
                self.p.lever = 0.0;
            }
        }
        let ly = lr.center().y + self.p.lever as f32 * 34.0;
        painter.rect(Rect::from_center_size(pos2(lr.center().x, ly), vec2(44.0, 22.0)), CornerRadius::same(6), ORANGE, Stroke::new(1.0_f32, edge), egui::StrokeKind::Middle);
        // ---- wheel ----
        let wc = o + vec2(180.0, 340.0);
        let wr = 96.0f32;
        let reel_off = self.reel == "off";
        let rec_on = self.rec.is_some();
        let spins = !reel_off && !(rec_on && self.reel == "play") || (self.p.is_scratching());
        let ang = if spins { self.p.platter_angle() } else { 0.0 };
        painter.circle_filled(wc, wr, if black { Color32::from_gray(0x0e) } else { Color32::from_gray(0x9c) });
        painter.circle_stroke(wc, wr, Stroke::new(3.0_f32, edge));
        for i in 0..72 {
            let a = (ang as f32 + i as f32 * 5.0).to_radians();
            let (s, c) = (a.sin(), a.cos());
            painter.line_segment([wc + vec2(s * (wr - 9.0), -c * (wr - 9.0)), wc + vec2(s * (wr - 2.0), -c * (wr - 2.0))], Stroke::new(if i % 6 == 0 { 2.5_f32 } else { 1.2_f32 }, if black { Color32::from_gray(0x44) } else { Color32::from_gray(0x5e) }));
        }
        {
            let a = (ang as f32).to_radians();
            painter.circle_filled(wc + vec2(a.sin() * (wr - 22.0), -a.cos() * (wr - 22.0)), 5.0, ORANGE);
        }
        painter.circle_filled(wc, 34.0, if black { Color32::from_gray(0x1c) } else { Color32::from_gray(0xc4) });
        painter.circle_stroke(wc, 34.0, Stroke::new(1.5_f32, edge));
        painter.text(wc, Align2::CENTER_CENTER, self.p.wm.label(), FontId::monospace(10.0), ink);
        let wresp = ui.interact(Rect::from_center_size(wc, vec2(wr * 2.0, wr * 2.0)), ui.id().with("wheel"), Sense::click_and_drag());
        let inp = ctx.input(|i| i.pointer.clone());
        if !reel_off {
            if let Some(pp) = inp.interact_pos() {
                let v = pp - wc;
                let a = (v.y as f64).atan2(v.x as f64).to_degrees();
                let inside = v.length() <= wr;
                if inp.primary_pressed() && inside && wresp.hovered() && !self.wheel_on {
                    if self.p.wm == WheelMode::Scratch || (self.p.wm == WheelMode::Seek && self.p.tape()) {}
                    self.wheel_on = true;
                    self.wheel_moved = false;
                    self.wheel_hub = v.length() <= 34.0;
                    self.wheel_last = a;
                    self.wheel_trav = 0.0;
                    self.wheel_t0 = Instant::now();
                    self.wheel_fired = false;
                    self.wheel_pause = false;
                    self.p.wheel_down();
                } else if self.wheel_on && inp.primary_down() {
                    let mut d = a - self.wheel_last;
                    if d > 180.0 {
                        d -= 360.0;
                    }
                    if d < -180.0 {
                        d += 360.0;
                    }
                    self.wheel_last = a;
                    self.wheel_trav += d.abs();
                    if self.wheel_trav > 4.0 && self.wheel_pause {
                        self.wheel_release_hold();
                    }
                    if d.abs() > 0.5 {
                        self.wheel_moved = true;
                    }
                    if d != 0.0 {
                        self.p.wheel_move(d, dt_of(ctx));
                    }
                }
            }
            if self.wheel_on && inp.primary_down() && !self.wheel_pause && !self.wheel_moved && self.wheel_trav <= 4.0 && !self.p.is_scratching() && self.wheel_t0.elapsed().as_millis() > 230 && !self.wheel_fired {
                // hold the reel: pause playback (or the recording) until let go
                self.wheel_fired = true;
                if let Some(r) = &self.rec {
                    r.paused.store(true, std::sync::atomic::Ordering::Relaxed);
                    self.rec_hold_pause = true;
                    self.wheel_pause = true;
                } else if self.p.playing() {
                    self.p.toggle(true);
                    self.wheel_pause = true;
                }
            }
            if self.wheel_on && !inp.primary_down() {
                if self.wheel_pause {
                    self.wheel_release_hold();
                }
                if !self.wheel_moved && self.wheel_hub && !self.wheel_fired {
                    self.p.cycle_wheel_mode();
                }
                self.p.wheel_up();
                self.wheel_on = false;
            }
            if wresp.hovered() {
                let sc = ctx.input(|i| i.smooth_scroll_delta.y) as f64;
                if sc != 0.0 {
                    self.p.wheel_scroll(-sc);
                }
            }
        }
        // ---- keys ----
        let ky = 452.0;
        let kw = 56.0;
        let keys: [(&'static str, f32); 5] = [("rec", 20.0), ("prev", 82.0), ("pp", 152.0), ("next", 224.0), ("stop", 284.0)];
        for (id, x) in keys {
            let rc = R(x, ky, if id == "pp" { 56.0 } else { kw }, 44.0);
            let resp = ui.interact(rc, ui.id().with(id), Sense::click_and_drag());
            let down = resp.is_pointer_button_down_on();
            let active = match id {
                "rec" => self.rec.is_some() || self.armed,
                "pp" => self.p.playing(),
                _ => false,
            };
            painter.rect(rc, CornerRadius::same(8), if down { Color32::from_gray(0x70) } else if black { Color32::from_gray(0x2e) } else { Color32::from_gray(0xe4) }, Stroke::new(1.5_f32, edge), egui::StrokeKind::Middle);
            let c = rc.center();
            let ic = if active && id == "rec" { Color32::from_rgb(0xe0, 0x20, 0x20) } else { ink };
            match id {
                "rec" => {
                    painter.circle_filled(c, 7.0, if self.rec.is_some() || (self.armed && blink) { Color32::from_rgb(0xe0, 0x20, 0x20) } else { Color32::from_rgb(0x90, 0x30, 0x30) });
                }
                "prev" => {
                    tri(&painter, c - vec2(5.0, 0.0), 7.0, -1.0, ic);
                    tri(&painter, c + vec2(6.0, 0.0), 7.0, -1.0, ic);
                }
                "next" => {
                    tri(&painter, c - vec2(6.0, 0.0), 7.0, 1.0, ic);
                    tri(&painter, c + vec2(5.0, 0.0), 7.0, 1.0, ic);
                }
                "pp" => {
                    if self.p.playing() {
                        painter.rect_filled(Rect::from_center_size(c - vec2(5.0, 0.0), vec2(5.0, 16.0)), CornerRadius::ZERO, ic);
                        painter.rect_filled(Rect::from_center_size(c + vec2(5.0, 0.0), vec2(5.0, 16.0)), CornerRadius::ZERO, ic);
                    } else {
                        tri(&painter, c, 9.0, 1.0, ic);
                    }
                }
                _ => {
                    painter.rect_filled(Rect::from_center_size(c, vec2(14.0, 14.0)), CornerRadius::same(1), ic);
                }
            }
            match id {
                "rec" => match self.hold_ev("rec", down, 0.35) {
                    Hold::Held => {
                        if self.rec.is_none() {
                            self.memo = true;
                            self.armed = false;
                            self.start_rec();
                        }
                    }
                    Hold::Tap => {
                        if self.memo {
                            self.memo = false;
                        } else if self.rec.is_some() {
                            self.stop_rec();
                        } else if self.armed {
                            self.armed = false;
                            self.start_rec();
                        } else {
                            self.set_armed(true);
                        }
                    }
                    Hold::None => {}
                },
                "prev" => {
                    if resp.clicked() {
                        self.p.prev_key();
                    }
                }
                "next" => {
                    if resp.clicked() {
                        self.p.step(1);
                    }
                }
                "pp" => {
                    if resp.clicked() {
                        self.play_key();
                    }
                }
                _ => {
                    if resp.clicked() {
                        self.stop_key();
                    }
                }
            }
        }
        // releasing REC after a memo hold stops the memo
        let rec_down = self.prev_down.get("rec").copied().unwrap_or(false);
        if self.memo && !rec_down && !ctx.input(|i| i.pointer.primary_down()) {
            self.memo = false;
            self.stop_rec();
        }
        // long-press on the OLED shows file info (title, length, rate)
        let oresp = ui.interact(oled, ui.id().with("oled"), Sense::click_and_drag());
        if self.hold_ev("oled", oresp.is_pointer_button_down_on(), 0.55) == Hold::Held {
            if let Some(i) = self.p.cur {
                let t = self.p.tracks.get(i).map(|t| t.title.clone()).unwrap_or_default();
                let d = self.p.dur();
                self.p.flash = Some((format!("{}  {}", t, fmt_time(d)), 2.5));
            }
        }
    }

    fn wheel_release_hold(&mut self) {
        self.wheel_pause = false;
        if self.rec_hold_pause {
            if let Some(r) = &self.rec {
                r.paused.store(false, std::sync::atomic::Ordering::Relaxed);
            }
            self.rec_hold_pause = false;
        } else if !self.p.playing() {
            self.p.toggle(true);
        }
    }

    fn panel(&mut self, ui: &mut Ui) {
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            let l = format!("WHEEL: {}", self.p.wm.label());
            if self.tbtn(ui, &l, false).clicked() {
                self.p.cycle_wheel_mode();
            }
            if self.tbtn(ui, if self.st.black { "EDITION: BLACK" } else { "EDITION: ALUMINUM" }, false).clicked() {
                self.st.black = !self.st.black;
                self.mark();
            }
            if self.tbtn(ui, if self.st.dark { "PAGE: DARK" } else { "PAGE: LIGHT" }, false).clicked() {
                self.st.dark = !self.st.dark;
                self.apply_theme(ui.ctx());
                self.mark();
            }
            let rl = format!("REEL: {}", self.reel.to_uppercase());
            if self.tbtn(ui, &rl, self.reel != "both").clicked() {
                self.reel = match self.reel.as_str() {
                    "both" => "play",
                    "play" => "off",
                    _ => "both",
                }
                .into();
                self.mark();
            }
        });
        ui.horizontal(|ui| {
            let r = self.tbtn(ui, "SLOW -", false);
            if self.repeat("slow", r.is_pointer_button_down_on()) {
                self.p.nudge(-1.0);
            }
            let sp = self.p.speed();
            let l = if sp >= 100.0 { format!("{}x", sp.round()) } else { format!("{}x", (sp * 10000.0).round() / 10000.0) };
            if ui.add(egui::Button::new(egui::RichText::new(l).monospace()).min_size(vec2(90.0, 0.0))).clicked() {
                self.p.set_speed(1.0);
            }
            let r = self.tbtn(ui, "FAST +", false);
            if self.repeat("fast", r.is_pointer_button_down_on()) {
                self.p.nudge(1.0);
            }
            let t = self.p.tape();
            if self.tbtn(ui, "TAPE", t).clicked() {
                self.p.toggle_tape();
            }
        });
        ui.horizontal(|ui| {
            let r = self.tbtn(ui, "PITCH -", false);
            if self.repeat("pdn", r.is_pointer_button_down_on()) {
                let v = self.p.pitch() - 1.0;
                self.p.set_pitch(v);
            }
            let ps = self.p.pitch();
            if ui.add(egui::Button::new(egui::RichText::new(format!("{:+} st", (ps * 100.0).round() / 100.0)).monospace()).min_size(vec2(90.0, 0.0))).clicked() {
                self.p.set_pitch(0.0);
            }
            let r = self.tbtn(ui, "PITCH +", false);
            if self.repeat("pup", r.is_pointer_button_down_on()) {
                let v = self.p.pitch() + 1.0;
                self.p.set_pitch(v);
            }
            let rv = self.p.reversed();
            if self.tbtn(ui, "REV", rv).clicked() {
                self.p.set_rev(!rv);
            }
        });
        ui.horizontal(|ui| {
            let r = self.tbtn(ui, "CUE", false);
            match self.hold_ev("cue", r.is_pointer_button_down_on(), 0.7) {
                Hold::Held => self.p.clear_cues(),
                Hold::Tap => self.p.add_cue(),
                _ => {}
            }
            if self.tbtn(ui, "< CUE", false).clicked() {
                self.p.jump_cue(-1);
            }
            if self.tbtn(ui, "CUE >", false).clicked() {
                self.p.jump_cue(1);
            }
            let l = self.p.ab_label();
            if self.tbtn(ui, &l, self.p.ab != Ab::Off).clicked() {
                self.p.ab_click();
            }
            if self.tbtn(ui, self.p.lm.label(), self.p.lm != LoopMode::Off).clicked() {
                self.p.cycle_loop();
                self.mark();
            }
        });
        ui.horizontal(|ui| {
            let te = ui.add(egui::TextEdit::singleline(&mut self.url).hint_text("audio link (https://…)").desired_width(230.0));
            if self.tbtn(ui, "ADD", false).clicked() || (te.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))) {
                self.add_url();
            }
            if self.tbtn(ui, "FILES…", false).clicked() {
                let tx = self.ftx.clone();
                let ctx = ui.ctx().clone();
                std::thread::spawn(move || {
                    if let Some(f) = rfd::FileDialog::new().add_filter("audio", &["mp3", "wav", "flac", "ogg", "opus", "m4a", "aac", "mp4", "mka", "webm", "oga"]).add_filter("all files", &["*"]).pick_files() {
                        let _ = tx.send(f);
                        ctx.request_repaint();
                    }
                });
            }
        });
        if update::enabled() {
            ui.horizontal(|ui| {
                let on = self.st.auto_update;
                if self.tbtn(ui, if on { "AUTO-UPDATE: ON" } else { "AUTO-UPDATE: OFF" }, on).clicked() {
                    self.st.auto_update = !on;
                    if !on {
                        self.start_check();
                    } else {
                        self.found = None;
                    }
                    self.mark();
                }
                if self.tbtn(ui, "CHECK NOW", false).clicked() {
                    self.manual_check = true;
                    self.msg = "Checking for updates…".into();
                    self.start_check();
                }
                if let Some(f) = self.found.clone() {
                    if self.st.auto_update || self.manual_check {
                        if ui.add(egui::Button::new(egui::RichText::new(format!("DOWNLOAD UPDATE: {}", f.tag)).color(Color32::WHITE)).fill(ORANGE)).clicked() {
                            update::open_url(&f.url);
                        }
                    }
                }
            });
        }
        ui.horizontal(|ui| {
            let on = self.st.lyric;
            if self.tbtn(ui, if on { "LYRIC LINK: ON" } else { "LYRIC LINK: OFF" }, on).clicked() {
                if on {
                    self.lyric_off();
                } else {
                    self.st.lyric = true;
                    self.np_last.0.clear();
                    self.mark();
                }
            }
            if let Some(k) = &mut self.key_box {
                let te = ui.add(egui::TextEdit::singleline(k).password(true).hint_text("key").desired_width(160.0));
                te.request_focus();
                if te.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    let v = k.trim().to_string();
                    self.key_box = None;
                    if v.is_empty() {
                        self.lyric_off();
                    } else {
                        self.st.np_key = v;
                        self.np_last.0.clear();
                        self.msg = "Lyric link key saved.".into();
                        self.mark();
                    }
                }
            }
        });
        if !self.msg.is_empty() {
            ui.add_space(4.0);
            ui.label(egui::RichText::new(&self.msg).size(12.0).weak());
        }
        ui.add_space(6.0);
        // ---- track list ----
        let mut load = None;
        let mut remove = None;
        let cur = self.p.cur;
        for (i, t) in self.p.tracks.iter().enumerate() {
            ui.horizontal(|ui| {
                let sel = cur == Some(i);
                let label = format!("{:02}  {}", i + 1, t.title);
                let r = ui.add_sized([ui.available_width() - 32.0, 22.0], egui::SelectableLabel::new(sel, egui::RichText::new(label).monospace().size(12.0)));
                if r.clicked() {
                    load = Some(i);
                }
                if ui.small_button("x").on_hover_text("Remove").clicked() {
                    remove = Some(i);
                }
            });
        }
        if let Some(i) = remove {
            self.p.remove(i);
            self.sync_tracks();
        } else if let Some(i) = load {
            self.p.load(i, true);
        }
        ui.add_space(20.0);
    }
}

fn dt_of(ctx: &egui::Context) -> f64 {
    ctx.input(|i| i.unstable_dt) as f64
}
