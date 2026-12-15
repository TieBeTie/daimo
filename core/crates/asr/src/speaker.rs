//! Who is speaking: a phrase becomes a voice print, 192 numbers from CAM++ (3D-Speaker,
//! speech_campplus_sv_zh_en_16k-common_advanced, the onnx of sherpa-onnx), and is compared with mine by the cosine.
//! Nothing is trained: the model already tells voices apart; my print is the mean of the prints of my recorded
//! phrases.
//!
//! The model takes Kaldi's filterbank features as sherpa-onnx computes them (kaldi-native-fbank): 80 log mel bands,
//! 25 ms frames every 10 ms, Povey window, pre-emphasis 0.97, no dither, each band's mean over the phrase taken away
//! ("feature_normalize_type": "global-mean" in the model's metadata).

use std::f32::consts::PI;
use std::path::Path;
use std::sync::Arc;

use ndarray::Array3;
use ort::session::Session;
use ort::value::Tensor;
use rustfft::{num_complex::Complex, Fft, FftPlanner};

const RATE: f32 = 16_000.0;
const FRAME: usize = 400; // 25 ms
const SHIFT: usize = 160; // 10 ms
const FFT: usize = 512;
const BANDS: usize = 80;

/// Kaldi's filterbank, with the settings of sherpa-onnx's speaker models.
pub struct Fbank {
    window: Vec<f32>,
    /// for each band, its weights over the FFT bins
    banks: Vec<Vec<(usize, f32)>>,
    fft: Arc<dyn Fft<f32>>,
}

fn mel(f: f32) -> f32 {
    1127.0 * (1.0 + f / 700.0).ln()
}

impl Default for Fbank {
    fn default() -> Self {
        let window =
            (0..FRAME).map(|n| (0.5 - 0.5 * (2.0 * PI * n as f32 / (FRAME - 1) as f32).cos()).powf(0.85)).collect();
        let (low, high) = (mel(20.0), mel(RATE / 2.0));
        let delta = (high - low) / (BANDS + 1) as f32;
        let banks = (0..BANDS)
            .map(|b| {
                let (left, center, right) =
                    (low + b as f32 * delta, low + (b + 1) as f32 * delta, low + (b + 2) as f32 * delta);
                (0..FFT / 2)
                    .filter_map(|i| {
                        let m = mel(i as f32 * RATE / FFT as f32);
                        if m <= left || m >= right {
                            return None;
                        }
                        let w = if m <= center { (m - left) / (center - left) } else { (right - m) / (right - center) };
                        Some((i, w))
                    })
                    .collect()
            })
            .collect();
        Self { window, banks, fft: FftPlanner::new().plan_fft_forward(FFT) }
    }
}

impl Fbank {
    /// [frames][80] of 16 kHz audio in [-1, 1], each band less its mean. Frames that do not fit whole are left out.
    pub fn features(&self, audio: &[f32]) -> Vec<[f32; BANDS]> {
        if audio.len() < FRAME {
            return Vec::new();
        }
        let frames = 1 + (audio.len() - FRAME) / SHIFT;
        let mut out = Vec::with_capacity(frames);
        let mut buf = vec![Complex::new(0.0f32, 0.0); FFT];
        let mut x = [0.0f32; FRAME];
        for f in 0..frames {
            x.copy_from_slice(&audio[f * SHIFT..f * SHIFT + FRAME]);
            let mean = x.iter().sum::<f32>() / FRAME as f32;
            x.iter_mut().for_each(|v| *v -= mean);
            for i in (1..FRAME).rev() {
                x[i] -= 0.97 * x[i - 1];
            }
            x[0] -= 0.97 * x[0];
            for (i, b) in buf.iter_mut().enumerate() {
                *b = Complex::new(if i < FRAME { x[i] * self.window[i] } else { 0.0 }, 0.0);
            }
            self.fft.process(&mut buf);
            let mut row = [0.0f32; BANDS];
            for (r, bank) in row.iter_mut().zip(&self.banks) {
                let e: f32 = bank.iter().map(|&(i, w)| w * buf[i].norm_sqr()).sum();
                *r = e.max(f32::EPSILON).ln();
            }
            out.push(row);
        }
        for b in 0..BANDS {
            let mean = out.iter().map(|r| r[b]).sum::<f32>() / frames as f32;
            out.iter_mut().for_each(|r| r[b] -= mean);
        }
        out
    }
}

