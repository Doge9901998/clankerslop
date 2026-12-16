use std::process::Command;
fn make(args: &[&str], out: &str) -> bool {
    Command::new("ffmpeg").args(["-y", "-loglevel", "error", "-f", "lavfi", "-i", "sine=frequency=440:duration=3:sample_rate=44100"]).args(args).arg(out).status().map(|s| s.success()).unwrap_or(false)
}
fn check(name: &str, args: &[&str], rate: u32) {
    let p = format!("{}/{}", std::env::temp_dir().display(), name);
    if !make(args, &p) {
        eprintln!("skipping {name}: ffmpeg cannot make it");
        return;
    }
    let a = tp7_decode::decode_file(&p).unwrap_or_else(|e| panic!("{name}: {e}"));
    assert_eq!(a.rate, rate, "{name}");
    let d = a.duration();
    assert!((d - 3.0).abs() < 0.1, "{name}: duration {d}");
    let pk = a.data.iter().fold(0f32, |m, v| m.max((*v as f32 / 32768.0).abs()));
    assert!(pk > 0.08 && pk < 1.01, "{name}: peak {pk}");
}
#[test]
fn wav() { check("t.wav", &[], 44100) }
#[test]
fn flac() { check("t.flac", &[], 44100) }
#[test]
fn mp3() { check("t.mp3", &[], 44100) }
#[test]
fn ogg_vorbis() { check("t.ogg", &["-c:a", "libvorbis"], 44100) }
#[test]
fn opus() { check("t.opus", &["-c:a", "libopus"], 48000) }
#[test]
fn m4a_aac() { check("t.m4a", &["-c:a", "aac"], 44100) }
#[test]
fn garbage_is_an_error_not_a_panic() {
    assert!(tp7_decode::decode_bytes(vec![1, 2, 3, 4, 5, 6, 7, 8], None).is_err());
    assert!(tp7_decode::decode_bytes(vec![], Some("mp3")).is_err());
    assert!(tp7_decode::decode_bytes(vec![0u8; 5000], Some("opus")).is_err());
}

#[test]
fn mapped_decode_matches_ram_decode() {
    let dir = std::env::temp_dir().join(format!("tp7-map-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let wav = dir.join("a.wav");
    let data: Vec<u8> = (0..8000i16).flat_map(|i| (i.wrapping_mul(7)).to_le_bytes()).collect();
    let mut f = Vec::new();
    f.extend_from_slice(b"RIFF");
    f.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    f.extend_from_slice(b"WAVEfmt ");
    for v in [16u32, 0x0002_0001, 8000, 32000, 0x0010_0004] {
        f.extend_from_slice(&v.to_le_bytes());
    }
    f.extend_from_slice(b"data");
    f.extend_from_slice(&(data.len() as u32).to_le_bytes());
    f.extend_from_slice(&data);
    std::fs::write(&wav, f).unwrap();
    let path = wav.to_str().unwrap();
    let ram = tp7_decode::decode_file(path).unwrap();
    let cache = dir.join("cache");
    for _ in 0..2 {
        // second pass is the cache hit
        let m = tp7_decode::decode_file_mapped(path, &cache, 1 << 20).unwrap();
        assert_eq!((m.channels, m.rate), (ram.channels, ram.rate));
        assert_eq!(&m.data[..], &ram.data[..]);
    }
    assert_eq!(std::fs::read_dir(&cache).unwrap().count(), 1);
    std::fs::remove_dir_all(dir).unwrap();
}
