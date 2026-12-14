//! Pitch shifter: two crossfading delay taps whose delay sweeps at (1 - ratio).
//! Port of the AudioWorklet in the web version; works for any ratio.
pub struct Shifter {
    b: [Vec<f32>; 2],
    w: usize,
    ph: f64,
    win: f64,
}

const N: usize = 16384;
const M: usize = N - 1;

impl Shifter {
    pub fn new(sample_rate: f64) -> Self {
        let win = (sample_rate * 0.06).round().max(512.0).min((N / 2) as f64);
        Shifter { b: [vec![0.0; N], vec![0.0; N]], w: 0, ph: 0.0, win }
    }
    pub fn clear(&mut self) {
        self.b[0].fill(0.0);
        self.b[1].fill(0.0);
    }
    /// Feed one stereo frame, get the shifted stereo frame. `r` = pitch ratio.
    #[inline]
    pub fn process(&mut self, l: f32, r_in: f32, r: f64) -> (f32, f32) {
        let w = self.w;
        self.b[0][w] = l;
        self.b[1][w] = r_in;
        let ph = self.ph;
        let g2 = (0.5 + 0.5 * (std::f64::consts::TAU * ph).cos()) as f32;
        let g1 = 1.0 - g2;
        let mut q = ph + 0.5;
        if q >= 1.0 {
            q -= 1.0;
        }
        let p1 = w as f64 - (ph * self.win + 1.0);
        let p2 = w as f64 - (q * self.win + 1.0);
        let tap = |b: &Vec<f32>, p: f64| -> f32 {
            let f = p.floor();
            let x = (p - f) as f32;
            let a = (f as i64 as usize) & M;
            let c = (a + 1) & M;
            b[a] * (1.0 - x) + b[c] * x
        };
        let o0 = g1 * tap(&self.b[0], p1) + g2 * tap(&self.b[0], p2);
        let o1 = g1 * tap(&self.b[1], p1) + g2 * tap(&self.b[1], p2);
        let inc = (1.0 - r) / self.win;
        let mut np = ph + inc;
        np -= np.floor();
        self.ph = np;
        self.w = (w + 1) & M;
        (o0, o1)
    }
}
