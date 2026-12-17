use std::sync::Arc;
use tp7_core::*;

const SR: u32 = 48000;
fn sine(freq: f64, secs: f64) -> Arc<Audio> {
    let n = (secs * SR as f64) as usize;
    let mut d = Vec::with_capacity(n * 2);
    for i in 0..n {
        let v = (std::f64::consts::TAU * freq * i as f64 / SR as f64).sin() as f32 * 0.5;
        d.push(v);
        d.push(v);
    }
    Arc::new(Audio::from_f32(2, SR, &d))
}
fn render(e: &mut Engine, secs: f64) -> Vec<f32> {
    let mut all = vec![];
    let mut left = (secs * SR as f64) as usize;
    while left > 0 {
        let n = left.min(512);
        let mut b = vec![0f32; n * 2];
        e.render(&mut b, 2);
        all.extend(b.chunks(2).map(|c| c[0]));
        left -= n;
    }
    all
}
/// frequency by upward zero crossings
fn freq(x: &[f32]) -> f64 {
    let mut c = 0;
    for w in x.windows(2) {
        if w[0] <= 0.0 && w[1] > 0.0 {
            c += 1;
        }
    }
    c as f64 / (x.len() as f64 / SR as f64)
}
fn eng(a: Arc<Audio>) -> Engine {
    let mut e = Engine::new(SR);
    e.vol = 1.0;
    e.set_audio(Some(a));
    e.on = true;
    e
}

#[test]
fn plain_playback_is_identity_pitch() {
    let mut e = eng(sine(440.0, 5.0));
    let x = render(&mut e, 1.0);
    assert!((freq(&x) - 440.0).abs() < 2.0, "{}", freq(&x));
    assert!((e.time() - 1.0).abs() < 0.001);
}
#[test]
fn varispeed_changes_pitch_and_position() {
    let mut e = eng(sine(440.0, 10.0));
    e.speed = 2.0;
    e.tape = true;
    render(&mut e, 0.1); // let the rate smoothing settle
    let t0 = e.time();
    let x = render(&mut e, 1.0);
    assert!((freq(&x) - 880.0).abs() < 8.0, "{}", freq(&x));
    assert!((e.time() - t0 - 2.0).abs() < 0.01);
}
#[test]
fn speed_with_pitch_kept_constant() {
    // not tape mode: speed changes tempo only, pitch stays 440
    let mut e = eng(sine(440.0, 10.0));
    e.speed = 2.0;
    render(&mut e, 0.3);
    let x = render(&mut e, 1.0);
    // not tape: plan keeps p = m = 1 so q = 1/2 and the shifter drops it an octave back
    assert!((freq(&x) - 440.0).abs() < 15.0, "{}", freq(&x));
}
#[test]
fn tape_mode_pitch_follows_speed() {
    let mut e = eng(sine(440.0, 10.0));
    e.speed = 2.0;
    e.tape = true;
    render(&mut e, 0.3);
    let x = render(&mut e, 1.0);
    assert!((freq(&x) - 880.0).abs() < 10.0, "{}", freq(&x));
}
#[test]
fn semitone_pitch_shift() {
    let mut e = eng(sine(440.0, 10.0));
    e.pst = 12.0;
    render(&mut e, 0.3);
    let x = render(&mut e, 1.0);
    assert!((freq(&x) - 880.0).abs() < 15.0, "{}", freq(&x));
    assert!((e.time() - 1.3).abs() < 0.01); // tempo untouched
    e.pst = -12.0;
    render(&mut e, 0.3);
    let x = render(&mut e, 1.0);
    assert!((freq(&x) - 220.0).abs() < 10.0, "{}", freq(&x));
}
#[test]
fn reverse_runs_backwards_and_ends() {
    let mut e = eng(sine(440.0, 2.0));
    e.rev = true;
    e.set_time(1.0);
    let x = render(&mut e, 0.5);
    assert!((e.time() - 0.5).abs() < 0.001);
    assert!((freq(&x) - 440.0).abs() < 3.0);
    render(&mut e, 1.0);
    assert!(!e.on);
    assert_eq!(e.ended, Some(false));
    assert_eq!(e.pos, 0.0);
}
#[test]
fn forward_end_is_reported() {
    let mut e = eng(sine(440.0, 0.5));
    render(&mut e, 1.0);
    assert!(!e.on);
    assert_eq!(e.ended, Some(true));
}
#[test]
fn extreme_speeds_are_finite() {
    for s in [0.001, 0.5, 100.0, 10000.0] {
        let mut e = eng(sine(440.0, 60.0));
        e.speed = s;
        e.tape = true;
        let x = render(&mut e, 0.2);
        assert!(x.iter().all(|v| v.is_finite() && v.abs() <= 1.0), "speed {s}");
    }
    let mut e = eng(sine(440.0, 5.0));
    e.pst = 240.0;
    let x = render(&mut e, 0.2);
    assert!(x.iter().all(|v| v.is_finite()));
}
#[test]
fn silent_when_paused() {
    let mut e = eng(sine(440.0, 1.0));
    e.on = false;
    assert!(render(&mut e, 0.1).iter().all(|v| *v == 0.0));
}
#[test]
fn volume_scales() {
    let mut e = eng(sine(440.0, 1.0));
    e.vol = 0.5;
    let x = render(&mut e, 0.2);
    let pk = x.iter().fold(0f32, |m, v| m.max(v.abs()));
    assert!((pk - 0.25).abs() < 0.02, "{pk}");
}
#[test]
fn different_source_rate_is_resampled() {
    let n = 44100 * 4;
    let d: Vec<f32> = (0..n).map(|i| (std::f64::consts::TAU * 440.0 * i as f64 / 44100.0).sin() as f32 * 0.5).collect();
    let a = Arc::new(Audio::from_f32(1, 44100, &d));
    let mut e = eng(a);
    let x = render(&mut e, 1.0);
    assert!((freq(&x) - 440.0).abs() < 3.0, "{}", freq(&x));
    assert!((e.time() - 1.0).abs() < 0.001);
}

