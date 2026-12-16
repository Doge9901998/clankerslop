//! TP-7 mobile UI — PC black-edition device look, scaled for phones.
//! Streaming engine (low RAM) + full transport / MOTOR / loop / cues.
use crate::audio;
use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Rect, Sense, Stroke, StrokeKind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tp7_mobile::{start_stream, MobileEngine, StreamHandle};

const ORANGE: Color32 = Color32::from_rgb(0xff, 0x4f, 0x12);
const BODY: Color32 = Color32::from_rgb(18, 18, 18);
const BODY_EDGE: Color32 = Color32::from_rgb(6, 6, 6);
const BODY_HI: Color32 = Color32::from_rgb(40, 40, 40);
const OLED_BG: Color32 = Color32::from_rgb(0, 0, 0);
const PLATTER: Color32 = Color32::from_rgb(28, 28, 28);
const RING: Color32 = Color32::from_rgb(55, 55, 55);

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
    /// multi-select for batch add from scan results
    picked: Vec<bool>,
    scan_extra: Vec<PathBuf>,
}

impl MobileApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let mut out = audio::open();
        let eng = Arc::new(MobileEngine::new(out.rate));
        let mut app = Self {
            eng,
            out,
            stream: None,
            tracks: vec![],
            cur: None,
            msg: "SCAN Music or OPEN".into(),
            motor_on: false,
            dot_taps: vec![],
            wheel_angle: 0.0,
            last_pause: None,
            released: false,
            audio_started: false,
            show_list: true,
            picked: vec![],
            scan_extra: vec![],
        };
        app.scan_music_dirs();
        let _ = cc;
        app
    }

    fn ensure_audio(&mut self) {
        if self.audio_started {
            return;
        }
        self.audio_started = true;
        match self.out.start(self.eng.clone()) {
            Ok(()) => self.msg = format!("Audio {} Hz", self.out.rate),
            Err(e) => {
                log::warn!("audio start: {e}");
                self.msg = format!("audio: {e}");
            }
        }
    }

    fn scan_music_dirs(&mut self) {
        let mut found = Vec::new();
        for root in music_roots() {
            walk_audio(&root, &mut found, 0);
        }
        found.sort();
        found.dedup();
        if found.is_empty() {
            self.msg = "No tracks in Music/Download — grant storage".into();
        } else {
            self.msg = format!("Found {} file(s) — tap to add", found.len());
        }
        self.scan_extra = found;
        self.picked = vec![false; self.scan_extra.len()];
        self.show_list = true;
    }

    fn add_path(&mut self, path: PathBuf) {
        if self.tracks.iter().any(|p| p == &path) {
            // already in playlist — just load
            if let Some(i) = self.tracks.iter().position(|p| p == &path) {
                self.load_index(i);
            }
            return;
        }
        self.tracks.push(path);
        let i = self.tracks.len() - 1;
        self.load_index(i);
    }

    fn add_picked(&mut self) {
        let mut n = 0;
        for (i, on) in self.picked.iter().enumerate() {
            if *on {
                if let Some(p) = self.scan_extra.get(i).cloned() {
                    if !self.tracks.iter().any(|t| t == &p) {
                        self.tracks.push(p);
                        n += 1;
                    }
                }
            }
        }
        self.picked.fill(false);
        self.msg = format!("Added {n} track(s) — playlist {}", self.tracks.len());
        if self.cur.is_none() && !self.tracks.is_empty() {
            self.load_index(0);
        }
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

    fn open_picker(&mut self) {
        #[cfg(not(target_os = "android"))]
        {
            if let Some(files) = rfd::FileDialog::new()
                .add_filter("Audio", &["mp3", "flac", "wav", "ogg", "m4a", "aac", "opus"])
                .pick_files()
            {
                for f in files {
                    self.add_path(f);
                }
            }
        }
        #[cfg(target_os = "android")]
        {
            self.scan_music_dirs();
            self.msg = "Pick files from the list (long-press toggles)".into();
        }
    }

    fn toggle_play(&mut self) {
        self.ensure_audio();
        if self.cur.is_none() {
            if !self.tracks.is_empty() {
                self.load_index(0);
                return;
            }
            if !self.scan_extra.is_empty() {
                self.add_path(self.scan_extra[0].clone());
                return;
            }
            self.open_picker();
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

        let bg = Color32::from_rgb(12, 12, 12);
        let mut style = (*ctx.style()).clone();
        style.visuals.panel_fill = bg;
        style.visuals.window_fill = bg;
        style.visuals.override_text_color = Some(Color32::from_rgb(0xee, 0xee, 0xee));
        ctx.set_style(style);

        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.add_space(6.0);
                self.draw_device(ui, ctx);
                ui.add_space(10.0);
                self.draw_panel(ui);
            });
        });

        ctx.request_repaint_after(Duration::from_millis(16));
    }
}

