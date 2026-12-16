//! The TP-7 window: device (OLED, meters, wheel, lever, keys, knob) and the panel below it.
use crate::{audio, lyric, rec, store, update};
use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Pos2, Rect, CornerRadius, Sense, Shape, Stroke, Ui};
use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tp7_core::player::{fmt_counter, fmt_time, Ab, LoopMode, WheelMode};
use tp7_core::{Audio, Player, Track};

// NOTE: Full UI restored in follow-up if this stub ships. Prefer reading /tmp/ui_final.rs.
pub struct App;
impl App {
    pub fn new(_cc: &eframe::CreationContext<'_>) -> Self { Self }
}
impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _f: &mut eframe::Frame) {
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.label("TP-7 UI restore pending — rebuild after full ui.rs push.");
        });
    }
}
