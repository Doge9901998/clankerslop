//! Audio output via cpal (default). Never starts more than one stream.
//! Prefer **stereo** (2-ch) so L/R from the decoder are not collapsed to mono.
use std::sync::{Arc, Mutex};
use tp7_core::Engine;

pub struct Out {
    pub rate: u32,
    pub channels: usize,
    #[cfg(feature = "audio")]
    dev: Option<cpal::Device>,
    #[cfg(feature = "audio")]
    cfg: Option<cpal::SupportedStreamConfig>,
    pub keep: Option<Box<dyn std::any::Any>>,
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
                keep: None,
                started: false,
            };
        }
    }
    Out {
        rate: 48000,
        channels: 2,
        dev: None,
        cfg: None,
        keep: None,
        started: false,
    }
}
#[cfg(not(feature = "audio"))]
pub fn open() -> Out {
    Out {
        rate: 48000,
        channels: 2,
        keep: None,
        started: false,
    }
}

impl Out {
    pub fn start(&mut self, eng: Arc<Mutex<Engine>>) -> Result<(), String> {
        // Prevent double-play: second start is a no-op.
        if self.started || self.keep.is_some() {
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
            let err = |e| eprintln!("audio error: {e}");
            macro_rules! build {
                ($t:ty, $conv:expr) => {{
                    let eng = eng.clone();
                    let mut tmp: Vec<f32> = Vec::new();
                    dev.build_output_stream(
                        &conf,
                        move |out: &mut [$t], _| {
                            tmp.resize(out.len(), 0.0);
                            match eng.try_lock() {
                                Ok(mut e) => e.render(&mut tmp, ch),
                                Err(_) => tmp.fill(0.0),
                            }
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
                F::U16 => build!(u16, |s: f32| ((s.clamp(-1.0, 1.0) * 0.5 + 0.5) * 65535.0) as u16),
                f => return Err(format!("unsupported sample format {f:?}")),
            }
            .map_err(|e| e.to_string())?;
            stream.play().map_err(|e| e.to_string())?;
            self.keep = Some(Box::new(stream));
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