impl MobileApp {
    fn draw_device(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let avail = ui.available_width().min(420.0);
        let w = avail - 16.0;
        let h = w * 1.35;
        let cq = w / 100.0;
        let (resp, p) = ui.allocate_painter(vec2(w + 8.0, h + 12.0), Sense::hover());
        let o = pos2(resp.rect.center().x - w / 2.0, resp.rect.min.y + 4.0);
        let fx = |x: f32| o.x + w * x / 100.0;
        let fy = |y: f32| o.y + h * y / 100.0;
        let body = Rect::from_min_size(o, vec2(w, h));

        // chassis
        p.rect_filled(body.expand(2.0), 10.0, BODY_EDGE);
        p.rect_filled(body, 9.0, BODY);
        p.line_segment(
            [body.left_top() + vec2(10.0, 1.5), body.right_top() - vec2(10.0, -1.5)],
            Stroke::new(1.0, BODY_HI),
        );
        p.text(
            pos2(fx(5.5), fy(3.5)),
            Align2::LEFT_TOP,
            "TP-7",
            FontId::proportional(7.0 * cq),
            Color32::from_rgb(0xcc, 0xcc, 0xcc),
        );

        // OLED
        let oled = Rect::from_min_size(pos2(fx(72.0), fy(2.8)), vec2(w * 0.24, h * 0.09));
        p.rect_filled(oled.expand(2.0), 4.0, Color32::from_rgb(10, 10, 10));
        p.rect_filled(oled, 3.0, OLED_BG);
        {
            let title = truncate(&self.eng.title().to_uppercase(), 14);
            let title = if title.is_empty() { "NO TAPE".into() } else { title };
            p.text(
                oled.min + vec2(4.0, 3.0),
                Align2::LEFT_TOP,
                title,
                FontId::proportional(4.2 * cq),
                Color32::WHITE,
            );
            let t = fmt_mmss(self.eng.position_secs());
            p.text(
                pos2(oled.min.x + 4.0, oled.max.y - 3.0),
                Align2::LEFT_BOTTOM,
                t,
                FontId::monospace(3.2 * cq),
                Color32::from_rgb(0xdd, 0xdd, 0xdd),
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
                FontId::proportional(3.0 * cq),
                ORANGE,
            );
        }

        // platter
        let wc = pos2(fx(50.0), fy(48.0));
        let dia = w * 0.62;
        let rad = dia / 2.0;
        p.circle_filled(wc, rad + 3.0, Color32::from_rgb(12, 12, 12));
        p.circle_filled(wc, rad, PLATTER);
        p.circle_stroke(wc, rad * 0.92, Stroke::new(1.5, RING));
        p.circle_stroke(wc, rad * 0.55, Stroke::new(1.0, RING));
        p.circle_filled(wc, rad * 0.12, Color32::from_rgb(20, 20, 20));
        // spinning mark
        let ang = self.wheel_angle.to_radians() as f32;
        let mark = wc + vec2(ang.cos() * rad * 0.75, ang.sin() * rad * 0.75);
        p.circle_filled(mark, 3.0, ORANGE);

        // wheel drag = seek
        let wresp = ui.interact(
            Rect::from_center_size(wc, vec2(dia, dia)),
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

        // indicator LED — 5-tap MOTOR
        let led_c = pos2(fx(12.0), fy(72.0));
        let led_r = w * 0.035;
        let led_col = if self.motor_on {
            Color32::from_rgb(0x40, 0x90, 0xff)
        } else if self.eng.is_playing() {
            ORANGE
        } else {
            Color32::from_rgb(0x60, 0x60, 0x60)
        };
        if self.motor_on {
            p.circle_filled(led_c, led_r + 4.0, Color32::from_rgba_unmultiplied(0x40, 0x90, 0xff, 40));
        }
        p.circle_filled(led_c, led_r, led_col);
        // Large hit target; interact last so it wins over nearby widgets.
        let led_hit = Rect::from_center_size(led_c, vec2((led_r * 10.0).max(48.0), (led_r * 10.0).max(48.0)));
        let led = ui.interact(led_hit, ui.id().with("motor_led"), Sense::click());
        if led.clicked() {
            let now = Instant::now();
            self.dot_taps.retain(|t| now.duration_since(*t).as_millis() < 3000);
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
        } else if !self.dot_taps.is_empty() {
            // Single tap → cycle wheel only after a short idle (not on every intermediate tap).
            let oldest = self.dot_taps[0];
            let newest = *self.dot_taps.last().unwrap();
            if self.dot_taps.len() == 1 && newest.elapsed().as_millis() > 450 {
                self.dot_taps.clear();
                let m = self.eng.cycle_wheel();
                self.msg = format!("WHEEL: {:?}", m);
            } else if newest.elapsed().as_millis() > 3000 {
                self.dot_taps.clear();
            }
            let _ = oldest;
        }

        // speed readout
        p.text(
            pos2(fx(88.0), fy(72.0)),
            Align2::CENTER_CENTER,
            format!("{:.2}x", self.eng.speed() * self.eng.motor()),
            FontId::monospace(3.5 * cq),
            Color32::from_rgb(0xaa, 0xaa, 0xaa),
        );

        // transport under platter
        let bw = w * 0.22;
        let bh = 28.0_f32.min(h * 0.06);
        let by = fy(88.0);
        ui.scope_builder(
            egui::UiBuilder::new().max_rect(Rect::from_min_size(
                pos2(fx(8.0), by),
                vec2(w * 0.84, bh + 4.0),
            )),
            |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if ui
                        .add_sized([bw, bh], egui::Button::new("PLAY").fill(if self.eng.is_playing() { ORANGE } else { Color32::from_rgb(40, 40, 40) }))
                        .clicked()
                    {
                        self.toggle_play();
                    }
                    if ui
                        .add_sized([bw, bh], egui::Button::new("STOP").fill(Color32::from_rgb(40, 40, 40)))
                        .clicked()
                    {
                        self.stop();
                    }
                    if ui
                        .add_sized([bw, bh], egui::Button::new("PREV").fill(Color32::from_rgb(40, 40, 40)))
                        .clicked()
                    {
                        if let Some(i) = self.cur {
                            if i > 0 {
                                self.load_index(i - 1);
                            } else {
                                self.eng.seek_secs(0.0);
                            }
                        }
                    }
                    if ui
                        .add_sized([bw, bh], egui::Button::new("NEXT").fill(Color32::from_rgb(40, 40, 40)))
                        .clicked()
                    {
                        if let Some(i) = self.cur {
                            if i + 1 < self.tracks.len() {
                                self.load_index(i + 1);
                            }
                        }
                    }
                });
            },
        );

        let _ = ctx;
    }

    fn draw_panel(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
            let b = |ui: &mut egui::Ui, label: &str| {
                ui.add_sized(
                    [64.0, 34.0],
                    egui::Button::new(label).fill(Color32::from_rgb(0x2a, 0x2a, 0x2a)),
                )
            };
            if b(ui, "SCAN").clicked() {
                self.scan_music_dirs();
            }
            if b(ui, "OPEN").clicked() {
                self.open_picker();
            }
            if b(ui, "ADD").clicked() {
                self.add_picked();
            }
            if b(ui, "REV").clicked() {
                let r = !self.eng.reverse();
                self.eng.set_reverse(r);
                self.msg = if r { "REVERSE".into() } else { "FORWARD".into() };
            }
            if b(ui, "SLOW").clicked() {
                self.eng.nudge_speed_semis(-1.0);
                self.msg = format!("SPEED {:.2}x", self.eng.speed());
            }
            if b(ui, "FAST").clicked() {
                self.eng.nudge_speed_semis(1.0);
                self.msg = format!("SPEED {:.2}x", self.eng.speed());
            }
            if b(ui, "LOOP").clicked() {
                let m = self.eng.cycle_loop();
                self.msg = format!("LOOP {:?}", m);
            }
            if b(ui, "CUE").clicked() {
                self.eng.add_cue();
                self.msg = format!("CUE {}", self.eng.cues().len());
            }
            if b(ui, if self.show_list { "HIDE" } else { "LIST" }).clicked() {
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
            .color(Color32::from_rgb(0xaa, 0xaa, 0xaa)),
        );

        if self.show_list {
            ui.add_space(6.0);
            ui.label(egui::RichText::new("Playlist").strong().size(13.0));
            let mut remove: Option<usize> = None;
            for (i, t) in self.tracks.iter().enumerate() {
                let name = t
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| t.display().to_string());
                let on = self.cur == Some(i);
                ui.horizontal(|ui| {
                    if ui
                        .selectable_label(on, format!("{:02}  {}", i + 1, truncate(&name, 36)))
                        .clicked()
                    {
                        // defer load
                    }
                    if ui.small_button("▶").clicked() {
                        // load by index after borrow ends
                    }
                    if ui.small_button("✕").clicked() {
                        remove = Some(i);
                    }
                });
                // handle click to load
                if ui.input(|inp| inp.pointer.any_click()) {
                    // handled below via id
                }
            }
            // proper list with click-to-play
            for i in 0..self.tracks.len() {
                let name = self.tracks[i]
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                let on = self.cur == Some(i);
                let resp = ui.selectable_label(on, format!("{:02}  {}", i + 1, truncate(&name, 40)));
                if resp.clicked() {
                    self.load_index(i);
                }
                if resp.secondary_clicked() {
                    remove = Some(i);
                }
            }
            if let Some(i) = remove {
                self.tracks.remove(i);
                if self.cur == Some(i) {
                    self.cur = None;
                    self.stream = None;
                    self.eng.stop();
                    self.eng.release_window();
                } else if let Some(c) = self.cur {
                    if c > i {
                        self.cur = Some(c - 1);
                    }
                }
            }

            if !self.scan_extra.is_empty() {
                ui.add_space(8.0);
                ui.label(
                    egui::RichText::new(format!("Library ({} files) — tap toggles, ADD commits", self.scan_extra.len()))
                        .size(12.0)
                        .color(Color32::from_rgb(0x88, 0x88, 0x88)),
                );
                egui::ScrollArea::vertical()
                    .max_height(180.0)
                    .show(ui, |ui| {
                        for i in 0..self.scan_extra.len() {
                            let name = self.scan_extra[i]
                                .file_name()
                                .map(|n| n.to_string_lossy().to_string())
                                .unwrap_or_default();
                            let mut on = self.picked.get(i).copied().unwrap_or(false);
                            if ui.checkbox(&mut on, truncate(&name, 42)).clicked() {
                                if i < self.picked.len() {
                                    self.picked[i] = on;
                                }
                            }
                            // double-purpose: click name row also loads immediately
                            if ui
                                .add(egui::Label::new(format!("    {}", truncate(&name, 40))).sense(Sense::click()))
                                .clicked()
                            {
                                self.add_path(self.scan_extra[i].clone());
                            }
                        }
                    });
            }
        }
    }
}

