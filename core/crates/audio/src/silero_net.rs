//! Silero's voice detector on candle, from its safetensors (requant's onnx-weights): the spectrum by the network's own
//! basis, four convolutions, one LSTM step. Each convolution is one product of matrices over the picked frames.

use std::path::Path;

use candle_core::{Device, Result, Tensor};

pub struct Net {
    basis: Tensor,
    convs: Vec<(Tensor, Tensor, usize)>,
    wih: Tensor,
    whh: Tensor,
    b: Vec<f32>,
    out: Vec<f32>,
    out_b: f32,
    h: Vec<f32>,
    c: Vec<f32>,
    context: Vec<f32>,
}

impl Net {
    pub fn load(file: &Path) -> Result<Self> {
        let w = candle_core::safetensors::load(file, &Device::Cpu)?;
        // [out, in, k] -> [in*k, out]: a row of the picked input times it is one frame
        let flat = |t: &Tensor| t.reshape((t.dim(0)?, ()))?.t()?.contiguous();
        let convs = [1, 2, 2, 1]
            .iter()
            .enumerate()
            .map(|(i, &s)| {
                Ok((
                    flat(&w[&format!("encoder.conv_layers.{i}.weight")])?,
                    w[&format!("encoder.conv_layers.{i}.bias")].clone(),
                    s,
                ))
            })
            .collect::<Result<_>>()?;
        let [ih, hh] = [&w["decoder.rnn.0.bias_ih"], &w["decoder.rnn.0.bias_hh"]].map(|b| b.to_vec1::<f32>());
        let (ih, hh) = (ih?, hh?);
        Ok(Self {
            basis: flat(&w["encoder.feature_extractor.forward_basis_buffer"])?,
            convs,
            wih: w["decoder.rnn.0.weight_ih"].t()?.contiguous()?,
            whh: w["decoder.rnn.0.weight_hh"].t()?.contiguous()?,
            b: ih.iter().zip(&hh).map(|(a, b)| a + b).collect(),
            out: w["decoder.conv1d.weight"].flatten_all()?.to_vec1()?,
            out_b: w["decoder.conv1d.bias"].flatten_all()?.to_vec1::<f32>()?[0],
            h: vec![0.; 128],
            c: vec![0.; 128],
            context: vec![0.; 64],
        })
    }
    pub fn reset(&mut self) {
        for v in [&mut self.h, &mut self.c, &mut self.context] {
            v.fill(0.0);
        }
    }

    /// The probability that this window of 512 samples holds voice.
    pub fn prob(&mut self, window: &[f32]) -> Result<f32> {
        let d = &Device::Cpu;
        let mut x = self.context.clone();
        x.extend_from_slice(window);
        self.context.copy_from_slice(&window[512 - 64..]);
        // reflected by 128 each side; the first frame is dropped, so from 128 on
        x = {
            let n = x.len() as isize;
            (0..n + 128).map(|i| x[if i < n { i } else { 2 * (n - 1) - i } as usize]).collect()
        };
        let frames = 1 + (x.len() - 256) / 128;
        let rows: Vec<f32> = (0..frames).flat_map(|f| x[f * 128..f * 128 + 256].iter().copied()).collect();
        let s = Tensor::from_vec(rows, (frames, 256), d)?.matmul(&self.basis)?.flatten_all()?.to_vec1::<f32>()?;
        let (mut t, mut ch) = (frames, 129);
        let mut y: Vec<f32> = (0..t * 129)
            .map(|i| {
                let (f, k) = (i / 129, i % 129);
                let (a, b) = (s[f * 258 + k], s[f * 258 + 129 + k]);
                (a * a + b * b).sqrt()
            })
            .collect();
        for (w, b, stride) in &self.convs {
            let n = (t - 1) / stride + 1;
            // [n, ch*3]: channel by channel, its three frames
            let mut p = vec![0.0f32; n * ch * 3];
            for f in 0..n {
                for k in 0..3 {
                    let i = (f * stride + k) as isize - 1;
                    if i >= 0 && (i as usize) < t {
                        for c in 0..ch {
                            p[(f * ch + c) * 3 + k] = y[i as usize * ch + c];
                        }
                    }
                }
            }
            let z = Tensor::from_vec(p, (n, ch * 3), d)?.matmul(w)?.broadcast_add(b)?.relu()?;
            (t, ch) = (n, w.dim(1)?);
            y = z.flatten_all()?.to_vec1()?;
        }
        assert_eq!(t, 1);
        let g = Tensor::from_vec(y, (1, 128), d)?
            .matmul(&self.wih)?
            .add(&Tensor::from_slice(&self.h, (1, 128), d)?.matmul(&self.whh)?)?
            .flatten_all()?
            .to_vec1::<f32>()?;
        let sig = |v: f32| 1.0 / (1.0 + (-v).exp());
        let mut p = self.out_b;
        for i in 0..128 {
            let v = |k: usize| g[k * 128 + i] + self.b[k * 128 + i];
            self.c[i] = sig(v(2)) * self.c[i] + sig(v(0)) * v(3).tanh();
            self.h[i] = sig(v(1)) * self.c[i].tanh();
            p += self.h[i].max(0.0) * self.out[i];
        }
        Ok(sig(p))
    }
}
