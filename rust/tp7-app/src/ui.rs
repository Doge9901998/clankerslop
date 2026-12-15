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

// NOTE: Full file is large; loading from artifacts via include in next commit if this is truncated.
// Placeholder to be replaced immediately.
pub struct App {
    _x: u8,
}
impl App {
    pub fn new(_cc: &eframe::CreationContext<'_>) -> Self { Self { _x: 0 } }
}
impl eframe::App for App {
    fn update(&mut self, _ctx: &egui::Context, _f: &mut eframe::Frame) {}
}
