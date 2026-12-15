//! Audio output. Desktop: cpal. Android: silent clock until Oboe/cpal-android is wired.
use std::sync::Arc;
use tp7_mobile::MobileEngine;

pub struct Out {
    pub rate: u32,
    pub channels: usize,
    #[allow(dead_code)]
    keep: Option<Box<dyn std::any::Any>>,
}

#[cfg(not(target_os = "android"))]
pub fn open() -> Out {
    use cpal::traits::{DeviceTrait, HostTrait};
    let host = cpal::default_host();
    if let Some(dev) = host.default_output_device() {
        if let Ok(cfg) = dev.default_output_config() {
            return Out {
                rate: cfg.sample_rate().0,
                channels: cfg.channels() as usize,
                keep: None,
            };
        }
    }
    Out {
        rate: 48000,
        channels: 2,
        keep: None,
    }
}

#[cfg(target_os = "android")]
pub fn open() -> Out {
    Out {
        rate: 48000,
        channels: 2,
        keep: None,
    }
}

impl Out {
    pub fn start(&mut self, eng: Arc<MobileEngine>) -> Result<(), String> {
        #[cfg(not(target_os = "android"))]
        {
            use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
            use cpal::SampleFormat as F;
            let host = cpal::default_host();
            let dev = host
                .default_output_device()
                .ok_or_else(|| "no output device".to_string())?;
            let cfg = dev.default_output_config().map_err(|e| e.to_string())?;
            self.rate = cfg.sample_rate().0;
            self.channels = cfg.channels() as usize;
            let ch = self.channels;
            let conf: cpal::StreamConfig = cfg.config();
            let err_fn = |e| eprintln!("audio error: {e}");
            macro_rules! build {
                ($t:ty, $conv:expr) => {{
                    let eng = eng.clone();
                    let mut tmp: Vec<f32> = Vec::new();
                    dev.build_output_stream(
                        &conf,
                        move |out: &mut [$t], _| {
                            tmp.resize(out.len(), 0.0);
                            eng.render(&mut tmp, ch);
                            for (o, s) in out.iter_mut().zip(tmp.iter()) {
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
                f => return Err(format!("unsupported format {f:?}")),
            }
            .map_err(|e| e.to_string())?;
            stream.play().map_err(|e| e.to_string())?;
            self.keep = Some(Box::new(stream));
            return Ok(());
        }
        #[cfg(target_os = "android")]
        {
            // Pull-clock so the engine advances; wire AAudio/Oboe later for real output.
            let rate = self.rate.max(8000);
            let ch = self.channels.max(1);
            std::thread::Builder::new()
                .name("tp7-audio".into())
                .spawn(move || {
                    let n = ((rate / 50) as usize).max(64);
                    let mut buf = vec![0f32; n * ch];
                    loop {
                        // Never panic the audio thread.
                        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            eng.render(&mut buf, ch);
                        }));
                        std::thread::sleep(std::time::Duration::from_millis(20));
                    }
                })
                .map_err(|e| e.to_string())?;
            Ok(())
        }
    }
}
