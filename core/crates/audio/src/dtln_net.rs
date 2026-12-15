//! The two networks of DTLN-aec on candle, from one safetensors: a mask over the spectrum, then a mask over 512
//! learned features of the frame; each is a norm of the microphone and of the speakers, two LSTM steps and a dense
//! layer.

use std::path::Path;

use candle_core::{Device, Error, Result, Tensor};

const UNITS: usize = 128;

type W = std::collections::HashMap<String, Tensor>;

/// x times w, w kept as [in, out]
struct Dense {
    w: Tensor,
    b: Vec<f32>,
}

impl Dense {
    fn forward(&self, x: &[f32]) -> Result<Vec<f32>> {
        let mut y = Tensor::from_slice(x, (1, x.len()), &Device::Cpu)?.matmul(&self.w)?.flatten_all()?.to_vec1::<f32>()?;
        y.iter_mut().zip(&self.b).for_each(|(y, b)| *y += b);
        Ok(y)
    }
}

/// One step at a time; the gates of Keras in their order: input, forget, cell, output.
struct Lstm {
    dense: Dense, // over the input and the last output, one after the other
    h: Vec<f32>,
    c: Vec<f32>,
}

impl Lstm {
    fn step(&mut self, x: &[f32]) -> Result<()> {
        let g = self.dense.forward(&[x, &self.h].concat())?;
        for i in 0..UNITS {
            let gate = |k: usize| g[k * UNITS + i];
            self.c[i] = sigmoid(gate(1)) * self.c[i] + sigmoid(gate(0)) * gate(2).tanh();
            self.h[i] = sigmoid(gate(3)) * self.c[i].tanh();
        }
        Ok(())
    }
}

fn sigmoid(x: f32) -> f32 {
    1.0 / (1.0 + (-x).exp())
}

/// What both networks share: the two norms, the two LSTM and the mask.
struct Half {
    norms: [(Vec<f32>, Vec<f32>); 2],
    eps: f32,
    lstm: [Lstm; 2],
    mask: Dense,
}

impl Half {
    fn new(w: &W, part: u8) -> Result<Self> {
        let get = |n: &str| tensor(w, &format!("{part}.{n}"));
        let vec = |n: &str| get(n)?.flatten_all()?.to_vec1::<f32>();
        let lstm = |i: usize| -> Result<Lstm> {
            let both = Tensor::cat(&[get(&format!("lstm{i}.w"))?, get(&format!("lstm{i}.r"))?], 1)?;
            let dense = Dense { w: both.t()?.contiguous()?, b: vec(&format!("lstm{i}.b"))? };
            Ok(Lstm { dense, h: vec![0.0; UNITS], c: vec![0.0; UNITS] })
        };
        Ok(Self {
            norms: [(vec("mic_norm.gamma")?, vec("mic_norm.beta")?), (vec("ref_norm.gamma")?, vec("ref_norm.beta")?)],
            eps: vec("eps")?[0],
            lstm: [lstm(0)?, lstm(1)?],
            mask: Dense { w: get("mask.w")?.t()?.contiguous()?, b: vec("mask.b")? },
        })
    }

    fn forward(&mut self, mic: &[f32], refs: &[f32]) -> Result<Vec<f32>> {
        let mut x = Vec::with_capacity(mic.len() + refs.len());
        for (v, (gamma, beta)) in [mic, refs].iter().zip(&self.norms) {
            let n = v.len() as f32;
            let mean = v.iter().sum::<f32>() / n;
            let var = v.iter().map(|a| (a - mean) * (a - mean)).sum::<f32>() / n;
            let scale = 1.0 / (var + self.eps).sqrt();
            x.extend(v.iter().zip(gamma.iter().zip(beta)).map(|(a, (g, b))| (a - mean) * scale * g + b));
        }
        let [first, second] = &mut self.lstm;
        first.step(&x)?;
        second.step(&first.h)?;
        Ok(self.mask.forward(&second.h)?.into_iter().map(sigmoid).collect())
    }
}

fn tensor(w: &W, name: &str) -> Result<Tensor> {
    w.get(name).cloned().ok_or_else(|| Error::msg(format!("no tensor {name}")))
}

pub struct Net {
    spectrum: Half,
    features: Half,
    encode: Dense,
    decode: Dense,
}

impl Net {
    pub fn load(file: &Path) -> Result<Self> {
        let w = candle_core::safetensors::load(file, &Device::Cpu)?;
        // both convolutions of one sample share the bias in the graph
        let dense = |n: &str| -> Result<Dense> {
            Ok(Dense { w: tensor(&w, n)?.t()?.contiguous()?, b: tensor(&w, "2.encode.b")?.to_vec1()? })
        };
        Ok(Self { spectrum: Half::new(&w, 1)?, features: Half::new(&w, 2)?, encode: dense("2.encode.w")?, decode: dense("2.decode.w")? })
    }

    pub fn reset(&mut self) {
        for lstm in self.spectrum.lstm.iter_mut().chain(&mut self.features.lstm) {
            lstm.h.fill(0.0);
            lstm.c.fill(0.0);
        }
    }

    /// The mask over the microphone's spectrum, from the magnitudes of both.
    pub fn mask(&mut self, mic: &[f32], refs: &[f32]) -> Result<Vec<f32>> {
        let eps = self.spectrum.eps;
        let log = |x: &[f32]| x.iter().map(|v| (v * v + eps).ln()).collect::<Vec<f32>>();
        self.spectrum.forward(&log(mic), &log(refs))
    }

    /// The cleaned frame, from the masked one and the speakers' frame.
    pub fn frame(&mut self, mic: &[f32], refs: &[f32]) -> Result<Vec<f32>> {
        let (mic, refs) = (self.encode.forward(mic)?, self.encode.forward(refs)?);
        let mask = self.features.forward(&mic, &refs)?;
        self.decode.forward(&mic.iter().zip(&mask).map(|(a, m)| a * m).collect::<Vec<f32>>())
    }
}