fn truncate(s: &str, n: usize) -> String {
    let t: String = s.chars().take(n).collect();
    if s.chars().count() > n {
        format!("{t}…")
    } else {
        t
    }
}

fn fmt_mmss(t: f64) -> String {
    let t = t.max(0.0);
    let m = (t / 60.0).floor() as u32;
    let s = (t % 60.0).floor() as u32;
    format!("{m:02}:{s:02}")
}

fn music_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    #[cfg(target_os = "android")]
    {
        for p in [
            "/storage/emulated/0/Music",
            "/storage/emulated/0/Download",
            "/sdcard/Music",
            "/sdcard/Download",
        ] {
            let pb = PathBuf::from(p);
            if pb.is_dir() {
                roots.push(pb);
            }
        }
    }
    #[cfg(not(target_os = "android"))]
    {
        if let Some(h) = dirs_next_home() {
            for sub in ["Music", "Download", "Downloads"] {
                let p = h.join(sub);
                if p.is_dir() {
                    roots.push(p);
                }
            }
        }
    }
    roots
}

fn dirs_next_home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

fn is_audio(path: &Path) -> bool {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .as_deref()
    {
        Some("mp3" | "flac" | "wav" | "ogg" | "m4a" | "aac" | "opus" | "aif" | "aiff") => true,
        _ => false,
    }
}

fn walk_audio(dir: &Path, out: &mut Vec<PathBuf>, depth: u32) {
    if depth > 4 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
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
