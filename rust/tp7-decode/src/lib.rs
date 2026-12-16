//! Decoder: any common audio file -> interleaved f32 `Audio` (mono or stereo).
//! symphonia does MP3 / FLAC / WAV / OGG Vorbis / AAC / M4A / ALAC / MKV; Opus goes through libopus (static).
use std::io::{BufWriter, Cursor, Write};
use std::path::Path;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::io::{Seek, SeekFrom};
use std::sync::atomic::{AtomicU32, Ordering};
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{DecoderOptions, CODEC_TYPE_NULL, CODEC_TYPE_OPUS};
use symphonia::core::errors::Error as SErr;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::{MediaSource, MediaSourceStream, MediaSourceStreamOptions};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use tp7_core::{Audio, Pcm};

pub fn decode_file(path: &str) -> Result<Audio, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("cannot read file: {e}"))?;
    let ext = std::path::Path::new(path).extension().and_then(|e| e.to_str()).map(|s| s.to_ascii_lowercase());
    decode_bytes(bytes, ext.as_deref())
}

pub fn decode_bytes(bytes: Vec<u8>, ext: Option<&str>) -> Result<Audio, String> {
    if bytes.is_empty() {
        return Err("the file is empty".into());
    }
    let mut data = Vec::new();
    let (channels, rate) = decode_into(Box::new(Cursor::new(bytes)), ext, &mut data)?;
    if data.is_empty() {
        return Err("no audio could be decoded".into());
    }
    Ok(Audio { channels, rate, data: data.into() })
}

/// Where decoded samples go.
trait Sink {
    fn put(&mut self, s: &[i16]) -> Result<(), String>;
}
impl Sink for Vec<i16> {
    fn put(&mut self, s: &[i16]) -> Result<(), String> {
        self.extend_from_slice(s);
        Ok(())
    }
}

/// Decodes packet by packet; returns (channels, sample rate).
fn decode_into(src: Box<dyn MediaSource>, ext: Option<&str>, sink: &mut dyn Sink) -> Result<(usize, u32), String> {
    let mss = MediaSourceStream::new(src, MediaSourceStreamOptions::default());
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
        return decode_opus(&mut *fmt, id, cp.channels.map(|c| c.count()).unwrap_or(2), cp.delay.unwrap_or(0) as usize, sink);
    }
    let mut dec = symphonia::default::get_codecs().make(&cp, &DecoderOptions::default()).map_err(|_| "unsupported audio codec".to_string())?;
    let mut scratch: Vec<i16> = Vec::new();
    let mut any = false;
    let (mut rate, mut chans) = (cp.sample_rate.unwrap_or(0), cp.channels.map(|c| c.count()).unwrap_or(0));
    let mut sb: Option<SampleBuffer<f32>> = None;
    loop {
        let pkt = match fmt.next_packet() {
            Ok(p) => p,
            Err(SErr::IoError(_)) | Err(SErr::ResetRequired) => break,
            Err(e) => {
                if !any {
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
                scratch.clear();
                push_frames(&mut scratch, s.samples(), chans);
                any |= !scratch.is_empty();
                sink.put(&scratch)?;
            }
            Err(SErr::DecodeError(_)) => continue, // a damaged frame: skip it
            Err(_) => break,
        }
    }
    if !any || rate == 0 {
        return Err("no audio could be decoded".into());
    }
    Ok((chans.clamp(1, 2), rate))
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

#[cfg(feature = "opus")]
fn decode_opus(fmt: &mut dyn symphonia::core::formats::FormatReader, id: u32, chans: usize, pre_skip: usize, sink: &mut dyn Sink) -> Result<(usize, u32), String> {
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
    let mut frame = vec![0f32; 5760 * chans];
    let mut scratch: Vec<i16> = Vec::new();
    let mut skip = pre_skip * chans;
    let mut any = false;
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
            let out = &frame[..n as usize * chans];
            let drop = skip.min(out.len());
            skip -= drop;
            scratch.clear();
            scratch.extend(out[drop..].iter().map(|v| q(*v)));
            any |= !scratch.is_empty();
            sink.put(&scratch)?;
        }
    }
    if !any {
        return Err("no audio could be decoded".into());
    }
    Ok((chans, 48000))
}
#[cfg(not(feature = "opus"))]
fn decode_opus(_: &mut dyn symphonia::core::formats::FormatReader, _: u32, _: usize, _: usize, _: &mut dyn Sink) -> Result<(usize, u32), String> {
    Err("Opus support is not built in".into())
}

