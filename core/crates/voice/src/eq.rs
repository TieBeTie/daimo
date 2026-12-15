//! A voice equalizer for the speech before it plays, set by the spectrum of the Silero voice: a high-pass takes the
//! rumble under 60 Hz, the low end and the body are lifted, the hiss above 7 kHz is lowered, then a soft limiter.
//! Biquad filters (RBJ cookbook): a few operations per sample, far below a millisecond a sentence.

#[derive(Clone, Copy)]
struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl Biquad {
    fn normalized(b0: f64, b1: f64, b2: f64, a0: f64, a1: f64, a2: f64) -> Self {
        Self {
            b0: (b0 / a0) as f32,
            b1: (b1 / a0) as f32,
            b2: (b2 / a0) as f32,
            a1: (a1 / a0) as f32,
            a2: (a2 / a0) as f32,
            z1: 0.0,
            z2: 0.0,
        }
    }

    fn low_shelf(rate: f64, freq: f64, gain_db: f64) -> Self {
        let a = 10f64.powf(gain_db / 40.0);
        let w = 2.0 * std::f64::consts::PI * freq / rate;
        let (sin, cos) = w.sin_cos();
        let alpha = sin / 2.0 * 2f64.sqrt(); // shelf slope 1
        let t = 2.0 * a.sqrt() * alpha;
        Self::normalized(
            a * ((a + 1.0) - (a - 1.0) * cos + t),
            2.0 * a * ((a - 1.0) - (a + 1.0) * cos),
            a * ((a + 1.0) - (a - 1.0) * cos - t),
            (a + 1.0) + (a - 1.0) * cos + t,
            -2.0 * ((a - 1.0) + (a + 1.0) * cos),
            (a + 1.0) + (a - 1.0) * cos - t,
        )
    }

    fn high_pass(rate: f64, freq: f64, q: f64) -> Self {
        let w = 2.0 * std::f64::consts::PI * freq / rate;
        let (sin, cos) = w.sin_cos();
        let alpha = sin / (2.0 * q);
        Self::normalized(
            (1.0 + cos) / 2.0,
            -(1.0 + cos),
            (1.0 + cos) / 2.0,
            1.0 + alpha,
            -2.0 * cos,
            1.0 - alpha,
        )
    }

    fn high_shelf(rate: f64, freq: f64, gain_db: f64) -> Self {
        let a = 10f64.powf(gain_db / 40.0);
        let w = 2.0 * std::f64::consts::PI * freq / rate;
        let (sin, cos) = w.sin_cos();
        let alpha = sin / 2.0 * 2f64.sqrt();
        let t = 2.0 * a.sqrt() * alpha;
        Self::normalized(
            a * ((a + 1.0) + (a - 1.0) * cos + t),
            -2.0 * a * ((a - 1.0) + (a + 1.0) * cos),
            a * ((a + 1.0) + (a - 1.0) * cos - t),
            (a + 1.0) - (a - 1.0) * cos + t,
            2.0 * ((a - 1.0) - (a + 1.0) * cos),
            (a + 1.0) - (a - 1.0) * cos - t,
        )
    }

    fn peaking(rate: f64, freq: f64, q: f64, gain_db: f64) -> Self {
        let a = 10f64.powf(gain_db / 40.0);
        let w = 2.0 * std::f64::consts::PI * freq / rate;
        let (sin, cos) = w.sin_cos();
        let alpha = sin / (2.0 * q);
        Self::normalized(
            1.0 + alpha * a,
            -2.0 * cos,
            1.0 - alpha * a,
            1.0 + alpha / a,
            -2.0 * cos,
            1.0 - alpha / a,
        )
    }

    fn run(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
}

/// A soft echo: a delay line with feedback, the repeats darkened by a one-pole low-pass so they stay behind the voice.
struct Echo {
    line: Vec<f32>,
    pos: usize,
    feedback: f32,
    wet: f32,
    dark: f32,
    lp: f32,
}

impl Echo {
    fn new(rate: u32) -> Self {
        Self {
            line: vec![0.0; (rate as f32 * 0.12) as usize], // 120 ms between repeats
            pos: 0,
            feedback: 0.3,
            wet: 0.0, // off: at 48 kHz the voice is clean, the echo only made it sound like a barrel
            dark: 0.35, // the higher, the darker the repeats
            lp: 0.0,
        }
    }

    fn run(&mut self, x: f32) -> f32 {
        let d = self.line[self.pos];
        self.lp += (d - self.lp) * (1.0 - self.dark);
        self.line[self.pos] = x + self.feedback * self.lp;
        self.pos = (self.pos + 1) % self.line.len();
        x + self.wet * d
    }
}

struct Comb {
    buf: Vec<f32>,
    pos: usize,
    store: f32,
    feedback: f32,
    damp: f32,
}

impl Comb {
    fn run(&mut self, x: f32) -> f32 {
        let out = self.buf[self.pos];
        self.store = out * (1.0 - self.damp) + self.store * self.damp;
        self.buf[self.pos] = x + self.store * self.feedback;
        self.pos = (self.pos + 1) % self.buf.len();
        out
    }
}

struct Allpass {
    buf: Vec<f32>,
    pos: usize,
}

impl Allpass {
    fn run(&mut self, x: f32) -> f32 {
        let held = self.buf[self.pos];
        self.buf[self.pos] = x + held * 0.5;
        self.pos = (self.pos + 1) % self.buf.len();
        held - x
    }
}

/// A small room (the Freeverb scheme): four damped combs in parallel, two all-pass filters after them.
/// Unlike one repeating delay it has no single pitch of its own, so it does not ring like a barrel.
struct Room {
    combs: Vec<Comb>,
    allpass: Vec<Allpass>,
    wet: f32,
}

impl Room {
    fn new(rate: u32, size: f32, damp: f32, wet: f32) -> Self {
        let k = rate as f32 / 44_100.0;
        let mk = |n: f32| vec![0.0; ((n * k) as usize).max(1)];
        Self {
            combs: [1116.0, 1188.0, 1277.0, 1356.0]
                .iter()
                .map(|n| Comb { buf: mk(*n), pos: 0, store: 0.0, feedback: size, damp })
                .collect(),
            allpass: [556.0, 441.0].iter().map(|n| Allpass { buf: mk(*n), pos: 0 }).collect(),
            wet,
        }
    }

    fn run(&mut self, x: f32) -> f32 {
        let input = x * 0.1;
        let mut sum = 0.0;
        for c in &mut self.combs {
            sum += c.run(input);
        }
        for a in &mut self.allpass {
            sum = a.run(sum);
        }
        x + self.wet * sum
    }
}

pub struct VoiceEq {
    bands: [Biquad; 6],
    echo: Echo,
    room: Room,
    gain: f32,
}

impl VoiceEq {
    /// For speech of the given sample rate.
    pub fn new(rate: u32) -> Self {
        let r = rate as f64;
        Self {
            bands: [
                Biquad::high_pass(r, 60.0, 0.707),     // the rumble under the voice
                Biquad::low_shelf(r, 230.0, 5.0),      // the low end the voice lacks
                Biquad::peaking(r, 420.0, 0.9, -3.0),  // the muddiness
                Biquad::peaking(r, 3000.0, 0.9, 1.5),  // a little clarity, softer than before
                Biquad::peaking(r, 5200.0, 1.5, -5.0), // the sharp "s" and the buzz of the voice
                Biquad::high_shelf(r, 5000.0, -12.0),  // the hiss and the rattle above
            ],
            echo: Echo::new(rate),
            room: Room::new(rate, 0.8, 0.5, 0.0),
            gain: 0.6, // headroom for the lifted bands
        }
    }

    /// Echo (delay in ms, feedback, level, darkness of the repeats) and a small room (size, damping, level).
    pub fn set_space(&mut self, rate: u32, echo: (f32, f32, f32, f32), room: (f32, f32, f32)) {
        self.echo = Echo::new(rate);
        self.echo.line = vec![0.0; ((rate as f32 * echo.0 / 1000.0) as usize).max(1)];
        self.echo.feedback = echo.1;
        self.echo.wet = echo.2;
        self.echo.dark = echo.3;
        self.room = Room::new(rate, room.0, room.1, room.2);
    }

    /// How much of the upper voice is taken away: the dip at 5.2 kHz and the shelf from the given frequency, both in dB.
    pub fn set_treble(&mut self, rate: u32, notch_db: f64, shelf_hz: f64, shelf_db: f64) {
        let r = rate as f64;
        self.bands[4] = Biquad::peaking(r, 5200.0, 1.5, notch_db);
        self.bands[5] = Biquad::high_shelf(r, shelf_hz, shelf_db);
    }

    /// Only a bass and a treble control over the plain voice (dB, below 230 Hz and above 4.5 kHz), no other shaping.
    pub fn bass_treble(rate: u32, bass_db: f64, treble_db: f64) -> Self {
        let r = rate as f64;
        let mut eq = Self::new(rate);
        eq.bands[1] = Biquad::low_shelf(r, 230.0, bass_db);
        eq.bands[2] = Biquad::peaking(r, 420.0, 0.9, 0.0);
        eq.bands[3] = Biquad::peaking(r, 3000.0, 0.9, 0.0);
        eq.bands[4] = Biquad::peaking(r, 5200.0, 1.5, 0.0);
        eq.bands[5] = Biquad::high_shelf(r, 4500.0, treble_db);
        eq.gain = 0.7;
        eq
    }

    /// The curve before it was softened, without echo: for hearing the difference.
    pub fn previous(rate: u32) -> Self {
        let r = rate as f64;
        let mut eq = Self::new(rate);
        eq.bands[3] = Biquad::peaking(r, 3000.0, 0.9, 3.0);
        eq.bands[4] = Biquad::peaking(r, 5500.0, 2.0, -3.0);
        eq.bands[5] = Biquad::high_shelf(r, 6500.0, -10.0);
        eq.echo.wet = 0.0;
        eq.room.wet = 0.0;
        eq
    }

    /// The filters keep their state between calls, so the sentence goes in as many pieces as it comes.
    pub fn process(&mut self, samples: &mut [f32]) {
        for s in samples {
            let mut x = *s * self.gain;
            for b in &mut self.bands {
                x = b.run(x);
            }
            *s = limit(self.room.run(self.echo.run(x)));
        }
    }

    /// What the echo still sounds after the speech has ended: the given time of silence run through it.
    pub fn tail(&mut self, rate: u32, seconds: f32) -> Vec<f32> {
        if self.echo.wet == 0.0 && self.room.wet == 0.0 {
            return Vec::new(); // nothing rings, nothing to wait for
        }
        let mut out = vec![0.0; (rate as f32 * seconds) as usize];
        self.process(&mut out);
        let n = out.len();
        for (i, v) in out.iter_mut().enumerate() {
            *v *= 1.0 - i as f32 / n as f32; // fades out, so the cut is not heard
        }
        out
    }
}

/// Linear below 0.8, then bends smoothly to 1.0: no hard clipping.
fn limit(x: f32) -> f32 {
    let a = x.abs();
    if a <= 0.8 {
        x
    } else {
        x.signum() * (0.8 + 0.2 * ((a - 0.8) / 0.2).tanh())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dry(rate: u32) -> VoiceEq {
        let mut eq = VoiceEq::new(rate);
        eq.echo.wet = 0.0;
        eq.room.wet = 0.0;
        eq
    }

    fn sine(freq: f32, rate: u32, n: usize) -> Vec<f32> {
        (0..n).map(|i| 0.2 * (2.0 * std::f32::consts::PI * freq * i as f32 / rate as f32).sin()).collect()
    }

    fn level(x: &[f32]) -> f32 {
        let tail = &x[x.len() / 2..];
        (tail.iter().map(|v| v * v).sum::<f32>() / tail.len() as f32).sqrt()
    }

    #[test]
    fn the_low_end_and_the_clarity_rise_over_the_middle_of_the_range() {
        let rate = 24_000;
        let mut gain = |f: f32| {
            let x = sine(f, rate, 24_000);
            let mut y = x.clone();
            dry(rate).process(&mut y);
            level(&y) / level(&x)
        };
        assert!(gain(120.0) > 1.3 * gain(1000.0), "the low end is lifted over the 1 kHz middle");
        assert!(gain(3000.0) > 0.7 * gain(1000.0), "the speech band is kept, only softened");
    }

    #[test]
    fn the_hiss_and_the_rumble_go_down() {
        let rate = 24_000;
        let gain = |f: f32| {
            let x = sine(f, rate, 24_000);
            let mut y = x.clone();
            dry(rate).process(&mut y);
            level(&y) / level(&x)
        };
        assert!(gain(10_000.0) < 0.4 * gain(1000.0), "the hiss is lowered");
        assert!(gain(30.0) < 0.5 * gain(200.0), "the rumble is lowered");
    }

    #[test]
    fn loud_speech_stays_below_full_scale() {
        let mut x = sine(300.0, 24_000, 4_800).iter().map(|v| v * 5.0).collect::<Vec<_>>();
        VoiceEq::new(24_000).process(&mut x);
        assert!(x.iter().all(|v| v.abs() <= 1.0));
    }

    #[test]
    fn the_echo_repeats_a_click_later_and_fades() {
        let rate = 24_000;
        let mut x = vec![0.0; 24_000];
        x[0] = 0.5;
        let mut eq = VoiceEq::new(rate);
        eq.set_space(rate, (120.0, 0.3, 0.16, 0.35), (0.8, 0.5, 0.0));
        eq.process(&mut x);
        let at = |i: usize| x[i - 20..i + 20].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        let first = at(2_880); // 120 ms after the click
        assert!(first > 0.001, "the echo sounds");
        assert!(at(5_760) < first, "the second repeat is quieter");
        assert!(eq.tail(rate, 0.3).iter().all(|v| v.abs() <= 1.0));
    }

    #[test]
    fn silence_stays_silence() {
        let mut x = vec![0.0; 1000];
        VoiceEq::new(24_000).process(&mut x);
        assert!(x.iter().all(|v| *v == 0.0));
    }
}