// ---------- player ----------
fn tr(n: &str) -> Track {
    Track { title: n.into(), src: n.into() }
}
fn player_with(n: usize) -> Player {
    let mut p = Player::new(SR);
    p.seed(42);
    p.add_many((0..n).map(|i| tr(&format!("t{i}"))).collect(), false);
    p
}
fn finish_load(p: &mut Player) {
    if let Some(i) = p.want_load.take() {
        p.audio_ready(i, sine(440.0, 10.0));
    }
}
#[test]
fn playlist_steps_and_loop_modes() {
    let mut p = player_with(3);
    finish_load(&mut p);
    assert_eq!(p.cur, Some(0));
    assert!(p.playing());
    p.step(1);
    assert_eq!(p.cur, Some(1));
    p.step(1);
    p.step(1); // past the end, LOOP OFF
    assert_eq!(p.cur, None);
    p.load(2, true);
    p.lm = LoopMode::All;
    p.step(1);
    assert_eq!(p.cur, Some(0));
    p.step(-1);
    assert_eq!(p.cur, Some(2));
}
#[test]
fn shuffle_plays_every_track_once_per_round_and_prev_goes_back() {
    let mut p = player_with(5);
    finish_load(&mut p);
    p.lm = LoopMode::Shuffle;
    let mut seen = vec![p.cur.unwrap()];
    for _ in 0..4 {
        p.step(1);
        seen.push(p.cur.unwrap());
    }
    let mut s = seen.clone();
    s.sort();
    s.dedup();
    assert_eq!(s.len(), 5, "{seen:?}");
    p.step(-1);
    assert_eq!(p.cur.unwrap(), seen[3]);
}
#[test]
fn auto_advance_and_loop_one() {
    let mut p = player_with(2);
    finish_load(&mut p);
    p.lm = LoopMode::One;
    p.seek(9.999);
    for _ in 0..400 {
        let mut b = vec![0f32; 512 * 2];
        p.eng.lock().unwrap().render(&mut b, 2);
        p.tick(0.01);
    }
    assert_eq!(p.cur, Some(0));
    assert!(p.playing(), "loop one restarts");
    p.lm = LoopMode::Off;
    p.seek(9.999);
    for _ in 0..400 {
        let mut b = vec![0f32; 512 * 2];
        p.eng.lock().unwrap().render(&mut b, 2);
        p.tick(0.01);
    }
    assert_eq!(p.cur, Some(1), "auto-advance");
}
#[test]
fn cues_and_ab_loop() {
    let mut p = player_with(1);
    finish_load(&mut p);
    p.pause();
    p.seek(2.0);
    p.add_cue();
    p.seek(5.0);
    p.add_cue();
    p.seek(5.1);
    p.add_cue(); // within 0.25 s: no duplicate
    assert_eq!(p.cues, vec![2.0, 5.0]);
    p.seek(0.0);
    p.jump_cue(1);
    assert!((p.time() - 2.0).abs() < 0.01);
    p.jump_cue(1);
    assert!((p.time() - 5.0).abs() < 0.01);
    p.jump_cue(-1);
    assert!((p.time() - 2.0).abs() < 0.01);
    // A-B
    p.seek(1.0);
    p.ab_click();
    p.seek(1.5);
    p.ab_click();
    assert_eq!(p.ab, player::Ab::On);
    p.seek(1.0);
    p.play();
    for _ in 0..300 {
        let mut b = vec![0f32; 480 * 2];
        p.eng.lock().unwrap().render(&mut b, 2);
        p.tick(0.01);
        assert!(p.time() <= 1.6, "t={}", p.time());
    }
}
#[test]
fn tape_stop_slows_to_a_halt_then_winds_up() {
    let mut p = player_with(1);
    finish_load(&mut p);
    p.tape_stop = true;
    assert!(p.playing());
    p.toggle(false);
    let mut last_mm = 1.0;
    for i in 0..130 {
        let mut b = vec![0f32; 480 * 2];
        p.eng.lock().unwrap().render(&mut b, 2);
        p.tick(0.01);
        let mm = p.eng.lock().unwrap().mm;
        if i < 90 {
            assert!(mm <= last_mm + 1e-9);
        }
        last_mm = mm;
    }
    assert!(!p.playing(), "paused after the spin-down");
    assert_eq!(p.eng.lock().unwrap().mm, 1.0);
    p.toggle(false);
    assert!(p.playing());
    for _ in 0..100 {
        p.tick(0.01);
    }
    assert_eq!(p.eng.lock().unwrap().mm, 1.0);
}
#[test]
fn lever_shuttles_and_springs_back() {
    let mut p = player_with(1);
    finish_load(&mut p);
    p.pause();
    p.seek(5.0);
    p.lever = 1.0; // rewind
    p.tick(0.016);
    assert!(p.playing());
    for _ in 0..100 {
        let mut b = vec![0f32; 480 * 2];
        p.eng.lock().unwrap().render(&mut b, 2);
        p.tick(0.01);
    }
    assert!(p.time() < 3.0, "rewinding, t={}", p.time());
    p.lever = 0.0;
    p.tick(0.016);
    assert!(!p.playing(), "was paused before: pauses again");
}
#[test]
fn scratch_follows_the_platter() {
    let mut p = player_with(1);
    finish_load(&mut p);
    p.pause();
    p.seek(5.0);
    p.wm = WheelMode::Scratch;
    p.wheel_down();
    p.wheel_move(200.0, 0.016); // 200 deg = 1 s forward
    for _ in 0..80 {
        let mut b = vec![0f32; 480 * 2];
        p.eng.lock().unwrap().render(&mut b, 2);
        p.tick(0.01);
    }
    assert!((p.time() - 6.0).abs() < 0.1, "t={}", p.time());
    p.wheel_up();
    p.tick(0.01);
    assert!(!p.playing());
}
#[test]
fn wheel_speed_mode_and_limits() {
    let mut p = player_with(1);
    finish_load(&mut p);
    p.wm = WheelMode::Speed;
    p.wheel_down();
    p.wheel_move(360.0, 0.01);
    assert!((p.speed() - 2.0).abs() < 0.01);
    p.set_speed(1e9);
    assert_eq!(p.speed(), 1e4);
    p.set_speed(0.0);
    assert_eq!(p.speed(), 0.001);
    p.set_pitch(1000.0);
    assert_eq!(p.pitch(), 240.0);
}

