//! Compact TP-7 device UI for phones (black edition look).
use crate::audio;
use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Rect, Sense, Stroke, StrokeKind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tp7_mobile::{start_stream, MobileEngine, StreamHandle};

const ORANGE: Color32 = Color32::from_rgb(0xff, 0x4f, 0x12);
const BODY: Color32 = Color32::from_rgb(22, 22, 22);
const BODY_EDGE: Color32 = Color32::from_rgb(8, 8, 8);
const BODY_HI: Color32 = Color32::from_rgb(42, 42, 42);
const OLED_BG: Color32 = Color32::from_rgb(6, 6, 6);
const OLED_FG: Color32 = Color32::from_rgb(235, 235, 235);
const KEY: Color32 = Color32::from_rgb(32, 32, 32);
const KEY_EDGE: Color32 = Color32::from_rgb(14, 14, 14);
const MUTED: Color32 = Color32::from_rgb(140, 140, 140);
const PANEL_BG: Color32 = Color32::from_rgb(14, 14, 14);

pub struct MobileApp {
    eng: Arc<MobileEngine>,
    out: audio::Out,
    stream: Option<StreamHandle>,
    tracks: Vec<PathBuf>,
    cur: Option<usize>,
    msg: String,
    motor_on: bool,
    motor_anim: f64,
    motor_target: f64,
    dot_taps: Vec<Instant>,
    wheel_angle: f64,
    last_pause: Option<Instant>,
    released: bool,
    audio_started: bool,
    show_list: bool,
}

