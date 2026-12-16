//! Audio output for desktop and Android.
//!
//! Android uses cpal → Oboe → AAudio when available; falls back to a silent
//! render clock so the engine still advances if the device rejects the stream.
use std::sync::Arc;
use tp7_mobile::MobileEngine;

pub struct Out {
    pub rate: u32,
    pub channels: usize,
    /// Holds the live stream / clock thread. cpal::Stream is !Send on some hosts
    /// (ALSA), so we cannot require Send here.
    #[allow(dead_code)]
    keep: Option<Box<dyn std::any::Any>>,
}

pub fn open() -> Out {
    #[cfg(not(target_os = "android"))]
    {
        use cpal::traits::{DeviceTrait, HostTrait};
        let host = cpal::default_host();
        if let Some(dev) = host.default_output_device() {
            if let Ok(cfg) = dev.default_output_config() {
                return Out {
                    rate: cfg.sample_rate().0,
                    // Prefer stereo even if the default config is mono.
                    channels: cfg.channels().max(2) as usize,
                    keep: None,
                };
            }
        }
    }
    Out {
        rate: 48000,
        channels: 2,
        keep: None,
    }
}

impl Out {
    pub fn start(&mut self, eng: Arc<MobileEngine>) -> Result<(), String> {
        // Prefer a real device stream on every platform (including Android/Oboe).
        match start_cpal(self, eng.clone()) {
            Ok(()) => {
                log::info!(
                    "tp7 audio: cpal stream {} Hz × {} ch",
                    self.rate,
                    self.channels
                );
                Ok(())
            }
            Err(e) => {
                log::warn!("tp7 audio: cpal failed ({e}); using silent clock");
                start_silent_clock(self, eng)
            }
        }
    }
}

fn start_cpal(out: &mut Out, eng: Arc<MobileEngine>) -> Result<(), String> {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use cpal::SampleFormat as F;

    let host = cpal::default_host();
    let dev = host
        .default_output_device()
        .ok_or_else(|| "no output device".to_string())?;
    let cfg = dev.default_output_config().map_err(|e| e.to_string())?;
    out.rate = cfg.sample_rate().0;

    // Force stereo when the device supports it (or at least report 2).
    let mut conf: cpal::StreamConfig = cfg.config();
    conf.channels = conf.channels.max(2);
    out.channels = conf.channels as usize;
    let ch = out.channels.max(1);

    let err_fn = |e| log::error!("tp7 audio stream error: {e}");

    macro_rules! build {
        ($t:ty, $conv:expr) => {{
            let eng = eng.clone();
            // Reused buffer — allocated once per stream, not per callback.
            let mut tmp: Vec<f32> = Vec::new();
            dev.build_output_stream(
                &conf,
                move |data: &mut [$t], _| {
                    tmp.resize(data.len(), 0.0);
                    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        eng.render(&mut tmp, ch);
                    }));
                    for (o, s) in data.iter_mut().zip(tmp.iter()) {
                        *o = $conv(*s);
                    }
                },
                err_fn,
                None,
            )
        }};
    }

    let stream = match cfg.sample_format() {
        F::F32 => build!(f32, |s: f32| s),
        F::I16 => build!(i16, |s: f32| (s.clamp(-1.0, 1.0) * 32767.0) as i16),
        F::U16 => build!(u16, |s: f32| ((s.clamp(-1.0, 1.0) * 0.5 + 0.5) * 65535.0) as u16),
        F::I32 => build!(i32, |s: f32| (s.clamp(-1.0, 1.0) * 2147483647.0) as i32),
        F::U32 => build!(u32, |s: f32| ((s.clamp(-1.0, 1.0) * 0.5 + 0.5) * 4294967295.0) as u32),
        _ => return Err(format!("unsupported sample format: {:?}", cfg.sample_format())),
    }
    .map_err(|e| e.to_string())?;

    stream.play().map_err(|e| e.to_string())?;
    out.keep = Some(Box::new(stream));
    Ok(())
}

fn start_silent_clock(out: &mut Out, eng: Arc<MobileEngine>) -> Result<(), String> {
    let rate = out.rate.max(8000);
    let ch = out.channels.max(1);
    // ~20 ms blocks
    let frames = ((rate as usize) / 50).max(64);
    let handle = std::thread::Builder::new()
        .name("tp7-audio-clock".into())
        .spawn(move || {
            let mut buf = vec![0f32; frames * ch];
            let period = std::time::Duration::from_millis(20);
            loop {
                let t0 = std::time::Instant::now();
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    eng.render(&mut buf, ch);
                }));
                let spent = t0.elapsed();
                if spent < period {
                    std::thread::sleep(period - spent);
                }
            }
        })
        .map_err(|e| e.to_string())?;
    out.keep = Some(Box::new(handle));
    Ok(())
}
