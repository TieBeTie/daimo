//! Parakeet's prediction and joint networks on candle, from decoder_joint.safetensors (onnx-weights): the arithmetic
//! of decoder_joint-model.int8.onnx. The prediction network is an embedding and two LSTM layers (ONNX gate order
//! i o f c); the joint network adds the projections of an encoder frame and of the prediction, applies ReLU and gives
//! the scores of the 8193 tokens and of the 5 durations.

use std::path::Path;

use candle_core::quantized::QMatMul;
use candle_core::{Device, Module, Tensor};

use crate::conformer::{err, File};

pub const HIDDEN: usize = 640;
const LAYERS: usize = 2;

struct Lstm {
    w: QMatMul,
    r: QMatMul,
    /// the input's and the recurrence's biases summed, [1, 4 HIDDEN]
    b: Tensor,
}

impl Lstm {
    /// x, h, c: [1, HIDDEN]
    fn step(&self, x: &Tensor, h: &Tensor, c: &Tensor) -> candle_core::Result<(Tensor, Tensor)> {
        let g = (self.w.forward(x)? + self.r.forward(h)?)?.broadcast_add(&self.b)?;
        let gate = |k: usize| g.narrow(1, k * HIDDEN, HIDDEN);
        let (i, o, f) = (candle_nn::ops::sigmoid(&gate(0)?)?, candle_nn::ops::sigmoid(&gate(1)?)?, candle_nn::ops::sigmoid(&gate(2)?)?);
        let c = ((f * c)? + (i * gate(3)?.tanh()?)?)?;
        let h = (o * c.tanh()?)?;
        Ok((h, c))
    }
}

/// The prediction network's memory: h and c of each layer, [1, HIDDEN].
#[derive(Clone)]
pub struct State {
    h: Vec<Tensor>,
    c: Vec<Tensor>,
}

pub struct Decoder {
    /// uint8 [tokens, HIDDEN], its zero point and scale: one row is read a step
    embed: Vec<u8>,
    embed_zero: f32,
    embed_scale: f32,
    lstm: Vec<Lstm>,
    enc: QMatMul,
    enc_bias: Tensor,
    pred: QMatMul,
    pred_bias: Tensor,
    out: QMatMul,
    out_bias: Tensor,
    device: Device,
}

impl Decoder {
    pub fn load(file: &Path, device: &Device) -> Result<Self, String> {
        Self::build(&File::open(file)?, device)
    }

    /// The Q8_0 file beside the int8 one, offline (see conformer's File).
    pub fn prepare(file: &Path) -> Result<(), String> {
        let f = File::open(file)?;
        Self::build(&f, &Device::Cpu)?;
        f.write_prepared(file)
    }

    fn build(f: &File, device: &Device) -> Result<Self, String> {
        let cpu = &Device::Cpu;
        let scalar = |n: &str| f.float(n, cpu)?.to_scalar::<f32>();
        let lstm = |k: usize| -> candle_core::Result<Lstm> {
            let p = format!("decoder.dec_rnn.lstm.{k}");
            let b = (f.float(&format!("{p}.bias_ih"), device)? + f.float(&format!("{p}.bias_hh"), device)?)?.unsqueeze(0)?;
            Ok(Lstm { w: f.linear(&format!("{p}.weight_ih"), device)?, r: f.linear(&format!("{p}.weight_hh"), device)?, b })
        };
        let run = || -> candle_core::Result<Self> {
            Ok(Self {
                embed: f.float("decoder.prediction.embed.weight", cpu)?.flatten_all()?.to_vec1::<f32>()?.iter().map(|&x| x as u8).collect(),
                embed_zero: scalar("decoder.prediction.embed.weight_zero_point")?,
                embed_scale: scalar("decoder.prediction.embed.weight_scale")?,
                lstm: (0..LAYERS).map(lstm).collect::<candle_core::Result<_>>()?,
                enc: f.linear("joint.enc.weight", device)?,
                enc_bias: f.float("joint.enc.bias", device)?,
                pred: f.linear("joint.pred.weight", device)?,
                pred_bias: f.float("joint.pred.bias", device)?,
                out: f.linear("joint.joint_net.2.weight", device)?,
                out_bias: f.float("joint.joint_net.2.bias", device)?,
                device: device.clone(),
            })
        };
        run().map_err(err)
    }

    pub fn start(&self) -> Result<State, String> {
        let z = Tensor::zeros((1, HIDDEN), candle_core::DType::F32, &self.device).map_err(err)?;
        Ok(State { h: vec![z.clone(); LAYERS], c: vec![z; LAYERS] })
    }

    /// The joint network's projection of every encoder frame: [DIM, len] in, [len, HIDDEN] out.
    pub fn project(&self, encoded: &[f32], len: usize) -> Result<Tensor, String> {
        let run = || -> candle_core::Result<Tensor> {
            let x = Tensor::from_slice(encoded, (crate::conformer::DIM, len), &self.device)?.t()?.contiguous()?;
            self.enc.forward(&x)?.broadcast_add(&self.enc_bias)
        };
        run().map_err(err)
    }

    /// The prediction network on the last token: its projection for the joint network, [1, HIDDEN], and the state
    /// it leaves.
    pub fn predict(&self, token: usize, state: &State) -> Result<(Tensor, State), String> {
        let run = || -> candle_core::Result<(Tensor, State)> {
            let row = &self.embed[token * HIDDEN..(token + 1) * HIDDEN];
            let x: Vec<f32> = row.iter().map(|&q| (f32::from(q) - self.embed_zero) * self.embed_scale).collect();
            let mut x = Tensor::from_vec(x, (1, HIDDEN), &self.device)?;
            let mut next = state.clone();
            for (k, l) in self.lstm.iter().enumerate() {
                let (h, c) = l.step(&x, &state.h[k], &state.c[k])?;
                (next.h[k], next.c[k]) = (h.clone(), c);
                x = h;
            }
            Ok((self.pred.forward(&x)?.broadcast_add(&self.pred_bias)?, next))
        };
        run().map_err(err)
    }

