//! Pipecat's Smart Turn v3.2 (a Whisper Tiny encoder with a linear head, int8 ONNX): whether the last 8 s of audio
//! end a finished phrase. Its input is Whisper's log-mel of 80 bins over 800 frames, computed here as
//! transformers.WhisperFeatureExtractor(chunk_length=8) does (tests/smart_turn.rs checks it against it).

use std::path::Path;
use std::sync::{Arc, OnceLock};

use ndarray::Array3;
use ort::session::builder::GraphOptimizationLevel;
use ort::session::Session;
use ort::value::Tensor;
use rustfft::num_complex::Complex;
use rustfft::{Fft, FftPlanner};

/// Whisper's front end: 16 kHz, 25 ms windows every 10 ms, 80 mel bins up to 8 kHz, 8 s heard by Smart Turn.
const RATE: usize = 16_000;
const N_FFT: usize = 400;
const HOP: usize = 160;
const BINS: usize = N_FFT / 2 + 1;
const SECONDS: usize = 8;
pub const MELS: usize = 80;
pub const FRAMES: usize = SECONDS * RATE / HOP;
/// Whisper's floor of the power, its range of 8 decades of log10 and its scaling to about [-1, 1].
const POWER_FLOOR: f64 = 1e-10;
const LOG_RANGE: f64 = 8.0;
const LOG_SHIFT: f64 = 4.0;
/// transformers' zero_mean_unit_var_norm adds this to the variance.
const VAR_EPS: f64 = 1e-7;

/// One mel band: the first FFT bin it covers and its weights from there (the Slaney filters are triangles).
struct Band {
    first: usize,
    weights: Vec<f64>,
}

struct Front {
    fft: Arc<dyn Fft<f64>>,
    hann: Vec<f64>,
    bands: Vec<Band>,
}

fn hz_to_mel(f: f64) -> f64 {
    // Slaney: linear below 1 kHz, logarithmic above
    let step = 6.4f64.ln() / 27.0;
    if f >= 1000.0 { 15.0 + (f / 1000.0).ln() / step } else { 3.0 * f / 200.0 }
}

fn mel_to_hz(m: f64) -> f64 {
    let step = 6.4f64.ln() / 27.0;
    if m >= 15.0 { 1000.0 * (step * (m - 15.0)).exp() } else { 200.0 * m / 3.0 }
}

fn front() -> &'static Front {
    static FRONT: OnceLock<Front> = OnceLock::new();
    FRONT.get_or_init(|| {
        let top = (RATE / 2) as f64;
        let points: Vec<f64> = (0..MELS + 2)
            .map(|i| mel_to_hz(hz_to_mel(top) * i as f64 / (MELS + 1) as f64))
            .collect();
        let bands = (0..MELS)
            .map(|m| {
                let (lo, mid, hi) = (points[m], points[m + 1], points[m + 2]);
                let norm = 2.0 / (hi - lo);
                let w: Vec<f64> = (0..BINS)
                    .map(|k| {
                        let f = top * k as f64 / (BINS - 1) as f64;
                        let down = (f - lo) / (mid - lo);
                        let up = (hi - f) / (hi - mid);
                        down.min(up).max(0.0) * norm
                    })
                    .collect();
                let first = w.iter().position(|&x| x > 0.0).unwrap_or(0);
                let last = w.iter().rposition(|&x| x > 0.0).map_or(first, |l| l + 1);
                Band { first, weights: w[first..last].to_vec() }
            })
            .collect();
        let hann = (0..N_FFT).map(|i| 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / N_FFT as f64).cos()).collect();
        Front { fft: FftPlanner::new().plan_fft_forward(N_FFT), hann, bands }
    })
}

/// Whisper's log-mel of the last 8 s of `audio` (16 kHz), zero-padded on the left, mel-major (MELS x FRAMES).
pub fn features(audio: &[f32]) -> Vec<f32> {
    let n = SECONDS * RATE;
    let tail = &audio[audio.len().saturating_sub(n)..];
    let mut a = vec![0.0f64; n - tail.len()];
    a.extend(tail.iter().map(|&x| f64::from(x)));
    let mean = a.iter().sum::<f64>() / n as f64;
    let var = a.iter().map(|x| (x - mean) * (x - mean)).sum::<f64>() / n as f64;
    let scale = 1.0 / (var + VAR_EPS).sqrt();
    a.iter_mut().for_each(|x| *x = (*x - mean) * scale);
    // centred frames: reflect half a window at each end
    let half = N_FFT / 2;
    let mut p = Vec::with_capacity(n + N_FFT);
    p.extend((1..=half).rev().map(|i| a[i]));
    p.extend_from_slice(&a);
    p.extend((1..=half).map(|i| a[n - 1 - i]));
    let fr = front();
    let mut out = vec![0.0f64; MELS * FRAMES];
    let mut buf = vec![Complex::new(0.0, 0.0); N_FFT];
    let mut power = [0.0f64; BINS];
    // Whisper drops the last frame: FRAMES of the FRAMES + 1
    for t in 0..FRAMES {
        let frame = &p[t * HOP..t * HOP + N_FFT];
        for (b, (&x, &w)) in buf.iter_mut().zip(frame.iter().zip(&fr.hann)) {
            *b = Complex::new(x * w, 0.0);
        }
        fr.fft.process(&mut buf);
        for (pw, c) in power.iter_mut().zip(&buf) {
            *pw = c.norm_sqr();
        }
        for (m, band) in fr.bands.iter().enumerate() {
            let e: f64 = band.weights.iter().zip(&power[band.first..]).map(|(w, p)| w * p).sum();
            out[m * FRAMES + t] = e.max(POWER_FLOOR).log10();
        }
    }
    let top = out.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    out.into_iter().map(|x| ((x.max(top - LOG_RANGE) + LOG_SHIFT) / LOG_SHIFT) as f32).collect()
}

pub struct SmartTurn {
    session: Session,
}

impl SmartTurn {
    pub fn new(model: &Path) -> ort::Result<Self> {
        let session = Session::builder()?
            .with_optimization_level(GraphOptimizationLevel::Level3)?
            .with_intra_threads(1)?
            .with_inter_threads(1)?
            .commit_from_file(model)?;
        Ok(Self { session })
    }

    /// The probability that the phrase in `audio` (16 kHz, its last 8 s are heard) is finished.
    pub fn score(&mut self, audio: &[f32]) -> ort::Result<f32> {
        let x = Array3::from_shape_vec((1, MELS, FRAMES), features(audio)).expect("shape");
        let outputs = self.session.run(ort::inputs!["input_features" => Tensor::from_array(x)?])?;
        Ok(outputs[0].try_extract_array::<f32>()?.iter().copied().next().unwrap_or(0.0))
    }
}
