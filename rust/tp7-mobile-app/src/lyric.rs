//! Lyric link: now-playing updates to the lyric server (same protocol as PC / web).
//! GET https://dogelyric.dogetuff.dev/np?key&title&artist&state&pos&rate
use std::sync::mpsc::{channel, Receiver, Sender};

pub const NP_HOST: &str = "https://dogelyric.dogetuff.dev";

pub struct Send {
    pub key: String,
    pub title: String,
    pub playing: bool,
    pub pos: f64,
    pub rate: f64,
}

pub enum Event {
    BadKey,
    Ok,
    Err(String),
}

pub struct Link {
    tx: Sender<Send>,
    pub events: Receiver<Event>,
}

pub fn clean_title(t: &str) -> String {
    let mut s = t.trim().to_string();
    if let Some(i) = s.rfind('.') {
        let ext = &s[i + 1..];
        if (2..=5).contains(&ext.len()) && ext.chars().all(|c| c.is_ascii_alphanumeric()) {
            s.truncate(i);
        }
    }
    s.replace('_', " ").trim().to_string()
}

pub fn spawn(host: &'static str) -> Link {
    let (tx, rx) = channel::<Send>();
    let (etx, erx) = channel::<Event>();
    std::thread::spawn(move || {
        let agent = ureq::AgentBuilder::new()
            .timeout(std::time::Duration::from_secs(8))
            .build();
        while let Ok(mut m) = rx.recv() {
            while let Ok(n) = rx.try_recv() {
                m = n;
            }
            if m.key.trim().is_empty() {
                continue;
            }
            let state = if m.playing { "playing" } else { "paused" };
            let url = format!("{host}/np");
            let r = agent
                .get(&url)
                .query("key", m.key.trim())
                .query("title", &m.title)
                .query("artist", "")
                .query("state", state)
                .query("pos", &format!("{:.2}", m.pos.max(0.0)))
                .query("rate", &format!("{}", m.rate))
                .call();
            match r {
                Ok(resp) => {
                    let code = resp.status();
                    if code == 403 {
                        let _ = etx.send(Event::BadKey);
                        log::warn!("lyric: 403 bad key");
                    } else {
                        let _ = etx.send(Event::Ok);
                        log::info!("lyric: ok status={code} title={:?}", m.title);
                    }
                }
                Err(ureq::Error::Status(403, _)) => {
                    let _ = etx.send(Event::BadKey);
                    log::warn!("lyric: 403 bad key");
                }
                Err(e) => {
                    let msg = e.to_string();
                    log::warn!("lyric: request failed: {msg}");
                    let _ = etx.send(Event::Err(msg));
                }
            }
        }
    });
    Link {
        tx,
        events: erx,
    }
}

impl Link {
    pub fn send(&self, m: Send) {
        let _ = self.tx.send(m);
    }
}
