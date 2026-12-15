//! Decoder: any common audio file -> interleaved f32 `Audio` (mono or stereo).
//! symphonia does MP3 / FLAC / WAV / OGG Vorbis / AAC / M4A / ALAC / MKV; Opus goes through libopus (static).
use std::io::Cursor;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{DecoderOptions, CODEC_TYPE_NULL, CODEC_TYPE_OPUS};
use symphonia::core::errors::Error as SErr;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::{MediaSourceStream, MediaSourceStreamOptions};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use tp7_core::Audio;

pub fn decode_file(path: &str) -> Result<Audio, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("cannot read file: {e}"))?;
    let ext = std::path::Path::new(path).extension().and_then(|e| e.to_str()).map(|s| s.to_ascii_lowercase());
    decode_bytes(bytes, ext.as_deref())
}

pub fn decode_bytes(bytes: Vec<u8>, ext: Option<&str>) -> Result<Audio, String> {
    if bytes.is_empty() {
        return Err("the file is empty".into());
    }
    let mss = MediaSourceStream::new(Box::new(Cursor::new(bytes)), MediaSourceStreamOptions::default());
    let mut hint = Hint::new();
    if let Some(e) = ext {
        hint.with_extension(e);
    }
    let probed = symphonia::default::get_probe()
        .format(&hint, mss, &FormatOptions { enable_gapless: true, ..Default::default() }, &MetadataOptions::default())
        .map_err(|_| "not a supported audio file".to_string())?;
    let mut fmt = probed.format;
    let track = fmt
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        .ok_or("no audio track found")?
        .clone();
    let id = track.id;
    let cp = track.codec_params.clone();
    if cp.codec == CODEC_TYPE_OPUS {
        return decode_opus(&mut *fmt, id, cp.channels.map(|c| c.count()).unwrap_or(2), cp.delay.unwrap_or(0) as usize);
    }
    let mut dec = symphonia::default::get_codecs().make(&cp, &DecoderOptions::default()).map_err(|_| "unsupported audio codec".to_string())?;
    let mut data: Vec<i16> = Vec::new();
    let (mut rate, mut chans) = (cp.sample_rate.unwrap_or(0), cp.channels.map(|c| c.count()).unwrap_or(0));
    let mut sb: Option<SampleBuffer<f32>> = None;
    loop {
        let pkt = match fmt.next_packet() {
            Ok(p) => p,
            Err(SErr::IoError(_)) | Err(SErr::ResetRequired) => break,
            Err(e) => {
                if data.is_empty() {
                    return Err(format!("decode error: {e}"));
                }
                break;
            }
        };
        if pkt.track_id() != id {
            continue;
        }
        match dec.decode(&pkt) {
            Ok(buf) => {
                let spec = *buf.spec();
                rate = spec.rate;
                chans = spec.channels.count();
                if sb.as_ref().map_or(true, |s| s.capacity() < buf.capacity() * chans) {
                    sb = Some(SampleBuffer::new(buf.capacity() as u64, spec));
                }
                let s = sb.as_mut().unwrap();
                s.copy_interleaved_ref(buf);
                push_frames(&mut data, s.samples(), chans);
            }
            Err(SErr::DecodeError(_)) => continue, // a damaged frame: skip it
            Err(_) => break,
        }
    }
    finish(data, rate, chans)
}

/// keep mono or stereo; more channels: front left / right
fn q(v: f32) -> i16 {
    (v.clamp(-1.0, 1.0) * 32767.0).round() as i16
}
fn push_frames(out: &mut Vec<i16>, s: &[f32], ch: usize) {
    if ch <= 2 {
        out.extend(s.iter().map(|v| q(*v)));
    } else {
        for f in s.chunks(ch) {
            out.push(q(f[0]));
            out.push(q(f[1]));
        }
    }
}
fn finish(data: Vec<i16>, rate: u32, chans: usize) -> Result<Audio, String> {
    let channels = chans.clamp(1, 2);
    if data.is_empty() || rate == 0 {
        return Err("no audio could be decoded".into());
    }
    Ok(Audio { channels, rate, data })
}

#[cfg(feature = "opus")]
fn decode_opus(fmt: &mut dyn symphonia::core::formats::FormatReader, id: u32, chans: usize, pre_skip: usize) -> Result<Audio, String> {
    use audiopus_sys as o;
    let chans = chans.clamp(1, 2);
    let mut err = 0i32;
    let dec = unsafe { o::opus_decoder_create(48000, chans as i32, &mut err) };
    if dec.is_null() || err != 0 {
        return Err(format!("opus decoder error {err}"));
    }
    struct G(*mut o::OpusDecoder);
    impl Drop for G {
        fn drop(&mut self) {
            unsafe { o::opus_decoder_destroy(self.0) }
        }
    }
    let _g = G(dec);
    let mut data: Vec<i16> = Vec::new();
    let mut frame = vec![0f32; 5760 * chans];
    loop {
        let pkt = match fmt.next_packet() {
            Ok(p) => p,
            Err(_) => break,
        };
        if pkt.track_id() != id {
            continue;
        }
        let n = unsafe { o::opus_decode_float(dec, pkt.data.as_ptr(), pkt.data.len() as i32, frame.as_mut_ptr(), 5760, 0) };
        if n > 0 {
            data.extend(frame[..n as usize * chans].iter().map(|v| q(*v)));
        }
    }
    let skip = (pre_skip * chans).min(data.len());
    data.drain(..skip);
    finish(data, 48000, chans)
}
#[cfg(not(feature = "opus"))]
fn decode_opus(_: &mut dyn symphonia::core::formats::FormatReader, _: u32, _: usize, _: usize) -> Result<Audio, String> {
    Err("Opus support is not built in".into())
}
