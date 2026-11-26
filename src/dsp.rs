//! Small DSP helpers: radix-2 FFT, log-spaced spectrum bars, EQ curve.

use std::f32::consts::PI;

/// VLC's 10 equalizer band centre frequencies (same layout as Winamp).
pub const EQ_FREQS: [f32; 10] = [60.0, 170.0, 310.0, 600.0, 1000.0, 3000.0, 6000.0, 12000.0, 14000.0, 16000.0];
pub const EQ_LABELS: [&str; 10] = ["60", "170", "310", "600", "1K", "3K", "6K", "12K", "14K", "16K"];

/// In-place iterative radix-2 FFT. `re.len()` must be a power of two.
pub fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let ang = -2.0 * PI / len as f32;
        let (wr, wi) = (ang.cos(), ang.sin());
        for start in (0..n).step_by(len) {
            let (mut cr, mut ci) = (1.0f32, 0.0f32);
            for k in 0..len / 2 {
                let a = start + k;
                let b = a + len / 2;
                let tr = re[b] * cr - im[b] * ci;
                let ti = re[b] * ci + im[b] * cr;
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
                let ncr = cr * wr - ci * wi;
                ci = cr * wi + ci * wr;
                cr = ncr;
            }
        }
        len <<= 1;
    }
}

/// Gain (dB) the equalizer applies at frequency `f`, interpolated on a log axis.
pub fn eq_gain_at(f: f32, preamp: f32, bands: &[f32; 10]) -> f32 {
    let lf = f.max(1.0).log2();
    let first = EQ_FREQS[0].log2();
    let last = EQ_FREQS[9].log2();
    let g = if lf <= first {
        bands[0]
    } else if lf >= last {
        bands[9]
    } else {
        let mut g = bands[9];
        for i in 0..9 {
            let (a, b) = (EQ_FREQS[i].log2(), EQ_FREQS[i + 1].log2());
            if lf >= a && lf <= b {
                let t = (lf - a) / (b - a);
                g = bands[i] + (bands[i + 1] - bands[i]) * t;
                break;
            }
        }
        g
    };
    g + preamp
}

pub struct Analyzer {
    n: usize,
    window: Vec<f32>,
    re: Vec<f32>,
    im: Vec<f32>,
}

impl Analyzer {
    pub fn new(n: usize) -> Self {
        let window = (0..n).map(|i| 0.5 - 0.5 * (2.0 * PI * i as f32 / (n - 1) as f32).cos()).collect();
        Analyzer { n, window, re: vec![0.0; n], im: vec![0.0; n] }
    }

    pub fn size(&self) -> usize {
        self.n
    }

    /// Compute `bars` log-spaced levels (0..1) from `samples` (len == n).
    /// The equalizer curve is applied so the display matches what is heard.
    pub fn bars(&mut self, samples: &[f32], rate: f32, bars: usize, eq: Option<(f32, &[f32; 10])>, out: &mut Vec<f32>) {
        out.clear();
        let n = self.n;
        for i in 0..n {
            self.re[i] = samples.get(i).copied().unwrap_or(0.0) * self.window[i];
            self.im[i] = 0.0;
        }
        fft(&mut self.re, &mut self.im);
        // Full-scale sine with a Hann window peaks at n/4.
        let norm = 4.0 / n as f32;
        let bin_hz = rate / n as f32;
        let (fmin, fmax) = (40.0f32, (rate / 2.0).min(16000.0));
        let ratio = (fmax / fmin).ln();
        for b in 0..bars {
            let f0 = fmin * (ratio * b as f32 / bars as f32).exp();
            let f1 = fmin * (ratio * (b + 1) as f32 / bars as f32).exp();
            let k0 = ((f0 / bin_hz).floor() as usize).max(1);
            let k1 = ((f1 / bin_hz).ceil() as usize).clamp(k0 + 1, n / 2);
            let mut m = 0.0f32;
            for k in k0..k1 {
                let v = (self.re[k] * self.re[k] + self.im[k] * self.im[k]).sqrt();
                m = m.max(v);
            }
            let mut db = 20.0 * (m * norm + 1e-9).log10();
            if let Some((pre, bands)) = eq {
                db += eq_gain_at((f0 * f1).sqrt(), pre, bands);
            }
            // -66 dB .. 0 dB  ->  0 .. 1
            out.push(((db + 66.0) / 66.0).clamp(0.0, 1.0));
        }
    }

