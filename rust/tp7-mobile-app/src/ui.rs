//! Compact TP-7 device UI for phones (black edition look).
use crate::audio;
use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Rect, Sense, Stroke};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tp7_mobile::{start_stream, MobileEngine, StreamHandle};

const ORANGE: Color32 = Color32::from_rgb(0xff, 0x4f, 0x12);
const BODY: Color32 = Color32::from_rgb(28, 28, 28);
const BODY_HI: Color32 = Color32::from_rgb(48, 48, 48);
const OLED_BG: Color32 = Color32::from_rgb(8, 8, 8);
const OLED_FG: Color32 = Color32::from_rgb(230, 230, 230);
const KEY: Color32 = Color32::from_rgb(36, 36, 36);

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
}

impl MobileApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        // Keep boot minimal: no threads until first frame after GL is up.
        cc.egui_ctx.set_visuals(egui::Visuals::dark());
        let out = audio::open();
        let eng = Arc::new(MobileEngine::new(out.rate));
        Self {
            eng,
            out,
            stream: None,
            tracks: vec![],
            cur: None,
            msg: "TP-7 Native".into(),
            motor_on: false,
            motor_anim: 1.0,
            motor_target: 1.0,
            dot_taps: vec![],
            wheel_angle: 0.0,
            last_pause: None,
            released: false,
            audio_started: false,
        }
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
            self.msg = "Put files in Music/; SAF picker next".into();
        }
    }

    fn toggle_play(&mut self) {
        self.ensure_audio();
        if self.cur.is_none() {
            self.open_picker();
            return;
        }
        if self.motor_on {
            if self.eng.is_playing() {
                self.motor_target = 0.0;
            } else {
                self.eng.set_motor(0.0);
                self.motor_anim = 0.0;
                self.motor_target = 1.0;
                self.eng.play();
            }
        } else {
            self.eng.toggle();
        }
        if !self.eng.is_playing() && self.motor_target <= 0.01 {
            self.last_pause = Some(Instant::now());
        } else {
            self.last_pause = None;
            self.released = false;
        }
    }

    fn tick_motor(&mut self, dt: f64) {
        let k = if self.motor_target < self.motor_anim {
            1.8
        } else {
            2.4
        };
        let d = self.motor_target - self.motor_anim;
        if d.abs() > 0.001 {
            self.motor_anim += d * (1.0 - (-k * dt).exp()).min(1.0);
            self.eng.set_motor(self.motor_anim);
            if self.motor_target <= 0.0 && self.motor_anim < 0.02 {
                self.motor_anim = 0.0;
                self.eng.set_motor(0.0);
                self.eng.pause();
                self.last_pause = Some(Instant::now());
            }
        }
    }
}

