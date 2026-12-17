//! TP-7 mobile UI — black-edition chassis matching desktop tp7-app device().
//! Explicit + FILES only (no auto-scan on launch).
use crate::audio;
use eframe::egui::{
    self, pos2, vec2, Align2, Color32, FontId, Pos2, Rect, CornerRadius, Sense, Shape, Stroke, Ui,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tp7_mobile::{start_stream, MobileEngine, StreamHandle};

const ORANGE: Color32 = Color32::from_rgb(0xff, 0x4f, 0x12);

fn h(x: u32) -> Color32 {
    Color32::from_rgb((x >> 16) as u8, (x >> 8) as u8, x as u8)
}

fn fmt_counter(t: f64) -> String {
    let t = t.max(0.0);
    let m = (t as u64) / 60;
    let s = (t as u64) % 60;
    format!("{m:02}:{s:02}")
}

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

fn grad_rr(p: &egui::Painter, r: Rect, rad: f32, stops: &[(f32, Color32)], horizontal: bool) {
    let rad = rad.min(r.width() / 2.0).min(r.height() / 2.0).max(0.0);
    let len = if horizontal { r.width() } else { r.height() };
    let n = len.ceil().max(1.0) as i32;
    for i in 0..n {
        let a = i as f32;
        let b = (a + 1.0).min(len);
        let mid = (a + b) / 2.0;
        let d = mid.min(len - mid);
        let inset = if d < rad {
            rad - (rad * rad - (rad - d) * (rad - d)).max(0.0).sqrt()
        } else {
            0.0
        };
        let col = lerp_stops(stops, mid / len);
        let rect = if horizontal {
            Rect::from_min_max(pos2(r.min.x + a, r.min.y + inset), pos2(r.min.x + b + 0.5, r.max.y - inset))
        } else {
            Rect::from_min_max(pos2(r.min.x + inset, r.min.y + a), pos2(r.max.x - inset, r.min.y + b + 0.5))
        };
        p.rect_filled(rect, CornerRadius::ZERO, col);
    }
}

fn rotv(v: egui::Vec2, a: f32) -> egui::Vec2 {
    vec2(v.x * a.cos() - v.y * a.sin(), v.x * a.sin() + v.y * a.cos())
}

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

fn tri(p: &egui::Painter, c: Pos2, s: f32, dir: f32, col: Color32) {
    let pts = vec![
        pos2(c.x + dir * s, c.y),
        pos2(c.x - dir * s * 0.7, c.y - s),
        pos2(c.x - dir * s * 0.7, c.y + s),
    ];
    p.add(Shape::convex_polygon(pts, col, Stroke::NONE));
}

struct Th {
    a1: Color32, a2: Color32, s1: Color32, s2: Color32, ring: Color32,
    bodyg: Vec<(f32, Color32)>, wheelg: Vec<(f32, Color32)>,
    grv: Color32, hl: Color32, logo: Color32, micbg: Color32, micr: Color32,
    bxbg: Color32, bxfg: Color32, pt: Color32, dg: Color32, lab: Color32,
    h1: Color32, h2: Color32, lring2: Color32, screw1: Color32, screw2: Color32,
    pr1: Color32, pr2: Color32, hub1: Color32, hub2: Color32, hubr: Color32,
    hd1: Color32, hd2: Color32, d1: Color32, d2: Color32, dr: Color32,
    c1: Color32, cr1: Color32, cr2: Color32, v1: Color32, v2: Color32, vr: Color32, vfg: Color32,
    k1: Color32, k2: Color32, kh: Color32, kr: Color32, kfg: Color32, rfg: Color32,
    sl: Color32, slr: Color32, xh: Color32, mlit: Color32, mun: Color32,
    kn1: Color32, kn2: Color32, knr: Color32,
}

impl Th {
    fn black() -> Self {
        Th {
            a1: h(0x262626), a2: h(0x0e0e0e), s1: h(0x1c1c1c), s2: h(0x2c2c2c), ring: h(0x303030),
            bodyg: vec![(0.0, h(0x343434)), (0.05, h(0x3b3b3b)), (0.16, h(0x2f2f2f)), (0.40, h(0x202020)), (0.63, h(0x151515)), (0.74, h(0x111111)), (0.85, h(0x0e0e0e)), (1.0, h(0x0e0e0e))],
            wheelg: vec![(0.0, h(0x353535)), (0.12, h(0x2f2f2f)), (0.49, h(0x202020)), (0.85, h(0x151515)), (1.0, h(0x111111))],
            grv: h(0x000000), hl: h(0x4a4a4a), logo: h(0xcdcdcd), micbg: h(0x050505), micr: h(0x454545),
            bxbg: h(0xe6e6e6), bxfg: h(0x111111), pt: h(0xcfcfcf), dg: h(0xc9c9c9), lab: h(0xe8e8e8),
            h1: h(0x303030), h2: h(0x1d1d1d), lring2: h(0x000000), screw1: h(0x4a4a4a), screw2: h(0x0c0c0c),
            pr1: h(0x333333), pr2: h(0x080808), hub1: h(0x0d0d0d), hub2: h(0x020202), hubr: h(0x1c1c1c),
            hd1: h(0x555555), hd2: h(0x1a1a1a), d1: h(0x8a8a85), d2: h(0x4c4c49), dr: h(0x1a1a1a),
            c1: h(0x121212), cr1: h(0x2c2c2c), cr2: h(0x000000), v1: h(0x222222), v2: h(0x0d0d0d), vr: h(0x353535), vfg: h(0xdddddd),
            k1: h(0x1e1e1e), k2: h(0x141414), kh: h(0x8e8e8e), kr: h(0x050505), kfg: h(0xf2f2f2), rfg: h(0xf2f2f2),
            sl: h(0x050505), slr: h(0x2a2a2a), xh: h(0xd0d0d0), mlit: h(0xe4e4e4), mun: h(0x454545),
            kn1: h(0x0a0a0a), kn2: h(0x2b2b2b), knr: h(0x000000),
        }
    }
}


pub struct MobileApp {
    eng: Arc<MobileEngine>,
    out: audio::Out,
    stream: Option<StreamHandle>,
    tracks: Vec<PathBuf>,
    cur: Option<usize>,
    msg: String,
    motor_on: bool,
    dot_taps: Vec<Instant>,
    wheel_angle: f64,
    wheel_drag_last: Option<f32>,
    last_bg_playing: bool,
    last_pause: Option<Instant>,
    released: bool,
    audio_started: bool,
    show_list: bool,
    /// one-shot pick list after user presses + FILES (Android)
    pick_list: Vec<PathBuf>,
    picked: Vec<bool>,
    show_picker: bool,
    // lyric link
    lyric_on: bool,
    np_key: String,
    np_asked: bool,
    key_box: Option<String>,
    link: crate::lyric::Link,
    np_last: (String, bool, i64, f64, Instant, f64),
}

impl MobileApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let out = audio::open();
        let eng = Arc::new(MobileEngine::new(out.rate));
        let _ = cc;
        Self {
            eng,
            out,
            stream: None,
            tracks: vec![],
            cur: None,
            msg: "+ FILES to add tracks".into(),
            motor_on: false,
            dot_taps: vec![],
            wheel_angle: 0.0,
            wheel_drag_last: None,
            last_bg_playing: false,
            last_pause: None,
            released: false,
            audio_started: false,
            show_list: true,
            pick_list: vec![],
            picked: vec![],
            show_picker: false,
            lyric_on: true,
            np_key: String::new(),
            np_asked: false,
            key_box: None,
            link: crate::lyric::spawn(crate::lyric::NP_HOST),
            np_last: (String::new(), false, -1, 1.0, Instant::now(), 0.0),
        }
    }

    fn ensure_audio(&mut self) {
        if self.audio_started {
            return;
        }
        self.audio_started = true;
        match self.out.start(self.eng.clone()) {
            Ok(()) => {
                if self.msg.starts_with('+') || self.msg.starts_with("Audio") {
                    self.msg = format!("Audio {} Hz · stereo", self.out.rate);
                }
            }
            Err(e) => {
                log::warn!("audio start: {e}");
                self.msg = format!("audio: {e}");
            }
        }
    }

    fn add_path(&mut self, path: PathBuf) {
        if self.tracks.iter().any(|p| p == &path) {
            if let Some(i) = self.tracks.iter().position(|p| p == &path) {
                self.load_index(i);
            }
            return;
        }
        self.tracks.push(path);
        let i = self.tracks.len() - 1;
        self.load_index(i);
    }

    fn load_index(&mut self, i: usize) {
        let Some(path) = self.tracks.get(i).cloned() else {
            return;
        };
        self.ensure_audio();
        self.stream = None;
        self.eng.release_window();
        self.eng.stop();
        match start_stream(self.eng.clone(), path.clone()) {
            Ok(h) => {
                self.stream = Some(h);
                self.cur = Some(i);
                self.released = false;
                self.last_pause = None;
                self.msg = path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| path.display().to_string());
                self.eng.set_tape_stop(self.motor_on);
                self.eng.play();
            }
            Err(e) => self.msg = format!("load: {e}"),
        }
    }

    /// Explicit + FILES — never auto-scan at launch.
    fn open_files(&mut self) {
        #[cfg(not(target_os = "android"))]
        {
            if let Some(files) = rfd::FileDialog::new()
                .add_filter("Audio", &["mp3", "flac", "wav", "ogg", "m4a", "aac", "opus"])
                .pick_files()
            {
                let n = files.len();
                for f in files {
                    if !self.tracks.iter().any(|t| t == &f) {
                        self.tracks.push(f);
                    }
                }
                self.msg = format!("Added · playlist {}", self.tracks.len());
                if self.cur.is_none() && !self.tracks.is_empty() {
                    self.load_index(0);
                } else if n > 0 {
                    self.msg = format!("+{n} · playlist {}", self.tracks.len());
                }
            }
        }
        #[cfg(target_os = "android")]
        {
            // One-shot scan only when the user asks — then multi-select list.
            let mut found = Vec::new();
            for root in music_roots() {
                walk_audio(&root, &mut found, 0);
            }
            found.sort();
            found.dedup();
            if found.is_empty() {
                self.msg = "No audio in Music/Download — grant storage".into();
                self.show_picker = false;
            } else {
                self.pick_list = found;
                self.picked = vec![false; self.pick_list.len()];
                self.show_picker = true;
                self.msg = format!("Select files ({}) then ADD", self.pick_list.len());
            }
        }
    }

    fn confirm_picked(&mut self) {
        let mut n = 0;
        for (i, on) in self.picked.iter().enumerate() {
            if *on {
                if let Some(p) = self.pick_list.get(i).cloned() {
                    if !self.tracks.iter().any(|t| t == &p) {
                        self.tracks.push(p);
                        n += 1;
                    }
                }
            }
        }
        self.show_picker = false;
        self.picked.clear();
        self.pick_list.clear();
        self.msg = format!("Added {n} · playlist {}", self.tracks.len());
        if self.cur.is_none() && !self.tracks.is_empty() {
            self.load_index(0);
        }
    }

    fn toggle_play(&mut self) {
        self.ensure_audio();
        if self.cur.is_none() {
            if !self.tracks.is_empty() {
                self.load_index(0);
                return;
            }
            self.open_files();
            return;
        }
        self.eng.set_tape_stop(self.motor_on);
        self.eng.toggle(false);
        if !self.eng.is_playing() {
            self.last_pause = Some(Instant::now());
        } else {
            self.last_pause = None;
            self.released = false;
        }
    }

    fn stop(&mut self) {
        self.eng.stop();
        self.eng.release_window();
        self.last_pause = Some(Instant::now());
        self.released = true;
    }
}


