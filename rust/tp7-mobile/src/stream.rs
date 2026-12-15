//! Packet-streaming decoder: never materializes a full PCM buffer.
//! Decodes ahead of the playhead into the MobileEngine sliding window.

use crate::{Chunk, MobileEngine, CHUNK_SECS, REVERSE_WINDOW_SECS};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::errors::Error as SErr;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::{MediaSourceStream, MediaSourceStreamOptions};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

pub struct StreamHandle {
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl Drop for StreamHandle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

impl StreamHandle {
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Start a background decoder that feeds `eng` from `path`.
/// Only keeps ~REVERSE_WINDOW_SECS of audio in the engine.
pub fn start_stream(eng: Arc<MobileEngine>, path: PathBuf) -> Result<StreamHandle, String> {
    let stop = Arc::new(AtomicBool::new(false));
    let stop_t = stop.clone();
    let eng_t = eng.clone();

    // probe once for total frames / rate
    let (rate, channels, total) = probe_meta(&path)?;
    eng.set_total_frames(total.unwrap_or(0));
    {
        // reset engine path
        let _ = eng.open(&path);
        eng.set_total_frames(total.unwrap_or(0));
    }

    let join = thread::spawn(move || {
        if let Err(e) = decode_loop(&eng_t, &path, rate, channels, stop_t.clone()) {
            log::warn!("stream decode ended: {e}");
        }
    });

    Ok(StreamHandle {
        stop,
        join: Some(join),
    })
}

fn probe_meta(path: &Path) -> Result<(u32, u16, Option<u64>), String> {
    let file = File::open(path).map_err(|e| e.to_string())?;
    let mss = MediaSourceStream::new(Box::new(file), MediaSourceStreamOptions::default());
    let mut hint = Hint::new();
    if let Some(e) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(e);
    }
    let probed = symphonia::default::get_probe()
        .format(
            &hint,
            mss,
            &FormatOptions {
                enable_gapless: true,
                ..Default::default()
            },
            &MetadataOptions::default(),
        )
        .map_err(|_| "not a supported audio file".to_string())?;
    let track = probed
        .format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        .ok_or("no audio track")?;
    let rate = track.codec_params.sample_rate.unwrap_or(44100);
    let ch = track
        .codec_params
        .channels
        .map(|c| c.count())
        .unwrap_or(2)
        .clamp(1, 2) as u16;
    let total = track
        .codec_params
        .n_frames
        .or_else(|| {
            let tb = track.codec_params.time_base?;
            let frames = track.codec_params.n_frames?;
            Some(frames)
        });
    // n_frames is already in frames when present
    Ok((rate, ch, track.codec_params.n_frames))
}

fn decode_loop(
    eng: &MobileEngine,
    path: &Path,
    _rate_hint: u32,
    _ch_hint: u16,
    stop: Arc<AtomicBool>,
) -> Result<(), String> {
    let file = File::open(path).map_err(|e| e.to_string())?;
    let mss = MediaSourceStream::new(Box::new(file), MediaSourceStreamOptions::default());
    let mut hint = Hint::new();
    if let Some(e) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(e);
    }
    let probed = symphonia::default::get_probe()
        .format(
            &hint,
            mss,
            &FormatOptions {
                enable_gapless: true,
                ..Default::default()
            },
            &MetadataOptions::default(),
        )
        .map_err(|_| "not a supported audio file".to_string())?;
    let mut fmt = probed.format;
    let track = fmt
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        .ok_or("no audio track")?
        .clone();
    let id = track.id;
    let mut dec = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|_| "unsupported codec".to_string())?;

    let mut sb: Option<SampleBuffer<f32>> = None;
    let mut frame_pos: u64 = 0;
    let mut pending: Vec<f32> = Vec::new();
    let mut rate = track.codec_params.sample_rate.unwrap_or(44100);
    let mut channels: u16 = track
        .codec_params
        .channels
        .map(|c| c.count())
        .unwrap_or(2)
        .clamp(1, 2) as u16;
    let chunk_frames = ((CHUNK_SECS * rate as f64) as usize).max(256);

    // target: keep window filled a bit ahead of playhead
    while !stop.load(Ordering::Relaxed) {
        // backpressure: if window already has enough ahead, wait
        let pos = eng.position_secs();
        let ahead_need = REVERSE_WINDOW_SECS * 0.85;
        // crude: if window_bytes large and pos not near end, sleep
        if eng.window_bytes() > (ahead_need * rate as f64 * channels as f64 * 4.0) as usize {
            thread::sleep(std::time::Duration::from_millis(30));
            // still ok to continue decoding slowly
        }

        let pkt = match fmt.next_packet() {
            Ok(p) => p,
            Err(SErr::IoError(_)) | Err(SErr::ResetRequired) => break,
            Err(_) => break,
        };
        if pkt.track_id() != id {
            continue;
        }
        match dec.decode(&pkt) {
            Ok(buf) => {
                let spec = *buf.spec();
                rate = spec.rate;
                channels = spec.channels.count().clamp(1, 2) as u16;
                if sb.as_ref().map_or(true, |s| s.capacity() < buf.capacity() * channels as usize)
                {
                    sb = Some(SampleBuffer::new(buf.capacity() as u64, spec));
                }
                let s = sb.as_mut().unwrap();
                s.copy_interleaved_ref(buf);
                let samples = s.samples();
                // downmix >2ch to stereo/mono
                let ch_in = spec.channels.count();
                if ch_in <= 2 {
                    pending.extend_from_slice(samples);
                } else {
                    for f in samples.chunks(ch_in) {
                        pending.push(f[0]);
                        if channels > 1 {
                            pending.push(f[1]);
                        }
                    }
                }
                while pending.len() >= chunk_frames * channels as usize {
                    let n = chunk_frames * channels as usize;
                    let chunk_samples: Vec<f32> = pending.drain(..n).collect();
                    let frames = chunk_samples.len() / channels as usize;
                    eng.feed_chunk(Chunk {
                        start_frame: frame_pos,
                        sample_rate: rate,
                        channels,
                        samples: chunk_samples,
                    });
                    frame_pos += frames as u64;
                }
            }
            Err(SErr::DecodeError(_)) => continue,
            Err(_) => break,
        }
    }

    // flush remainder
    if !pending.is_empty() && !stop.load(Ordering::Relaxed) {
        let frames = pending.len() / channels.max(1) as usize;
        if frames > 0 {
            eng.feed_chunk(Chunk {
                start_frame: frame_pos,
                sample_rate: rate,
                channels,
                samples: pending,
            });
        }
    }
    Ok(())
}
