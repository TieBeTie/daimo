//! Takes the speakers' sound out of the microphone, so the tutor can be talked to without headphones: a port of
//! voice/echo.py. DTLN-aec (Westhausen and Meyer, ICASSP 2021 AEC Challenge, models in voice/models/dtln_aec, MIT)
//! subtracts what the computer plays, recorded by WASAPI loopback of the default output, from the microphone.
//!
//! The network wants the speakers' sound a little ahead of its echo (25 ms was best), so the offset between the two
//! streams is measured from the sound itself whenever the speakers play (GCC with the cross spectrum divided by its
//! magnitude to the power 0.6). The same measure tells headphones: the computer plays and the microphone hears none
//! of it; then the network rests and the microphone passes as it is.

use std::path::Path;
use std::sync::{Arc, Mutex};

use rustfft::num_complex::Complex32;
use rustfft::{Fft, FftPlanner};

use crate::tflite::{Interpreter, Runtime};

pub const BLOCK: usize = 512;
pub const SHIFT: usize = 128;
const BINS: usize = BLOCK / 2 + 1;

/// DTLN-aec run block by block: 128 new samples of the microphone and of the speakers in, 128 cleaned out, 24 ms
/// later than they came in.
pub struct Dtln {
    nets: Nets,
    mic: Vec<f32>,
    refs: Vec<f32>,
    out: Vec<f32>,
    fwd: Arc<dyn Fft<f32>>,
    inv: Arc<dyn Fft<f32>>,
}

/// The two networks: on candle from their safetensors, or the published graphs through LiteRT with their states.
enum Nets {
    Candle(Box<crate::dtln_net::Net>),
    Lite { i1: Interpreter, i2: Interpreter, s1: Vec<f32>, s2: Vec<f32> },
}

impl Dtln {
    /// The networks of the folder `models`: its safetensors when it is there, else the graphs through the library `litert`.
    pub fn new(models: &Path, litert: &Path) -> Result<Self, String> {
        let file = models.join("dtln_aec_128.safetensors");
        if file.is_file() {
            return Self::candle(&file);
        }
        Self::lite(models, litert)
    }

    pub fn candle(file: &Path) -> Result<Self, String> {
        let net = crate::dtln_net::Net::load(file).map_err(|e| format!("{}: {e}", file.display()))?;
        Ok(Self::with(Nets::Candle(Box::new(net))))
    }

    pub fn lite(models: &Path, litert: &Path) -> Result<Self, String> {
        let rt = Runtime::load(litert)?;
        let i1 = rt.interpreter(&models.join("dtln_aec_128_1.tflite"), 1)?;
        let i2 = rt.interpreter(&models.join("dtln_aec_128_2.tflite"), 1)?;
        // inputs, in the order of the authors' run_aec.py: the microphone, the states, the speakers
        let (s1, s2) = (vec![0.0; i1.inputs[1]], vec![0.0; i2.inputs[1]]);
        Ok(Self::with(Nets::Lite { i1, i2, s1, s2 }))
    }

    fn with(nets: Nets) -> Self {
        let mut planner = FftPlanner::new();
        Self {
            nets,
            mic: vec![0.0; BLOCK],
            refs: vec![0.0; BLOCK],
            out: vec![0.0; BLOCK],
            fwd: planner.plan_fft_forward(BLOCK),
            inv: planner.plan_fft_inverse(BLOCK),
        }
    }

    pub fn reset(&mut self) {
        for v in [&mut self.mic, &mut self.refs, &mut self.out] {
            v.fill(0.0);
        }
        match &mut self.nets {
            Nets::Candle(net) => net.reset(),
            Nets::Lite { s1, s2, .. } => {
                s1.fill(0.0);
                s2.fill(0.0);
            }
        }
    }

    fn rfft(&self, x: &[f32]) -> Vec<Complex32> {
        let mut buf: Vec<Complex32> = x.iter().map(|&v| Complex32::new(v, 0.0)).collect();
        self.fwd.process(&mut buf);
        buf.truncate(BINS);
        buf
    }