impl eframe::App for MobileApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let dt = ctx.input(|i| i.unstable_dt) as f64;
        self.eng.set_tape_stop(self.motor_on);
        self.eng.tick_motor(dt);

        if self.eng.is_playing() {
            self.wheel_angle += dt * 33.3 * self.eng.speed() * self.eng.motor();
            self.last_pause = None;
            self.released = false;
        } else if let Some(t0) = self.last_pause {
            if !self.released && t0.elapsed() > Duration::from_secs(2) {
                self.eng.release_window();
                self.released = true;
            }
        }

        if self.eng.took_ended() {
            if let Some(i) = self.cur {
                if i + 1 < self.tracks.len() {
                    self.load_index(i + 1);
                }
            }
        }

        // page background — match PC black edition page
        let bg = h(0x0c0c0c);
        let mut style = (*ctx.style()).clone();
        style.visuals.panel_fill = bg;
        style.visuals.window_fill = bg;
        style.visuals.override_text_color = Some(h(0xeeeeee));
        ctx.set_style(style);

        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.add_space(4.0);
                self.draw_device(ui, ctx);
                ui.add_space(8.0);
                self.draw_panel(ui);
            });
        });

        // Keep audio alive in background (wake lock / sticky intent on Android).
        let playing = self.eng.is_playing();
        if playing != self.last_bg_playing {
            crate::bg::set_playing(playing);
            self.last_bg_playing = playing;
        }

        self.lyric_tick();
        ctx.request_repaint_after(Duration::from_millis(16));
    }
}