impl MobileApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        cc.egui_ctx.set_visuals(egui::Visuals::dark());
        let out = audio::open();
        let eng = Arc::new(MobileEngine::new(out.rate));
        let mut app = Self {
            eng,
            out,
            stream: None,
            tracks: vec![],
            cur: None,
            msg: "OPEN or SCAN".into(),
            motor_on: false,
            motor_anim: 1.0,
            motor_target: 1.0,
            dot_taps: vec![],
            wheel_angle: 0.0,
            last_pause: None,
            released: false,
            audio_started: false,
            show_list: true,
        };
        app.scan_music_dirs();
        app
    }

    fn ensure_audio(&mut self) {
        if self.audio_started {
            return;
        }
        self.audio_started = true;
        if let Err(e) = self.out.start(self.eng.clone()) {
            log::warn!("audio start: {e}");
            self.msg = format!("audio: {e}");
        }
    }

    fn scan_music_dirs(&mut self) {
        let roots = music_roots();
        let mut found = Vec::new();
        for root in roots {
            walk_audio(&root, &mut found, 0);
        }
        found.sort();
        found.dedup();
        if found.is_empty() {
            self.msg = "No tracks in Music/ — grant storage or OPEN".into();
        } else {
            self.msg = format!("Found {} track(s)", found.len());
            self.tracks = found;
            self.show_list = true;
        }
    }

    fn load(&mut self, path: PathBuf) {
        self.ensure_audio();
        self.stream = None;
        self.eng.release_window();
        self.eng.stop();
        match start_stream(self.eng.clone(), path.clone()) {
            Ok(h) => {
                self.stream = Some(h);
                if !self.tracks.iter().any(|p| p == &path) {
                    self.tracks.push(path.clone());
                }
                self.cur = self.tracks.iter().position(|p| p == &path);
                self.msg = path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| path.display().to_string());
                self.released = false;
                self.last_pause = None;
                self.eng.play();
            }
            Err(e) => self.msg = e,
        }
    }

    fn open_picker(&mut self) {
        #[cfg(not(target_os = "android"))]
        {
            if let Some(files) = rfd::FileDialog::new()
                .add_filter("Audio", &["mp3", "wav", "flac", "ogg", "m4a", "aac"])
                .pick_files()
            {
                for f in files {
                    self.load(f);
                }
            }
        }
        #[cfg(target_os = "android")]
        {
            // NativeActivity has no SAF yet — rescan common folders.
            self.scan_music_dirs();
            if self.tracks.is_empty() {
                self.msg = "Put audio in Music or Download, then SCAN".into();
            } else {
                self.show_list = true;
            }
        }
    }

    fn toggle_play(&mut self) {
        self.ensure_audio();
        if self.cur.is_none() {
            if !self.tracks.is_empty() {
                let p = self.tracks[0].clone();
                self.load(p);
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

    fn tick_motor(&mut self, dt: f64) {
        self.eng.set_tape_stop(self.motor_on);
        self.eng.tick_motor(dt);
        if !self.eng.is_playing() && self.last_pause.is_none() {
            self.last_pause = Some(Instant::now());
        }
    }
}

impl eframe::App for MobileApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.ensure_audio();

        let dt = ctx.input(|i| i.unstable_dt) as f64;
        self.tick_motor(dt);

        if !self.eng.is_playing() {
            if let Some(t0) = self.last_pause {
                if !self.released && t0.elapsed() > Duration::from_secs(20) {
                    self.eng.release_window();
                    self.released = true;
                    self.msg = format!("{} · RAM free", self.eng.title());
                }
            }
        } else {
            self.last_pause = None;
            self.released = false;
        }

        if self.eng.is_playing() {
            self.wheel_angle = self.eng.position_secs() * 36.0;
        }

        if self.eng.took_ended() {
            self.msg = "END".into();
        }

        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(Color32::from_rgb(10, 10, 10)))
            .show(ctx, |ui| {
                let full = ui.available_rect_before_wrap();
                let w = full.width();
                let h = full.height();
                // Device face takes most of the phone; panel is a slim strip under it.
                let device_h = (h * 0.74).min(w * 1.65).max(h * 0.55);
                let panel_h = (h - device_h - 6.0).max(72.0);

                let (dev_resp, painter) =
                    ui.allocate_painter(vec2(w, device_h), Sense::click_and_drag());
                let rect = dev_resp.rect.shrink2(vec2(10.0, 6.0));
                let cq = (rect.width() / 100.0).max(0.5);

                // Chassis
                painter.rect_filled(rect, 22.0, BODY);
                painter.rect_stroke(
                    rect,
                    22.0,
                    Stroke::new(2.0, BODY_EDGE),
                    StrokeKind::Outside,
                );
                // subtle top bevel
                painter.rect_filled(
                    Rect::from_min_max(
                        pos2(rect.left() + 4.0, rect.top() + 3.0),
                        pos2(rect.right() - 4.0, rect.top() + 5.0 * cq),
                    ),
                    2.0,
                    Color32::from_rgb(30, 30, 30),
                );

                // OLED
                let oled = Rect::from_min_size(
                    pos2(rect.left() + 10.0 * cq, rect.top() + 7.0 * cq),
                    vec2(rect.width() - 20.0 * cq, 16.0 * cq),
                );
                painter.rect_filled(oled, 5.0, OLED_BG);
                painter.rect_stroke(
                    oled,
                    5.0,
                    Stroke::new(1.0, Color32::from_rgb(0, 0, 0)),
                    StrokeKind::Outside,
                );

                let title = if self.eng.title().is_empty() {
                    self.msg.clone()
                } else {
                    self.eng.title()
                };
                let t = self.eng.position_secs();
                let dur = self.eng.duration_secs();
                let time = if dur > 0.1 {
                    format!(
                        "{:02}:{:02} / {:02}:{:02}  {}",
                        (t / 60.0) as u32,
                        (t % 60.0) as u32,
                        (dur / 60.0) as u32,
                        (dur % 60.0) as u32,
                        if self.eng.is_playing() { "PLAY" } else { "STOP" }
                    )
                } else {
                    format!(
                        "{:02}:{:02}  {}",
                        (t / 60.0) as u32,
                        (t % 60.0) as u32,
                        if self.eng.is_playing() { "PLAY" } else { "STOP" }
                    )
                };
                painter.text(
                    oled.left_top() + vec2(8.0, 5.0),
                    Align2::LEFT_TOP,
                    truncate(&title, 26),
                    FontId::proportional((12.0 * cq * 0.38).clamp(11.0, 16.0)),
                    OLED_FG,
                );
                painter.text(
                    oled.left_bottom() + vec2(8.0, -5.0),
                    Align2::LEFT_BOTTOM,
                    time,
                    FontId::monospace((10.0 * cq * 0.34).clamp(9.0, 13.0)),
                    MUTED,
                );

                // Level meters
                let lvl = self.eng.level();
                let mx = oled.right() - 8.0;
                for (i, &lv) in lvl.iter().enumerate() {
                    let bh = lv * (oled.height() - 8.0);
                    let x = mx - 10.0 + i as f32 * 5.0;
                    painter.rect_filled(
                        Rect::from_min_max(
                            pos2(x, oled.bottom() - 4.0 - bh),
                            pos2(x + 3.5, oled.bottom() - 4.0),
                        ),
                        1.0,
                        ORANGE,
                    );
                }

                // Indicator LED (5-tap MOTOR)
                let dot_c = pos2(rect.center().x, oled.bottom() + 9.0 * cq);
                let dr = (2.8 * cq).clamp(5.0, 10.0);
                let motor_col = if self.motor_on {
                    Color32::from_rgb(0x40, 0x90, 0xff)
                } else if self.eng.is_playing() {
                    Color32::from_rgb(0xd0, 0xd0, 0xd0)
                } else {
                    Color32::from_rgb(0x55, 0x55, 0x55)
                };
                if self.motor_on {
                    painter.circle_filled(
                        dot_c,
                        dr + 4.0,
                        Color32::from_rgba_unmultiplied(0x40, 0x90, 0xff, 55),
                    );
                }
                painter.circle_filled(dot_c, dr, motor_col);
                painter.circle_stroke(
                    dot_c,
                    dr,
                    Stroke::new(1.0, Color32::from_rgb(20, 20, 20)),
                );
                let dot_r = ui.interact(
                    Rect::from_center_size(dot_c, vec2(dr * 6.0, dr * 6.0)),
                    ui.id().with("mdot"),
                    Sense::click(),
                );
                if dot_r.clicked() {
                    self.dot_taps.retain(|t| t.elapsed().as_millis() < 2200);
                    self.dot_taps.push(Instant::now());
                    if self.dot_taps.len() >= 5 {
                        self.dot_taps.clear();
                        self.motor_on = !self.motor_on;
                        self.eng.set_tape_stop(self.motor_on);
                        self.msg = if self.motor_on {
                            "MOTOR ON — pause winds down".into()
                        } else {
                            "MOTOR OFF".into()
                        };
                    }
                }

                // Platter
                let wc = pos2(rect.center().x, rect.top() + 46.0 * cq);
                let wr = (20.0 * cq).min(rect.width() * 0.28);
                // outer rings
                painter.circle_filled(wc, wr + 4.0, Color32::from_rgb(10, 10, 10));
                painter.circle_filled(wc, wr + 1.5, Color32::from_rgb(18, 18, 18));
                painter.circle_filled(wc, wr, Color32::from_rgb(26, 26, 26));
                painter.circle_stroke(
                    wc,
                    wr,
                    Stroke::new(1.5, Color32::from_rgb(6, 6, 6)),
                );
                // inner groove ring
                painter.circle_stroke(
                    wc,
                    wr * 0.72,
                    Stroke::new(1.0, Color32::from_rgb(40, 40, 40)),
                );
                painter.circle_stroke(
                    wc,
                    wr * 0.45,
                    Stroke::new(1.0, Color32::from_rgb(35, 35, 35)),
                );
                let ang = self.wheel_angle.to_radians() as f32;
                let arm = pos2(
                    wc.x + ang.cos() * wr * 0.78,
                    wc.y + ang.sin() * wr * 0.78,
                );
                painter.line_segment(
                    [wc, arm],
                    Stroke::new(2.5, Color32::from_rgb(90, 90, 90)),
                );
                painter.circle_filled(wc, wr * 0.14, Color32::from_rgb(8, 8, 8));
                painter.circle_stroke(
                    wc,
                    wr * 0.14,
                    Stroke::new(1.0, Color32::from_rgb(50, 50, 50)),
                );

                let wresp = ui.interact(
                    Rect::from_center_size(wc, vec2(wr * 2.3, wr * 2.3)),
                    ui.id().with("wheel"),
                    Sense::click_and_drag(),
                );
                if wresp.dragged() {
                    let d = ctx.input(|i| i.pointer.delta());
                    // angular-ish: horizontal drag scrubs
                    let delta = d.x as f64 * 0.06 - d.y as f64 * 0.02;
                    if self.eng.window_bytes() > 0 {
                        let t = (self.eng.position_secs() + delta).max(0.0);
                        self.eng.seek_secs(t);
                    }
                    self.wheel_angle += d.x as f64 * 1.2;
                }

                // Speed readout
                painter.text(
                    pos2(rect.center().x, wc.y + wr + 5.5 * cq),
                    Align2::CENTER_TOP,
                    format!(
                        "{:.2}×{}",
                        self.eng.speed(),
                        if self.eng.reverse() { "  REV" } else { "" }
                    ),
                    FontId::proportional((9.5 * cq * 0.32).clamp(9.0, 13.0)),
                    MUTED,
                );

                // Transport keys
                let ky = rect.bottom() - 15.0 * cq;
                let kw = rect.width() * 0.26;
                let gap = rect.width() * 0.035;
                let keys = [
                    ("OPEN", Color32::from_rgb(210, 210, 210)),
                    (
                        if self.eng.is_playing() { "PAUSE" } else { "PLAY" },
                        ORANGE,
                    ),
                    ("STOP", Color32::from_rgb(210, 210, 210)),
                ];
                let start_x = rect.center().x - (kw * 1.5 + gap);
                for (i, (label, col)) in keys.iter().enumerate() {
                    let x = start_x + i as f32 * (kw + gap);
                    let kr =
                        Rect::from_min_size(pos2(x, ky - 7.5 * cq), vec2(kw, 11.0 * cq));
                    let r = ui.interact(kr, ui.id().with(*label), Sense::click());
                    let fill = if r.is_pointer_button_down_on() {
                        BODY_HI
                    } else {
                        KEY
                    };
                    painter.rect_filled(kr, 4.0, fill);
                    painter.rect_stroke(
                        kr,
                        4.0,
                        Stroke::new(1.0, KEY_EDGE),
                        StrokeKind::Outside,
                    );
                    painter.text(
                        kr.center(),
                        Align2::CENTER_CENTER,
                        *label,
                        FontId::proportional((10.5 * cq * 0.33).clamp(10.0, 14.0)),
                        *col,
                    );
                    if r.clicked() {
                        match i {
                            0 => self.open_picker(),
                            1 => self.toggle_play(),
                            2 => {
                                self.eng.stop();
                                self.motor_anim = 1.0;
                                self.motor_target = 1.0;
                                self.eng.set_motor(1.0);
                            }
                            _ => {}
                        }
                    }
                }

                // ---- Control panel ----
                ui.add_space(4.0);
                egui::Frame::NONE
                    .fill(PANEL_BG)
                    .inner_margin(egui::Margin::symmetric(12, 10))
                    .show(ui, |ui| {
                        ui.set_min_height(panel_h);
                        ui.spacing_mut().item_spacing = vec2(8.0, 6.0);

                        ui.horizontal_wrapped(|ui| {
                            if ui
                                .add_sized([72.0, 32.0], egui::Button::new("SCAN"))
                                .on_hover_text("Rescan Music / Download")
                                .clicked()
                            {
                                self.scan_music_dirs();
                            }
                            if ui
                                .add_sized([72.0, 32.0], egui::Button::new("OPEN"))
                                .clicked()
                            {
                                self.open_picker();
                            }
                            if ui
                                .add_sized([56.0, 32.0], egui::Button::new("REV"))
                                .clicked()
                            {
                                let r = !self.eng.reverse();
                                self.eng.set_reverse(r);
                                self.msg =
                                    if r { "REVERSE".into() } else { "FORWARD".into() };
                            }
                            if ui
                                .add_sized([56.0, 32.0], egui::Button::new("SLOW"))
                                .clicked()
                            {
                                self.eng.nudge_speed_semis(-1.0);
                                self.msg = format!("SPEED {:.2}x", self.eng.speed());
                            }
                            if ui
                                .add_sized([56.0, 32.0], egui::Button::new("FAST"))
                                .clicked()
                            {
                                self.eng.nudge_speed_semis(1.0);
                                self.msg = format!("SPEED {:.2}x", self.eng.speed());
                            }
                            if ui
                                .add_sized([56.0, 32.0], egui::Button::new("LOOP"))
                                .clicked()
                            {
                                let m = self.eng.cycle_loop();
                                self.msg = match m {
                                    tp7_mobile::LoopMode::Off => "LOOP OFF".into(),
                                    tp7_mobile::LoopMode::All => "LOOP ALL".into(),
                                    tp7_mobile::LoopMode::One => "LOOP ONE".into(),
                                };
                            }
                            if ui
                                .add_sized([56.0, 32.0], egui::Button::new("CUE"))
                                .clicked()
                            {
                                self.eng.add_cue();
                                self.msg = format!("CUE {}", self.eng.cues().len());
                            }
                            if ui
                                .add_sized(
                                    [56.0, 32.0],
                                    egui::Button::new(if self.show_list {
                                        "HIDE"
                                    } else {
                                        "LIST"
                                    }),
                                )
                                .clicked()
                            {
                                self.show_list = !self.show_list;
                            }
                        });

                        ui.add_space(2.0);
                        ui.label(
                            egui::RichText::new(format!(
                                "{}  ·  {:.1} MB{}",
                                self.msg,
                                self.eng.window_bytes() as f64 / (1024.0 * 1024.0),
                                if self.motor_on { "  ·  MOTOR" } else { "" }
                            ))
                            .size(12.0)
                            .color(MUTED),
                        );

                        if self.show_list {
                            ui.add_space(4.0);
                            egui::ScrollArea::vertical()
                                .max_height((panel_h - 90.0).max(48.0))
                                .show(ui, |ui| {
                                    if self.tracks.is_empty() {
                                        ui.label(
                                            egui::RichText::new(
                                                "No tracks — put files in Music/ or Download/",
                                            )
                                            .weak(),
                                        );
                                    }
                                    let mut load_i = None;
                                    for (i, p) in self.tracks.iter().enumerate() {
                                        let name = p
                                            .file_name()
                                            .map(|n| n.to_string_lossy().to_string())
                                            .unwrap_or_else(|| p.display().to_string());
                                        let sel = self.cur == Some(i);
                                        let text = format!("{:02}  {}", i + 1, name);
                                        if ui.selectable_label(sel, text).clicked() {
                                            load_i = Some(i);
                                        }
                                    }
                                    if let Some(i) = load_i {
                                        let path = self.tracks[i].clone();
                                        self.load(path);
                                    }
                                });
                        }
                    });
            });

        ctx.request_repaint_after(Duration::from_millis(16));
    }
}

