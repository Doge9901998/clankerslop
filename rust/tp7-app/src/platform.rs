//! What differs between a PC and a phone: file picking, text entry, links and permissions.
//! On Android these call into `android/java/.../MainActivity.java`, which answers by dropping a
//! small text file into `<files>/inbox` (no native callbacks needed).
use eframe::egui;
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::sync::OnceLock;

pub const ANDROID: bool = cfg!(target_os = "android");

#[derive(Debug, PartialEq)]
pub enum Reply {
    Files(Vec<PathBuf>),
    Url(String),
    Key(String),
    Error(String),
    /// notification buttons, headphones unplugged, another app taking audio focus
    Media(String),
}

static DATA: OnceLock<PathBuf> = OnceLock::new();

/// Where settings, recordings and imported files live (phones only; PCs use the config folder).
pub fn data_dir() -> Option<PathBuf> {
    DATA.get().cloned()
}

/// Files copied in by the Android picker.
pub fn library_dir() -> Option<PathBuf> {
    data_dir().map(|d| d.join("library"))
}

pub fn parse_reply(s: &str) -> Option<Reply> {
    let (kind, rest) = s.split_once('\n')?;
    Some(match kind {
        "files" => Reply::Files(rest.lines().filter(|l| !l.is_empty()).map(PathBuf::from).collect()),
        "url" => Reply::Url(rest.trim().to_string()),
        "key" => Reply::Key(rest.trim().to_string()),
        "error" => Reply::Error(rest.trim().to_string()),
        "media" => Reply::Media(rest.trim().to_string()),
        _ => return None,
    })
}

pub fn poll() -> Vec<Reply> {
    let Some(dir) = data_dir().map(|d| d.join("inbox")) else { return vec![] };
    let Ok(rd) = std::fs::read_dir(dir) else { return vec![] };
    let mut paths: Vec<_> = rd.flatten().map(|e| e.path()).filter(|p| p.extension().map_or(false, |e| e == "msg")).collect();
    paths.sort();
    paths
        .into_iter()
        .filter_map(|p| {
            let s = std::fs::read_to_string(&p).ok();
            let _ = std::fs::remove_file(&p);
            parse_reply(&s?)
        })
        .collect()
}

#[cfg(not(target_os = "android"))]
mod imp {
    use super::*;
    pub fn pick_files(tx: Sender<Vec<PathBuf>>, ctx: egui::Context) {
        std::thread::spawn(move || {
            if let Some(f) = rfd::FileDialog::new()
                .add_filter("audio", &["mp3", "wav", "flac", "ogg", "opus", "m4a", "aac", "mp4", "mka", "webm", "oga"])
                .add_filter("all files", &["*"])
                .pick_files()
            {
                let _ = tx.send(f);
                ctx.request_repaint();
            }
        });
    }
    pub fn prompt(_kind: &str, _title: &str, _current: &str) {}
    pub fn mic_allowed() -> bool {
        true
    }
    pub fn set_playback(_state: &str, _title: &str) {}
    pub fn open_url(u: &str) {
        if !(u.starts_with("https://") || u.starts_with("http://")) {
            return;
        }
        #[cfg(windows)]
        let _ = std::process::Command::new("cmd").args(["/C", "start", "", u]).spawn();
        #[cfg(target_os = "macos")]
        let _ = std::process::Command::new("open").arg(u).spawn();
        #[cfg(all(unix, not(target_os = "macos")))]
        let _ = std::process::Command::new("xdg-open").arg(u).spawn();
    }
    /// PC uses `update::download_and_open` instead.
    pub fn download_and_install(_u: &str) {}
}

#[cfg(target_os = "android")]
mod imp {
    use super::*;
    use jni::objects::{JObject, JValue};
    use jni::JavaVM;

    static JAVA: OnceLock<(usize, usize)> = OnceLock::new();

    /// # Safety
    /// `vm` and `activity` must be the JavaVM and the (global) activity reference of this process.
    pub unsafe fn init(vm: *mut std::ffi::c_void, activity: *mut std::ffi::c_void, data: PathBuf) {
        let _ = JAVA.set((vm as usize, activity as usize));
        let _ = DATA.set(data);
    }

    /// Call a `void name(String...)` or `boolean name()` method on the activity.
    fn call(name: &str, args: &[&str]) -> Option<bool> {
        let (vm, act) = *JAVA.get()?;
        let vm = unsafe { JavaVM::from_raw(vm as *mut jni::sys::JavaVM) }.ok()?;
        let mut env = vm.attach_current_thread().ok()?;
        let act = unsafe { JObject::from_raw(act as jni::sys::jobject) };
        let strings: Vec<_> = args.iter().filter_map(|a| env.new_string(a).ok()).collect();
        let vals: Vec<JValue> = strings.iter().map(|s| JValue::Object(s)).collect();
        let ret = if name == "micAllowed" { "Z" } else { "V" };
        let sig = format!("({}){ret}", "Ljava/lang/String;".repeat(args.len()));
        let r = env.call_method(&act, name, sig, &vals);
        if env.exception_check().unwrap_or(false) {
            let _ = env.exception_describe();
            let _ = env.exception_clear();
        }
        let r = r.ok()?;
        Some(r.z().unwrap_or(true))
    }

    pub fn pick_files(_tx: Sender<Vec<PathBuf>>, _ctx: egui::Context) {
        call("pickFiles", &[]);
    }
    pub fn prompt(kind: &str, title: &str, current: &str) {
        call("prompt", &[kind, title, current]);
    }
    pub fn mic_allowed() -> bool {
        call("micAllowed", &[]).unwrap_or(false)
    }
    pub fn set_playback(state: &str, title: &str) {
        call("setPlayback", &[state, title]);
    }
    pub fn open_url(u: &str) {
        call("openUrl", &[u]);
    }
    /// Download the release APK and open the system package installer.
    pub fn download_and_install(u: &str) {
        call("downloadAndInstall", &[u]);
    }
}

pub use imp::*;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn replies_parse() {
        assert_eq!(parse_reply("files\n/a b.mp3\n/c.wav\n"), Some(Reply::Files(vec!["/a b.mp3".into(), "/c.wav".into()])));
        assert_eq!(parse_reply("url\nhttps://x/y.mp3"), Some(Reply::Url("https://x/y.mp3".into())));
        assert_eq!(parse_reply("key\n"), Some(Reply::Key(String::new())));
        assert_eq!(parse_reply("junk\nx"), None);
    }
}