impl MobileApp {

    /// Pixel layout matches desktop `tp7-app` `device()` (black edition).

    fn lyric_tick(&mut self) {
        while let Ok(ev) = self.link.events.try_recv() {
            match ev {
                crate::lyric::Event::BadKey => {
                    self.np_key.clear();
                    self.np_asked = false;
                    self.key_box = Some(String::new());
                    self.msg = "Lyric link: bad key (403) — enter again".into();
                }
                crate::lyric::Event::Ok => {}
                crate::lyric::Event::Err(e) => {
                    self.msg = format!("Lyric link error: {e}");
                }
            }
        }
        if !self.lyric_on {
            return;
        }
        let pl = self.eng.is_playing();
        let name = self
            .cur
            .and_then(|i| self.tracks.get(i))
            .map(|p| {
                crate::lyric::clean_title(
                    &p.file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_default(),
                )
            })
            .unwrap_or_default();
        let st_playing = self.cur.is_some() && pl;
        let dur = self.eng.duration_secs();
        let pos = self
            .eng
            .position_secs()
            .min(if dur > 0.0 { dur } else { f64::MAX });
        let mut r = (self.eng.speed() * self.eng.motor()).clamp(0.0, 16.0);
        if r < 0.05 && pl {
            r = 0.05;
        }
        if self.eng.reverse() {
            r = -r;
        }
        let r = (r * 1000.0).round() / 1000.0;
        let mk = format!(
            "{}|{}|{}",
            self.cur.map(|c| c as i64).unwrap_or(-1),
            name,
            self.tracks.len()
        );
        let dd = dur.round() as i64;
        let (lmk, lst, ldd, lr, ln, lp) = self.np_last.clone();
        if mk == lmk && st_playing == lst && dd == ldd && r == lr {
            let exp = lp + if lst { ln.elapsed().as_secs_f64() * lr.abs() } else { 0.0 };
            if (pos - exp).abs() < 1.5 && ln.elapsed().as_secs() < 10 {
                return;
            }
        }
        if self.np_key.is_empty() {
            if !st_playing || self.np_asked {
                return;
            }
            self.np_asked = true;
            self.key_box = Some(String::new());
            self.msg = "Lyric link: type key, Enter to save (empty = off)".into();
            return;
        }
        self.np_last = (mk, st_playing, dd, r, Instant::now(), pos);
        self.link.send(crate::lyric::Send {
            key: self.np_key.clone(),
            title: name,
            playing: st_playing,
            pos,
            rate: r,
        });
    }

