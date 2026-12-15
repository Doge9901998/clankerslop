//! Lyric Link – send now-playing status to a home server (std only).

use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

pub const DEFAULT_NP_HOST: &str = "https://dogelyric.dogetuff.dev";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LyricState {
    None,
    Playing,
    Paused,
}

impl LyricState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Playing => "playing",
            Self::Paused => "paused",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LyricLink {
    pub enabled: bool,
    pub host: String,
    pub key: String,
    #[serde(skip)]
    last_sent: Option<(String, LyricState, Instant)>,
    #[serde(skip)]
    pub need_key: bool,
}

impl Default for LyricLink {
    fn default() -> Self {
        Self {
            enabled: true,
            host: DEFAULT_NP_HOST.to_string(),
            key: String::new(),
            last_sent: None,
            need_key: false,
        }
    }
}

impl LyricLink {
    pub fn toggle(&mut self) {
        self.enabled = !self.enabled;
        if !self.enabled {
            let _ = self.send_raw("", LyricState::None, 0.0, 1.0);
        }
    }

    pub fn set_key(&mut self, key: String) {
        self.key = key.trim().to_string();
        self.need_key = false;
        self.last_sent = None;
    }

    pub fn clear_key(&mut self) {
        self.key.clear();
        self.need_key = false;
    }

    pub fn tick(&mut self, title: &str, state: LyricState, pos: f64, rate: f64) {
        if !self.enabled || self.host.is_empty() {
            return;
        }
        if self.key.is_empty() {
            if state == LyricState::Playing {
                self.need_key = true;
            }
            return;
        }
        let name = strip_extension(title);
        if let Some((ref last_title, last_st, t)) = self.last_sent {
            if last_title == &name
                && last_st == state
                && t.elapsed() < Duration::from_millis(800)
            {
                return;
            }
        }
        if self.send_raw(&name, state, pos, rate) {
            self.last_sent = Some((name, state, Instant::now()));
        }
    }

    fn send_raw(&self, title: &str, state: LyricState, pos: f64, rate: f64) -> bool {
        let host = self
            .host
            .trim_start_matches("https://")
            .trim_start_matches("http://")
            .trim_end_matches('/');
        let (host, port) = if let Some((h, p)) = host.split_once(':') {
            (h, p.parse().unwrap_or(80))
        } else {
            (host, 80)
        };
        let path = format!(
            "/np?key={}&title={}&artist=&state={}&pos={:.2}&rate={}",
            urlencode(&self.key),
            urlencode(title),
            state.as_str(),
            pos.max(0.0),
            rate
        );
        let req = format!(
            "GET {path} HTTP/1.0\r\nHost: {host}\r\nConnection: close\r\n\r\n"
        );
        let addr = format!("{host}:{port}");
        let Ok(mut stream) = TcpStream::connect_timeout(
            &match addr.parse() {
                Ok(a) => a,
                Err(_) => return false,
            },
            Duration::from_millis(800),
        ) else {
            return false;
        };
        let _ = stream.set_write_timeout(Some(Duration::from_millis(800)));
        let _ = stream.set_read_timeout(Some(Duration::from_millis(800)));
        if stream.write_all(req.as_bytes()).is_err() {
            return false;
        }
        let mut buf = [0u8; 128];
        let _ = stream.read(&mut buf);
        true
    }
}

fn strip_extension(s: &str) -> String {
    if let Some((name, ext)) = s.rsplit_once('.') {
        if ext.len() <= 5 && ext.chars().all(|c| c.is_ascii_alphanumeric()) {
            return name.replace('_', " ").trim().to_string();
        }
    }
    s.replace('_', " ").trim().to_string()
}

fn urlencode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.as_bytes() {
        match *b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*b as char)
            }
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}
