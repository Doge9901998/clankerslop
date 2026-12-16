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
            show_list: false,
            pick_list: vec![],
            picked: vec![],
            show_picker: false,
        }
    }
}

impl eframe::App for MobileApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // minimal stub until full restore is re-applied via larger push
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("TP-7 Mobile");
            ui.label(&self.msg);
            if ui.button("+ FILES").clicked() {
                self.msg = "File picker not fully restored yet — re-run full UI push".into();
            }
            if ui.button("MOTOR 5-tap LED").clicked() {
                self.motor_on = !self.motor_on;
                self.msg = if self.motor_on { "MOTOR ON".into() } else { "MOTOR OFF".into() };
            }
        });
        ctx.request_repaint_after(Duration::from_millis(33));
    }
}
