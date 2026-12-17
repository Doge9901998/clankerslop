use std::sync::Arc;
use tp7_core::player::{Player, Track, WheelMode};
use tp7_core::Audio;

fn tone_audio(secs: f64, rate: u32, amp: f32) -> Arc<Audio> {
    let n = (secs * rate as f64) as usize;
    let mut s = Vec::with_capacity(n * 2);
    for i in 0..n {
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
    p.tracks.push(Track {
        title: "t".into(),
        src: "x".into(),
    });
    p.cur = Some(0);
    p.audio_ready(0, tone_audio(30.0, 44100, 0.5));
    p.play();
    p.wm = WheelMode::Seek;
    let t0 = p.time();
    p.wheel_down();
    p.wheel_move(120.0, 0.016);
    p.wheel_up();
    let t1 = p.time();
    assert!(
        (t1 - t0 - 10.0).abs() < 0.05,
        "seek delta {} expected ~10",
        t1 - t0
    );
}

#[test]
fn tape_seek_uses_velocity_scrub() {
    let mut p = Player::new(48000);
    p.tracks.push(Track {
        title: "t".into(),
        src: "x".into(),
    });
    p.cur = Some(0);
    p.audio_ready(0, tone_audio(30.0, 44100, 0.5));
    p.seek(5.0);
    p.pause();
    // enable tape mode
    p.toggle_tape();
    assert!(p.tape());
    p.wm = WheelMode::Seek;
    p.wheel_down();
    // positive angular velocity
    for _ in 0..10 {
        p.wheel_move(30.0, 0.016);
        p.tick(0.016);
        let mut b = vec![0f32; 256];
        p.eng.lock().unwrap().render(&mut b, 2);
    }
    let t = p.time();
    assert!(t > 5.0, "tape scrub should advance time, t={t}");
    p.wheel_up();
    p.tick(0.016);
}

#[test]
fn scratch_follows_platter_like_main() {
    let mut p = Player::new(48000);
    p.tracks.push(Track {
        title: "t".into(),
        src: "x".into(),
    });
    p.cur = Some(0);
    p.audio_ready(0, tone_audio(30.0, 44100, 0.5));
    p.pause();
    p.seek(5.0);
    p.wm = WheelMode::Scratch;
    p.wheel_down();
    p.wheel_move(200.0, 0.016); // +1s target
    for _ in 0..80 {
        let mut b = vec![0f32; 480 * 2];
        p.eng.lock().unwrap().render(&mut b, 2);
        p.tick(0.01);
    }
    assert!(
        (p.time() - 6.0).abs() < 0.15,
        "scratch t={} expected ~6",
        p.time()
    );
    p.wheel_up();
    p.tick(0.01);
}

#[test]
fn scratch_moving_is_audible() {
    let mut p = Player::new(48000);
    p.tracks.push(Track {
        title: "t".into(),
        src: "x".into(),
    });
    p.cur = Some(0);
    p.audio_ready(0, tone_audio(30.0, 44100, 0.5));
    p.seek(2.0);
    p.wm = WheelMode::Scratch;
    p.wheel_down();
    p.wheel_move(200.0, 0.016);
    p.tick(0.016);
    let mut peak = 0f32;
    for _ in 0..20 {
        p.wheel_move(20.0, 0.016);
        p.tick(0.016);
        let mut out = vec![0f32; 512];
        p.eng.lock().unwrap().render(&mut out, 2);
        peak = peak.max(out.iter().map(|x| x.abs()).fold(0f32, f32::max));
    }
    assert!(peak > 0.01, "scratch should be audible while moving, peak={peak}");
    p.wheel_up();
}
