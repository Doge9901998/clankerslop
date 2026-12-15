//! Update check: looks at the GitHub releases of this project. Rust builds are published as `rs-N` releases.
use serde::Deserialize;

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
    pub url: String,
}

/// Only dev builds have no version stamp: they never check.
pub fn enabled() -> bool {
    TAG.is_some() && BUILT.is_some()
}

pub fn check() -> Result<Option<Found>, String> {
    let (tag, built) = (TAG.ok_or("no version")?, BUILT.ok_or("no version")?);
    let list: Vec<Rel> = ureq::get(&format!("https://api.github.com/repos/{REPO}/releases?per_page=20"))
        .set("Accept", "application/vnd.github+json")
        .set("User-Agent", "tp7-rs")
        .timeout(std::time::Duration::from_secs(15))
        .call()
        .map_err(|e| e.to_string())?
        .into_json()
        .map_err(|e| e.to_string())?;
    let want = if cfg!(windows) { "windows" } else { "linux" };
    let mut rels: Vec<&Rel> = list.iter().filter(|r| !r.draft && r.tag_name.starts_with("rs-") && r.published_at.is_some()).collect();
    rels.sort_by(|a, b| b.published_at.cmp(&a.published_at));
    // ISO-8601 UTC strings compare correctly as text
    Ok(rels.first().filter(|r| r.tag_name != tag && r.published_at.as_deref().unwrap_or("") > built).map(|r| Found {
        tag: r.tag_name.clone(),
        url: r.assets.iter().find(|a| a.name.contains(want)).map(|a| a.browser_download_url.clone()).unwrap_or_else(|| r.html_url.clone()),
    }))
}

pub fn open_url(u: &str) {
    if !u.starts_with("https://") {
        return;
    }
    #[cfg(windows)]
    let _ = std::process::Command::new("cmd").args(["/C", "start", "", u]).spawn();
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(u).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let _ = std::process::Command::new("xdg-open").arg(u).spawn();
}