    fn lyric_off(&mut self) {
        if !self.np_key.is_empty() {
            self.link.send(crate::lyric::Send {
                key: self.np_key.clone(),
                title: String::new(),
                playing: false,
                pos: 0.0,
                rate: 1.0,
            });
        }
        self.lyric_on = false;
        self.msg = "Lyric link OFF".into();
    }

    fn draw_device(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        let avail = ui.available_width();
        let w = (avail - 84.0).clamp(260.0, 400.0);
        let bh = w * 783.0 / 542.0;
        let cq = w / 100.0;
        let (resp, painter) = ui.allocate_painter(vec2(w + 24.0 * cq, bh * 1.2 + 6.0 * cq), Sense::hover());
        let o = pos2(resp.rect.center().x - w / 2.0, resp.rect.min.y + 0.075 * bh);
        let th = Th::black();
        let fx = |p: f32| o.x + w * p / 100.0;
        let fy = |p: f32| o.y + bh * p / 100.0;
        let R = |l: f32, t: f32, wp: f32, hp: f32| {
            Rect::from_min_size(pos2(fx(l), fy(t)), vec2(w * wp / 100.0, bh * hp / 100.0))
        };
        let body = Rect::from_min_size(o, vec2(w, bh));
        let blink = (ctx.input(|i| i.time) * 1.2).fract() < 0.5;
        let playing = self.eng.is_playing();
        let rec_on = false;
        let motor_on = self.motor_on;

        // ---- antenna, lever track (behind body) ----
        grad_rr(&painter, R(12.0, -6.6, 3.0, 7.6), 0.6 * cq, &[(0.0, th.a1), (1.0, th.a2)], true);
        grad_rr(&painter, R(-1.7, 78.1, 1.8, 15.0), 0.9 * cq, &[(0.0, th.s2), (1.0, th.s1)], true);

        // ---- body ----
        painter.rect_filled(body.expand(1.0), CornerRadius::same((2.6 * cq + 1.0) as u8), th.ring);
        grad_rr(&painter, body, 2.6 * cq, &th.bodyg, false);
        painter.rect_filled(R(0.0, 75.2, 75.0, 0.8), CornerRadius::ZERO, th.grv);
        painter.line_segment(
            [body.left_top() + vec2(2.6 * cq, 1.0), body.right_top() + vec2(-2.6 * cq, 1.0)],
            Stroke::new(1.0_f32, th.hl),
        );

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
            let pc = painter.with_clip_rect(oled);
            let mut title = self.eng.title().to_uppercase();
            if title.is_empty() {
                title = "NO TAPE".into();
            }
            // truncate to fit
            if title.chars().count() > 14 {
                title = title.chars().take(13).collect::<String>() + "…";
            }
            pc.text(oled.min + vec2(1.6 * cq, 1.0 * cq), Align2::LEFT_TOP, title, FontId::proportional(4.7 * cq), Color32::WHITE);
            let t = self.eng.position_secs();
            pc.text(oled.min + vec2(1.6 * cq, oled.height() - 1.0 * cq), Align2::LEFT_BOTTOM, fmt_counter(t), FontId::monospace(2.7 * cq), Color32::WHITE);
            let trk = self.cur.map(|c| format!("{:02}", c + 1)).unwrap_or_else(|| "--".into());
            let tr = Rect::from_min_max(
                pos2(oled.max.x - 1.6 * cq - 3.6 * cq, oled.max.y - 1.0 * cq - 3.0 * cq),
                pos2(oled.max.x - 1.6 * cq, oled.max.y - 1.0 * cq),
            );
            pc.rect_filled(tr, CornerRadius::same((0.8 * cq) as u8), Color32::WHITE);
            pc.text(tr.center(), Align2::CENTER_CENTER, trk, FontId::monospace(2.3 * cq), Color32::BLACK);
        }
        // "M" box
        {
            let c = pos2(fx(94.0) + 2.05 * cq, fy(19.1) + 2.05 * cq);
            let s = 4.1 * cq;
            let rect = Rect::from_center_size(c, vec2(s, s));
            painter.rect_filled(rect, CornerRadius::same((0.7 * cq) as u8), th.bxbg);
            painter.text(rect.center(), Align2::CENTER_CENTER, "M", FontId::proportional(3.0 * cq * 1.1), th.bxfg);
        }

