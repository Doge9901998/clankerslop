//! Update check against GitHub Releases (`rs-N` tags).
//! Built with `TP7_TAG` + `TP7_BUILT` env vars so release binaries can detect newer builds.
use serde::Deserialize;
use std::path::PathBuf;

pub const REPO: &str = "Doge9901998/clankerslop";
pub const TAG: Option<&str> = option_env!("TP7_TAG");
pub const BUILT: Option<&str> = option_env!("TP7_BUILT");

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
}
#[derive(Deserialize)]
struct Rel {
    tag_name: String,
    html_url: String,
    draft: bool,
    published_at: Option<String>,
    assets: Vec<Asset>,
}

#[derive(Clone, Debug)]
pub struct Found {
    pub tag: String,
    /// Direct asset URL when possible, else the release page.
    pub url: String,
    pub asset_name: Option<String>,
}

/// Dev builds (no version stamp) never check.
pub fn enabled() -> bool {
    TAG.is_some() && BUILT.is_some()
}

pub fn current_tag() -> Option<&'static str> {
    TAG
}

pub fn check() -> Result<Option<Found>, String> {
    let (tag, built) = (TAG.ok_or("no version")?, BUILT.ok_or("no version")?);
    let list: Vec<Rel> = ureq::get(&format!("https://api.github.com/repos/{REPO}/releases?per_page=30"))
        .set("Accept", "application/vnd.github+json")
        .set("User-Agent", "tp7-rs")
        .timeout(std::time::Duration::from_secs(15))
        .call()
        .map_err(|e| e.to_string())?
        .into_json()
        .map_err(|e| e.to_string())?;

    let mut rels: Vec<&Rel> = list
        .iter()
        .filter(|r| !r.draft && r.tag_name.starts_with("rs-") && r.published_at.is_some())
        .collect();
    // ISO-8601 UTC strings compare correctly as text
    rels.sort_by(|a, b| b.published_at.cmp(&a.published_at));

    let Some(r) = rels.first() else {
        return Ok(None);
    };
    if r.tag_name == tag {
        return Ok(None);
    }
    if r.published_at.as_deref().unwrap_or("") <= built {
        return Ok(None);
    }

    let (url, name) = pick_asset(r);
    Ok(Some(Found {
        tag: r.tag_name.clone(),
        url,
        asset_name: name,
    }))
}

fn pick_asset(r: &Rel) -> (String, Option<String>) {
    if cfg!(target_os = "android") {
        return match r.assets.iter().find(|a| a.name.ends_with(".apk")) {
            Some(a) => (a.browser_download_url.clone(), Some(a.name.clone())),
            None => (r.html_url.clone(), None),
        };
    }
    #[cfg(windows)]
    let prefer: &[&str] = &[
        "tp7-rs-windows.exe",
        "tp7-windows.exe",
        "tp7.exe",
        "tp7-setup.exe",
    ];
    #[cfg(not(windows))]
    let prefer: &[&str] = &["tp7-rs-linux", "tp7-linux", "tp7", "tp7.AppImage"];

    for want in prefer {
        if let Some(a) = r.assets.iter().find(|a| a.name == *want) {
            return (a.browser_download_url.clone(), Some(a.name.clone()));
        }
    }
    // Fallback: any asset whose name contains platform keyword
    #[cfg(windows)]
    let key = "windows";
    #[cfg(not(windows))]
    let key = "linux";
    if let Some(a) = r.assets.iter().find(|a| a.name.to_ascii_lowercase().contains(key)) {
        return (a.browser_download_url.clone(), Some(a.name.clone()));
    }
    (r.html_url.clone(), None)
}

/// Download the update and apply it:
/// - **PC:** replace the running binary, delete the old one, launch the new build, exit.
/// - **Android:** save the APK (Capacitor UpdaterPlugin installs + closes the app).
pub fn download_and_open(f: &Found) -> Result<PathBuf, String> {
    if f.asset_name.is_none() && f.url.contains("/releases/tag/") {
        return Err(
            "No downloadable asset on the release — only the release page was found.".into(),
        );
    }
    let path = download_to_temp(f)?;
    apply_update(&path)?;
    Ok(path)
}

fn download_to_temp(f: &Found) -> Result<PathBuf, String> {
    let name = f.asset_name.clone().unwrap_or_else(|| {
        f.url
            .rsplit('/')
            .next()
            .unwrap_or("tp7-update")
            .split('?')
            .next()
            .unwrap_or("tp7-update")
            .to_string()
    });
    let dir = std::env::temp_dir().join("tp7-update");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join(&name);

    let resp = ureq::get(&f.url)
        .set("User-Agent", "tp7-rs")
        .timeout(std::time::Duration::from_secs(300))
        .call()
        .map_err(|e| e.to_string())?;
    let mut reader = resp.into_reader();
    let mut file = std::fs::File::create(&path).map_err(|e| e.to_string())?;
    std::io::copy(&mut reader, &mut file).map_err(|e| e.to_string())?;
    drop(file);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = std::fs::metadata(&path)
            .map_err(|e| e.to_string())?
            .permissions();
        perms.set_mode(0o755);
        let _ = std::fs::set_permissions(&path, perms);
    }

    Ok(path)
}