    fn irfft(&self, spec: &[Complex32]) -> Vec<f32> {
        let mut buf = vec![Complex32::new(0.0, 0.0); BLOCK];
        buf[..BINS].copy_from_slice(spec);
        for k in 1..BLOCK - BINS + 1 {
            buf[BLOCK - k] = spec[k].conj();
        }
        self.inv.process(&mut buf);
        buf.iter().map(|c| c.re / BLOCK as f32).collect()
    }

    pub fn block(&mut self, mic: &[f32], refs: &[f32]) -> Result<Vec<f32>, String> {
        self.mic.copy_within(SHIFT.., 0);
        self.mic[BLOCK - SHIFT..].copy_from_slice(mic);
        self.refs.copy_within(SHIFT.., 0);
        self.refs[BLOCK - SHIFT..].copy_from_slice(refs);
        let spec = self.rfft(&self.mic);
        let mag: Vec<f32> = spec.iter().map(|c| c.norm()).collect();
        let ref_mag: Vec<f32> = self.rfft(&self.refs).iter().map(|c| c.norm()).collect();
        let mask = match &mut self.nets {
            Nets::Candle(net) => net.mask(&mag, &ref_mag).map_err(|e| e.to_string())?,
            Nets::Lite { i1, s1, .. } => lite_step(i1, s1, &mag, &ref_mag)?,
        };
        let masked: Vec<Complex32> = spec.iter().zip(&mask).map(|(c, m)| c * *m).collect();
        let frame_in = self.irfft(&masked);
        let frame = match &mut self.nets {
            Nets::Candle(net) => net.frame(&frame_in, &self.refs).map_err(|e| e.to_string())?,
            Nets::Lite { i2, s2, .. } => lite_step(i2, s2, &frame_in, &self.refs)?,
        };
        self.out.copy_within(SHIFT.., 0);
        self.out[BLOCK - SHIFT..].fill(0.0);
        for (o, f) in self.out.iter_mut().zip(&frame) {
            *o += f;
        }
        Ok(self.out[..SHIFT].to_vec())
    }
}

/// One run of a graph: the microphone and the speakers in, as much as the microphone gave out; its states go on.
fn lite_step(net: &mut Interpreter, states: &mut [f32], mic: &[f32], refs: &[f32]) -> Result<Vec<f32>, String> {
    net.set(0, mic);
    net.set(1, states);
    net.set(2, refs);
    net.invoke()?;
    let mut out = vec![0.0; mic.len()];
    net.get(0, &mut out);
    net.get(1, states);
    Ok(out)
}

/// By how many samples the microphone hears the speakers later, and how sure that is: the peak over the median of
/// the correlation. An echo gives 26 and more (quiet speakers) to 130 and more (loud ones), no echo up to 12.
pub fn gcc_offset(mic: &[f32], refs: &[f32], max_lag: usize) -> (i64, f32) {
    let n = (mic.len() + refs.len()).next_power_of_two();
    let mut planner = FftPlanner::<f32>::new();
    let (fwd, inv) = (planner.plan_fft_forward(n), planner.plan_fft_inverse(n));
    let spectrum = |x: &[f32]| {
        let mut b = vec![Complex32::new(0.0, 0.0); n];
        for (d, s) in b.iter_mut().zip(x) {
            d.re = *s;
        }
        fwd.process(&mut b);
        b
    };
    let (m, r) = (spectrum(mic), spectrum(refs));
    let mut cross: Vec<Complex32> = m.iter().zip(&r).map(|(a, b)| a * b.conj()).collect();
    for c in cross.iter_mut() {
        *c /= (c.norm() + 1e-12).powf(0.6);
    }
    inv.process(&mut cross);
    let cc: Vec<f32> = cross.iter().map(|c| (c.re / n as f32).abs()).collect();
    let window: Vec<f32> = cc[n - max_lag..].iter().chain(&cc[..=max_lag]).copied().collect();
    let (k, peak) = window.iter().enumerate().fold((0, f32::MIN), |b, (i, &v)| if v > b.1 { (i, v) } else { b });
    let mut sorted = window.clone();
    sorted.sort_by(f32::total_cmp);
    let n_ = sorted.len();
    let median = if n_ % 2 == 1 { sorted[n_ / 2] } else { (sorted[n_ / 2 - 1] + sorted[n_ / 2]) / 2.0 };
    (k as i64 - max_lag as i64, peak / (median + 1e-12))
}

