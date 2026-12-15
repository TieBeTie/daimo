//! Faster or slower speech at the same pitch, for every voice: the models always speak at their normal speed and
//! this stretches the sound afterwards. WSOLA (Verhelst and Roelands, ICASSP 1993), the algorithm Chrome uses for a
//! video's playback speed (media/filters/audio_renderer_algorithm.cc: 20 ms windows, a search around the nominal
//! position). Works on a stream: samples go in piece by piece and come out as soon as they are complete.

/// One stream of mono samples at one rate, stretched by `speed` (2.0 = twice as fast).
pub struct Stretch {
    speed: f64,
    n: usize,        // window length
    hop: usize,      // output hop, half the window
    search: usize,   // how far from the nominal position a window may move, each way
    window: Vec<f32>, // periodic Hann: with half overlap the windows sum to one
    inp: Vec<f32>,
    base: usize,  // absolute index of inp[0]
    nominal: f64, // absolute input position the next window is centred on before the search
    prev: Option<usize>, // absolute start of the previous window
    acc: Vec<f32>,       // the overlap being summed, `n` long
}

impl Stretch {
    pub fn new(rate: u32, speed: f64) -> Self {
        let n = ((rate as usize * 20) / 1000).max(32) & !1;
        let window = (0..n).map(|i| (0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / n as f64).cos()) as f32).collect();
        Self {
            speed: speed.max(f64::MIN_POSITIVE), // the session keeps it within config.json speed_range
            n,
            hop: n / 2,
            search: (rate as usize * 15) / 1000,
            window,
            inp: Vec::new(),
            base: 0,
            nominal: 0.0,
            prev: None,
            acc: vec![0.0; n],
        }
    }

    /// Normal speed: the samples pass untouched, with no delay.
    fn bypass(&self) -> bool {
        (self.speed - 1.0).abs() < 0.01
    }

    fn at(&self, abs: usize) -> &[f32] {
        &self.inp[abs - self.base..abs - self.base + self.n]
    }

    /// The window start near the nominal position whose sound continues the previous window best.
    fn best_start(&self, lo: usize, hi: usize, prev: usize) -> usize {
        let target = &self.inp[prev + self.hop - self.base..prev + self.hop - self.base + self.n];
        let score = |s: usize| {
            let c = self.at(s);
            let (mut dot, mut energy) = (0.0f32, 1e-9f32);
            for i in (0..self.n).step_by(2) {
                dot += c[i] * target[i];
                energy += c[i] * c[i];
            }
            dot / energy.sqrt()
        };
        // coarse steps first, then every sample around the best coarse one
        let mut best = (f32::MIN, lo);
        let mut s = lo;
        while s <= hi {
            let v = score(s);
            if v > best.0 {
                best = (v, s);
            }
            s += 4;
        }
        let (a, b) = (best.1.saturating_sub(3).max(lo), (best.1 + 3).min(hi));
        for s in a..=b {
            let v = score(s);
            if v > best.0 {
                best = (v, s);
            }
        }
        best.1
    }

    /// Takes the next samples and appends what is complete to `out`.
    pub fn push(&mut self, input: &[f32], out: &mut Vec<f32>) {
        if self.bypass() {
            out.extend_from_slice(input);
            return;
        }
        self.inp.extend_from_slice(input);
        let end = self.base + self.inp.len();
        loop {
            let nominal = self.nominal.round() as usize;
            let lo = nominal.saturating_sub(self.search).max(self.base);
            let hi = nominal + self.search;
            let start = match self.prev {
                None if nominal + self.n <= end => nominal,
                Some(prev) if hi + self.n <= end && prev + self.hop + self.n <= end => self.best_start(lo, hi, prev),
                _ => break,
            };
            for i in 0..self.n {
                self.acc[i] += self.window[i] * self.inp[start - self.base + i];
            }
            out.extend_from_slice(&self.acc[..self.hop]);
            self.acc.copy_within(self.hop.., 0);
            for v in &mut self.acc[self.n - self.hop..] {
                *v = 0.0;
            }
            self.prev = Some(start);
            self.nominal += self.hop as f64 * self.speed;
            // what no later window can reach any more is dropped
            let keep = (self.nominal as usize).saturating_sub(self.search).min(start + self.hop);
            if keep > self.base {
                self.inp.drain(..keep - self.base);
                self.base = keep;
            }
        }
    }

    /// The end of the stream: the overlap still held, fading out.
    pub fn finish(&mut self, out: &mut Vec<f32>) {
        if !self.bypass() {
            out.extend_from_slice(&self.acc[..self.hop]);
            self.acc.iter_mut().for_each(|v| *v = 0.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(rate: u32, hz: f32, secs: f32) -> Vec<f32> {
        (0..(rate as f32 * secs) as usize).map(|i| (2.0 * std::f32::consts::PI * hz * i as f32 / rate as f32).sin() * 0.5).collect()
    }

    fn zero_crossings(x: &[f32]) -> usize {
        x.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count()
    }

    #[test]
    fn faster_is_shorter_at_the_same_pitch() {
        let rate = 48_000;
        let x = tone(rate, 220.0, 2.0);
        let mut s = Stretch::new(rate, 1.7);
        let mut y = Vec::new();
        for piece in x.chunks(1000) {
            s.push(piece, &mut y);
        }
        s.finish(&mut y);
        let ratio = x.len() as f64 / y.len() as f64;
        assert!((ratio - 1.7).abs() < 0.05, "length ratio {ratio}");
        // the pitch: zero crossings per second stay at 220
        let mid = &y[y.len() / 4..3 * y.len() / 4];
        let hz = zero_crossings(mid) as f32 / (mid.len() as f32 / rate as f32);
        assert!((hz - 220.0).abs() < 5.0, "pitch {hz}");
        // and no clicks: neighbouring samples never jump more than the tone itself can
        let jump = mid.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
        assert!(jump < 0.03, "jump {jump}");
    }

    #[test]
    fn normal_speed_passes_untouched() {
        let x = tone(24_000, 300.0, 0.5);
        let mut s = Stretch::new(24_000, 1.0);
        let mut y = Vec::new();
        s.push(&x, &mut y);
        assert_eq!(x, y);
    }
}