        // ---- platter / wheel ----
        let wc = pos2(fx(50.0), fy(42.5));
        let dia = w * 0.78;
        let wr = dia / 2.0;
        // advance angle while playing
        if playing {
            self.wheel_angle += ctx.input(|i| i.unstable_dt) as f64 * self.eng.speed() * self.eng.motor() * 0.35;
        }
        let ang = self.wheel_angle.to_degrees() as f32;
        painter.circle_filled(wc, wr + 1.2 * cq, th.pr1);
        grad_rr(&painter, Rect::from_center_size(wc, vec2(dia, dia)), wr, &th.wheelg, false);
        painter.circle_stroke(wc, wr, Stroke::new(1.0_f32, th.pr1));
        {
            let a = ang.to_radians();
            let rot = |v: egui::Vec2| vec2(v.x * a.cos() - v.y * a.sin(), v.x * a.sin() + v.y * a.cos());
            let d1 = vec2(1.0, -1.0).normalized();
            let half = dia * 0.478;
            for (s, e) in [(-1.0f32, -0.308f32), (0.308, 1.0)] {
                painter.line_segment([wc + rot(d1 * half * s), wc + rot(d1 * half * e)], Stroke::new(1.0_f32, th.dg));
            }
            // tick ring
            for i in 0..60 {
                let aa = (i as f32 / 60.0) * std::f32::consts::TAU;
                let outer = wr * 0.96;
                let inner = if i % 5 == 0 { wr * 0.88 } else { wr * 0.92 };
                let c = aa.cos();
                let s = aa.sin();
                let p0 = wc + rot(vec2(c * inner, s * inner));
                let p1 = wc + rot(vec2(c * outer, s * outer));
                painter.line_segment([p0, p1], Stroke::new(if i % 5 == 0 { 1.1 } else { 0.55 }, if i % 5 == 0 { th.pt } else { h(0x555555) }));
            }
            // orange mark
            {
                let c = (-std::f32::consts::FRAC_PI_2).cos();
                let s = (-std::f32::consts::FRAC_PI_2).sin();
                let p0 = wc + rot(vec2(c * wr * 0.50, s * wr * 0.50));
                let p1 = wc + rot(vec2(c * wr * 0.94, s * wr * 0.94));
                painter.line_segment([p0, p1], Stroke::new(2.2, ORANGE));
            }
            // labels M / + / −
            for (fx_, fy_, lab, sz) in [
                (78.0f32, 22.0f32, "M", 3.0 * cq),
                (62.0, 78.0, "+", 4.0 * cq),
                (38.0, 82.0, "−", 4.0 * cq),
            ] {
                let p = wc + rot(vec2((fx_ / 100.0 - 0.5) * dia, (fy_ / 100.0 - 0.5) * dia));
                rot_text(&painter, p, lab, sz, th.pt, ang);
            }
            // hub
            let hr = dia * 0.262 / 2.0;
            painter.circle_filled(wc, hr + 0.3 * cq, th.hubr);
            painter.circle_filled(wc, hr, th.hub1);
            painter.circle_filled(wc + vec2(hr * 0.12, hr * 0.15), hr * 0.8, th.hub2.gamma_multiply(0.7));
            for (sx, sy) in [(0.35f32, -0.25), (-0.30, 0.20), (0.10, 0.35)] {
                let p = wc + vec2(sx * hr, sy * hr);
                painter.circle_filled(p, hr * 0.065, th.hd2);
                painter.circle_filled(p - vec2(hr * 0.02, hr * 0.02), hr * 0.04, th.hd1);
            }
        }
        // wheel drag — Seek / Speed / Scratch (matches desktop player)
        let wresp = ui.interact(
            Rect::from_center_size(wc, vec2(dia, dia)),
            ui.id().with("wheel"),
            Sense::click_and_drag(),
        );
        if wresp.drag_started() {
            self.wheel_drag_last = None;
        }
        if wresp.dragged() {
            // Angular delta from center for accurate platter feel
            if let Some(pos) = wresp.interact_pointer_pos() {
                let v = pos - wc;
                let ang = v.y.atan2(v.x);
                if let Some(prev) = self.wheel_drag_last {
                    let mut d = (ang - prev).to_degrees() as f64;
                    if d > 180.0 {
                        d -= 360.0;
                    }
                    if d < -180.0 {
                        d += 360.0;
                    }
                    self.wheel_angle += d.to_radians();
                    self.eng.wheel_nudge(d);
                }
                self.wheel_drag_last = Some(ang);
            } else {
                let dx = wresp.drag_delta().x as f64;
                self.wheel_angle += dx * 0.015;
                self.eng.wheel_nudge(dx * 0.8);
            }
        }
        if wresp.drag_stopped() {
            self.wheel_drag_last = None;
        }
        // Hub click cycles wheel mode
        let hub_r = dia * 0.262 / 2.0;
        if ui
            .interact(
                Rect::from_center_size(wc, vec2(hub_r * 2.2, hub_r * 2.2)),
                ui.id().with("wheel_hub"),
                Sense::click(),
            )
            .clicked()
        {
            let m = self.eng.cycle_wheel();
            self.msg = format!("WHEEL {}", m.label());
        }