enum Net {
    Onnx(Session),
    Candle(crate::campplus::Net),
}

pub struct VoicePrint {
    net: Net,
    fbank: Fbank,
}

/// The cosine of two prints.
pub fn similarity(a: &[f32], b: &[f32]) -> f32 {
    let dot: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    let n = |v: &[f32]| v.iter().map(|x| x * x).sum::<f32>().sqrt();
    dot / (n(a) * n(b)).max(1e-12)
}

/// The mean of unit prints, itself of unit length.
pub fn mean_print(prints: &[Vec<f32>]) -> Vec<f32> {
    let mut m = vec![0.0f32; prints.first().map_or(0, Vec::len)];
    for p in prints {
        let n = p.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-12);
        m.iter_mut().zip(p).for_each(|(a, x)| *a += x / n);
    }
    let n = m.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-12);
    m.iter_mut().for_each(|a| *a /= n);
    m
}

impl VoicePrint {
    /// A .safetensors file (requant's onnx-weights) runs on candle, an .onnx one on onnxruntime.
    pub fn load(model: &Path) -> Result<Self, String> {
        if model.extension().is_some_and(|e| e == "safetensors") {
            let net = crate::campplus::Net::load(model).map_err(|e| format!("{}: {e}", model.display()))?;
            return Ok(Self { net: Net::Candle(net), fbank: Fbank::default() });
        }
        let session = Session::builder()
            .and_then(|b| b.with_intra_threads(1))
            .and_then(|b| b.commit_from_file(model))
            .map_err(|e| format!("{}: {e}", model.display()))?;
        Ok(Self { net: Net::Onnx(session), fbank: Fbank::default() })
    }

    /// The print of 16 kHz audio in [-1, 1]; None when it is shorter than a frame.
    pub fn print(&mut self, audio: &[f32]) -> Result<Option<Vec<f32>>, String> {
        let feats = self.fbank.features(audio);
        if feats.is_empty() {
            return Ok(None);
        }
        let session = match &mut self.net {
            Net::Candle(net) => return Ok(Some(net.print(&feats))),
            Net::Onnx(session) => session,
        };
        let flat: Vec<f32> = feats.iter().flatten().copied().collect();
        let x = Array3::from_shape_vec((1, feats.len(), BANDS), flat).map_err(|e| e.to_string())?;
        let out = session
            .run(ort::inputs!["x" => Tensor::from_array(x).map_err(|e| e.to_string())?])
            .map_err(|e| e.to_string())?;
        let e = out["embedding"].try_extract_array::<f32>().map_err(|e| e.to_string())?;
        Ok(Some(e.iter().copied().collect()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_count_and_the_mean_taken_away() {
        let fb = Fbank::default();
        let tone: Vec<f32> = (0..16_000).map(|i| (2.0 * PI * 440.0 * i as f32 / RATE).sin() * 0.3).collect();
        let f = fb.features(&tone);
        assert_eq!(f.len(), 1 + (16_000 - 400) / 160);
        for b in 0..BANDS {
            assert!(f.iter().map(|r| r[b]).sum::<f32>().abs() < 1e-2);
        }
        assert!(fb.features(&tone[..399]).is_empty());
    }

    #[test]
    fn every_band_has_weights_and_they_rise_with_frequency() {
        let fb = Fbank::default();
        assert!(fb.banks.iter().all(|b| !b.is_empty()));
        assert!(fb.banks.windows(2).all(|w| w[0][0].0 <= w[1][0].0));
    }

    #[test]
    fn the_mean_print_is_a_unit_vector() {
        let m = mean_print(&[vec![3.0, 0.0], vec![0.0, 2.0]]);
        assert!((m[0] - m[1]).abs() < 1e-6 && (similarity(&m, &m) - 1.0).abs() < 1e-6);
    }
}
