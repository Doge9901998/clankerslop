//! Audio output via cpal (default). Never starts more than one stream.
//! Prefer **stereo** (2-ch) so L/R from the decoder are not collapsed to mono.
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tp7_core::Engine;

pub struct Out {
    pub rate: u32,
    pub channels: usize,
    #[cfg(feature = "audio")]
    dev: Option<cpal::Device>,
    #[cfg(feature = "audio")]
    cfg: Option<cpal::SupportedStreamConfig>,
    #[cfg(feature = "audio")]
    stream: Option<cpal::Stream>,
    /// set by the stream's error callback (e.g. headphones unplugged on a phone)
    dead: Arc<AtomicBool>,
    active: bool,
    started: bool,
}

#[cfg(feature = "audio")]
pub fn open() -> Out {
    use cpal::traits::{DeviceTrait, HostTrait};
    let host = cpal::default_host();
    if let Some(dev) = host.default_output_device() {
        if let Ok(cfg) = dev.default_output_config() {
            // Prefer stereo even if the default is mono-ish reporting.
            let channels = cfg.channels().max(2) as usize;
            return Out {
                rate: cfg.sample_rate().0,
                channels,
                dev: Some(dev),
                cfg: Some(cfg),
                stream: None,
                dead: Default::default(),
                active: true,
                started: false,
            };
        }
    }
    Out {
        rate: 48000,
        channels: 2,
        dev: None,
        cfg: None,
        stream: None,
        dead: Default::default(),
        active: true,
        started: false,
    }
}
#[cfg(not(feature = "audio"))]
pub fn open() -> Out {
    Out {
        rate: 48000,
        channels: 2,
        dead: Default::default(),
        active: true,
        started: false,
    }
}

impl Out {
    /// Stop the device callback while nothing is playing (saves battery), or start it again.
    pub fn set_active(&mut self, on: bool) {
        if on == self.active {
            return;
        }
        self.active = on;
        #[cfg(feature = "audio")]
        if let Some(s) = &self.stream {
            use cpal::traits::StreamTrait;
            if on {
                let _ = s.play();
            } else {
                let _ = s.pause();
            }
        }
    }

    /// Reopen the device if the stream died.
    pub fn revive(&mut self, eng: &Arc<Mutex<Engine>>) {
        if !self.dead.swap(false, Ordering::Relaxed) {
            return;
        }
        #[cfg(feature = "audio")]
        {
            let rate = self.rate;
            let mut fresh = open();
            // the engine was built for `rate`; keep asking for it
            if let Some(c) = &fresh.cfg {
                if c.sample_rate().0 != rate {
                    fresh.cfg = fresh.dev.as_ref().and_then(|d| {
                        use cpal::traits::DeviceTrait;
                        d.supported_output_configs().ok()?.find_map(|r| {
                            (r.min_sample_rate().0..=r.max_sample_rate().0).contains(&rate).then(|| r.with_sample_rate(cpal::SampleRate(rate)))
                        })
                    });
                }
            }
            if fresh.cfg.is_some() && fresh.start(eng.clone()).is_ok() {
                *self = fresh;
            }
        }
    }

    pub fn start(&mut self, eng: Arc<Mutex<Engine>>) -> Result<(), String> {
        // Prevent double-play: second start is a no-op.
        if self.started {
            return Ok(());
        }
        self.started = true;

        #[cfg(feature = "audio")]
        if let (Some(dev), Some(cfg)) = (&self.dev, &self.cfg) {
            use cpal::traits::{DeviceTrait, StreamTrait};
            use cpal::SampleFormat as F;
            // Force stereo stream when the device allows it.
            let mut conf: cpal::StreamConfig = cfg.config();
            if conf.channels < 2 {
                conf.channels = 2;
            }
            let ch = conf.channels as usize;
            self.channels = ch;
            self.rate = conf.sample_rate.0;
            let dead = self.dead.clone();
            let err = move |e| {
                log_err(&e);
                dead.store(true, Ordering::Relaxed);
            };
            macro_rules! build {
                ($t:ty, $conv:expr) => {{
                    let eng = eng.clone();
                    let mut tmp: Vec<f32> = Vec::new();
                    let err = err.clone();
                    dev.build_output_stream(
                        &conf,
                        move |out: &mut [$t], _| {
                            tmp.resize(out.len(), 0.0);
                            // The UI only holds this for microseconds. (try_lock here dropped whole
                            // buffers, which was audible as crackle.)
                            eng.lock().unwrap_or_else(|p| p.into_inner()).render(&mut tmp, ch);
                            for (o, s) in out.iter_mut().zip(tmp.iter()) {
                                *o = $conv(*s);
                            }
                        },
                        err,
                        None,
                    )
                }};
            }
            let stream = match cfg.sample_format() {
                F::F32 => build!(f32, |s: f32| s),
                F::I16 => build!(i16, |s: f32| (s.clamp(-1.0, 1.0) * 32767.0) as i16),
                F::I32 => build!(i32, |s: f32| (s.clamp(-1.0, 1.0) * 2147483647.0) as i32),
                F::U16 => build!(u16, |s: f32| ((s.clamp(-1.0, 1.0) * 0.5 + 0.5) * 65535.0) as u16),
                f => return Err(format!("unsupported sample format {f:?}")),
            }
            .map_err(|e| e.to_string())?;
            stream.play().map_err(|e| e.to_string())?;
            self.stream = Some(stream);
            eprintln!("tp7 audio: {} Hz × {} ch", self.rate, self.channels);
            return Ok(());
        }

        // Fallback silent clock only when there is no real device.
        let rate = self.rate;
        let ch = self.channels.max(2);
        self.channels = ch;
        std::thread::spawn(move || {
            let n = (rate / 100) as usize;
            let mut buf = vec![0f32; n * ch];
            loop {
                if let Ok(mut e) = eng.lock() {
                    e.render(&mut buf, ch);
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        });
        Ok(())
    }
}

#[cfg(feature = "audio")]
fn log_err(e: &cpal::StreamError) {
    eprintln!("audio error: {e}");
}
