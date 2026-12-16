//! TP-7 mobile UI — black-edition device chassis matching the desktop rs build.
//! Explicit + FILES only (no auto-scan on launch).
use crate::audio;
use eframe::egui::{
    self, pos2, vec2, Align2, Color32, FontId, Rect, Sense, Stroke,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tp7_mobile::{start_stream, MobileEngine, StreamHandle};

const ORANGE: Color32 = Color32::from_rgb(0xff, 0x4f, 0x12);

fn h(x: u32) -> Color32 {
    Color32::from_rgb((x >> 16) as u8, (x >> 8) as u8, x as u8)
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
    last_pause: Option<Instant>,
    released: bool,
    audio_started: bool,
    show_list: bool,
    /// one-shot pick list after user presses + FILES (Android)
    pick_list: Vec<PathBuf>,
    picked: Vec<bool>,
    show_picker: bool,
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
            last_pause: None,
            released: false,
            audio_started: false,
            show_list: true,
            pick_list: vec![],
            picked: vec![],
            show_picker: false,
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

        ctx.request_repaint_after(Duration::from_millis(16));
    }
}

impl MobileApp {
    /// Black-edition chassis — layout aligned with desktop tp7-app device().
    fn draw_device(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let avail = ui.available_width().min(420.0);
        let w = (avail - 12.0).clamp(280.0, 400.0);
        // same aspect as PC body (542×783-ish)
        let bh = w * 783.0 / 542.0;
        let cq = w / 100.0;
        let (resp, p) = ui.allocate_painter(vec2(w + 8.0, bh + 10.0 + w * 0.16), Sense::hover());
        let o = pos2(resp.rect.center().x - w / 2.0, resp.rect.min.y + 4.0);
        let fx = |x: f32| o.x + w * x / 100.0;
        let fy = |y: f32| o.y + bh * y / 100.0;
        let body = Rect::from_min_size(o, vec2(w, bh));

        // body ring + fill (black edition)
        p.rect_filled(body.expand(1.5), 3.0 * cq, h(0x303030));
        p.rect_filled(body, 2.6 * cq, h(0x1a1a1a));
        // subtle top highlight
        p.line_segment(
            [
                body.left_top() + vec2(2.6 * cq, 1.0),
                body.right_top() + vec2(-2.6 * cq, 1.0),
            ],
            Stroke::new(1.0, h(0x4a4a4a)),
        );
        // groove line above keys
        p.rect_filled(
            Rect::from_min_size(pos2(fx(0.0), fy(75.2)), vec2(w * 0.75, bh * 0.008)),
            0.0,
            Color32::BLACK,
        );

        // logo
        p.text(
            pos2(fx(5.5), fy(4.1)),
            Align2::LEFT_TOP,
            "TP-7",
            FontId::proportional(6.8 * cq * 1.15),
            h(0xcdcdcd),
        );

        // OLED (top-right)
        let oled = Rect::from_min_size(pos2(fx(68.0), fy(2.5)), vec2(w * 0.28, bh * 0.10));
        p.rect_filled(oled.expand(1.5), 2.0, h(0x0a0a0a));
        p.rect_filled(oled, 1.5, Color32::BLACK);
        {
            let title = truncate(&self.eng.title().to_uppercase(), 12);
            let title = if title.is_empty() {
                "NO TAPE".into()
            } else {
                title
            };
            p.text(
                oled.min + vec2(4.0, 3.0),
                Align2::LEFT_TOP,
                title,
                FontId::proportional(3.8 * cq),
                Color32::WHITE,
            );
            let t = fmt_mmss(self.eng.position_secs());
            p.text(
                pos2(oled.min.x + 4.0, oled.max.y - 3.0),
                Align2::LEFT_BOTTOM,
                t,
                FontId::monospace(3.0 * cq),
                h(0xdddddd),
            );
            let st = if self.eng.is_playing() {
                if self.eng.reverse() {
                    "REV"
                } else {
                    "PLAY"
                }
            } else if self.cur.is_none() {
                "STOP"
            } else {
                "PAUSE"
            };
            p.text(
                pos2(oled.max.x - 4.0, oled.max.y - 3.0),
                Align2::RIGHT_BOTTOM,
                st,
                FontId::proportional(2.8 * cq),
                ORANGE,
            );
        }

        // platter
        let wc = pos2(fx(50.0), fy(42.0));
        let rad = w * 0.34;
        p.circle_filled(wc, rad + 2.5 * cq, h(0x0c0c0c));
        p.circle_filled(wc, rad, h(0x202020));
        p.circle_stroke(wc, rad * 0.94, Stroke::new(1.2, h(0x353535)));
        p.circle_stroke(wc, rad * 0.58, Stroke::new(1.0, h(0x2a2a2a)));
        p.circle_stroke(wc, rad * 0.22, Stroke::new(1.0, h(0x1c1c1c)));
        p.circle_filled(wc, rad * 0.10, h(0x0d0d0d));
        // spinning mark
        let ang = self.wheel_angle.to_radians() as f32;
        let mark = wc + vec2(ang.cos() * rad * 0.78, ang.sin() * rad * 0.78);
        p.circle_filled(mark, 2.2 * cq, ORANGE);

        // wheel drag = seek
        let wresp = ui.interact(
            Rect::from_center_size(wc, vec2(rad * 2.0, rad * 2.0)),
            ui.id().with("wheel"),
            Sense::click_and_drag(),
        );
        if wresp.dragged() {
            if let Some(pos) = wresp.interact_pointer_pos() {
                let d = (pos.x - wc.x) as f64 * 0.02;
                self.eng.seek_secs((self.eng.position_secs() + d).max(0.0));
                self.wheel_angle += d * 8.0;
            }
        }

        // indicator LED (5-tap MOTOR) — left under platter, matches PC
        let led_c = pos2(fx(12.5), fy(68.5));
        let led_r = 2.2 * cq;
        let led_col = if self.motor_on {
            Color32::from_rgb(0x40, 0x90, 0xff)
        } else if self.eng.is_playing() {
            ORANGE
        } else {
            h(0x454545)
        };
        if self.motor_on {
            p.circle_filled(
                led_c,
                led_r + 3.0,
                Color32::from_rgba_unmultiplied(0x40, 0x90, 0xff, 50),
            );
        }
        p.circle_filled(led_c, led_r, led_col);
        let led_hit = Rect::from_center_size(
            led_c,
            vec2((led_r * 12.0).max(44.0), (led_r * 12.0).max(44.0)),
        );
        let led = ui.interact(led_hit, ui.id().with("motor_led"), Sense::click());
        if led.clicked() {
            let now = Instant::now();
            self.dot_taps
                .retain(|t| now.duration_since(*t).as_millis() < 3000);
            self.dot_taps.push(now);
            let n = self.dot_taps.len();
            if n >= 5 {
                self.dot_taps.clear();
                self.motor_on = !self.motor_on;
                self.eng.set_tape_stop(self.motor_on);
                self.msg = if self.motor_on {
                    "MOTOR ON — pause winds down".into()
                } else {
                    "MOTOR OFF".into()
                };
            } else {
                self.msg = format!("MOTOR? {n}/5");
            }
        }

        // speed readout
        p.text(
            pos2(fx(88.0), fy(68.5)),
            Align2::CENTER_CENTER,
            format!("{:.2}x", self.eng.speed() * self.eng.motor()),
            FontId::monospace(3.2 * cq),
            h(0xaaaaaa),
        );

        // bottom keys: REC · PLAY · STOP (hardware layout)
        let key_y = fy(75.9);
        let key_h = bh * 0.241;
        let key_w = w * 0.238;
        let keys = [
            ("rec", fx(2.0), "●"),
            ("pp", fx(28.0), if self.eng.is_playing() { "❚❚" } else { "▶" }),
            ("stop", fx(54.0), "■"),
        ];
        for (id, x, glyph) in keys {
            let rc = Rect::from_min_size(pos2(x, key_y), vec2(key_w, key_h));
            let r = ui.interact(rc, ui.id().with(id), Sense::click());
            let down = r.is_pointer_button_down_on();
            let rcd = if down {
                rc.translate(vec2(0.0, 1.0))
            } else {
                rc
            };
            p.rect_filled(rcd.expand(0.5), 1.5, h(0x050505));
            p.rect_filled(rcd, 1.2, h(0x181818));
            p.line_segment(
                [
                    rcd.left_top() + vec2(2.0, 0.5),
                    rcd.right_top() + vec2(-2.0, 0.5),
                ],
                Stroke::new(0.6, h(0x6a6a6a)),
            );
            let col = if id == "rec" {
                ORANGE
            } else {
                h(0xf2f2f2)
            };
            p.text(
                rcd.center(),
                Align2::CENTER_CENTER,
                glyph,
                FontId::proportional(if id == "pp" { 5.5 * cq } else { 4.5 * cq }),
                col,
            );
            if r.clicked() {
                match id {
                    "pp" => self.toggle_play(),
                    "stop" => self.stop(),
                    "rec" => {
                        // no mic on mobile yet — flash message
                        self.msg = "REC (desktop only)".into();
                    }
                    _ => {}
                }
            }
        }

        
        // VU meters (PC layout)
        for x in [84.9f32, 90.8] {
            let slot = Rect::from_min_size(pos2(fx(x), fy(76.1)), vec2(w * 0.013, bh * 0.204));
            p.rect_filled(slot.expand(0.5), 1.0, h(0x2a2a2a));
            p.rect_filled(slot, 1.0, h(0x050505));
        }
        let lvl = self.eng.level();
        let n1 = ((lvl * 1.6 * 16.0).ceil() as i32).min(16);
        let n2 = ((lvl * 0.93 * 1.6 * 16.0).ceil() as i32).min(16);
        let mr = Rect::from_min_size(pos2(fx(79.0), fy(76.1)), vec2(w * 0.18, bh * 0.204));
        let (sx, sy) = (mr.width() / 98.0, mr.height() / 160.0);
        for (cx, n) in [(35.5f32, n1), (67.5, n2)] {
            for i in 0..16 {
                let r = Rect::from_min_size(
                    mr.min + vec2((cx - 2.0) * sx, (150.0 - i as f32 * 10.0) * sy),
                    vec2(4.0 * sx, 8.0 * sy),
                );
                let col = if i < n {
                    if i > 12 { ORANGE } else { h(0xe4e4e4) }
                } else {
                    h(0x454545)
                };
                p.rect_filled(r, 0.0, col);
            }
        }

        // volume knob (below body, PC position)
        let kn = Rect::from_min_size(pos2(fx(76.6), fy(100.0)), vec2(w * 0.198, bh * 0.139));
        let knresp = ui.interact(kn, ui.id().with("knob"), Sense::drag());
        if knresp.dragged() {
            let v = (self.eng.volume() + knresp.drag_delta().x as f64 / 200.0).clamp(0.0, 1.5);
            self.eng.set_volume(v);
        }
        p.rect_filled(kn.expand(0.5), 2.0, Color32::BLACK);
        p.rect_filled(kn, 2.0, h(0x0a0a0a));
        {
            let off = (self.eng.volume() as f32 * 300.0) % 8.0;
            let mut x = kn.min.x - kn.height() + off;
            while x < kn.max.x + kn.height() {
                p.line_segment([pos2(x, kn.max.y), pos2(x + kn.height(), kn.min.y)], Stroke::new(1.0, h(0x2b2b2b)));
                p.line_segment([pos2(x, kn.min.y), pos2(x + kn.height(), kn.max.y)], Stroke::new(1.0, h(0x2b2b2b)));
                x += 8.0;
            }
        }

// side prev / next as small tabs on the right of keys
        let side_y = key_y + key_h * 0.25;
        for (id, yoff, label, delta) in [
            ("prev", 0.0_f32, "◀", -1isize),
            ("next", key_h * 0.4, "▶", 1isize),
        ] {
            let rc = Rect::from_min_size(
                pos2(fx(80.0), side_y + yoff),
                vec2(w * 0.16, key_h * 0.35),
            );
            let r = ui.interact(rc, ui.id().with(id), Sense::click());
            p.rect_filled(rc, 1.0, h(0x141414));
            p.text(
                rc.center(),
                Align2::CENTER_CENTER,
                label,
                FontId::proportional(3.5 * cq),
                h(0xcccccc),
            );
            if r.clicked() {
                if let Some(i) = self.cur {
                    let ni = i as isize + delta;
                    if ni >= 0 && (ni as usize) < self.tracks.len() {
                        self.load_index(ni as usize);
                    } else if delta < 0 {
                        self.eng.seek_secs(0.0);
                    }
                }
            }
        }

        let _ = ctx;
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
        ui.label(
            egui::RichText::new(format!(
                "{}  ·  {:.2} MB{}",
                self.msg,
                self.eng.window_bytes() as f64 / (1024.0 * 1024.0),
                if self.motor_on { "  ·  MOTOR" } else { "" }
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
