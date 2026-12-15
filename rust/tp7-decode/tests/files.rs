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