impl eframe::App for MobileApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Start silent audio clock once the first frame renders (GL is live).
        self.ensure_audio();

        let dt = ctx.input(|i| i.unstable_dt) as f64;
        self.tick_motor(dt);

        if !self.eng.is_playing() {
            if let Some(t0) = self.last_pause {
                if !self.released && t0.elapsed() > Duration::from_secs(20) {
                    self.eng.release_window();
                    self.released = true;
                    self.msg = format!("{} (RAM released)", self.eng.title());
                }
            }
        } else {
            self.last_pause = None;
            self.released = false;
        }

        if self.eng.is_playing() {
            self.wheel_angle = self.eng.position_secs() * 30.0;
        }

        if self.eng.took_ended() {
            self.msg = "END".into();
        }

        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(Color32::from_rgb(12, 12, 12)))
            .show(ctx, |ui| {
                let h = ui.available_height();
                let w = ui.available_width();
                let device_h = (h * 0.72).min(w * 1.55);
                let panel_h = h - device_h - 8.0;

                let (dev_resp, painter) =
                    ui.allocate_painter(vec2(w, device_h), Sense::click_and_drag());
                let rect = dev_resp.rect.shrink(8.0);
                let cq = (rect.width() / 100.0).max(0.5);

                painter.rect_filled(rect, 18.0, BODY);
                painter.rect_stroke(
                    rect,
                    18.0,
                    Stroke::new(1.5_f32, Color32::from_rgb(10, 10, 10)),
                    egui::StrokeKind::Outside,
                );

                let oled = Rect::from_min_size(
                    pos2(rect.left() + 12.0 * cq, rect.top() + 8.0 * cq),
                    vec2(rect.width() - 24.0 * cq, 18.0 * cq),
                );
                painter.rect_filled(oled, 4.0, OLED_BG);
                let title = if self.eng.title().is_empty() {
                    self.msg.clone()
                } else {
                    self.eng.title()
                };
                let t = self.eng.position_secs();
                let time = format!(
                    "{:02}:{:02}  {}",
                    (t / 60.0) as u32,
                    (t % 60.0) as u32,
                    if self.eng.is_playing() { "PLAY" } else { "STOP" }
                );
                painter.text(
                    oled.left_top() + vec2(6.0, 4.0),
                    Align2::LEFT_TOP,
                    truncate(&title, 22),
                    FontId::proportional((11.0 * cq * 0.35).max(10.0)),
                    OLED_FG,
                );
                painter.text(
                    oled.left_bottom() + vec2(6.0, -4.0),
                    Align2::LEFT_BOTTOM,
                    time,
                    FontId::monospace((10.0 * cq * 0.32).max(9.0)),
                    Color32::from_rgb(180, 180, 180),
                );

                let lvl = self.eng.level();
                let mx = oled.right() - 6.0;
                for (i, &lv) in lvl.iter().enumerate() {
                    let bh = lv * (oled.height() - 6.0);
                    let x = mx - 8.0 + i as f32 * 4.0;
                    painter.rect_filled(
                        Rect::from_min_max(
                            pos2(x, oled.bottom() - 3.0 - bh),
                            pos2(x + 3.0, oled.bottom() - 3.0),
                        ),
                        0.0,
                        ORANGE,
                    );
                }

                let dot_c = pos2(rect.center().x, oled.bottom() + 10.0 * cq);
                let dr = 3.2 * cq;
                let motor_col = if self.motor_on {
                    Color32::from_rgb(0x40, 0x90, 0xff)
                } else if self.eng.is_playing() {
                    Color32::from_rgb(0xc0, 0xc0, 0xc0)
                } else {
                    Color32::from_rgb(0x60, 0x60, 0x60)
                };
                if self.motor_on {
                    painter.circle_filled(
                        dot_c,
                        dr + 3.0,
                        Color32::from_rgba_unmultiplied(0x40, 0x90, 0xff, 50),
                    );
                }
                painter.circle_filled(dot_c, dr, motor_col);
                let dot_r = ui.interact(
                    Rect::from_center_size(dot_c, vec2(dr * 5.0, dr * 5.0)),
                    ui.id().with("mdot"),
                    Sense::click(),
                );
                if dot_r.clicked() {
                    self.dot_taps.retain(|t| t.elapsed().as_millis() < 2000);
                    self.dot_taps.push(Instant::now());
                    if self.dot_taps.len() >= 5 {
                        self.dot_taps.clear();
                        self.motor_on = !self.motor_on;
                        self.msg = if self.motor_on {
                            "MOTOR ON".into()
                        } else {
                            "MOTOR OFF".into()
                        };
                        if !self.motor_on {
                            self.motor_target = 1.0;
                            self.motor_anim = 1.0;
                            self.eng.set_motor(1.0);
                        }
                    }
                }

                let wc = pos2(rect.center().x, rect.top() + 48.0 * cq);
                let wr = 22.0 * cq;
                painter.circle_filled(wc, wr + 2.0, Color32::from_rgb(12, 12, 12));
                painter.circle_filled(wc, wr, Color32::from_rgb(22, 22, 22));
                painter.circle_stroke(
                    wc,
                    wr,
                    Stroke::new(1.2_f32, Color32::from_rgb(8, 8, 8)),
                );
                let ang = self.wheel_angle.to_radians() as f32;
                let arm = pos2(wc.x + ang.cos() * wr * 0.72, wc.y + ang.sin() * wr * 0.72);
                painter.line_segment(
                    [wc, arm],
                    Stroke::new(2.0_f32, Color32::from_rgb(70, 70, 70)),
                );
                painter.circle_filled(wc, wr * 0.18, Color32::from_rgb(8, 8, 8));

                let wresp = ui.interact(
                    Rect::from_center_size(wc, vec2(wr * 2.2, wr * 2.2)),
                    ui.id().with("wheel"),
                    Sense::click_and_drag(),
                );
                if wresp.dragged() {
                    let d = ctx.input(|i| i.pointer.delta());
                    let delta = d.x as f64 * 0.08;
                    if self.eng.window_bytes() > 0 {
                        let t = (self.eng.position_secs() + delta).max(0.0);
                        self.eng.seek_secs(t);
                    }
                    self.wheel_angle += d.x as f64;
                }

                painter.text(
                    pos2(rect.center().x, wc.y + wr + 6.0 * cq),
                    Align2::CENTER_TOP,
                    format!("{:.2}×", self.eng.speed()),
                    FontId::proportional((9.0 * cq * 0.3).max(9.0)),
                    Color32::from_rgb(160, 160, 160),
                );

                let ky = rect.bottom() - 18.0 * cq;
                let kw = rect.width() * 0.28;
                let gap = rect.width() * 0.04;
                let keys = [
                    ("OPEN", Color32::from_rgb(200, 200, 200)),
                    (
                        if self.eng.is_playing() { "PAUSE" } else { "PLAY" },
                        ORANGE,
                    ),
                    ("STOP", Color32::from_rgb(200, 200, 200)),
                ];
                let start_x = rect.center().x - (kw * 1.5 + gap);
                for (i, (label, col)) in keys.iter().enumerate() {
                    let x = start_x + i as f32 * (kw + gap);
                    let kr =
                        Rect::from_min_size(pos2(x, ky - 8.0 * cq), vec2(kw, 12.0 * cq));
                    let r = ui.interact(kr, ui.id().with(*label), Sense::click());
                    let fill = if r.is_pointer_button_down_on() {
                        BODY_HI
                    } else {
                        KEY
                    };
                    painter.rect_filled(kr, 3.0, fill);
                    painter.text(
                        kr.center(),
                        Align2::CENTER_CENTER,
                        *label,
                        FontId::proportional((10.0 * cq * 0.32).max(10.0)),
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

                ui.add_space(4.0);
                egui::Frame::NONE
                    .fill(Color32::from_rgb(18, 18, 18))
                    .inner_margin(10.0)
                    .show(ui, |ui| {
                        ui.set_min_height(panel_h.max(80.0));
                        ui.horizontal(|ui| {
                            if ui.button("OPEN FILES").clicked() {
                                self.open_picker();
                            }
                            if ui.button("REV").clicked() {
                                let r = !self.eng.reverse();
                                self.eng.set_reverse(r);
                                self.msg = if r { "REVERSE".into() } else { "FORWARD".into() };
                            }
                            if ui.button("SLOW").clicked() {
                                self.eng.set_speed((self.eng.speed() / 1.122).max(0.25));
                            }
                            if ui.button("FAST").clicked() {
                                self.eng.set_speed((self.eng.speed() * 1.122).min(4.0));
                            }
                        });
                        ui.add_space(4.0);
                        ui.label(
                            egui::RichText::new(format!(
                                "{}  ·  window {:.1} MB{}",
                                self.msg,
                                self.eng.window_bytes() as f64 / (1024.0 * 1024.0),
                                if self.motor_on { "  ·  MOTOR" } else { "" }
                            ))
                            .small()
                            .color(Color32::from_rgb(160, 160, 160)),
                        );
                        ui.add_space(4.0);
                        egui::ScrollArea::vertical()
                            .max_height(panel_h.max(60.0) - 50.0)
                            .show(ui, |ui| {
                                let mut load_i = None;
                                for (i, p) in self.tracks.iter().enumerate() {
                                    let name = p
                                        .file_name()
                                        .map(|n| n.to_string_lossy().to_string())
                                        .unwrap_or_else(|| p.display().to_string());
                                    let sel = self.cur == Some(i);
                                    if ui.selectable_label(sel, name).clicked() {
                                        load_i = Some(i);
                                    }
                                }
                                if let Some(i) = load_i {
                                    let path = self.tracks[i].clone();
                                    self.load(path);
                                }
                            });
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