/// What the speakers played, kept for a few seconds and counted from the start of the stream.
#[derive(Default)]
pub struct RefStream {
    samples: Vec<f32>,
    start: i64, // the number of the first kept sample
}

const SAMPLE_RATE: usize = 16_000;
const HISTORY: usize = 8 * SAMPLE_RATE;

impl RefStream {
    pub fn feed(&mut self, x: &[f32]) {
        self.samples.extend_from_slice(x);
        let extra = self.samples.len().saturating_sub(HISTORY);
        if extra > 0 {
            self.samples.drain(..extra);
            self.start += extra as i64;
        }
    }

    /// Samples a..b, zeros where they are older than the history or not recorded yet; and where the stream ends.
    pub fn range(&self, a: i64, b: i64) -> (Vec<f32>, i64) {
        let mut out = vec![0.0; (b - a).max(0) as usize];
        let end = self.start + self.samples.len() as i64;
        let (lo, hi) = (a.max(self.start), b.min(end));
        if hi > lo {
            let src = &self.samples[(lo - self.start) as usize..(hi - self.start) as usize];
            out[(lo - a) as usize..(hi - a) as usize].copy_from_slice(src);
        }
        (out, end)
    }

    /// How loud the computer plays now: the RMS of the newest tenth of a second.
    pub fn level(&self) -> f32 {
        let tail = &self.samples[self.samples.len().saturating_sub(SAMPLE_RATE / 10)..];
        if tail.is_empty() {
            0.0
        } else {
            (tail.iter().map(|x| x * x).sum::<f32>() / tail.len() as f32).sqrt()
        }
    }

    /// The stream began anew (another output device): its first sample comes `at` on the microphone's count.
    pub fn restart(&mut self, at: i64) {
        self.samples.clear();
        self.start = at;
    }
}

/// clean(new microphone samples) gives back the microphone without the speakers' sound. The microphone samples are
/// counted from start(), the speakers' too; an echo of speakers' sample j is microphone sample j + offset.
pub struct EchoCanceller {
    net: Dtln,
    pub refs: Arc<Mutex<RefStream>>,
    lead: i64,
    offset: i64,
    offset0: i64,
    pub active: bool, // the network runs; false: the microphone does not hear the speakers, it passes as is
    pub last_sure: f32,
    mic: Vec<f32>,
    mic_n: i64,
    mic_hist: Vec<f32>,
    since_measure: usize,
    estimates: Vec<i64>,
    quiet_windows: u32,
    log: Box<dyn Fn(&str) + Send>,
}

const WINDOW: usize = 4 * SAMPLE_RATE;
const MAX_LAG: usize = SAMPLE_RATE * 6 / 10;
const PLAYING: f32 = 0.005;
const SURE_ON: f32 = 18.0;
const SURE_OFF: f32 = 12.0;
const SILENT_MIC: f32 = 0.03;

fn tenths(x: &[f32]) -> Vec<f32> {
    x.chunks_exact(1600).map(|c| (c.iter().map(|v| v * v).sum::<f32>() / 1600.0).sqrt()).collect()
}

impl EchoCanceller {
    /// lead_ms, offset_ms: config.json echo_lead_ms, echo_offset_ms.
    pub fn new(net: Dtln, lead_ms: f64, offset_ms: f64, log: Box<dyn Fn(&str) + Send>) -> Self {
        let ms = |v: f64| (v * SAMPLE_RATE as f64 / 1000.0) as i64;
        Self {
            net,
            refs: Arc::new(Mutex::new(RefStream::default())),
            lead: ms(lead_ms),
            offset: ms(offset_ms),
            offset0: ms(offset_ms),
            active: true,
            last_sure: 0.0,
            mic: Vec::new(),
            mic_n: 0,
            mic_hist: Vec::new(),
            since_measure: 0,
            estimates: Vec::new(),
            quiet_windows: 0,
            log,
        }
    }

    /// Both streams open now: the counts start again. The offset is kept, the streams open the same way each time.
    pub fn reset(&mut self) {
        *self.refs.lock().unwrap() = RefStream::default();
        self.mic.clear();
        self.mic_n = 0;
        self.mic_hist.clear();
        self.since_measure = 0;
        self.estimates.clear();
        self.quiet_windows = 0;
        self.net.reset();
    }