    /// Level (0..1, -66..0 dB) of every FFT bin 0..n/2, EQ curve applied.
    pub fn spectrum(&mut self, samples: &[f32], rate: f32, eq: Option<(f32, &[f32; 10])>, out: &mut Vec<f32>) {
        out.clear();
        let n = self.n;
        for i in 0..n {
            self.re[i] = samples.get(i).copied().unwrap_or(0.0) * self.window[i];
            self.im[i] = 0.0;
        }
        fft(&mut self.re, &mut self.im);
        let norm = 4.0 / n as f32;
        let bin_hz = rate / n as f32;
        for k in 0..n / 2 {
            let m = (self.re[k] * self.re[k] + self.im[k] * self.im[k]).sqrt();
            let mut db = 20.0 * (m * norm + 1e-9).log10();
            if let Some((pre, bands)) = eq {
                db += eq_gain_at((k as f32 * bin_hz).max(1.0), pre, bands);
            }
            out.push(((db + 66.0) / 66.0).clamp(0.0, 1.0));
        }
    }
}

/// Group a per-bin spectrum (from `Analyzer::spectrum`) into `count`
/// log-spaced bands between `fmin` and `fmax` (max level in each band).
pub fn log_bands(mags: &[f32], rate: f32, count: usize, fmin: f32, fmax: f32, out: &mut Vec<f32>) {
    out.clear();
    if mags.is_empty() || count == 0 {
        out.resize(count, 0.0);
        return;
    }
    let bin_hz = rate / (mags.len() * 2) as f32;
    let ratio = (fmax / fmin).ln();
    for b in 0..count {
        let f0 = fmin * (ratio * b as f32 / count as f32).exp();
        let f1 = fmin * (ratio * (b + 1) as f32 / count as f32).exp();
        let k0 = ((f0 / bin_hz) as usize).clamp(1, mags.len() - 1);
        let k1 = ((f1 / bin_hz).ceil() as usize).clamp(k0 + 1, mags.len());
        out.push(mags[k0..k1].iter().copied().fold(0.0, f32::max));
    }
}

/// Tiny xorshift PRNG for shuffle (no external crates).
pub struct Rng(u64);
impl Rng {
    pub fn new() -> Self {
        Rng(crate::vlc::unique_id() | 1)
    }
    /// Uniform float in [0, 1).
    pub fn unit(&mut self) -> f32 {
        (self.below(1 << 24) as f32) / (1u32 << 24) as f32
    }
    pub fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n.max(1) as u64) as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fft_finds_sine() {
        let n = 1024;
        let mut re: Vec<f32> = (0..n).map(|i| (2.0 * PI * 64.0 * i as f32 / n as f32).sin()).collect();
        let mut im = vec![0.0; n];
        fft(&mut re, &mut im);
        let mags: Vec<f32> = (0..n / 2).map(|k| (re[k] * re[k] + im[k] * im[k]).sqrt()).collect();
        let peak = mags.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).unwrap().0;
        assert_eq!(peak, 64);
        assert!((mags[64] - n as f32 / 2.0).abs() < 1.0);
    }

    #[test]
    fn full_scale_sine_is_near_top() {
        let n = 2048;
        let mut a = Analyzer::new(n);
        let s: Vec<f32> = (0..n).map(|i| (2.0 * PI * 1000.0 * i as f32 / 32000.0).sin()).collect();
        let mut out = vec![];
        a.bars(&s, 32000.0, 20, None, &mut out);
        let max = out.iter().cloned().fold(0.0, f32::max);
        assert!(max > 0.95, "max {max}");
    }

    #[test]
    fn eq_interp() {
        let mut b = [0.0; 10];
        b[4] = 10.0;
        assert!((eq_gain_at(1000.0, 0.0, &b) - 10.0).abs() < 1e-3);
        assert!(eq_gain_at(800.0, 0.0, &b) > 0.0);
        assert_eq!(eq_gain_at(20.0, 2.0, &b), 2.0);
    }
}
