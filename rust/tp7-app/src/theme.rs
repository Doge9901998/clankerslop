use eframe::egui;

pub fn apply_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    ctx.set_fonts(fonts);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.button_padding = egui::vec2(12.0, 6.0);
    ctx.set_style(style);
}

/// Body colours for black edition (matches screenshot).
pub mod black {
    use egui::Color32;
    pub const BODY_TOP: Color32 = Color32::from_rgb(52, 52, 52);
    pub const BODY_MID: Color32 = Color32::from_rgb(32, 32, 32);
    pub const BODY_BOT: Color32 = Color32::from_rgb(14, 14, 14);
    pub const WHEEL: Color32 = Color32::from_rgb(28, 28, 28);
    pub const HUB: Color32 = Color32::from_rgb(8, 8, 8);
    pub const KEY: Color32 = Color32::from_rgb(30, 30, 30);
    pub const KEY_HI: Color32 = Color32::from_rgb(48, 48, 48);
    pub const OLED_BG: Color32 = Color32::from_rgb(8, 8, 8);
    pub const OLED_FG: Color32 = Color32::from_rgb(230, 230, 230);
    pub const LABEL: Color32 = Color32::from_rgb(200, 200, 200);
    pub const RING: Color32 = Color32::from_rgb(0, 0, 0);
    pub const REC: Color32 = Color32::from_rgb(255, 79, 18);
    pub const ORANGE: Color32 = Color32::from_rgb(255, 79, 18);
}

pub mod aluminum {
    use egui::Color32;
    pub const BODY_TOP: Color32 = Color32::from_rgb(228, 228, 228);
    pub const BODY_MID: Color32 = Color32::from_rgb(210, 210, 210);
    pub const BODY_BOT: Color32 = Color32::from_rgb(167, 167, 167);
    pub const WHEEL: Color32 = Color32::from_rgb(210, 210, 210);
    pub const HUB: Color32 = Color32::from_rgb(140, 140, 142);
    pub const KEY: Color32 = Color32::from_rgb(200, 200, 202);
    pub const KEY_HI: Color32 = Color32::from_rgb(230, 230, 230);
    pub const OLED_BG: Color32 = Color32::from_rgb(8, 8, 8);
    pub const OLED_FG: Color32 = Color32::from_rgb(230, 230, 230);
    pub const LABEL: Color32 = Color32::from_rgb(60, 60, 60);
    pub const RING: Color32 = Color32::from_rgb(155, 156, 158);
    pub const REC: Color32 = Color32::from_rgb(255, 90, 31);
    pub const ORANGE: Color32 = Color32::from_rgb(255, 90, 31);
}
