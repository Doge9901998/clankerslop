//! The TP-7 window: device (OLED, meters, wheel, lever, keys, knob) and the panel below it.
use crate::{audio, lyric, platform, rec, store, update};
use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Pos2, Rect, CornerRadius, Sense, Shape, Stroke, Ui};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::sync::mpsc::{channel, Receiver, Sender};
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

#[derive(Clone, Copy)]
pub struct Config {
    /// phones: play from a disk-mapped cache, pause the audio device when idle, redraw less often
    pub low_memory: bool,
}

/// decoded audio kept on disk in low-memory mode
const CACHE_MAX: u64 = 600 << 20;

pub struct App {
    p: Player,
    out: audio::Out,
    cfg: Config,
    idle_since: Option<Instant>,
    last_tick: Instant,
    /// when the last frame was drawn
    last_frame: Instant,
    swiped: bool,
    loading: bool,
    playback: (&'static str, String),
    focused: bool,
    dtx: Sender<String>,
    drx: Receiver<String>,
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
    key_need_focus: bool,
    np_last: (String, bool, i64, f64, Instant, f64),
    engaged: bool,
    // updater
    urx: Receiver<Result<Option<update::Found>, String>>,
    utx: Sender<Result<Option<update::Found>, String>>,
    found: Option<update::Found>,
    manual_check: bool,
    msg: String,
    // mobile page scroll glide (inertial fling)
    scroll_y: f32,
    scroll_v: f32,
    scroll_drag: bool,
    scroll_last: Option<(f32, Instant)>,
}

fn cache_dir() -> std::path::PathBuf {
    store::dir().join("pcm-cache")
}

/// Fetch a link. In low-memory mode it goes to disk, never through one big buffer.
fn load_url(src: &str, low_memory: bool) -> Result<Audio, String> {
    let resp = ureq::get(src).timeout(Duration::from_secs(120)).call().map_err(|e| format!("download failed: {e}"))?;
    let ext = src.split(['?', '#']).next().unwrap_or("").rsplit('.').next().map(|s| s.to_ascii_lowercase());
    let ext = ext.filter(|e| e.len() <= 5 && e.chars().all(|c| c.is_ascii_alphanumeric()));
    let mut r = resp.into_reader();
    if !low_memory {
        let mut b = Vec::new();
        std::io::Read::read_to_end(&mut r, &mut b).map_err(|e| e.to_string())?;
        return tp7_decode::decode_bytes(b, ext.as_deref());
    }
    let dir = cache_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let tmp = dir.join(format!("download-{stamp}.{}", ext.as_deref().unwrap_or("bin")));
    let out = std::fs::File::create(&tmp)
        .and_then(|mut f| std::io::copy(&mut r, &mut f))
        .map_err(|e| format!("download failed: {e}"))
        .and_then(|_| tp7_decode::decode_file_mapped(&tmp.to_string_lossy(), &dir, CACHE_MAX));
    let _ = std::fs::remove_file(&tmp);
    out
}

fn spawn_load(tx: Sender<Loaded>, ctx: egui::Context, i: usize, src: String, low_memory: bool) {
    std::thread::spawn(move || {
        let r = std::panic::catch_unwind(|| {
            if src.starts_with("http://") || src.starts_with("https://") {
                load_url(&src, low_memory)
            } else if low_memory {
                tp7_decode::decode_file_mapped(&src, &cache_dir(), CACHE_MAX)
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
    pub fn new(cc: &eframe::CreationContext<'_>, cfg: Config) -> Self {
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
        let (dtx, drx) = channel();
        let mut app = App {
            cfg,
            idle_since: None,
            last_tick: Instant::now(),
            last_frame: Instant::now(),
            swiped: false,
            loading: false,
            playback: ("stop", String::new()),
            focused: true,
            dtx,
            drx,
            reel: st.reel.clone(),
            st,
            p,
            out,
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
            key_need_focus: false,
            np_last: (String::new(), false, 0, 1.0, Instant::now(), 0.0),
            engaged: false,
            urx,
            utx,
            found: None,
            manual_check: false,
            msg: String::new(),
            scroll_y: 0.0,
            scroll_v: 0.0,
            scroll_drag: false,
            scroll_last: None,
        };
        // reopen where we were
        if let Some(i) = app.p.tracks.iter().position(|t| t.src == app.st.last_src) {
            app.p.resume_at = app.st.last_t;
            app.p.load(i, false);
        }
        if update::enabled() && app.st.auto_update {
            app.start_check(&cc.egui_ctx);
        }
        app.apply_theme(&cc.egui_ctx);
        app
    }

    fn start_check(&self, ctx: &egui::Context) {
        let tx = self.utx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(update::check());
            ctx.request_repaint();
        });
    }

    /// Downloads off the UI thread (it used to freeze the window until the download finished).
    fn fetch_update(&mut self, f: update::Found, ctx: &egui::Context) {
        if platform::ANDROID {
            // In-app download + PackageInstaller (MainActivity.downloadAndInstall).
            self.msg = format!("Downloading update {}…", f.tag);
            self.st.last_offered_update = f.tag.clone();
            self.mark();
            if f.url.ends_with(".apk") || f.url.contains("/download/") {
                platform::download_and_install(&f.url);
            } else {
                platform::open_url(&f.url);
                self.msg = format!("Open {} to get the APK.", f.tag);
            }
            return;
        }
        self.msg = format!("Downloading update {}…", f.tag);
        self.st.last_offered_update = f.tag.clone();
        self.mark();
        let tx = self.dtx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let m = match update::download_and_open(&f) {
                Ok(p) => format!("Update {} saved, confirm install/replace: {}", f.tag, p.display()),
                Err(e) => {
                    platform::open_url(&f.url);
                    format!("Update download failed ({e}), opened the download page.")
                }
            };
            let _ = tx.send(m);
            ctx.request_repaint();
        });
    }
    fn apply_theme(&self, ctx: &egui::Context) {
        // set_theme, not set_visuals: otherwise the system theme overrides the PAGE choice
        ctx.set_theme(if self.st.dark { egui::Theme::Dark } else { egui::Theme::Light });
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

    fn remove_track(&mut self, i: usize) {
        let Some(src) = self.p.tracks.get(i).map(|t| t.src.clone()) else { return };
        self.p.remove(i);
        self.sync_tracks();
        // files the phone picker copied into the app go away with their last playlist entry
        let ours = platform::library_dir().map_or(false, |d| std::path::Path::new(&src).starts_with(d));
        if ours && !self.p.tracks.iter().any(|t| t.src == src) {
            let _ = std::fs::remove_file(&src);
            self.st.cues.remove(&src);
        }
    }
    fn apply_key(&mut self, v: &str) {
        let v = v.trim().to_string();
        self.key_box = None;
        if v.is_empty() {
            self.lyric_off();
        } else {
            self.st.np_key = v;
            self.np_last.0.clear();
            self.msg = "Lyric link key saved — press Play to update the server.".into();
            self.mark();
        }
    }

    // ----- press helpers -----
    /// edge detection for a pressable rect: (pressed, released, down)
    fn edges(&mut self, id: &'static str, down: bool) -> (bool, bool, bool) {
        let prev = self.prev_down.insert(id, down).unwrap_or(false);
        (down && !prev, !down && prev, down)
    }
    /// Is a finger resting on this control? Raw pointer state, so the control can sense clicks only
    /// (leaving drags to the page scroll) and long presses still last as long as the finger does.
    fn finger_on(&self, ctx: &egui::Context, resp: &egui::Response) -> bool {
        !self.swiped && ctx.input(|i| i.pointer.primary_down() && i.pointer.press_origin().map_or(false, |o| resp.interact_rect.contains(o)))
    }
    fn hold_ev(&mut self, id: &'static str, down: bool, thr: f32) -> Hold {
        if self.swiped {
            // the finger is scrolling the page: neither a tap nor a hold
            if !self.hold_t.get(id).map_or(false, |h| h.1) {
                self.hold_t.remove(id);
            }
        }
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
        while let Ok(ev) = self.link.events.try_recv() {
            match ev {
                lyric::Event::BadKey => {
                    self.st.np_key.clear();
                    self.np_asked = false;
                    self.msg = "Lyric link: server rejected the key (403). Enter it again.".into();
                    self.key_box = Some(String::new());
                    self.key_need_focus = true;
                    self.mark();
                }
                lyric::Event::Ok => {
                    // quiet success — keep prior status message if user-facing
                }
                lyric::Event::Err(e) => {
                    self.msg = format!("Lyric link error: {e}");
                }
            }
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
        // Effective rate: speed × motor (tape-stop), signed when reverse.
        let mut r = (self.p.speed() * self.p.motor_factor()).clamp(0.0, 16.0);
        if r < 0.05 && self.p.playing() {
            r = 0.05; // avoid zero rate while notionally playing
        }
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
            self.key_need_focus = true;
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

/// The app plus a thread that keeps it running while nothing is being drawn (screen off, app in
/// the background). Android stops asking for frames then, so without this the playlist would stall.
pub struct Shared(Arc<Mutex<Sendable>>);

struct Sendable(App);
// SAFETY: `App` is only !Send because cpal marks its stream handles so. The mutex gives one thread
// at a time exclusive access, and the Android stream (AAudio / Oboe) may be controlled from any thread.
unsafe impl std::marker::Send for Sendable {}

impl Shared {
    pub fn new(app: App, ctx: &egui::Context) -> Self {
        let shared = Arc::new(Mutex::new(Sendable(app)));
        let weak = Arc::downgrade(&shared);
        let ctx = ctx.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_millis(200));
            let Some(app) = weak.upgrade() else { break };
            let mut g = app.lock().unwrap_or_else(|p| p.into_inner());
            g.0.background_tick(&ctx);
        });
        Shared(shared)
    }
}

impl eframe::App for Shared {
    fn update(&mut self, ctx: &egui::Context, f: &mut eframe::Frame) {
        self.0.lock().unwrap_or_else(|p| p.into_inner()).0.update(ctx, f);
    }
    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
        self.0.lock().unwrap_or_else(|p| p.into_inner()).0.on_exit(gl);
    }
}

impl App {
    fn background_tick(&mut self, ctx: &egui::Context) {
        if self.last_frame.elapsed() < Duration::from_millis(700) {
            return; // the screen is live; `update` is doing the work
        }
        // no finger can be on the wheel or lever if nothing is on screen
        if self.wheel_on {
            self.p.wheel_up();
            self.wheel_on = false;
        }
        self.lever_on = false;
        self.p.lever = 0.0;
        self.advance(ctx);
        self.drive_audio(false);
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _f: &mut eframe::Frame) {
        let dropped: Vec<_> = ctx.input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect());
        if !dropped.is_empty() {
            self.add_paths(dropped);
        }
        // a finger that moves up or down (not on the wheel or lever) is scrolling
        let (down, dy) = ctx.input(|i| {
            (i.pointer.primary_down(), i.pointer.press_origin().zip(i.pointer.latest_pos()).map_or(0.0, |(a, b)| (b.y - a.y).abs()))
        });
        self.swiped = down && !self.wheel_on && !self.lever_on && (self.swiped || dy > 10.0);
        self.keys(ctx);
        self.last_frame = Instant::now();
        self.advance(ctx);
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

        let pg = if self.st.dark { Color32::from_rgb(0x12, 0x12, 0x12) } else if self.st.black { Color32::from_rgb(0xcf, 0xcf, 0xcf) } else { Color32::from_rgb(0xf0, 0xf0, 0xf1) };
        // Mobile: inertial page scroll (fling / glide). Desktop keeps normal ScrollArea.
        let mobile = platform::ANDROID || self.cfg.low_memory;
        if mobile && !self.scroll_drag {
            let dt = ctx.input(|i| i.unstable_dt).max(1e-4);
            if self.scroll_v.abs() > 8.0 {
                self.scroll_y = (self.scroll_y + self.scroll_v * dt).max(0.0);
                // Exponential friction ~ glide that settles in ~0.4–0.7s
                self.scroll_v *= (-6.5 * dt).exp();
                if self.scroll_v.abs() < 12.0 {
                    self.scroll_v = 0.0;
                }
                ctx.request_repaint();
            } else {
                self.scroll_v = 0.0;
            }
        }

        egui::CentralPanel::default().frame(egui::Frame::NONE.fill(pg)).show(ctx, |ui| {
            let mut area = egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .drag_to_scroll(true);
            if mobile {
                // Drive offset while gliding; while dragging, egui owns the offset.
                if !self.scroll_drag && self.scroll_v.abs() > 0.0 {
                    area = area.vertical_scroll_offset(self.scroll_y);
                } else if !self.scroll_drag {
                    // Keep programmatic position stable between frames
                    area = area.vertical_scroll_offset(self.scroll_y);
                }
            }
            let out = area.show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    self.device(ui, ctx);
                    self.panel(ui);
                });
            });
            if mobile {
                let y = out.state.offset.y;
                let max_y = out.content_size.y - out.inner_rect.height();
                let max_y = max_y.max(0.0);
                let pointer_down = ui.input(|i| i.pointer.any_down());
                if pointer_down {
                    if (y - self.scroll_y).abs() > 0.25 || self.scroll_drag {
                        let now = Instant::now();
                        if let Some((py, t0)) = self.scroll_last {
                            let dt = now.duration_since(t0).as_secs_f32().max(1e-3);
                            // Blend toward latest sample so short flicks still register
                            let sample = (y - py) / dt;
                            self.scroll_v = self.scroll_v * 0.35 + sample * 0.65;
                        }
                        self.scroll_last = Some((y, now));
                        self.scroll_drag = true;
                        self.scroll_y = y;
                    }
                } else if self.scroll_drag {
                    // Finger up → keep velocity for glide
                    self.scroll_drag = false;
                    self.scroll_last = None;
                    self.scroll_v = self.scroll_v.clamp(-5500.0, 5500.0);
                    // Tiny movements shouldn't coast
                    if self.scroll_v.abs() < 180.0 {
                        self.scroll_v = 0.0;
                    }
                    self.scroll_y = y.clamp(0.0, max_y);
                    if self.scroll_v.abs() > 0.0 {
                        ctx.request_repaint();
                    }
                } else if self.scroll_v.abs() < 1.0 {
                    // Scrollbar / wheel adjustments while idle
                    self.scroll_y = y.clamp(0.0, max_y);
                } else {
                    self.scroll_y = self.scroll_y.clamp(0.0, max_y);
                    if self.scroll_y <= 0.0 && self.scroll_v < 0.0 {
                        self.scroll_v = 0.0;
                    }
                    if self.scroll_y >= max_y && self.scroll_v > 0.0 {
                        self.scroll_v = 0.0;
                    }
                }
            }
        });
        self.pace(ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if self.rec.is_some() {
            self.stop_rec();
        }
        self.save_now();
    }
}