        // ---- indicator LED (MOTOR 5-tap) ----
        let dot_c = pos2(fx(7.9) + w * 0.077 / 2.0, fy(66.2) + w * 0.077 / 2.0);
        let dr = w * 0.077 / 2.0;
        let (d1c, d2c) = if motor_on {
            (Color32::from_rgb(0xb0, 0xd8, 0xff), Color32::from_rgb(0x40, 0x90, 0xff))
        } else {
            (th.d1, th.d2)
        };
        if playing {
            painter.circle_filled(dot_c, dr + 2.4 * cq, Color32::from_white_alpha(28));
        }
        if motor_on {
            painter.circle_filled(dot_c, dr + 3.0 * cq, Color32::from_rgba_unmultiplied(0x40, 0x90, 0xff, 50));
        }
        painter.circle_filled(dot_c, dr + 0.3 * cq, th.dr);
        painter.circle_filled(dot_c, dr, d2c);
        painter.circle_filled(dot_c - vec2(dr * 0.2, dr * 0.25), dr * 0.7, d1c);
        let dot_hit = Rect::from_center_size(dot_c, vec2(dr * 12.0, dr * 12.0));
        if ui.interact(dot_hit, ui.id().with("motor_dot"), Sense::click()).clicked() {
            let now = Instant::now();
            self.dot_taps.retain(|t| now.duration_since(*t) < Duration::from_secs(2));
            self.dot_taps.push(now);
            let n = self.dot_taps.len();
            if n >= 5 {
                self.dot_taps.clear();
                self.motor_on = !self.motor_on;
                self.eng.set_tape_stop(self.motor_on);
                self.msg = if self.motor_on { "MOTOR ON".into() } else { "MOTOR OFF".into() };
            } else {
                self.msg = format!("MOTOR? {n}/5");
            }
        }

        // speed readout
        painter.text(
            pos2(fx(88.0), fy(68.5)),
            Align2::CENTER_CENTER,
            format!("{:.2}x", self.eng.speed() * self.eng.motor()),
            FontId::monospace(3.0 * cq),
            h(0xaaaaaa),
        );

