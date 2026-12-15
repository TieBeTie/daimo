//! Parakeet's features in Rust, the same arithmetic as nemo128.onnx: preemphasis 0.97, 256 zeros on each side, STFT
//! of 512 points every 160 samples under the file's Hann window, power, 128 mel bands, log(x + 2^-24), and each band
//! brought to mean 0 and deviation 1 over the audio's L = N / 160 frames (the deviation with L - 1). T = L + 1
//! frames go out, the last one zero.

use std::path::Path;
use std::sync::Arc;

use rustfft::num_complex::Complex32;
use rustfft::{Fft, FftPlanner};

pub const BANDS: usize = 128;
const N_FFT: usize = 512;
const BINS: usize = N_FFT / 2 + 1;
const HOP: usize = 160;
const PREEMPH: f32 = 0.97;
const LOG_GUARD: f32 = 5.960_464_5e-8;
const STD_GUARD: f32 = 1e-5;

pub struct Mel {
    window: Vec<f32>,
    /// [BINS, BANDS]
    banks: Vec<f32>,
    fft: Arc<dyn Fft<f32>>,
}

/// The features of one piece of audio: [BANDS, frames], `len` of the frames are the audio's.
pub struct Features {
    pub data: Vec<f32>,
    pub frames: usize,
    pub len: usize,
}

fn floats(st: &safetensors::SafeTensors, name: &str, want: usize) -> Result<Vec<f32>, String> {
    let t = st.tensor(name).map_err(|e| format!("features: {name}: {e}"))?;
    let v: Vec<f32> = t.data().chunks_exact(4).map(|c| f32::from_le_bytes(c.try_into().unwrap())).collect();
    if v.len() != want {
        return Err(format!("features: {name} has {} values, not {want}", v.len()));
    }
    Ok(v)
}

impl Mel {
    /// file: features.safetensors, the window and the mel banks of nemo128.onnx (onnx-weights).
    pub fn load(file: &Path) -> Result<Self, String> {
        let bytes = std::fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
        let st = safetensors::SafeTensors::deserialize(&bytes).map_err(|e| format!("{}: {e}", file.display()))?;
        Ok(Self {
            window: floats(&st, "hann_window", N_FFT)?,
            banks: floats(&st, "melscale_fbanks128", BINS * BANDS)?,
            fft: FftPlanner::new().plan_fft_forward(N_FFT),
        })
    }

    /// The features of 16 kHz mono audio.
    pub fn features(&self, audio: &[f32]) -> Features {
        let n = audio.len();
        let (len, frames) = (n / HOP, n / HOP + 1);
        let mut padded = vec![0f32; n + N_FFT];
        for (i, x) in audio.iter().enumerate() {
            padded[N_FFT / 2 + i] = if i == 0 { *x } else { x - PREEMPH * audio[i - 1] };
        }
        // log mel, [frames, BANDS]
        let mut logmel = vec![0f32; frames * BANDS];
        let mut buf = vec![Complex32::new(0.0, 0.0); N_FFT];
        let mut power = [0f32; BINS];
        for f in 0..frames {
            let at = &padded[f * HOP..f * HOP + N_FFT];
            for (k, b) in buf.iter_mut().enumerate() {
                *b = Complex32::new(at[k] * self.window[k], 0.0);
            }
            self.fft.process(&mut buf);
            for (p, b) in power.iter_mut().zip(&buf) {
                *p = b.norm_sqr();
            }
            let row = &mut logmel[f * BANDS..(f + 1) * BANDS];
            for (k, p) in power.iter().enumerate() {
                let bank = &self.banks[k * BANDS..(k + 1) * BANDS];
                for (r, w) in row.iter_mut().zip(bank) {
                    *r += p * w;
                }
            }
            for r in row.iter_mut() {
                *r = (*r + LOG_GUARD).ln();
            }
        }
        // each band to mean 0 and deviation 1 over the audio's frames, [BANDS, frames]
        let mut data = vec![0f32; BANDS * frames];
        for b in 0..BANDS {
            let x = |t: usize| logmel[t * BANDS + b];
            let mean = (0..len).map(x).sum::<f32>() / len as f32;
            let var = (0..len).map(|t| (x(t) - mean).powi(2)).sum::<f32>() / (len as f32 - 1.0);
            let scale = 1.0 / (var.sqrt() + STD_GUARD);
            for t in 0..len {
                data[b * frames + t] = (x(t) - mean) * scale;
            }
        }
        Features { data, frames, len }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model() -> std::path::PathBuf {
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../voice/models/parakeet-tdt-0.6b-v3-int8")
    }

    fn wav(p: &Path) -> Vec<f32> {
        let b = std::fs::read(p).unwrap();
        let at = b.windows(4).position(|w| w == b"data").unwrap() + 8;
        b[at..].chunks_exact(2).map(|x| f32::from(i16::from_le_bytes([x[0], x[1]])) / 32768.0).collect()
    }

    /// The same features as nemo128.onnx under onnxruntime, on a recording of mine.
    #[test]
    fn the_features_are_those_of_nemo128() {
        let (m, take) = (model(), model().join("../../bench/takes/01.wav"));
        if !m.join("features.safetensors").exists() || !take.exists() {
            return;
        }
        let audio = wav(&take);
        let got = Mel::load(&m.join("features.safetensors")).unwrap().features(&audio);

        let mut s = ort::session::Session::builder().unwrap().commit_from_file(m.join("nemo128.onnx")).unwrap();
        let wave = ndarray::Array2::from_shape_vec((1, audio.len()), audio.clone()).unwrap();
        let lens = ndarray::Array1::from_vec(vec![audio.len() as i64]);
        let out = s
            .run(ort::inputs![
                "waveforms" => ort::value::Tensor::from_array(wave).unwrap(),
                "waveforms_lens" => ort::value::Tensor::from_array(lens).unwrap(),
            ])
            .unwrap();
        let want = out["features"].try_extract_array::<f32>().unwrap();
        assert_eq!(want.shape(), [1, BANDS, got.frames]);
        assert_eq!(out["features_lens"].try_extract_array::<i64>().unwrap()[0] as usize, got.len);
        let worst = want.iter().zip(&got.data).map(|(a, b)| (a - b).abs()).fold(0f32, f32::max);
        assert!(worst < 1e-4, "the largest difference is {worst}");
    }
}