    /// The scores of the tokens and the durations for one projected frame [1, HIDDEN] and a prediction [1, HIDDEN].
    pub fn joint(&self, frame: &Tensor, prediction: &Tensor) -> Result<Vec<f32>, String> {
        let run = || -> candle_core::Result<Vec<f32>> {
            let x = (frame + prediction)?.relu()?;
            self.out.forward(&x)?.broadcast_add(&self.out_bias)?.flatten_all()?.to_vec1()
        };
        run().map_err(err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use ndarray::{Array1, Array2, Array3};

    fn model() -> std::path::PathBuf {
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../voice/models/parakeet-tdt-0.6b-v3-int8")
    }

    fn cosine(a: &[f32], b: &[f32]) -> f32 {
        let dot: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
        dot / (a.iter().map(|x| x * x).sum::<f32>().sqrt() * b.iter().map(|x| x * x).sum::<f32>().sqrt())
    }

    /// Three steps of tokens over one encoder frame: the same scores as onnxruntime, the same best token and
    /// duration, and the same state carried from step to step.
    #[test]
    fn the_decoder_gives_what_onnx_gives() {
        let m = model();
        if !m.join("decoder_joint.safetensors").exists() {
            return;
        }
        let d = Decoder::load(&m.join("decoder_joint.safetensors"), &Device::Cpu).unwrap();
        let mut s = ort::session::Session::builder().unwrap().commit_from_file(m.join("decoder_joint-model.int8.onnx")).unwrap();
        let frame: Vec<f32> = (0..crate::conformer::DIM).map(|i| ((i * 7919) % 1000) as f32 / 500.0 - 1.0).collect();
        let projected = d.project(&frame, 1).unwrap();
        let (mut h, mut c) = (Array3::<f32>::zeros((2, 1, HIDDEN)), Array3::<f32>::zeros((2, 1, HIDDEN)));
        let mut state = d.start().unwrap();
        for token in [8192usize, 100, 2000] {
            let out = s
                .run(ort::inputs![
                    "encoder_outputs" => ort::value::Tensor::from_array(Array3::from_shape_vec((1, frame.len(), 1), frame.clone()).unwrap()).unwrap(),
                    "targets" => ort::value::Tensor::from_array(Array2::from_elem((1, 1), token as i32)).unwrap(),
                    "target_length" => ort::value::Tensor::from_array(Array1::from_elem(1, 1i32)).unwrap(),
                    "input_states_1" => ort::value::Tensor::from_array(h.clone()).unwrap(),
                    "input_states_2" => ort::value::Tensor::from_array(c.clone()).unwrap(),
                ])
                .unwrap();
            let want: Vec<f32> = out["outputs"].try_extract_array::<f32>().unwrap().iter().copied().collect();
            h = out["output_states_1"].try_extract_array::<f32>().unwrap().to_owned().into_dimensionality().unwrap();
            c = out["output_states_2"].try_extract_array::<f32>().unwrap().to_owned().into_dimensionality().unwrap();

            let (prediction, next) = d.predict(token, &state).unwrap();
            let got = d.joint(&projected, &prediction).unwrap();
            state = next;
            let tokens = 8193;
            assert_eq!(crate::decode::argmax_of(&got[..tokens]), crate::decode::argmax_of(&want[..tokens]), "token after {token}");
            assert_eq!(crate::decode::argmax_of(&got[tokens..]), crate::decode::argmax_of(&want[tokens..]), "duration after {token}");
            let (sc, hc) = (cosine(&got, &want), cosine(&state.h[1].flatten_all().unwrap().to_vec1::<f32>().unwrap(), h.as_slice().unwrap()[HIDDEN..].as_ref()));
            eprintln!("after {token}: scores {sc}, h of the last layer {hc}");
            assert!(sc > 0.999 && hc > 0.999, "after {token}: scores {sc}, h {hc}");
        }
    }

    /// A load writes nothing (the disk is only read while Daimo runs); prepare, run once offline, writes the Q8_0
    /// matrices beside the file, and the next load reads them as they are: the same scores.
    #[test]
    fn a_load_reads_the_matrices_prepared_offline() {
        let m = model();
        if !m.join("decoder_joint.safetensors").exists() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("tutor-prepared-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("decoder_joint.safetensors");
        std::fs::copy(m.join("decoder_joint.safetensors"), &src).unwrap();
        let scores = |d: &Decoder| {
            let frame: Vec<f32> = (0..crate::conformer::DIM).map(|i| (i % 7) as f32 / 7.0).collect();
            let (p, _) = d.predict(100, &d.start().unwrap()).unwrap();
            d.joint(&d.project(&frame, 1).unwrap(), &p).unwrap()
        };
        let first = scores(&Decoder::load(&src, &Device::Cpu).unwrap());
        let prepared = dir.join("decoder_joint.q8_0.safetensors");
        assert!(!prepared.exists(), "a load writes nothing");
        Decoder::prepare(&src).unwrap();
        assert!(prepared.exists(), "prepare writes the file");
        let bytes = std::fs::read(&prepared).unwrap();
        let st = safetensors::SafeTensors::deserialize(&bytes).unwrap();
        assert!(st.tensor("joint.enc.weight.q8_0").is_ok() && st.tensor("joint.enc.weight").is_err(), "the matrix is there once, as Q8_0");
        let second = scores(&Decoder::load(&src, &Device::Cpu).unwrap());
        assert_eq!(first, second);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