        // ---- keys REC / PLAY / STOP ----
        let keys: [(&'static str, f32, f32); 3] = [("rec", 0.0, 23.8), ("pp", 24.9, 24.0), ("stop", 50.0, 24.2)];
        for (id, x, kw) in keys {
            let rc = R(x, 75.9, kw, 24.1);
            let kresp = ui.interact(rc, ui.id().with(id), Sense::click());
            let down = kresp.is_pointer_button_down_on();
            let rcd = if down { rc.translate(vec2(0.0, 0.4 * cq)) } else { rc };
            let rad = CornerRadius {
                nw: (0.6 * cq) as u8,
                ne: (0.6 * cq) as u8,
                sw: if id == "rec" { (2.6 * cq) as u8 } else { 0 },
                se: 0,
            };
            painter.rect_filled(rcd.expand(0.3 * cq), rad, th.kr);
            grad_rr(&painter, rcd, 0.6 * cq, &[(0.0, th.k1), (1.0, th.k2)], false);
            painter.line_segment(
                [rcd.left_top() + vec2(0.6 * cq, 0.3 * cq), rcd.right_top() + vec2(-0.6 * cq, 0.3 * cq)],
                Stroke::new(0.45 * cq, th.kh),
            );
            let c = pos2(rcd.center().x, rcd.min.y + 8.1 * cq);
            match id {
                "rec" => {
                    let col = if rec_on || blink { ORANGE } else { th.rfg };
                    painter.circle_filled(c, 2.5 * cq, col);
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
            if kresp.clicked() {
                match id {
                    "pp" => self.toggle_play(),
                    "stop" => self.stop(),
                    "rec" => self.msg = "REC (desktop only)".into(),
                    _ => {}
                }
            }
        }

        // ---- meters ----
        for x in [84.9f32, 90.8] {
            painter.rect_filled(R(x, 76.1, 1.3, 20.4).expand(0.2 * cq), CornerRadius::same((1.2 * cq) as u8), th.slr);
            painter.rect_filled(R(x, 76.1, 1.3, 20.4), CornerRadius::same((1.0 * cq) as u8), th.sl);
        }
        let lvl = self.eng.level();
        let n1 = ((lvl[0] * 1.6 * 16.0).ceil() as i32).min(16);
        let n2 = ((lvl[1] * 1.6 * 16.0).ceil() as i32).min(16);
        let mr = R(79.0, 76.1, 18.0, 20.4);
        let (sx, sy) = (mr.width() / 98.0, mr.height() / 160.0);
        for (cx, n) in [(35.5f32, n1), (67.5, n2)] {
            for i in 0..16 {
                let r = Rect::from_min_size(
                    mr.min + vec2((cx - 2.0) * sx, (150.0 - i as f32 * 10.0) * sy),
                    vec2(4.0 * sx, 8.0 * sy),
                );
                let col = if i < n {
                    if i > 12 { ORANGE } else { th.mlit }
                } else {
                    th.mun
                };
                painter.rect_filled(r, CornerRadius::ZERO, col);
            }
        }
        painter.line_segment([pos2(fx(79.2), fy(81.2)), pos2(fx(96.2), fy(81.2))], Stroke::new(1.0_f32, th.xh.gamma_multiply(0.85)));

        // ---- volume knob ----
        let kn = R(76.6, 100.0, 19.8, 13.9);
        let knresp = ui.interact(kn, ui.id().with("knob"), Sense::drag());
        if knresp.dragged() {
            let v = (self.eng.volume() + knresp.drag_delta().x / 200.0).clamp(0.0, 1.5);
            self.eng.set_volume(v);
        }
        painter.rect_filled(kn.expand(0.3 * cq), CornerRadius { nw: 0, ne: 0, sw: cq as u8, se: cq as u8 }, th.knr);
        painter.rect_filled(kn, CornerRadius { nw: 0, ne: 0, sw: cq as u8, se: cq as u8 }, th.kn1);
        {
            let off = (self.eng.volume() as f32 * 300.0) % 8.0;
            let mut x = kn.min.x - kn.height() + off;
            while x < kn.max.x + kn.height() {
                painter.line_segment([pos2(x, kn.max.y), pos2(x + kn.height(), kn.min.y)], Stroke::new(1.0_f32, th.kn2.gamma_multiply(0.55)));
                painter.line_segment([pos2(x, kn.min.y), pos2(x + kn.height(), kn.max.y)], Stroke::new(1.0_f32, th.kn2.gamma_multiply(0.55)));
                x += 8.0;
            }
        }

        // side tabs prev/next
        for (id, y, lab, delta) in [("prev", 78.0f32, "◀", -1isize), ("next", 88.0, "▶", 1isize)] {
            let rc = R(96.5, y, 3.2, 8.0);
            let r = ui.interact(rc, ui.id().with(id), Sense::click());
            painter.rect_filled(rc, CornerRadius::same(1), th.v2);
            painter.text(rc.center(), Align2::CENTER_CENTER, lab, FontId::proportional(2.8 * cq), th.pt);
            if r.clicked() {
                if let Some(c) = self.cur {
                    let n = self.tracks.len() as isize;
                    if n > 0 {
                        let ni = ((c as isize + delta).rem_euclid(n)) as usize;
                        self.load_index(ni);
                    }
                }
            }
        }
    }

    fn draw_panel(&mut self, ui: &mut egui::Ui) {
        // Primary row — matches desktop: + FILES, LOOP, …
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            let btn = |ui: &mut egui::Ui, label: &str, accent: bool| {
                let mut b = egui::Button::new(
                    egui::RichText::new(label)
                        .size(13.0)
                        .color(if accent {
                            Color32::WHITE
                        } else {
                            h(0xeeeeee)
                        }),
                )
                .min_size(vec2(72.0, 36.0));
                if accent {
                    b = b.fill(ORANGE);
                } else {
                    b = b.fill(h(0x2a2a2a));
                }
                ui.add(b)
            };

            if btn(ui, "+ FILES", true).clicked() {
                self.open_files();
            }
            if btn(ui, "LOOP", false).clicked() {
                let m = self.eng.cycle_loop();
                self.msg = format!("LOOP {:?}", m);
            }
            if btn(ui, "WHEEL", false).clicked() {
                let m = self.eng.cycle_wheel();
                self.msg = format!("WHEEL {}", m.label());
            }
            let lyric_label = if self.lyric_on { "LYRIC: ON" } else { "LYRIC: OFF" };
            if btn(ui, lyric_label, self.lyric_on).clicked() {
                if self.lyric_on {
                    self.lyric_off();
                } else {
                    self.lyric_on = true;
                    self.np_asked = false;
                    self.np_last.0.clear();
                    self.msg = "Lyric link ON".into();
                }
            }
            if btn(ui, "REV", false).clicked() {
                let r = !self.eng.reverse();
                self.eng.set_reverse(r);
                self.msg = if r { "REVERSE".into() } else { "FORWARD".into() };
            }
            if btn(ui, "SLOW", false).clicked() {
                self.eng.nudge_speed_semis(-1.0);
                self.msg = format!("SPEED {:.2}x", self.eng.speed());
            }
            if btn(ui, "FAST", false).clicked() {
                self.eng.nudge_speed_semis(1.0);
                self.msg = format!("SPEED {:.2}x", self.eng.speed());
            }
            if btn(ui, "CUE", false).clicked() {
                self.eng.add_cue();
                self.msg = format!("CUE {}", self.eng.cues().len());
            }
            if btn(
                ui,
                if self.show_list { "HIDE" } else { "LIST" },
                false,
            )
            .clicked()
            {
                self.show_list = !self.show_list;
            }
        });

        ui.add_space(4.0);
        if let Some(k) = &mut self.key_box {
            ui.horizontal(|ui| {
                let te = ui.add(
                    egui::TextEdit::singleline(k)
                        .password(true)
                        .hint_text("Lyric key, Enter")
                        .desired_width(200.0),
                );
                te.request_focus();
                if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    let v = k.trim().to_string();
                    self.key_box = None;
                    if v.is_empty() {
                        self.lyric_off();
                    } else {
                        self.np_key = v;
                        self.np_last.0.clear();
                        self.msg = "Lyric key saved — press Play".into();
                    }
                }
            });
        }
        ui.label(
            egui::RichText::new(format!(
                "{}  ·  {:.2} MB{}  ·  {}{}",
                self.msg,
                self.eng.window_bytes() as f64 / (1024.0 * 1024.0),
                if self.motor_on { "  ·  MOTOR" } else { "" },
                self.eng.wheel_mode().label(),
                if self.lyric_on { "  ·  LYRIC" } else { "" },
            ))
            .size(12.0)
            .color(h(0xaaaaaa)),
        );

        // Android multi-select picker (only after + FILES)
        if self.show_picker {
            ui.add_space(6.0);
            ui.label(
                egui::RichText::new("Tap rows to select, then ADD selected")
                    .size(12.0)
                    .color(ORANGE),
            );
            ui.horizontal(|ui| {
                if ui.button("ADD selected").clicked() {
                    self.confirm_picked();
                }
                if ui.button("Cancel").clicked() {
                    self.show_picker = false;
                    self.pick_list.clear();
                    self.picked.clear();
                    self.msg = "+ FILES to add tracks".into();
                }
            });
            egui::ScrollArea::vertical()
                .max_height(220.0)
                .show(ui, |ui| {
                    for (i, path) in self.pick_list.iter().enumerate() {
                        let name = path
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_else(|| path.display().to_string());
                        let on = self.picked.get(i).copied().unwrap_or(false);
                        if ui.selectable_label(on, truncate(&name, 42)).clicked() {
                            if let Some(s) = self.picked.get_mut(i) {
                                *s = !*s;
                            }
                        }
                    }
                });
        }

        if self.show_list && !self.show_picker {
            ui.add_space(6.0);
            ui.label(egui::RichText::new("Playlist").strong().size(13.0));
            if self.tracks.is_empty() {
                ui.label(
                    egui::RichText::new("Empty — press + FILES")
                        .size(12.0)
                        .color(h(0x666666)),
                );
            }
            let mut remove: Option<usize> = None;
            let mut load: Option<usize> = None;
            for (i, t) in self.tracks.iter().enumerate() {
                let name = t
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| t.display().to_string());
                let on = self.cur == Some(i);
                ui.horizontal(|ui| {
                    if ui
                        .selectable_label(on, format!("{:02}  {}", i + 1, truncate(&name, 34)))
                        .clicked()
                    {
                        load = Some(i);
                    }
                    if ui.small_button("✕").clicked() {
                        remove = Some(i);
                    }
                });
            }
            if let Some(i) = load {
                self.load_index(i);
            }
            if let Some(i) = remove {
                self.tracks.remove(i);
                if self.cur == Some(i) {
                    self.cur = None;
                    self.eng.stop();
                    self.stream = None;
                } else if let Some(c) = self.cur {
                    if c > i {
                        self.cur = Some(c - 1);
                    }
                }
            }
        }
    }
}

