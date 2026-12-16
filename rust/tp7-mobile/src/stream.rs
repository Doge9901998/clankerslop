//! Packet-streaming decoder: never materializes a full PCM buffer.
//! Decodes ahead of the playhead into the MobileEngine sliding window (i16).

use crate::{Chunk, MobileEngine, PREFETCH_SECS, WINDOW_SECS};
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

/// Background decoder: only keeps ~WINDOW_SECS of i16 PCM in the engine.
pub fn start_stream(eng: Arc<MobileEngine>, path: PathBuf) -> Result<StreamHandle, String> {
    let stop = Arc::new(AtomicBool::new(false));
    let stop_t = stop.clone();
    let eng_t = eng.clone();

    let (rate, channels, total) = probe_meta(&path)?;
    let _ = eng.open(&path);
    eng.set_total_frames(total.unwrap_or(0));

    let join = thread::spawn(move || {
        // Outer loop: restart decode from a seek position when requested.
        loop {
            if stop_t.load(Ordering::Relaxed) {
                break;
            }
            let start_secs = eng_t.take_seek_request().unwrap_or(0.0);
            if let Err(e) = decode_from(&eng_t, &path, rate, channels, start_secs, stop_t.clone()) {
                log::warn!("stream decode: {e}");
            }
            // Wait for next seek or stop
            let mut waited = 0;
            while !stop_t.load(Ordering::Relaxed) {
                if eng_t.take_seek_request().is_some() {
                    // put it back by seeking again
                    break;
                }
                // Peek without consuming: if playing near edge, keep alive
                thread::sleep(std::time::Duration::from_millis(40));
                waited += 1;
                if waited > 2 && eng_t.take_seek_request().is_none() {
                    // idle — check again for seek via position gap is handled by open/seek_secs
                    if !eng_t.is_playing() {
                        continue;
                    }
                    // If window is empty while playing, restart from current pos
                    if eng_t.window_bytes() == 0 {
                        let t = eng_t.position_secs();
                        eng_t.seek_secs(t);
                        break;
                    }
                }
            }
            if stop_t.load(Ordering::Relaxed) {
                break;
            }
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
    let total = track.codec_params.n_frames.or_else(|| {
        track
            .codec_params
            .sample_rate
            .and_then(|_| None)
    });
    Ok((rate, ch, total))
}

fn decode_from(
    eng: &MobileEngine,
    path: &Path,
    mut rate: u32,
    mut channels: u16,
    start_secs: f64,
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
        .map_err(|e| e.to_string())?;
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
        .map_err(|e| e.to_string())?;

    let start_frame = (start_secs.max(0.0) * rate as f64) as u64;
    // Time-seek when the demuxer supports it
    let tb = track.codec_params.time_base;
    if start_frame > 0 {
        if let Some(tb) = tb {
            let ts = tb.calc_time(start_frame);
            let _ = fmt.seek(
                symphonia::core::formats::SeekMode::Accurate,
                symphonia::core::formats::SeekTo::Time {
                    time: ts,
                    track_id: Some(id),
                },
            );
        }
    }

    let chunk_frames = ((2.0_f64) * rate as f64).max(256.0) as usize;
    let mut pending: Vec<i16> = Vec::with_capacity(chunk_frames * channels as usize);
    let mut frame_pos = start_frame;
    let mut sb: Option<SampleBuffer<f32>> = None;
    let max_ahead = ((WINDOW_SECS + PREFETCH_SECS) * rate as f64) as u64;

    while !stop.load(Ordering::Relaxed) {
        // Back-pressure: don't decode far ahead of the playhead
        let pos = (eng.position_secs() * rate as f64) as u64;
        if frame_pos > pos.saturating_add(max_ahead) {
            thread::sleep(std::time::Duration::from_millis(25));
            // New seek requested?
            if eng.take_seek_request().is_some() {
                return Ok(());
            }
            continue;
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
                if sb.as_ref()
                    .map_or(true, |s| s.capacity() < buf.capacity() * channels as usize)
                {
                    sb = Some(SampleBuffer::new(buf.capacity() as u64, spec));
                }
                let s = sb.as_mut().unwrap();
                s.copy_interleaved_ref(buf);
                let samples = s.samples();
                let ch_in = spec.channels.count();
                if ch_in <= 2 {
                    for &v in samples {
                        pending.push((v.clamp(-1.0, 1.0) * 32767.0) as i16);
                    }
                } else {
                    for f in samples.chunks(ch_in) {
                        pending.push((f[0].clamp(-1.0, 1.0) * 32767.0) as i16);
                        if channels > 1 {
                            pending.push((f.get(1).copied().unwrap_or(f[0]).clamp(-1.0, 1.0) * 32767.0) as i16);
                        }
                    }
                }
                while pending.len() >= chunk_frames * channels as usize {
                    let n = chunk_frames * channels as usize;
                    let chunk_samples: Vec<i16> = pending.drain(..n).collect();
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

        if eng.take_seek_request().is_some() {
            return Ok(());
        }
    }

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