impl App {
    /// Everything that must keep going whether or not a frame is being drawn: loading, the player
    /// clock (auto-advance, loops), lyric link and saving.
    fn advance(&mut self, ctx: &egui::Context) {
        let dt = self.last_tick.elapsed().as_secs_f64().min(0.25);
        self.last_tick = Instant::now();
        // loader / pickers / updater
        if let Some(i) = self.p.want_load.take() {
            let src = self.p.tracks.get(i).map(|t| t.src.clone()).unwrap_or_default();
            self.p.cues = self.st.cues.get(&src).cloned().unwrap_or_default();
            self.loading = true;
            spawn_load(self.ltx.clone(), ctx.clone(), i, src, self.cfg.low_memory);
        }
        while let Ok((i, r)) = self.lrx.try_recv() {
            self.loading = false;
            match r {
                Ok(a) => self.p.audio_ready(i, a),
                Err(e) => self.p.load_failed(i, &format!("Could not load that audio: {e}")),
            }
        }
        while let Ok(ps) = self.frx.try_recv() {
            self.add_paths(ps);
        }
        for r in platform::poll() {
            match r {
                platform::Reply::Files(f) => self.add_paths(f),
                platform::Reply::Url(u) => {
                    self.url = u;
                    self.add_url();
                }
                platform::Reply::Key(k) => self.apply_key(&k),
                platform::Reply::Error(e) => self.msg = e,
                platform::Reply::Media(c) => match c.as_str() {
                    "toggle" => self.p.toggle(true),
                    "next" => self.p.step(1),
                    "prev" => self.p.prev_key(),
                    "pause" if self.p.playing() => self.p.toggle(true),
                    _ => {}
                },
            }
        }
        while let Ok(m) = self.drx.try_recv() {
            self.msg = m;
        }
        while let Ok(r) = self.urx.try_recv() {
            match r {
                Ok(f) => {
                    if self.manual_check {
                        self.msg = match &f {
                            Some(f) => format!("Update available: {}", f.tag),
                            None => match update::current_tag() {
                                Some(t) => format!("You have the latest version ({t})."),
                                None => "You have the latest version.".into(),
                            },
                        };
                    }
                    if self.st.auto_update {
                        if let Some(found) = f.clone().filter(|f| f.tag != self.st.last_offered_update) {
                            self.fetch_update(found, ctx);
                        }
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
        self.p.tick(dt);
        // cues persist per track. Not while a load is pending: auto-advance has already cleared the
        // cues for the new track, and saving that would erase the ones stored for it.
        if let Some(c) = self.p.cur.filter(|_| self.p.want_load.is_none()).and_then(|c| self.p.tracks.get(c)) {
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
    }

    /// Open, pause or reopen the audio device to match what is going on.
    fn drive_audio(&mut self, focused: bool) {
        let sounding = self.p.playing() || self.wheel_on || self.lever_on;
        if sounding {
            self.idle_since = None;
            self.out.set_active(true);
        } else if self.cfg.low_memory {
            let t = *self.idle_since.get_or_insert_with(Instant::now);
            if !focused || t.elapsed() > Duration::from_secs(2) {
                self.out.set_active(false);
            }
        }
        self.out.revive(&self.p.eng);
        self.report_playback();
    }

    /// Tell the phone's playback service (screen-off playback, notification) what we are doing.
    fn report_playback(&mut self) {
        let title = self.p.cur.and_then(|c| self.p.tracks.get(c)).map(|t| t.title.clone());
        // a track that is still loading counts as playing, so the service survives auto-advance
        let changing = (self.loading || self.p.want_load.is_some()) && self.p.autoplay_on_load;
        let state = match &title {
            _ if self.rec.is_some() => "rec",
            Some(_) if self.p.playing() || changing => "play",
            Some(_) => "pause",
            None => "stop",
        };
        let now = (state, title.unwrap_or_default());
        if self.playback.0 != now.0 || self.playback.1 != now.1 {
            platform::set_playback(now.0, &now.1);
            self.playback = now;
        }
    }

    /// Audio device and redraw scheduling.
    fn pace(&mut self, ctx: &egui::Context) {
        let (focused, touching) = ctx.input(|i| (i.focused, i.pointer.any_down()));
        if self.focused && !focused && self.dirty {
            self.save_now(); // a phone may kill a backgrounded app without calling on_exit
        }
        self.focused = focused;
        self.drive_audio(focused);
        let sounding = self.p.playing() || self.wheel_on || self.lever_on;
        let interacting = touching || self.wheel_on || self.lever_on;
        let animating = sounding || self.rec.is_some() || self.lvl > 0.01 || self.p.flash.is_some();
        let ms = if interacting {
            16
        } else if animating {
            if self.cfg.low_memory { 33 } else { 16 }
        } else if self.armed || !self.dot_taps.is_empty() {
            100
        } else {
            500
        };
        ctx.request_repaint_after(Duration::from_millis(ms));
    }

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
        let avail = ui.available_width();
        let w = (avail - 84.0).clamp(260.0, 440.0);
        let h = w * 783.0 / 542.0;
        let cq = w / 100.0;
        // room around the body for the antenna, the lever track (left), the side keys (right) and the knob (below)
        let (resp, painter) = ui.allocate_painter(vec2(w + 24.0 * cq, h * 1.2 + 6.0 * cq), Sense::hover());
        let o = pos2(resp.rect.center().x - w / 2.0, resp.rect.min.y + 0.075 * h);
        let black = self.st.black;
        let pgdark = self.st.dark;
        let th = Th::new(black, pgdark);
        let fx = |p: f32| o.x + w * p / 100.0;
        let fy = |p: f32| o.y + h * p / 100.0;
        let R = |l: f32, t: f32, wp: f32, hp: f32| Rect::from_min_size(pos2(fx(l), fy(t)), vec2(w * wp / 100.0, h * hp / 100.0));
        let body = Rect::from_min_size(o, vec2(w, h));
        let ink = th.pt;
        let blink = (ctx.input(|i| i.time) * 1.2).fract() < 0.5;
        let playing = self.p.playing();
        let rec_on = self.rec.is_some();

        // ---- antenna, lever track, tabs (behind / outside the body) ----
        grad_rr(&painter, R(12.0, -6.6, 3.0, 7.6), 0.6 * cq, &[(0.0, th.a1), (1.0, th.a2)], true);
        grad_rr(&painter, R(-1.7, 78.1, 1.8, 15.0), 0.9 * cq, &[(0.0, th.s2), (1.0, th.s1)], true);
        // ---- body ----
        painter.rect_filled(body.expand(1.0), CornerRadius::same((2.6 * cq + 1.0) as u8), th.ring);
        grad_rr(&painter, body, 2.6 * cq, &th.bodyg, false);
        painter.rect_filled(R(0.0, 75.2, 75.0, 0.8), CornerRadius { nw: 0, ne: 0, sw: 0, se: 0 }, th.grv);
        painter.line_segment([body.left_top() + vec2(2.6 * cq, 1.0), body.right_top() + vec2(-2.6 * cq, 1.0)], Stroke::new(1.0_f32, th.hl));
        // logo, mics
        painter.text(pos2(fx(5.5), fy(4.1)), Align2::LEFT_TOP, "TP-7", FontId::proportional(6.8 * cq * 1.25), th.logo);
        for (x, big) in [(33.8f32, true), (50.0, true)] {
            let c = pos2(fx(x) + cq, fy(5.5) + cq);
            painter.circle_filled(c, 1.0 * cq + 0.3 * cq, th.micr);
            painter.circle_filled(c, 1.0 * cq, th.micbg);
            if big {
                painter.circle_filled(c, 0.7 * cq, th.micbg.gamma_multiply(0.75));
            }
        }
        // ---- OLED ----
        let oled = R(74.2, 2.6, 22.1, 8.4);
        painter.rect_filled(oled.expand(0.75 * cq), CornerRadius::same((2.0 * cq) as u8), Color32::from_rgb(0x0a, 0x0a, 0x0a));
        painter.rect_filled(oled.expand(0.35 * cq), CornerRadius::same((1.7 * cq) as u8), Color32::from_rgb(0x3a, 0x3a, 0x3a));
        painter.rect_filled(oled, CornerRadius::same((1.4 * cq) as u8), Color32::BLACK);
        {
            // OLED readouts. On Android, fractional font sizes / positions cause glyphs to
            // eat into each other; keep everything on whole pixels and ellipsize cleanly.
            let snap = |v: f32| v.round();
            let pad = snap((1.4 * cq).max(3.0));
            // Clip a hair larger than the black bezel so glyph margins are not shaved off.
            let clip = oled.expand(1.0);
            let pc = painter.with_clip_rect(clip);

            let mut title = self.p.title().to_uppercase();
            if rec_on {
                title = "REC".into();
            } else if self.armed {
                title = "ARMED".into();
            }
            // Prefer a modest integer size so the font atlas is stable.
            let title_px = snap((3.4 * cq).clamp(10.0, 13.0)).max(10.0);
            let font = FontId::proportional(title_px);
            let max_w = (oled.width() - pad * 2.0).max(8.0);

            // Fit title: measure full string, then ellipsize by whole characters.
            let mut shown = title.clone();
            let mut galley = pc.layout_no_wrap(shown.clone(), font.clone(), Color32::WHITE);
            if galley.size().x > max_w {
                let chars: Vec<char> = title.chars().collect();
                let mut lo = 0usize;
                let mut hi = chars.len();
                shown = "…".into();
                while lo < hi {
                    let mid = (lo + hi + 1) / 2;
                    let candidate: String = chars[..mid].iter().collect::<String>().trim_end().to_string() + "…";
                    let g = pc.layout_no_wrap(candidate.clone(), font.clone(), Color32::WHITE);
                    if g.size().x <= max_w {
                        shown = candidate;
                        galley = g;
                        lo = mid;
                    } else {
                        hi = mid - 1;
                    }
                }
                if lo == 0 {
                    galley = pc.layout_no_wrap(shown.clone(), font.clone(), Color32::WHITE);
                }
            }

            let title_pos = pos2(snap(oled.min.x + pad), snap(oled.min.y + pad * 0.55));
            pc.galley(title_pos, galley, Color32::WHITE);

            // Counter (mm.ss) bottom-left.
            let t = if let Some(r) = &self.rec { r.secs() } else { self.p.time() };
            let counter = fmt_counter(t);
            let cpx = snap((2.3 * cq).clamp(9.0, 11.0)).max(9.0);
            let cfont = FontId::monospace(cpx);
            let cgalley = pc.layout_no_wrap(counter, cfont, Color32::WHITE);
            let cpos = pos2(
                snap(oled.min.x + pad),
                snap(oled.max.y - pad - cgalley.size().y),
            );
            pc.galley(cpos, cgalley, Color32::WHITE);

            // Track badge bottom-right.
            let trk = self.p.cur.map(|c| format!("{:02}", c + 1)).unwrap_or_else(|| "--".into());
            let bpx = snap((2.0 * cq).clamp(8.0, 10.0)).max(8.0);
            let bfont = FontId::monospace(bpx);
            let bgalley = pc.layout_no_wrap(trk, bfont, Color32::BLACK);
            let badge_w = snap((bgalley.size().x + 1.2 * cq).max(3.4 * cq));
            let badge_h = snap((bgalley.size().y + 0.8 * cq).max(2.6 * cq));
            let tr = Rect::from_min_max(
                pos2(snap(oled.max.x - pad - badge_w), snap(oled.max.y - pad - badge_h)),
                pos2(snap(oled.max.x - pad), snap(oled.max.y - pad)),
            );
            pc.rect_filled(tr, CornerRadius::same(snap((0.7 * cq).clamp(2.0, 4.0)) as u8), Color32::WHITE);
            let bpos = pos2(
                snap(tr.center().x - bgalley.size().x * 0.5),
                snap(tr.center().y - bgalley.size().y * 0.5),
            );
            pc.galley(bpos, bgalley, Color32::BLACK);
        }
        // "M" boxes
        let mbox = |c: Pos2, rot: bool| {
            let s = 4.1 * cq;
            let rect = Rect::from_center_size(c, vec2(s, s));
            if rot {
                painter.add(Shape::convex_polygon(rr_pts(c, vec2(s, s) / 2.0, 0.7 * cq, -45f32.to_radians()), Color32::TRANSPARENT, Stroke::new(1.0_f32, th.pt)));
            } else {
                painter.rect_filled(rect, CornerRadius::same((0.7 * cq) as u8), th.bxbg);
                painter.text(rect.center(), Align2::CENTER_CENTER, "M", FontId::proportional(3.0 * cq * 1.1), th.bxfg);
            }
        };
        mbox(pos2(fx(94.0) + 2.05 * cq, fy(19.1) + 2.05 * cq), false);
        // ---- side keys (right edge): wheel mode / previous / next ----
        for (id, t, hh) in [("s1", 14.0f32, 13.2f32), ("s2", 31.2, 5.6), ("s3", 43.8, 5.4)] {
            let rc = R(100.0, t, 1.2, hh);
            let rr = ui.interact(rc.expand2(vec2(6.0, 0.0)), ui.id().with(id), Sense::click());
            let off = if rr.is_pointer_button_down_on() { -0.4 * cq } else { 0.0 };
            grad_rr(&painter, rc.translate(vec2(off, 0.0)).expand(0.0), 0.6 * cq, &[(0.0, th.s1), (1.0, th.s2)], true);
            if rr.clicked() {
                match id {
                    "s1" => self.p.cycle_wheel_mode(),
                    "s2" => self.p.prev_key(),
                    _ => self.p.step(1),
                }
            }
        }
        // ---- lever (left) ----
        let lt = R(-8.4, 13.9, 4.2, 52.8);
        let lresp = ui.interact(lt.expand(6.0), ui.id().with("lever"), Sense::drag());
        let down = lresp.is_pointer_button_down_on();
        if down && !self.lever_on {
            self.lever_on = true;
            self.lever_y0 = ctx.input(|i| i.pointer.interact_pos()).map(|p| p.y).unwrap_or(0.0);
        }
        if self.lever_on {
            if down {
                if let Some(p) = ctx.input(|i| i.pointer.interact_pos()) {
                    self.p.lever = ((p.y - self.lever_y0) / (lt.height() * 0.28)).clamp(-1.0, 1.0) as f64;
                }
            } else {
                self.lever_on = false;
                self.p.lever = 0.0;
            }
        }
        {
            // springs back to centre when released
            let ang = (-(self.p.lever as f32) * 7.0).to_radians();
            let c = lt.center();
            painter.add(Shape::convex_polygon(rr_pts(c, lt.size() / 2.0, 2.1 * cq, ang), th.h1, Stroke::new(0.22 * cq, th.lring2)));
            // pivot arm and screw head
            let rot = |v: egui::Vec2| vec2(v.x * ang.cos() - v.y * ang.sin(), v.x * ang.sin() + v.y * ang.cos());
            let arm_c = c + rot(vec2(lt.width() * (0.35 + 0.825 - 0.5), 0.0));
            painter.add(Shape::convex_polygon(rr_pts(arm_c, vec2(lt.width() * 1.65, lt.height() * 0.112) / 2.0, 4.0 * cq, ang), th.h2, Stroke::new(0.22 * cq, th.lring2)));
            let sc = c + rot(vec2(lt.width() * (0.84 - 0.5), 0.0));
            painter.circle_filled(sc, lt.width() * 0.36 + 0.25 * cq, th.lring2);
            painter.circle_filled(sc, lt.width() * 0.36, th.screw1.lerp_to_gamma(th.screw2, 0.6));
            painter.circle_filled(sc - vec2(lt.width() * 0.08, lt.width() * 0.1), lt.width() * 0.14, th.screw1);
        }
        let tri_d = |c: Pos2, down: bool| {
            let s = 1.5 * cq;
            let pts = if down { vec![pos2(c.x - s, c.y - s * 0.8), pos2(c.x + s, c.y - s * 0.8), pos2(c.x, c.y + s * 0.9)] } else { vec![pos2(c.x - s, c.y + s * 0.8), pos2(c.x + s, c.y + s * 0.8), pos2(c.x, c.y - s * 0.9)] };
            painter.add(Shape::convex_polygon(pts, th.lab, Stroke::NONE));
        };
        tri_d(pos2(fx(3.35), fy(18.4) + 1.5 * cq), false);
        tri_d(pos2(fx(3.35), fy(18.4) + 3.4 * cq), false);
        tri_d(pos2(fx(3.35), fy(57.7) + 1.5 * cq), true);
        painter.text(pos2(fx(3.35), fy(57.7) + 5.0 * cq), Align2::CENTER_CENTER, "R", FontId::proportional(3.2 * cq * 1.1), th.lab);
        // ---- wheel ----
        let dia = w * 0.928;
        let wc = pos2(fx(4.1) + dia / 2.0, fy(8.3) + dia / 2.0);
        let wr = dia / 2.0;
        let reel_off = self.reel == "off";
        let spins = (!reel_off && !(rec_on && self.reel == "play")) || self.p.is_scratching();
        let ang = if spins { self.p.platter_angle() as f32 } else { 0.0 };
        painter.circle_filled(wc, wr + 0.8 * cq, th.pr2);
        painter.circle_filled(wc, wr + 0.22 * cq, th.pr1);
        grad_rr(&painter, Rect::from_center_size(wc, vec2(dia, dia)), wr, &th.wheelg, false);
        painter.circle_stroke(wc, wr, Stroke::new(1.0_f32, th.pr1));
        {
            let a = ang.to_radians();
            let rot = |v: egui::Vec2| vec2(v.x * a.cos() - v.y * a.sin(), v.x * a.sin() + v.y * a.cos());
            let to = |fx_: f32, fy_: f32| wc + rot(vec2((fx_ / 100.0 - 0.5) * dia, (fy_ / 100.0 - 0.5) * dia));
            // diagonal rule with a gap in the middle
            let d1 = vec2(1.0, -1.0).normalized();
            let half = dia * 0.478;
            for (s, e) in [(-1.0f32, -0.308f32), (0.308, 1.0)] {
                painter.line_segment([wc + rot(d1 * half * s), wc + rot(d1 * half * e)], Stroke::new(1.0_f32, th.dg));
            }
            // labels, rotated with the wheel
            rot_text(&painter, to(27.7, 27.9), "96 / 24", 3.1 * cq * 1.15, th.pt, ang + 45.0);
            let c2 = to(71.1, 71.4);
            let u = rot(rotv(vec2(1.0, 0.0), 45f32.to_radians()));
            rot_text(&painter, c2 + u * (-5.2 * cq), "3", 3.1 * cq * 1.15, th.pt, ang + 45.0);
            for k in [-2.2f32, -0.7] {
                painter.circle_stroke(c2 + u * (k * cq), 1.2 * cq, Stroke::new(1.0_f32, th.pt));
            }
            let mc = c2 + u * (4.2 * cq);
            painter.add(Shape::convex_polygon(rr_pts(mc, vec2(4.1 * cq, 4.1 * cq) / 2.0, 0.7 * cq, ang.to_radians()), Color32::TRANSPARENT, Stroke::new(1.0_f32, th.pt)));
            rot_text(&painter, mc, "M", 3.0 * cq * 1.1, th.pt, ang);
            // hub with its three screws
            let hr = dia * 0.262 / 2.0;
            painter.circle_filled(wc, hr + 0.3 * cq, th.hubr);
            painter.circle_filled(wc, hr, th.hub1);
            painter.circle_filled(wc + vec2(hr * 0.12, hr * 0.15), hr * 0.8, th.hub2.gamma_multiply(0.7));
            let hub_tl = wc - vec2(hr, hr);
            for (sx, sy) in [(39.8f32, 16.3f32), (81.4, 57.1), (26.1, 72.1)] {
                let p = wc + rot(hub_tl + vec2(sx / 100.0 * hr * 2.0, sy / 100.0 * hr * 2.0) - wc);
                painter.circle_filled(p, hr * 0.065, th.hd2);
                painter.circle_filled(p - vec2(hr * 0.02, hr * 0.02), hr * 0.04, th.hd1);
            }
        }
        // ---- indicator dot (wheel mode / hidden tape-stop switch) ----
        let dot_c = pos2(fx(7.9) + w * 0.077 / 2.0, fy(66.2) + w * 0.077 / 2.0);
        let dr = w * 0.077 / 2.0;
        let motor_on = self.p.tape_stop;
        let (d1c, d2c) = if rec_on || (self.armed && blink) {
            (Color32::from_rgb(0xff, 0x9a, 0x70), Color32::from_rgb(0xff, 0x4f, 0x12))
        } else if motor_on {
            (Color32::from_rgb(0xb0, 0xd8, 0xff), Color32::from_rgb(0x40, 0x90, 0xff))
        } else {
            (th.d1, th.d2)
        };
        if playing {
            painter.circle_filled(dot_c, dr + 2.4 * cq, Color32::from_white_alpha(28));
        }
        if rec_on {
            painter.circle_filled(dot_c, dr + 3.0 * cq, Color32::from_rgba_unmultiplied(0xff, 0x4f, 0x12, 60));
        } else if motor_on {
            painter.circle_filled(dot_c, dr + 3.0 * cq, Color32::from_rgba_unmultiplied(0x40, 0x90, 0xff, 50));
        }
        painter.circle_filled(dot_c, dr + 0.3 * cq, th.dr);
        painter.circle_filled(dot_c, dr, d2c);
        painter.circle_filled(dot_c - vec2(dr * 0.2, dr * 0.25), dr * 0.7, if self.p.wm == WheelMode::Speed { d1c.gamma_multiply(1.3) } else { d1c });
        // Generous hit target so 5-tap is easy on trackpads / touch.
        // Read the press straight from the pointer: the wheel's square hit box overlaps this corner and,
        // being registered later, used to swallow the clicks before the dot ever saw them.
        let dot_hit = (dr * 4.0).max(18.0);
        let dot_pressed = ctx.input(|i| i.pointer.primary_pressed() && i.pointer.interact_pos().map_or(false, |p| (p - dot_c).length() <= dot_hit));
        if dot_pressed {
            let now = Instant::now();
            self.dot_taps.retain(|t| now.duration_since(*t).as_millis() < 3000);
            self.dot_taps.push(now);
            let n = self.dot_taps.len();
            if n >= 5 {
                self.dot_taps.clear();
                self.p.toggle_motor_feature();
                self.st.tape_stop = self.p.tape_stop;
                self.mark();
                self.msg = if self.p.tape_stop { "MOTOR ON (tape stop)".into() } else { "MOTOR OFF".into() };
            } else {
                self.msg = format!("MOTOR? {n}/5");
            }
        } else if self.dot_taps.len() == 1 && self.dot_taps[0].elapsed().as_millis() > 450 {
            // Idle single tap → cycle wheel mode (deferred so it does not break 5-tap).
            self.dot_taps.clear();
            self.p.cycle_wheel_mode();
        } else if !self.dot_taps.is_empty() {
            if self.dot_taps.last().map(|t| t.elapsed().as_millis() > 3000).unwrap_or(false) {
                self.dot_taps.clear();
            }
        }
        // ---- volume cap (+ / -) ----
        {
            let c = pos2(fx(87.5), fy(67.1));
            let ang = -45f32.to_radians();
            painter.add(Shape::convex_polygon(rr_pts(c, vec2(23.0 * cq, 9.5 * cq) / 2.0 + vec2(0.55 * cq, 0.55 * cq), 5.0 * cq, ang), th.cr2, Stroke::NONE));
            painter.add(Shape::convex_polygon(rr_pts(c, vec2(23.0 * cq, 9.5 * cq) / 2.0 + vec2(0.3 * cq, 0.3 * cq), 5.0 * cq, ang), th.cr1, Stroke::NONE));
            painter.add(Shape::convex_polygon(rr_pts(c, vec2(23.0 * cq, 9.5 * cq) / 2.0, 5.0 * cq, ang), th.c1, Stroke::NONE));
            for (id, cx, cy, sym) in [("vp", 92.1f32, 63.9f32, "+"), ("vm", 83.0, 70.2, "−")] {
                let cc = pos2(fx(cx), fy(cy));
                let rr = w * 0.077 / 2.0;
                let resp = ui.interact(Rect::from_center_size(cc, vec2(rr * 2.4, rr * 2.4)), ui.id().with(id), Sense::click());
                painter.circle_filled(cc, rr + 0.3 * cq, th.vr);
                painter.circle_filled(cc, rr, th.v2);
                painter.circle_filled(cc - vec2(0.0, rr * 0.1), rr * 0.85, th.v1.gamma_multiply(0.9));
                painter.text(cc, Align2::CENTER_CENTER, sym, FontId::proportional(4.4 * cq * 1.3), th.vfg);
                if { let f = self.finger_on(ctx, &resp); self.repeat(if id == "vp" { "vp" } else { "vm" }, f) } {
                    let v = self.p.volume() + if id == "vp" { 0.05 } else { -0.05 };
                    self.p.set_volume(v);
                    self.mark();
                }
            }
        }
        // ---- wheel interaction ----
        let wresp = ui.interact(Rect::from_center_size(wc, vec2(dia, dia)), ui.id().with("wheel"), Sense::click_and_drag());
        let inp = ctx.input(|i| i.pointer.clone());
        if !reel_off {
            if let Some(pp) = inp.interact_pos() {
                let v = pp - wc;
                let a = (v.y as f64).atan2(v.x as f64).to_degrees();
                if !self.wheel_on && wresp.is_pointer_button_down_on() && inp.press_origin().map_or(false, |o| (o - wc).length() <= wr) {
                    self.wheel_on = true;
                    self.wheel_moved = false;
                    self.wheel_hub = v.length() <= dia * 0.131;
                    self.wheel_last = a;
                    self.wheel_trav = 0.0;
                    self.wheel_t0 = Instant::now();
                    self.wheel_fired = false;
                    self.wheel_pause = false;
                    self.p.on_hub = self.wheel_hub;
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
            if wresp.hovered() && inp.hover_pos().map_or(false, |p| (p - wc).length() <= wr) {
                let sc = ctx.input(|i| i.smooth_scroll_delta.y) as f64;
                if sc != 0.0 {
                    self.p.wheel_scroll(-sc);
                    ctx.input_mut(|i| i.smooth_scroll_delta = egui::Vec2::ZERO);
                }
            }
        }
        // ---- keys: REC / PLAY / STOP ----
        let keys: [(&'static str, f32, f32); 3] = [("rec", 0.0, 23.8), ("pp", 24.9, 24.0), ("stop", 50.0, 24.2)];
        for (id, x, kw) in keys {
            let rc = R(x, 75.9, kw, 24.1);
            let resp = ui.interact(rc, ui.id().with(id), Sense::click());
            let down = self.finger_on(ctx, &resp);
            let rcd = if down { rc.translate(vec2(0.0, 0.4 * cq)) } else { rc };
            let r6 = (0.6 * cq) as u8;
            let rad = CornerRadius { nw: r6, ne: r6, sw: if id == "rec" { (2.6 * cq) as u8 } else { 0 }, se: 0 };
            painter.rect_filled(rcd.expand(0.3 * cq), rad, th.kr);
            grad_rr(&painter, rcd, 0.6 * cq, &[(0.0, th.k1), (1.0, th.k2)], false);
            painter.line_segment([rcd.left_top() + vec2(0.6 * cq, 0.3 * cq), rcd.right_top() + vec2(-0.6 * cq, 0.3 * cq)], Stroke::new(0.45 * cq, th.kh));
            let c = pos2(rcd.center().x, rcd.min.y + 8.1 * cq);
            match id {
                "rec" => {
                    let col = if rec_on || (self.armed && blink) { Color32::from_rgb(0xff, 0x4f, 0x12) } else { th.rfg };
                    { painter.circle_filled(c, 2.5 * cq, col); }
                }
                "pp" => {
                    if playing {
                        painter.rect_filled(Rect::from_center_size(c - vec2(1.5 * cq, 0.0), vec2(1.3 * cq, 4.4 * cq)), CornerRadius::ZERO, th.kfg);
                        painter.rect_filled(Rect::from_center_size(c + vec2(1.5 * cq, 0.0), vec2(1.3 * cq, 4.4 * cq)), CornerRadius::ZERO, th.kfg);
                    } else {
                        tri(&painter, c, 2.6 * cq, 1.0, th.kfg);
                    }
                }
                _ => {
                    painter.rect_filled(Rect::from_center_size(c, vec2(3.8 * cq, 3.8 * cq)), CornerRadius::ZERO, th.kfg);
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
        let rec_down = self.prev_down.get("rec").copied().unwrap_or(false);
        if self.memo && !rec_down && !ctx.input(|i| i.pointer.primary_down()) {
            self.memo = false;
            self.stop_rec();
        }
        // ---- meters ----
        for x in [84.9f32, 90.8] {
            painter.rect_filled(R(x, 76.1, 1.3, 20.4).expand(0.2 * cq), CornerRadius::same((1.2 * cq) as u8), th.slr);
            painter.rect_filled(R(x, 76.1, 1.3, 20.4), CornerRadius::same((1.0 * cq) as u8), th.sl);
        }
        let n1 = ((self.lvl * 1.6 * 16.0).ceil() as i32).min(16);
        let n2 = ((self.lvl * 0.93 * 1.6 * 16.0).ceil() as i32).min(16);
        let mr = R(79.0, 76.1, 18.0, 20.4);
        let (sx, sy) = (mr.width() / 98.0, mr.height() / 160.0);
        for (cx, n) in [(35.5f32, n1), (67.5, n2)] {
            for i in 0..16 {
                let r = Rect::from_min_size(mr.min + vec2((cx - 2.0) * sx, (150.0 - i as f32 * 10.0) * sy), vec2(4.0 * sx, 8.0 * sy));
                painter.rect_filled(r, CornerRadius::ZERO, if i < n { if i > 12 { Color32::from_rgb(0xff, 0x4f, 0x12) } else { th.mlit } } else { th.mun });
            }
        }
        painter.line_segment([pos2(fx(79.2), fy(81.2)), pos2(fx(96.2), fy(81.2))], Stroke::new(1.0_f32, th.xh.gamma_multiply(0.85)));
        // ---- volume knob (hangs below the body) ----
        let kn = R(76.6, 100.0, 19.8, 13.9);
        let kresp = ui.interact(kn, ui.id().with("knob"), Sense::drag());
        if kresp.dragged() {
            let v = self.p.volume() + kresp.drag_delta().x / 200.0;
            self.p.set_volume(v);
            self.mark();
        }
        if kresp.hovered() {
            let sc = ctx.input(|i| i.smooth_scroll_delta.y);
            if sc != 0.0 {
                self.p.set_volume(self.p.volume() + sc / 1500.0);
                self.mark();
                ctx.input_mut(|i| i.smooth_scroll_delta = egui::Vec2::ZERO);
            }
        }
        {
            painter.rect_filled(kn.expand(0.3 * cq), CornerRadius { nw: 0, ne: 0, sw: cq as u8, se: cq as u8 }, th.knr);
            painter.rect_filled(kn, CornerRadius { nw: 0, ne: 0, sw: cq as u8, se: cq as u8 }, th.kn1);
            let kp = painter.with_clip_rect(kn);
            let off = (self.p.volume() * 300.0) % 8.0;
            let step = 4.0f32;
            let mut x = kn.min.x - kn.height() + off;
            while x < kn.max.x + kn.height() {
                kp.line_segment([pos2(x, kn.max.y), pos2(x + kn.height(), kn.min.y)], Stroke::new(1.0_f32, th.kn2.gamma_multiply(0.55)));
                kp.line_segment([pos2(x, kn.min.y), pos2(x + kn.height(), kn.max.y)], Stroke::new(1.0_f32, th.kn2.gamma_multiply(0.55)));
                x += step * 2.0;
            }
            kp.rect_filled(Rect::from_min_size(kn.min, vec2(kn.width(), kn.height() * 0.13)), CornerRadius::ZERO, th.kn2);
            // edge shading
            for i in 0..14 {
                let a = (190.0 * (1.0 - i as f32 / 14.0)) as u8;
                kp.line_segment([pos2(kn.min.x + i as f32, kn.min.y), pos2(kn.min.x + i as f32, kn.max.y)], Stroke::new(1.0_f32, Color32::from_black_alpha(a)));
                kp.line_segment([pos2(kn.max.x - i as f32, kn.min.y), pos2(kn.max.x - i as f32, kn.max.y)], Stroke::new(1.0_f32, Color32::from_black_alpha(a)));
            }
        }
        // long-press on the OLED shows file info
        let oresp = ui.interact(oled, ui.id().with("oled"), Sense::click());
        let on_oled = self.finger_on(ctx, &oresp);
        if self.hold_ev("oled", on_oled, 0.55) == Hold::Held {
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

    fn pbtn(&self, ui: &mut Ui, w: f32, label: &str, on: bool) -> egui::Response {
        let fill = if on { ORANGE } else if self.st.dark { Color32::from_rgb(0x2d, 0x2d, 0x2d) } else { Color32::from_rgb(0x1b, 0x1b, 0x1b) };
        let t = egui::RichText::new(label).size(12.0).strong().color(Color32::from_rgb(0xee, 0xee, 0xee));
        ui.add_sized([w, 36.0], egui::Button::new(t).fill(fill).corner_radius(9.0).stroke(Stroke::NONE))
    }
    /// a row of buttons sharing the width by weight
    fn prow(&self, ui: &mut Ui, pw: f32, items: &[(&str, bool, f32)]) -> Vec<egui::Response> {
        let gap = 8.0;
        let tot: f32 = items.iter().map(|i| i.2).sum();
        let avail = pw - gap * (items.len() as f32 - 1.0);
        let mut out = vec![];
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for (l, on, wt) in items {
                out.push(self.pbtn(ui, avail * wt / tot, l, *on));
            }
        });
        ui.add_space(2.0);
        out
    }

    fn panel(&mut self, ui: &mut Ui) {
        let pw = (ui.available_width() - 32.0).clamp(240.0, 440.0);
        ui.add_space(14.0);
        ui.allocate_ui(vec2(pw, 0.0), |ui| {
            ui.set_width(pw);
            let r = self.prow(ui, pw, &[(if self.st.black { "EDITION: BLACK" } else { "EDITION: ALUMINUM" }, false, 1.0), (if self.st.dark { "PAGE: DARK" } else { "PAGE: LIGHT" }, false, 1.0)]);
            if r[0].clicked() {
                self.st.black = !self.st.black;
                self.mark();
            }
            if r[1].clicked() {
                self.st.dark = !self.st.dark;
                self.apply_theme(ui.ctx());
                self.mark();
            }
            // status line
            let status = if self.rec.is_some() { "REC" } else if self.armed { "ARMED" } else { self.p.status() };
            ui.horizontal(|ui| {
                ui.set_height(30.0);
                ui.label(egui::RichText::new(status).monospace().size(11.0));
                let d = self.p.dur();
                let txt = if d > 0.0 { fmt_time(d) } else { "--:--".into() };
                ui.add_space((pw - 260.0).max(10.0) / 2.0);
                ui.label(egui::RichText::new(txt).monospace().size(11.0));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let t = egui::RichText::new(format!("◎ {}", self.p.wm.label())).size(12.0).strong().color(Color32::from_rgb(0xee, 0xee, 0xee));
                    let fill = if self.st.dark { Color32::from_rgb(0x2d, 0x2d, 0x2d) } else { Color32::from_rgb(0x1b, 0x1b, 0x1b) };
                    if ui.add_sized([84.0, 28.0], egui::Button::new(t).fill(fill).corner_radius(9.0)).clicked() {
                        self.p.cycle_wheel_mode();
                    }
                });
            });
            let sp = self.p.speed();
            let sl = if sp >= 100.0 { format!("{}×", sp.round()) } else { format!("{:.2}×", sp) };
            let t = self.p.tape();
            let r = self.prow(ui, pw, &[("◀ SLOW", false, 1.0), (&sl, false, 1.3), ("FAST ▶", false, 1.0), ("TAPE", t, 1.0)]);
            let f = self.finger_on(ui.ctx(), &r[0]);
            if self.repeat("slow", f) {
                self.p.nudge(-1.0);
            }
            if r[1].clicked() {
                self.p.set_speed(1.0);
            }
            let f = self.finger_on(ui.ctx(), &r[2]);
            if self.repeat("fast", f) {
                self.p.nudge(1.0);
            }
            if r[3].clicked() {
                self.p.toggle_tape();
            }
            let ps = self.p.pitch();
            let pl = format!("{:+} st", (ps * 100.0).round() / 100.0);
            let rv = self.p.reversed();
            let r = self.prow(ui, pw, &[("- PITCH", false, 1.0), (&pl, false, 1.3), ("PITCH +", false, 1.0), ("◀ REV", rv, 1.0)]);
            let f = self.finger_on(ui.ctx(), &r[0]);
            if self.repeat("pdn", f) {
                let v = self.p.pitch() - 1.0;
                self.p.set_pitch(v);
            }
            if r[1].clicked() {
                self.p.set_pitch(0.0);
            }
            let f = self.finger_on(ui.ctx(), &r[2]);
            if self.repeat("pup", f) {
                let v = self.p.pitch() + 1.0;
                self.p.set_pitch(v);
            }
            if r[3].clicked() {
                self.p.set_rev(!rv);
            }
            let ab = self.p.ab_label();
            let r = self.prow(ui, pw, &[("⚑ CUE", false, 1.0), ("◀ CUE", false, 1.0), ("CUE ▶", false, 1.0), (&ab, self.p.ab != Ab::Off, 1.0)]);
            let f = self.finger_on(ui.ctx(), &r[0]);
            match self.hold_ev("cue", f, 0.7) {
                Hold::Held => self.p.clear_cues(),
                Hold::Tap => self.p.add_cue(),
                _ => {}
            }
            if r[1].clicked() {
                self.p.jump_cue(-1);
            }
            if r[2].clicked() {
                self.p.jump_cue(1);
            }
            if r[3].clicked() {
                self.p.ab_click();
            }
            // link + LOAD
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let size = [pw - 8.0 - 70.0, 36.0];
                if platform::ANDROID {
                    // the soft keyboard cannot type into a native-activity surface, so use a system dialog
                    let t = egui::RichText::new("Audio URL (mp3, wav, CDN…)").size(12.0).weak();
                    let tapped = ui.add_sized(size, egui::Button::new(t)).clicked();
                    if self.pbtn(ui, 70.0, "LOAD", false).clicked() || tapped {
                        platform::prompt("url", "Audio URL", &self.url);
                    }
                } else {
                    let te = ui.add_sized(size, egui::TextEdit::singleline(&mut self.url).hint_text("Audio URL (mp3, wav, CDN…)").margin(vec2(12.0, 8.0)));
                    if self.pbtn(ui, 70.0, "LOAD", false).clicked() || (te.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))) {
                        self.add_url();
                    }
                }
            });
            ui.add_space(2.0);
            let lm = self.p.lm;
            let rl = format!("REEL: {}", self.reel.to_uppercase());
            let r = self.prow(ui, pw, &[("+ FILES", false, 1.0), (lm.label(), lm != LoopMode::Off, 1.0), (&rl, self.reel != "both", 1.0)]);
            if r[0].clicked() {
                platform::pick_files(self.ftx.clone(), ui.ctx().clone());
            }
            if r[1].clicked() {
                self.p.cycle_loop();
                self.mark();
            }
            if r[2].clicked() {
                self.reel = match self.reel.as_str() {
                    "both" => "play",
                    "play" => "off",
                    _ => "both",
                }
                .into();
                self.mark();
            }
            if update::enabled() {
                ui.add_space(6.0);
                let on = self.st.auto_update;
                let mut items: Vec<(String, bool, f32)> = vec![(if on { "AUTO-UPDATE: ON".into() } else { "AUTO-UPDATE: OFF".into() }, on, 1.0), ("CHECK NOW".into(), false, 1.0)];
                let found = if on || self.manual_check { self.found.clone() } else { None };
                if let Some(f) = &found {
                    items.push((format!("⬇ UPDATE: {}", f.tag), true, 1.0));
                }
                let its: Vec<(&str, bool, f32)> = items.iter().map(|(a, b, c)| (a.as_str(), *b, *c)).collect();
                let r = self.prow(ui, pw, &its);
                if r[0].clicked() {
                    self.st.auto_update = !on;
                    if !on {
                        self.start_check(ui.ctx());
                    } else {
                        self.found = None;
                    }
                    self.mark();
                }
                if r[1].clicked() {
                    self.manual_check = true;
                    self.msg = "Checking for updates…".into();
                    self.start_check(ui.ctx());
                }
                if r.len() > 2 && r[2].clicked() {
                    if let Some(f) = found {
                        self.fetch_update(f, ui.ctx());
                    }
                }
            }
            ui.add_space(6.0);
            let on = self.st.lyric;
            let mut clicked = false;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let bw = if self.key_box.is_some() { (pw - 8.0) / 3.0 } else { (pw - 8.0) / 2.0 };
                if self.pbtn(ui, bw, if on { "LYRIC LINK: ON" } else { "LYRIC LINK: OFF" }, on).clicked() {
                    clicked = true;
                }
                let mut entered = None;
                if let Some(k) = &mut self.key_box {
                    if platform::ANDROID {
                        if self.pbtn(ui, bw * 2.0, "TAP TO ENTER LYRIC KEY", false).clicked() {
                            platform::prompt("key", "Lyric key (empty turns the link off)", "");
                        }
                    } else {
                        let te = ui.add_sized([bw * 2.0, 36.0], egui::TextEdit::singleline(k).password(true).hint_text("Lyric key, then Enter").margin(vec2(10.0, 8.0)));
                        if self.key_need_focus {
                            te.request_focus();
                            self.key_need_focus = false;
                        }
                        if te.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            entered = Some(k.clone());
                        }
                    }
                }
                if let Some(v) = entered {
                    self.apply_key(&v);
                }
            });
            if clicked {
                if on {
                    self.lyric_off();
                } else {
                    self.st.lyric = true;
                    self.np_asked = false;
                    self.np_last.0.clear();
                    self.mark();
                    self.msg = "Lyric link ON".into();
                }
            }
            ui.add_space(8.0);
            if !self.msg.is_empty() {
                ui.label(egui::RichText::new(&self.msg).size(11.0).weak());
            }
            ui.add_space(8.0);
            // ---- track list ----
            let mut load = None;
            let mut remove = None;
            let cur = self.p.cur;
            for (i, t) in self.p.tracks.iter().enumerate() {
                let (rect, resp) = ui.allocate_exact_size(vec2(pw, 34.0), Sense::click());
                if !ui.is_rect_visible(rect) {
                    continue;
                }
                if cur == Some(i) {
                    ui.painter().rect_filled(rect, CornerRadius::same(8), if self.st.dark { Color32::from_white_alpha(0x22) } else { Color32::from_black_alpha(0x22) });
                }
                ui.painter().text(rect.min + vec2(10.0, 17.0), Align2::LEFT_CENTER, format!("{:02}", i + 1), FontId::monospace(12.0), Color32::from_rgb(0xe8, 0x44, 0x0e));
                let clip = ui.painter().with_clip_rect(Rect::from_min_max(rect.min + vec2(40.0, 0.0), rect.max - vec2(30.0, 0.0)));
                clip.text(rect.min + vec2(40.0, 17.0), Align2::LEFT_CENTER, &t.title, FontId::proportional(12.0), ui.visuals().text_color());
                let xr = Rect::from_center_size(rect.max - vec2(16.0, 17.0), vec2(24.0, 24.0));
                ui.painter().text(xr.center(), Align2::CENTER_CENTER, "x", FontId::proportional(11.0), ui.visuals().weak_text_color());
                if resp.clicked() {
                    if resp.interact_pointer_pos().map_or(false, |p| xr.contains(p)) { remove = Some(i) } else { load = Some(i) }
                }
            }
            if let Some(i) = remove {
                self.remove_track(i);
            } else if let Some(i) = load {
                self.p.load(i, true);
            }
        });
        ui.add_space(20.0);
    }
}

// ---------- drawing helpers for the device ----------
fn lerp_stops(stops: &[(f32, Color32)], t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    for w in stops.windows(2) {
        if t <= w[1].0 {
            let u = if w[1].0 > w[0].0 { (t - w[0].0) / (w[1].0 - w[0].0) } else { 0.0 };
            return w[0].1.lerp_to_gamma(w[1].1, u);
        }
    }
    stops.last().map(|s| s.1).unwrap_or(Color32::BLACK)
}
/// Rounded rectangle (or circle) filled with a linear gradient, as one anti-aliased mesh.
fn grad_rr(p: &egui::Painter, r: Rect, rad: f32, stops: &[(f32, Color32)], horizontal: bool) {
    let rad = rad.min(r.width() / 2.0).min(r.height() / 2.0).max(0.0);
    // work in (u across, v along the gradient) and swap at the end for horizontal ones
    let (w, len) = if horizontal { (r.height(), r.width()) } else { (r.width(), r.height()) };
    if w <= 0.0 || len <= 0.0 {
        return;
    }
    let arc = ((rad.sqrt() * 2.0).ceil() as i32).clamp(2, 24);
    let mut vs: Vec<f32> = stops.iter().map(|s| s.0 * len).collect();
    for i in 0..=arc {
        let v = rad * (1.0 - (std::f32::consts::FRAC_PI_2 * i as f32 / arc as f32).cos());
        vs.push(v);
        vs.push(len - v);
    }
    vs.extend([0.0, len]);
    vs.retain(|v| (0.0..=len).contains(v));
    vs.sort_by(|a, b| a.total_cmp(b));
    vs.dedup_by(|a, b| (*a - *b).abs() < 0.05);
    let at = |u: f32, v: f32| if horizontal { pos2(r.min.x + v, r.min.y + u) } else { pos2(r.min.x + u, r.min.y + v) };
    let inset = |v: f32| {
        let d = v.min(len - v);
        if d < rad { rad - (rad * rad - (rad - d) * (rad - d)).max(0.0).sqrt() } else { 0.0 }
    };
    // outline, clockwise in (u, v): down the right side, back up the left
    let mut ring: Vec<(f32, f32)> = vs.iter().map(|&v| (w - inset(v), v)).collect();
    ring.extend(vs.iter().rev().map(|&v| (inset(v), v)));
    let mut m = egui::Mesh::default();
    for &v in &vs {
        let c = lerp_stops(stops, v / len);
        m.colored_vertex(at(inset(v), v), c);
        m.colored_vertex(at(w - inset(v), v), c);
    }
    for i in 0..(vs.len() as u32 - 1) {
        let k = i * 2;
        m.add_triangle(k, k + 1, k + 2);
        m.add_triangle(k + 1, k + 3, k + 2);
    }
    // feather: a 1 px fringe fading to transparent
    let base = m.vertices.len() as u32;
    let n = ring.len();
    let feather = 1.0 / p.ctx().pixels_per_point();
    for i in 0..n {
        let (u, v) = ring[i];
        let (pu, pv) = ring[(i + n - 1) % n];
        let (nu, nv) = ring[(i + 1) % n];
        let t = vec2(nu - pu, nv - pv).normalized();
        let out = vec2(t.y, -t.x) * feather;
        let c = lerp_stops(stops, v / len);
        m.colored_vertex(at(u, v), c);
        m.colored_vertex(at(u + out.x, v + out.y), Color32::TRANSPARENT);
    }
    for i in 0..n as u32 {
        let (a, b) = (base + i * 2, base + ((i + 1) % n as u32) * 2);
        m.add_triangle(a, a + 1, b);
        m.add_triangle(a + 1, b + 1, b);
    }
    p.add(Shape::mesh(m));
}
fn rotv(v: egui::Vec2, a: f32) -> egui::Vec2 {
    vec2(v.x * a.cos() - v.y * a.sin(), v.x * a.sin() + v.y * a.cos())
}
/// outline of a rounded rectangle, rotated about its centre
fn rr_pts(c: Pos2, half: egui::Vec2, r: f32, ang: f32) -> Vec<Pos2> {
    let r = r.min(half.x).min(half.y).max(0.01);
    let mut v = Vec::new();
    for (cx, cy, a0) in [(1.0f32, 1.0f32, 0.0f32), (-1.0, 1.0, 90.0), (-1.0, -1.0, 180.0), (1.0, -1.0, 270.0)] {
        let ctr = vec2(cx * (half.x - r), cy * (half.y - r));
        for k in 0..=5 {
            let a = (a0 + k as f32 * 18.0).to_radians();
            v.push(c + rotv(ctr + vec2(a.cos(), a.sin()) * r, ang));
        }
    }
    v
}
fn rot_text(p: &egui::Painter, center: Pos2, text: &str, size: f32, col: Color32, deg: f32) {
    let g = p.layout_no_wrap(text.to_string(), FontId::proportional(size), col);
    let a = deg.to_radians();
    let pos = center - rotv(g.size() / 2.0, a);
    p.add(egui::epaint::TextShape::new(pos, g, col).with_angle(a));
}

struct Th {
    a1: Color32, a2: Color32, s1: Color32, s2: Color32, ring: Color32, bodyg: Vec<(f32, Color32)>, wheelg: Vec<(f32, Color32)>,
    grv: Color32, hl: Color32, logo: Color32, micbg: Color32, micr: Color32, bxbg: Color32, bxfg: Color32, pt: Color32, dg: Color32,
    lab: Color32, h1: Color32, h2: Color32, lring2: Color32, screw1: Color32, screw2: Color32, pr1: Color32, pr2: Color32,
    hub1: Color32, hub2: Color32, hubr: Color32, hd1: Color32, hd2: Color32, d1: Color32, d2: Color32, dr: Color32,
    c1: Color32, cr1: Color32, cr2: Color32, v1: Color32, v2: Color32, vr: Color32, vfg: Color32,
    k1: Color32, k2: Color32, kh: Color32, kr: Color32, kfg: Color32, rfg: Color32, sl: Color32, slr: Color32, xh: Color32,
    mlit: Color32, mun: Color32, kn1: Color32, kn2: Color32, knr: Color32,
}
fn h(x: u32) -> Color32 {
    Color32::from_rgb((x >> 16) as u8, (x >> 8) as u8, x as u8)
}
impl Th {
    fn new(black: bool, pgdark: bool) -> Th {
        if black {
            Th {
                a1: h(0x262626), a2: h(0x0e0e0e), s1: h(0x1c1c1c), s2: h(0x2c2c2c), ring: if pgdark { h(0x303030) } else { h(0x000000) },
                bodyg: vec![(0.0, h(0x343434)), (0.05, h(0x3b3b3b)), (0.16, h(0x2f2f2f)), (0.40, h(0x202020)), (0.63, h(0x151515)), (0.74, h(0x111111)), (0.85, h(0x0e0e0e)), (1.0, h(0x0e0e0e))],
                wheelg: vec![(0.0, h(0x353535)), (0.12, h(0x2f2f2f)), (0.49, h(0x202020)), (0.85, h(0x151515)), (1.0, h(0x111111))],
                grv: h(0x000000), hl: h(0x4a4a4a), logo: h(0xcdcdcd), micbg: h(0x050505), micr: h(0x454545), bxbg: h(0xe6e6e6), bxfg: h(0x111111),
                pt: h(0xcfcfcf), dg: h(0xc9c9c9), lab: h(0xe8e8e8), h1: h(0x303030), h2: h(0x1d1d1d), lring2: h(0x000000), screw1: h(0x4a4a4a), screw2: h(0x0c0c0c),
                pr1: h(0x333333), pr2: h(0x080808), hub1: h(0x0d0d0d), hub2: h(0x020202), hubr: h(0x1c1c1c), hd1: h(0x555555), hd2: h(0x1a1a1a),
                d1: h(0x8a8a85), d2: h(0x4c4c49), dr: h(0x1a1a1a), c1: h(0x121212), cr1: h(0x2c2c2c), cr2: h(0x000000),
                v1: h(0x222222), v2: h(0x0d0d0d), vr: h(0x353535), vfg: h(0xdddddd), k1: h(0x1e1e1e), k2: h(0x141414), kh: h(0x8e8e8e), kr: h(0x050505),
                kfg: h(0xf2f2f2), rfg: h(0xf2f2f2), sl: h(0x050505), slr: h(0x2a2a2a), xh: h(0xd0d0d0), mlit: h(0xe4e4e4), mun: h(0x454545),
                kn1: h(0x0a0a0a), kn2: h(0x2b2b2b), knr: h(0x000000),
            }
        } else {
            Th {
                a1: h(0xe8e9ea), a2: h(0xa0a1a3), s1: h(0xcfd0d1), s2: h(0xa7a8aa), ring: h(0x9b9c9e),
                bodyg: vec![(0.0, h(0xe4e4e4)), (0.05, h(0xd7d7d7)), (0.16, h(0xd5d5d5)), (0.40, h(0xd2d2d2)), (0.63, h(0xc2c2c2)), (0.74, h(0xb4b4b4)), (0.85, h(0xababab)), (1.0, h(0xa7a7a7))],
                wheelg: vec![(0.0, h(0xd9d9d9)), (0.12, h(0xd4d4d4)), (0.49, h(0xd2d2d2)), (0.85, h(0xc2c2c2)), (1.0, h(0xb6b6b6))],
                grv: h(0x4a4b4d), hl: h(0xffffff), logo: h(0x4a4b4d), micbg: h(0x161616), micr: h(0xb8b9bb), bxbg: h(0xff5a1f), bxfg: h(0xffffff),
                pt: h(0x3b3b3b), dg: h(0x2b2b2b), lab: h(0x555555), h1: h(0xd8d8d8), h2: h(0xbcbcbc), lring2: h(0xe9e9ea), screw1: h(0xaaaaaa), screw2: h(0x555555),
                pr1: h(0x6d6e70), pr2: h(0xbcbcbd), hub1: h(0xf2f2f3), hub2: h(0x8d8e90), hubr: h(0x7d7e80), hd1: h(0x999999), hd2: h(0x444444),
                d1: h(0xa5a6a8), d2: h(0x8b8c8e), dr: h(0xc4c5c7), c1: h(0xc7c8ca), cr1: h(0x8f9092), cr2: h(0xe6e7e8),
                v1: h(0xe4e5e6), v2: h(0xbcbdbf), vr: h(0x8d8e90), vfg: h(0x333333), k1: h(0xc3c3c3), k2: h(0xafafaf), kh: h(0xffffff), kr: h(0x7a7b7d),
                kfg: h(0x151515), rfg: h(0xff5a1f), sl: h(0xa2a3a5), slr: h(0xececed), xh: h(0x4a4a4a), mlit: h(0x2b2b2b), mun: h(0x9d9ea0),
                kn1: h(0x9a9b9d), kn2: h(0xcfd0d2), knr: h(0x7f8082),
            }
        }
    }
}

fn dt_of(ctx: &egui::Context) -> f64 {
    ctx.input(|i| i.unstable_dt) as f64
}
