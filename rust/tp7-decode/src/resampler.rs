//! Linear resampler for speed / reverse. Clean near 1×, gritty at extremes
//! (same character as the original granular worklet).

pub fn render_block(
    input: &[f32],
    channels: usize,
    pos: f64,
    rate: f64,
    out: &mut [f32],
) -> f64 {
    let frames_in = input.len() / channels.max(1);
    if frames_in == 0 || rate.abs() < 1e-9 {
        out.fill(0.0);
        return pos;
    }
    let out_frames = out.len() / channels.max(1);
    let mut p = pos;
    for i in 0..out_frames {
        let ip = p.floor() as isize;
        let frac = (p - ip as f64) as f32;
        for ch in 0..channels {
            let i0 = (ip.max(0) as usize).min(frames_in - 1) * channels + ch;
            let i1 = ((ip + 1).max(0) as usize).min(frames_in - 1) * channels + ch;
            let s = input[i0] + (input[i1] - input[i0]) * frac;
            out[i * channels + ch] = s;
        }
        p += rate;
        if p < 0.0 {
            p = 0.0;
        }
        if p >= frames_in as f64 {
            p = frames_in as f64;
        }
    }
    p
}
