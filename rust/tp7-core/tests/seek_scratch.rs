use std::sync::Arc;
use tp7_core::player::{Player, WheelMode, Track};
use tp7_core::Audio;

fn tone_audio(secs: f64, rate: u32, amp: f32) -> Arc<Audio> {
    let n = (secs * rate as f64) as usize;
    let mut s = Vec::with_capacity(n * 2);
    for i in 0..n {
        // avoid exact zero crossings: slow sine + DC offset
        let t = i as f64 / rate as f64;
        let v = amp * (0.25 + 0.75 * (2.0 * std::f64::consts::PI * 55.0 * t).sin() as f32);
        s.push(v);
        s.push(v);
    }
    Arc::new(Audio::from_f32(2, rate, &s))
}

#[test]
fn seek_mode_moves_playhead() {
    let mut p = Player::new(48000);
    p.tracks.push(Track { title: "t".into(), src: "x".into() });
    p.cur = Some(0);
    p.audio_ready(0, tone_audio(30.0, 44100, 0.5));
    p.play();
    p.wm = WheelMode::Seek;
    let t0 = p.time();
    p.wheel_down();
    p.wheel_move(120.0, 0.016);
    p.wheel_up();
    let t1 = p.time();
    assert!((t1 - t0 - 10.0).abs() < 0.05, "seek delta {} expected ~10", t1 - t0);
}

#[test]
fn scratch_mode_moves_and_is_audible() {
    let mut p = Player::new(48000);
    p.tracks.push(Track { title: "t".into(), src: "x".into() });
    p.cur = Some(0);
    p.audio_ready(0, tone_audio(30.0, 44100, 0.5));
    p.seek(2.0);
    p.wm = WheelMode::Scratch;
    p.wheel_down();
    assert!(p.is_scratching());
    p.wheel_move(200.0, 0.016);
    assert!((p.time() - 3.0).abs() < 0.05, "pos {}", p.time());
    {
        let mut e = p.eng.lock().unwrap();
        e.scratching = true;
        e.ov = Some(0.0);
        e.on = true;
        let mut out = vec![0f32; 512];
        e.render(&mut out, 2);
        let peak = out.iter().map(|x| x.abs()).fold(0f32, f32::max);
        assert!(peak > 0.01, "still frame silent: peak={peak}");
    }
    p.wheel_up();
    assert!(!p.is_scratching());
}
