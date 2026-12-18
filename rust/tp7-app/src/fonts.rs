//! Load system fonts so CJK / emoji / non-Latin titles render.
use eframe::egui;
use std::sync::Arc;

const MAX: usize = 8;

pub fn install(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let mut loaded = Vec::new();

    for path in candidate_fonts() {
        // Mapped, not read: CJK fonts are tens of MB and only the glyphs in use get paged in.
        let mapped = std::fs::File::open(&path).ok().and_then(|f| unsafe { memmap2::Mmap::map(&f).ok() });
        if let Some(bytes) = mapped {
            if bytes.len() < 1024 {
                continue;
            }
            let name = format!("sys{}", loaded.len());
            fonts
                .font_data
                .insert(name.clone(), Arc::new(egui::FontData::from_static(Box::leak(Box::new(bytes)))));
            loaded.push(name);
            if loaded.len() >= MAX {
                break;
            }
        }
    }

    if loaded.is_empty() {
        eprintln!("tp7: no system unicode fonts found");
        return;
    }

    for family in [
        egui::FontFamily::Proportional,
        egui::FontFamily::Monospace,
    ] {
        if let Some(list) = fonts.families.get_mut(&family) {
            // after egui's own fonts: the interface keeps one look everywhere, and the system
            // fonts only fill in what those lack (CJK, symbols, other scripts)
            list.extend(loaded.iter().cloned());
        }
    }

    ctx.set_fonts(fonts);
    eprintln!("tp7: unicode fonts loaded ({})", loaded.len());
}

fn candidate_fonts() -> Vec<String> {
    let mut v = Vec::new();
    // Android keeps its fallback fonts in one folder; pick the regular-weight ones by script
    if let Ok(rd) = std::fs::read_dir("/system/fonts") {
        let mut found: Vec<(usize, String)> = Vec::new();
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            let rank = [
                "NotoSansSymbols-Regular", "NotoSansSymbols2-Regular", "Roboto-Regular", "NotoSansCJK-Regular", "NotoSansJP-Regular", "NotoSansKR-Regular",
                "NotoSansSC-Regular", "NotoSansTC-Regular", "NotoSansArabic-Regular", "NotoSansHebrew-Regular", "NotoSansThai-Regular",
                "NotoSansDevanagari-Regular", "DroidSansFallback", "SamsungSans", "NotoSansMath-Regular", "NotoSansArmenian-Regular",
            ]
            .iter()
            .position(|k| n.starts_with(k));
            if let Some(r) = rank {
                found.push((r, e.path().to_string_lossy().to_string()));
            }
        }
        found.sort();
        v.extend(found.into_iter().map(|f| f.1));
    }
    for p in [
        "/system/fonts/Roboto-Regular.ttf",
        "/system/fonts/NotoSansCJK-Regular.ttc",
        "/system/fonts/DroidSansFallback.ttf",
        "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/TTF/DejaVuSans.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
        "/System/Library/Fonts/PingFang.ttc",
        "/System/Library/Fonts/Hiragino Sans GB.ttc",
        "/Library/Fonts/Arial Unicode.ttf",
        "/System/Library/Fonts/Supplemental/Arial Unicode.ttf",
        r"C:\Windows\Fonts\msyh.ttc",
        r"C:\Windows\Fonts\msyh.ttf",
        r"C:\Windows\Fonts\malgun.ttf",
        r"C:\Windows\Fonts\meiryo.ttc",
        r"C:\Windows\Fonts\seguiemj.ttf",
        r"C:\Windows\Fonts\arial.ttf",
        r"C:\Windows\Fonts\segoeui.ttf",
    ] {
        v.push(p.into());
    }
    if let Ok(extra) = std::env::var("TP7_FONT") {
        v.insert(0, extra);
    }
    v
}