/// render `n` 10 ms blocks, turning the wheel by `deg` before each; returns the loudest sample
fn turn(p: &mut tp7_core::Player, n: usize, deg: f64) -> f32 {
    let mut peak = 0f32;
    for _ in 0..n {
        if deg != 0.0 {
            p.wheel_move(deg, 0.01);
        }
        p.tick(0.01);
        let mut b = vec![0f32; 480 * 2];
        p.eng.lock().unwrap().render(&mut b, 2);
        peak = b.iter().fold(peak, |m, v| m.max(v.abs()));
    }
    peak
}
#[test]
fn scratch_is_audible_both_ways_and_silent_when_held() {
    let mut p = player_with(1);
    finish_load(&mut p);
    p.seek(5.0);
    p.wm = WheelMode::Scratch;
    p.wheel_down();
    assert!(turn(&mut p, 50, 2.0) > 0.1, "forwards is silent");
    assert!((p.time() - 5.5).abs() < 0.1, "t={}", p.time());
    assert!(turn(&mut p, 100, -2.0) > 0.1, "backwards is silent");
    assert!((p.time() - 4.5).abs() < 0.1, "t={}", p.time());
    turn(&mut p, 40, 0.0);
    assert_eq!(turn(&mut p, 10, 0.0), 0.0, "a held record is silent");
    p.wheel_up();
    assert!(turn(&mut p, 10, 0.0) > 0.1, "resumes after letting go");
    assert!(p.playing());
}
#[test]
fn tape_mode_wheel_scrubs_audibly() {
    let mut p = player_with(1);
    finish_load(&mut p);
    p.pause();
    p.seek(5.0);
    p.toggle_tape();
    p.wheel_down();
    assert!(turn(&mut p, 50, 0.6) > 0.1, "60 deg/s = 2x forwards");
    assert!(p.time() > 5.5, "t={}", p.time());
    let t = p.time();
    assert!(turn(&mut p, 50, -0.6) > 0.1, "backwards is audible");
    assert!(p.time() < t - 0.5, "t={}", p.time());
    p.wheel_up();
    turn(&mut p, 2, 0.0);
    assert!(!p.playing(), "was paused, stays paused");
}
#[test]
fn seek_mode_wheel_moves_the_playhead() {
    let mut p = player_with(1);
    finish_load(&mut p);
    p.pause();
    p.seek(5.0);
    p.wheel_down();
    p.wheel_move(12.0, 0.01);
    p.tick(0.01);
    assert!((p.time() - 6.0).abs() < 0.01);
    p.wheel_up();
}
