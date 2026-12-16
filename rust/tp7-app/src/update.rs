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

pub fn open_url(u: &str) {
    if !(u.starts_with("https://") || u.starts_with("http://")) {
        return;
    }
    #[cfg(windows)]
    let _ = std::process::Command::new("cmd")
        .args(["/C", "start", "", u])
        .spawn();
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(u).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let _ = std::process::Command::new("xdg-open").arg(u).spawn();
}

/// Download the asset into the temp folder and open it (user confirms install/replace).
pub fn download_and_open(f: &Found) -> Result<PathBuf, String> {
    let name = f
        .asset_name
        .clone()
        .unwrap_or_else(|| {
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

    // Make executable on Unix
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = std::fs::metadata(&path).map_err(|e| e.to_string())?.permissions();
        perms.set_mode(0o755);
        let _ = std::fs::set_permissions(&path, perms);
    }

    open_path(&path);
    Ok(path)
}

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
        // Open containing folder so the user can replace the binary
        if let Some(parent) = p.parent() {
            let _ = std::process::Command::new("xdg-open").arg(parent).spawn();
        }
        let _ = std::process::Command::new("xdg-open").arg(p).spawn();
    }
}
