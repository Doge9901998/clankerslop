//! Settings and library, saved as JSON in the user's config folder.
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Clone)]
pub struct TrackS {
    pub title: String,
    pub src: String,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Settings {
    pub tracks: Vec<TrackS>,
    pub last_src: String,
    pub last_t: f64,
    pub lm: String,
    pub wm: String,
    pub reel: String,
    pub tape_stop: bool,
    pub black: bool,
    pub dark: bool,
    pub volume: f32,
    pub auto_update: bool,
    /// tag of the last update we already auto-downloaded (skip repeat)
    pub last_offered_update: String,
    pub lyric: bool,
    pub np_key: String,
    pub cues: HashMap<String, Vec<f64>>,
}
impl Default for Settings {
    fn default() -> Self {
        Settings {
            tracks: vec![],
            last_src: String::new(),
            last_t: 0.0,
            lm: "off".into(),
            wm: "seek".into(),
            reel: "both".into(),
            tape_stop: false,
            black: true,
            dark: false,
            volume: 0.8,
            auto_update: true,
            last_offered_update: String::new(),
            lyric: true,
            np_key: String::new(),
            cues: HashMap::new(),
        }
    }
}

pub fn dir() -> PathBuf {
    if let Some(d) = crate::platform::data_dir() {
        return d;
    }
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from))
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(|| PathBuf::from("."));
    let d = base.join("tp7");
    let _ = std::fs::create_dir_all(&d);
    d
}
pub fn load() -> Settings {
    std::fs::read_to_string(dir().join("settings.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}
pub fn save(s: &Settings) {
    if let Ok(j) = serde_json::to_string_pretty(s) {
        let tmp = dir().join("settings.json.tmp");
        if std::fs::write(&tmp, j).is_ok() {
            let _ = std::fs::rename(tmp, dir().join("settings.json"));
        }
    }
}