fn apply_update(new_path: &std::path::Path) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        open_path(new_path);
        return Ok(());
    }
    #[cfg(windows)]
    {
        return apply_windows(new_path);
    }
    #[cfg(all(unix, not(target_os = "android")))]
    {
        return apply_unix(new_path);
    }
    #[cfg(not(any(windows, unix)))]
    {
        open_path(new_path);
        Ok(())
    }
}

#[cfg(windows)]
fn apply_windows(new_path: &std::path::Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const DETACHED_PROCESS: u32 = 0x0000_0008;

    let current = std::env::current_exe().map_err(|e| e.to_string())?;
    let current = std::fs::canonicalize(&current).unwrap_or(current);
    let pid = std::process::id();
    let target = current.to_string_lossy().replace('/', "\\");
    let new_s = new_path.to_string_lossy().replace('/', "\\");
    let old_s = format!("{target}.old");

    // Prefer in-process swap: rename running image → copy new → start → exit → delete .old
    let swapped = (|| -> Result<(), String> {
        let old = std::path::PathBuf::from(&old_s);
        let _ = std::fs::remove_file(&old);
        std::fs::rename(&current, &old).map_err(|e| e.to_string())?;
        if let Err(e) = std::fs::copy(new_path, &current) {
            let _ = std::fs::rename(&old, &current);
            return Err(e.to_string());
        }
        let _ = std::fs::remove_file(new_path);
        std::process::Command::new(&current)
            .creation_flags(DETACHED_PROCESS)
            .spawn()
            .map_err(|e| e.to_string())?;
        let _ = std::process::Command::new("cmd")
            .args([
                "/C",
                &format!("ping 127.0.0.1 -n 3 >nul & del /F /Q \"{old_s}\""),
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
        Ok(())
    })();

    if let Err(e) = swapped {
        // Fallback: batch waits for this process to exit, then replaces and starts.
        let bat = std::env::temp_dir().join(format!("tp7-apply-{pid}.bat"));
        let bat_body = format!(
            r#"@echo off
setlocal
set "PID={pid}"
set "TARGET={target}"
set "NEW={new_s}"
set "OLD={old_s}"
:wait
tasklist /FI "PID eq %PID%" 2>NUL | find "%PID%" >NUL
if not errorlevel 1 (
  timeout /t 1 /nobreak >NUL
  goto wait
)
if exist "%OLD%" del /F /Q "%OLD%" >NUL 2>&1
if exist "%TARGET%" (
  move /Y "%TARGET%" "%OLD%" >NUL 2>&1
  del /F /Q "%OLD%" >NUL 2>&1
)
move /Y "%NEW%" "%TARGET%" >NUL 2>&1
if not exist "%TARGET%" copy /Y "%NEW%" "%TARGET%" >NUL 2>&1
start "" "%TARGET%"
del /F /Q "%~f0" >NUL 2>&1
"#
        );
        std::fs::write(&bat, bat_body).map_err(|e2| format!("swap failed ({e}); batch: {e2}"))?;
        std::process::Command::new("cmd")
            .args(["/C", "start", "/MIN", "", &bat.to_string_lossy()])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e2| format!("swap failed ({e}); start batch: {e2}"))?;
    }

    std::process::exit(0);
}

#[cfg(all(unix, not(target_os = "android")))]
fn apply_unix(new_path: &std::path::Path) -> Result<(), String> {
    let current = std::env::current_exe().map_err(|e| e.to_string())?;
    let current = std::fs::canonicalize(&current).unwrap_or(current);
    let pid = std::process::id();
    let script = std::env::temp_dir().join(format!("tp7-apply-{pid}.sh"));
    let body = format!(
        "#!/bin/sh\nTARGET={target}\nNEW={new}\nPID={pid}\nwhile kill -0 \"$PID\" 2>/dev/null; do sleep 0.4; done\nmv -f \"$NEW\" \"$TARGET\" 2>/dev/null || cp -f \"$NEW\" \"$TARGET\"\nchmod +x \"$TARGET\"\nrm -f \"$0\"\nexec \"$TARGET\"\n",
        target = format!("'{}'", current.to_string_lossy().replace('\'', r#"'\''"#)),
        new = format!("'{}'", new_path.to_string_lossy().replace('\'', r#"'\''"#)),
        pid = pid,
   
    );
    std::fs::write(&script, body).map_err(|e| e.to_string())?;
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = std::fs::metadata(&script)
            .map_err(|e| e.to_string())?
            .permissions();
        perms.set_mode(0o755);
        let _ = std::fs::set_permissions(&script, perms);
    }
    std::process::Command::new("sh")
        .arg(&script)
        .spawn()
        .map_err(|e| e.to_string())?;
    std::process::exit(0);
}

#[allow(dead_code)]
fn open_path(p: &std::path::Path) {
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("cmd")
            .args(["/C", "start", "", &p.to_string_lossy()])
            .spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(p).spawn();
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = std::process::Command::new("xdg-open").arg(p).spawn();
    }
}