fn truncate(s: &str, n: usize) -> String {
    let mut t: String = s.chars().take(n).collect();
    if s.chars().count() > n {
        t.push('…');
    }
    t
}

fn music_roots() -> Vec<PathBuf> {
    let mut v = Vec::new();
    #[cfg(target_os = "android")]
    {
        for s in [
            "/storage/emulated/0/Music",
            "/storage/emulated/0/Download",
            "/sdcard/Music",
            "/sdcard/Download",
            "/storage/emulated/0/Podcasts",
        ] {
            let p = PathBuf::from(s);
            if p.is_dir() {
                v.push(p);
            }
        }
    }
    #[cfg(not(target_os = "android"))]
    {
        if let Some(h) = dirs_next_home() {
            for sub in ["Music", "Downloads", "Download"] {
                let p = h.join(sub);
                if p.is_dir() {
                    v.push(p);
                }
            }
        }
    }
    v
}

#[cfg(not(target_os = "android"))]
fn dirs_next_home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

fn is_audio(path: &Path) -> bool {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("mp3" | "wav" | "flac" | "ogg" | "m4a" | "aac" | "opus" | "aiff" | "aif") => true,
        _ => false,
    }
}

fn walk_audio(dir: &Path, out: &mut Vec<PathBuf>, depth: u32) {
    if depth > 4 {
        return;
    }
    let rd = match std::fs::read_dir(dir) {
        Ok(r) => r,
        Err(_) => return,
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
