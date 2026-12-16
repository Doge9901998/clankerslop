//! Load system fonts so CJK / emoji / non-Latin titles render.
egui uses a small default set that drops most Unicode glyphs.
use eframe::egui;

pub fn install(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let mut loaded = Vec::new();

    for path in candidate_fonts() {
        if let Ok(bytes) = std::fs::read(&path) {
            if bytes.len() < 1024 {
                continue;
            }
            let name = format!("sys{}", loaded.len());
            fonts.font_data.insert(
                name.clone(),
                egui::FontData::from_owned(bytes).into(),
            );
            loaded.push(name);
            // A couple of faces is enough — avoid loading every TTF on the device.
            if loaded.len() >= 3 {
                break;
            }
        }
    }

    if loaded.is_empty() {
        log::warn!("unicode fonts: no system fonts found; sticking to egui default");
        return;
    }

    // Prefer system fonts first so missing glyphs fall through to egui built-ins.
    for family in [
        egui::FontFamily::Proportional,
        egui::FontFamily::Monospace,
    ] {
        if let Some(list) = fonts.families.get_mut(&family) {
            for name in loaded.iter().rev() {
                list.insert(0, name.clone());
            }
        }
    }

    ctx.set_fonts(fonts);
    log::info!("unicode fonts: loaded {}", loaded.join(", "));
}

fn candidate_fonts() -> Vec<String> {
    let mut v = Vec::new();

    // Android
    for p in [
        "/system/fonts/NotoSansCJK-Regular.ttc",
        "/system/fonts/NotoSansSC-Regular.otf",
        "/system/fonts/NotoSansJP-Regular.otf",
        "/system/fonts/NotoSansKR-Regular.otf",
        "/system/fonts/NotoColorEmoji.ttf",
        "/system/fonts/Roboto-Regular.ttf",
        "/system/fonts/DroidSansFallback.ttf",
        "/system/fonts/NotoSans-Regular.ttf",
    ] {
        v.push(p.into());
    }

    // Linux desktop
    for p in [
        "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/TTF/DejaVuSans.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
    ] {
        v.push(p.into());
    }

    // macOS
    for p in [
        "/System/Library/Fonts/PingFang.ttc",
        "/System/Library/Fonts/Hiragino Sans GB.ttc",
        "/System/Library/Fonts/AppleSDGothicNeo.ttc",
        "/Library/Fonts/Arial Unicode.ttf",
        "/System/Library/Fonts/Supplemental/Arial Unicode.ttf",
        "/System/Library/Fonts/Helvetica.ttc",
    ] {
        v.push(p.into());
    }

    // Windows
    for p in [
        r"C:\Windows\Fonts\msyh.ttc",       // Microsoft YaHei
        r"C:\Windows\Fonts\msyh.ttf",
        r"C:\Windows\Fonts\malgun.ttf",     // Korean
        r"C:\Windows\Fonts\meiryo.ttc",     // Japanese
        r"C:\Windows\Fonts\seguiemj.ttf",   // emoji
        r"C:\Windows\Fonts\arial.ttf",
        r"C:\Windows\Fonts\segoeui.ttf",
    ] {
        v.push(p.into());
    }

    // Optional override
    if let Ok(extra) = std::env::var("TP7_FONT") {
        v.insert(0, extra);
    }

    v
}