    /// The speakers' stream began anew: its first sample is heard about offset0 after the microphone's newest.
    pub fn reference_restarted(&mut self) {
        self.refs.lock().unwrap().restart(self.mic_n + self.mic.len() as i64);
        self.offset = self.offset0;
        self.estimates.clear();
    }

    pub fn offset_ms(&self) -> f64 {
        self.offset as f64 * 1000.0 / SAMPLE_RATE as f64
    }

    /// The newest microphone samples in, the cleaned ones that are ready out (the same count over time, 24 ms behind,
    /// later still when the speakers' sound has not arrived yet). Resting, they come back as they are.
    pub fn clean(&mut self, new: &[f32]) -> Result<Vec<f32>, String> {
        self.mic.extend_from_slice(new);
        self.mic_hist.extend_from_slice(new);
        let extra = self.mic_hist.len().saturating_sub(WINDOW);
        self.mic_hist.drain(..extra);
        let mut out = Vec::new();
        if !self.active {
            out.append(&mut self.mic);
            self.mic_n += out.len() as i64;
        }
        while self.mic.len() >= SHIFT {
            let j = self.mic_n + self.lead - self.offset; // the speakers' sample that goes with this block
            let (refs, have) = self.refs.lock().unwrap().range(j, j + SHIFT as i64);
            if have < j + SHIFT as i64 && self.mic.len() < SAMPLE_RATE / 2 {
                break; // its speakers' sound is not recorded yet; after half a second, go on without it
            }
            let block: Vec<f32> = self.mic.drain(..SHIFT).collect();
            out.extend(self.net.block(&block, &refs)?);
            self.mic_n += SHIFT as i64;
        }
        self.since_measure += new.len();
        if self.since_measure >= SAMPLE_RATE {
            self.since_measure = 0;
            self.measure();
        }
        Ok(out)
    }

    /// While the speakers play: whether the microphone hears them, and with what offset (the median of the last
    /// three measures).
    fn measure(&mut self) {
        if self.mic_hist.len() < WINDOW {
            return;
        }
        let received = self.mic_n + self.mic.len() as i64; // mic_hist ends here
        let (refs, _) = self.refs.lock().unwrap().range(received - WINDOW as i64, received);
        let t = tenths(&refs);
        if (t.iter().filter(|&&x| x > PLAYING).count() as f32) < 0.4 * t.len() as f32 {
            return;
        }
        let (lag, sure) = gcc_offset(&self.mic_hist, &refs, MAX_LAG);
        self.last_sure = sure;
        if sure < SURE_ON {
            // a voice over quiet speakers hides their echo too: "not heard" is told only from windows without voice
            let mut m = tenths(&self.mic_hist);
            m.sort_by(f32::total_cmp);
            let q95 = m.get((m.len() as f32 * 0.95) as usize).copied().unwrap_or(0.0);
            let silent = q95 < SILENT_MIC;
            self.quiet_windows = if sure < SURE_OFF && silent { self.quiet_windows + 1 } else { 0 };
            if self.active && self.quiet_windows >= 3 {
                self.active = false;
                (self.log)("the computer plays and the microphone does not hear it (headphones): the network rests");
            }
            return;
        }
        self.quiet_windows = 0;
        if !self.active {
            self.active = true;
            self.net.reset();
            (self.log)("the microphone hears the speakers again: the network takes them out");
        }
        self.estimates.push(lag);
        let extra = self.estimates.len().saturating_sub(3);
        self.estimates.drain(..extra);
        let mut e = self.estimates.clone();
        e.sort();
        let n = e.len();
        let new = if n % 2 == 1 { e[n / 2] } else { (e[n / 2 - 1] + e[n / 2]) / 2 }; // as int(np.median(...))
        if (new - self.offset).abs() > (SAMPLE_RATE / 200) as i64 {
            (self.log)(&format!(
                "the speakers reach the microphone {:.0} ms after their recording (was {:.0} ms)",
                new as f64 * 1000.0 / SAMPLE_RATE as f64,
                self.offset_ms()
            ));
            self.offset = new;
        }
    }
}
