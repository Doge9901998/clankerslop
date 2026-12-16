//! Microphone recording (TP-7 REC): collects mono samples, writes a 16-bit WAV when stopped.
use std::sync::{Arc, Mutex};

pub struct Recorder {
    /// 16-bit, the same as the WAV it becomes (half the memory of f32)
    pub data: Arc<Mutex<Vec<i16>>>,
    pub level: Arc<Mutex<f32>>,
    pub rate: u32,
    pub paused: Arc<std::sync::atomic::AtomicBool>,
    _stream: Option<Box<dyn std::any::Any>>,
}

impl Recorder {
    #[cfg(feature = "audio")]
    pub fn start() -> Result<Recorder, String> {
        use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
        use cpal::SampleFormat as F;
        if !crate::platform::mic_allowed() {
            return Err("allow the microphone, then press REC again".into());
        }
        let dev = cpal::default_host().default_input_device().ok_or("no microphone found")?;
        let cfg = dev.default_input_config().map_err(|e| e.to_string())?;
        let ch = cfg.channels() as usize;
        let data = Arc::new(Mutex::new(Vec::<i16>::new()));
        let level = Arc::new(Mutex::new(0f32));
        let paused = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let conf: cpal::StreamConfig = cfg.config();
        macro_rules! inp {
            ($t:ty, $conv:expr) => {{
                let (d, l, p) = (data.clone(), level.clone(), paused.clone());
                dev.build_input_stream(
                    &conf,
                    move |inb: &[$t], _| {
                        let mut pk = 0f32;
                        let mut v = Vec::with_capacity(inb.len() / ch);
                        for f in inb.chunks(ch) {
                            let s: f32 = f.iter().map(|x| $conv(*x)).sum::<f32>() / ch as f32;
                            pk = pk.max(s.abs());
                            v.push((s.clamp(-1.0, 1.0) * 32767.0) as i16);
                        }
                        if let Ok(mut lv) = l.lock() {
                            *lv = pk;
                        }
                        if !p.load(std::sync::atomic::Ordering::Relaxed) {
                            if let Ok(mut dd) = d.lock() {
                                dd.extend_from_slice(&v);
                            }
                        }
                    },
                    |e| eprintln!("mic error: {e}"),
                    None,
                )
            }};
        }
        let stream = match cfg.sample_format() {
            F::F32 => inp!(f32, |x: f32| x),
            F::I16 => inp!(i16, |x: i16| x as f32 / 32768.0),
            F::U16 => inp!(u16, |x: u16| (x as f32 - 32768.0) / 32768.0),
            f => return Err(format!("unsupported microphone format {f:?}")),
        }
        .map_err(|e| format!("microphone: {e}"))?;
        stream.play().map_err(|e| e.to_string())?;
        Ok(Recorder { data, level, rate: cfg.sample_rate().0, paused, _stream: Some(Box::new(stream)) })
    }
    #[cfg(not(feature = "audio"))]
    pub fn start() -> Result<Recorder, String> {
        Err("this build has no audio support".into())
    }
    pub fn secs(&self) -> f64 {
        self.data.lock().map(|d| d.len() as f64 / self.rate as f64).unwrap_or(0.0)
    }
    pub fn level(&self) -> f32 {
        self.level.lock().map(|l| *l).unwrap_or(0.0)
    }
    /// stop and write a WAV; returns its path
    pub fn finish(self, path: &std::path::Path) -> Result<(), String> {
        let d = self.data.lock().map_err(|_| "lock")?;
        write_wav(path, &d, self.rate).map_err(|e| e.to_string())
    }
}

pub fn write_wav(path: &std::path::Path, s: &[i16], rate: u32) -> std::io::Result<()> {
    use std::io::Write;
    let mut f = std::io::BufWriter::new(std::fs::File::create(path)?);
    let bytes = (s.len() * 2) as u32;
    f.write_all(b"RIFF")?;
    f.write_all(&(36 + bytes).to_le_bytes())?;
    f.write_all(b"WAVEfmt ")?;
    f.write_all(&16u32.to_le_bytes())?;
    f.write_all(&1u16.to_le_bytes())?;
    f.write_all(&1u16.to_le_bytes())?;
    f.write_all(&rate.to_le_bytes())?;
    f.write_all(&(rate * 2).to_le_bytes())?;
    f.write_all(&2u16.to_le_bytes())?;
    f.write_all(&16u16.to_le_bytes())?;
    f.write_all(b"data")?;
    f.write_all(&bytes.to_le_bytes())?;
    for v in s {
        f.write_all(&v.to_le_bytes())?;
    }
    f.flush()
}
