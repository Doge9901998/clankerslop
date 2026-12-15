use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TrackId(pub String);

impl TrackId {
    pub fn new() -> Self {
        use std::time::{SystemTime, UNIX_EPOCH};
        let t = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        Self(format!("{t:x}"))
    }
}

impl Default for TrackId {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Track {
    pub id: TrackId,
    pub title: String,
    pub path: Option<PathBuf>,
    pub url: Option<String>,
    pub duration: Option<f64>,
}

impl Track {
    pub fn from_path(path: PathBuf) -> Self {
        let title = path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Untitled".into());
        let title = title
            .rsplit_once('.')
            .filter(|(_, e)| e.len() <= 5)
            .map(|(n, _)| n.to_string())
            .unwrap_or(title);
        Self {
            id: TrackId::new(),
            title,
            path: Some(path),
            url: None,
            duration: None,
        }
    }

    pub fn from_url(url: String) -> Self {
        let title = url.rsplit('/').next().unwrap_or(&url).to_string();
        let title = title
            .rsplit_once('.')
            .filter(|(_, e)| e.len() <= 5)
            .map(|(n, _)| n.to_string())
            .unwrap_or(title);
        Self {
            id: TrackId::new(),
            title,
            path: None,
            url: Some(url),
            duration: None,
        }
    }
}

#[derive(Debug, Default)]
pub struct Playlist {
    pub tracks: Vec<Track>,
    pub history: Vec<usize>,
    pub shuffle_bag: Vec<usize>,
}

impl Playlist {
    pub fn len(&self) -> usize {
        self.tracks.len()
    }
    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty()
    }
    pub fn add(&mut self, track: Track) {
        self.tracks.push(track);
        self.shuffle_bag.clear();
    }
    pub fn remove(&mut self, index: usize) {
        if index < self.tracks.len() {
            self.tracks.remove(index);
            self.history.retain(|&i| i != index);
            for i in &mut self.history {
                if *i > index {
                    *i -= 1;
                }
            }
            self.shuffle_bag.clear();
        }
    }
    pub fn clear(&mut self) {
        self.tracks.clear();
        self.history.clear();
        self.shuffle_bag.clear();
    }
}