// ---------- low-memory path: decode to a cache file and map it ----------
const MAGIC: &[u8; 4] = b"TP7P";
const HEADER: usize = 16;

struct Mapped(memmap2::Mmap);
impl AsRef<[i16]> for Mapped {
    fn as_ref(&self) -> &[i16] {
        // a mapping is page aligned and HEADER is even, so the samples are aligned for i16
        let b = &self.0[HEADER..];
        unsafe { std::slice::from_raw_parts(b.as_ptr().cast::<i16>(), b.len() / 2) }
    }
}

struct FileSink(BufWriter<std::fs::File>);
impl Sink for FileSink {
    fn put(&mut self, s: &[i16]) -> Result<(), String> {
        // native byte order: the cache never leaves the device
        let b = unsafe { std::slice::from_raw_parts(s.as_ptr().cast::<u8>(), s.len() * 2) };
        self.0.write_all(b).map_err(|e| format!("cannot write the audio cache (storage full?): {e}"))
    }
}

fn open_cached(p: &Path) -> Option<Audio> {
    let f = std::fs::File::open(p).ok()?;
    // SAFETY: cache files are written to a temporary name, renamed into place and never modified again.
    let m = unsafe { memmap2::Mmap::map(&f).ok()? };
    if m.len() <= HEADER || &m[..4] != MAGIC {
        return None;
    }
    let channels = u32::from_le_bytes(m[4..8].try_into().ok()?) as usize;
    let rate = u32::from_le_bytes(m[8..12].try_into().ok()?);
    if !(1..=2).contains(&channels) || rate == 0 {
        return None;
    }
    Some(Audio { channels, rate, data: Pcm::Shared(Box::new(Mapped(m))) })
}

/// Drop the least recently written entries until the cache fits.
fn trim_cache(dir: &Path, keep: &Path, max: u64) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut v: Vec<_> = rd
        .flatten()
        .filter_map(|e| {
            let m = e.metadata().ok()?;
            Some((m.modified().ok()?, m.len(), e.path()))
        })
        .collect();
    v.sort_by(|a, b| b.0.cmp(&a.0));
    let mut total = 0;
    for (_, len, p) in v {
        total += len;
        if total > max && p != keep {
            let _ = std::fs::remove_file(p);
        }
    }
}

/// Same result as `decode_file`, but neither the file nor the decoded audio is held in RAM.
pub fn decode_file_mapped(path: &str, cache_dir: &Path, max_cache: u64) -> Result<Audio, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("cannot read file: {e}"))?;
    if meta.len() == 0 {
        return Err("the file is empty".into());
    }
    let mut h = DefaultHasher::new();
    (path, meta.len(), meta.modified().ok()).hash(&mut h);
    let cached = cache_dir.join(format!("{:016x}.pcm", h.finish()));
    if let Some(a) = open_cached(&cached) {
        return Ok(a);
    }
    std::fs::create_dir_all(cache_dir).map_err(|e| e.to_string())?;
    static N: AtomicU32 = AtomicU32::new(0);
    let tmp = cache_dir.join(format!("{}.tmp", N.fetch_add(1, Ordering::Relaxed)));
    let r = (|| {
        let src = std::fs::File::open(path).map_err(|e| format!("cannot read file: {e}"))?;
        let mut sink = FileSink(BufWriter::new(std::fs::File::create(&tmp).map_err(|e| e.to_string())?));
        sink.0.write_all(&[0; HEADER]).map_err(|e| e.to_string())?;
        let ext = Path::new(path).extension().and_then(|e| e.to_str()).map(|s| s.to_ascii_lowercase());
        let (channels, rate) = decode_into(Box::new(src), ext.as_deref(), &mut sink)?;
        let mut f = sink.0.into_inner().map_err(|e| e.to_string())?;
        let mut header = [0u8; HEADER];
        header[..4].copy_from_slice(MAGIC);
        header[4..8].copy_from_slice(&(channels as u32).to_le_bytes());
        header[8..12].copy_from_slice(&rate.to_le_bytes());
        f.seek(SeekFrom::Start(0)).and_then(|_| f.write_all(&header)).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &cached).map_err(|e| e.to_string())
    })();
    if let Err(e) = r {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    trim_cache(cache_dir, &cached, max_cache);
    open_cached(&cached).ok_or_else(|| "no audio could be decoded".into())
}