fn truncate(s: &str, n: usize) -> String {
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i >= n {
            out.push('…');
            break;
        }
        out.push(ch);
    }
    out
}

fn fmt_mmss(t: f64) -> String {
    let t = t.max(0.0);
    let m = (t / 60.0).floor() as u32;
    let s = (t % 60.0).floor() as u32;
    format!("{m:02}:{s:02}")
}

#[cfg(target_os = "android")]
fn music_roots() -> Vec<PathBuf> {
    let mut v = Vec::new();
    for p in [
        "/sdcard/Music",
        "/sdcard/Download",
        "/storage/emulated/0/Music",
        "/storage/emulated/0/Download",
    ] {
        let pb = PathBuf::from(p);
        if pb.is_dir() {
            v.push(pb);
        }
    }
    v
}

#[cfg(not(target_os = "android"))]
fn music_roots() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Some(d) = dirs::audio_dir() {
        v.push(d);
    }
    if let Some(d) = dirs::download_dir() {
        v.push(d);
    }
    v
}

fn walk_audio(root: &Path, out: &mut Vec<PathBuf>, depth: u32) {
    if depth > 4 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(root) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk_audio(&p, out, depth + 1);
        } else if is_audio(&p) {
            out.push(p);
        }
    }
}

fn is_audio(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .map(|e| {
            matches!(
                e.to_ascii_lowercase().as_str(),
                "mp3" | "flac" | "wav" | "ogg" | "m4a" | "aac" | "opus" | "aiff" | "aif"
            )
        })
        .unwrap_or(false)
}
