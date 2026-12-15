use std::path::{Path, PathBuf};

use ndarray::{Array1, Array2, Array3};
use ort::session::Session;
use ort::value::Tensor as OrtTensor;

use crate::decode::{argmax_of, detokenize, tdt_greedy, Step};
use crate::ov::OvEncoder;

/// Which cores the encoder runs on: "PCORE_ONLY" (the four fast cores, 0.65 s a phrase), "ECORE_ONLY" (the slow ones,
/// leaving the fast ones to Live), "ANY_CORE".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cores {
    Fast,
    Slow,
    Any,
}

impl Cores {
    pub fn from_config(s: &str) -> Self {
        match s {
            "ECORE_ONLY" => Cores::Slow,
            "ANY_CORE" => Cores::Any,
            _ => Cores::Fast,
        }
    }

    fn openvino(self) -> &'static str {
        match self {
            Cores::Fast => "PCORE_ONLY",
            Cores::Slow => "ECORE_ONLY",
            Cores::Any => "ANY_CORE",
        }
    }
}

const SUBSAMPLING_STATES: usize = 640;
const MAX_TOKENS_PER_STEP: usize = 10;

/// What the features and the encoder give for one piece of audio.
pub struct Encoded {
    /// [128, frames], the mel features
    pub features: Vec<f32>,
    pub bands: usize,
    pub frames: usize,
    /// [dim, t_out], the encoder's output; `len` of its frames are the audio's
    pub data: Vec<f32>,
    pub dim: usize,
    pub t_out: usize,
    pub len: usize,
}

pub struct Parakeet {
    features: Session,
    encoder: OvEncoder,
    decoder: Session,
    vocab: Vec<String>,
    blank: usize,
}

fn err<E: std::fmt::Display>(what: &'static str) -> impl Fn(E) -> String {
    move |e| format!("{what}: {e}")
}

impl Parakeet {
    /// model: the folder with encoder-model.int8.onnx, decoder_joint-model.int8.onnx, vocab.txt and nemo128.onnx;
    /// openvino_libs: where openvino_c.dll and its plugins are (the openvino package of the tutor's venv); cache: where
    /// OpenVINO keeps the compiled encoder, so that only the first start takes long.
    pub fn load(model: &Path, openvino_libs: &Path, cache: &Path, cores: Cores, threads: u32) -> Result<Self, String> {
        let (vocab, blank) = vocab(model)?;

        let session = |file: &str, threads: usize| -> Result<Session, String> {
            Session::builder()
                .and_then(|b| b.with_intra_threads(threads))
                .and_then(|b| b.commit_from_file(model.join(file)))
                .map_err(|e| format!("{file}: {e}"))
        };
        let features = session("nemo128.onnx", 1)?;
        let decoder = session("decoder_joint-model.int8.onnx", 3)?; // more threads only spill onto the slow cores

        // the OpenVINO runtime is found by its folder on PATH, as openvino-finder looks for it
        let path = std::env::var_os("PATH").unwrap_or_default();
        let mut dirs = vec![openvino_libs.to_path_buf()];
        dirs.extend(std::env::split_paths(&path));
        std::env::set_var("PATH", std::env::join_paths(dirs).map_err(err("PATH"))?);
        let _ = std::fs::create_dir_all(cache);
        let encoder = OvEncoder::new(&encoder_file(model)?, cache, threads, cores.openvino())?;
        let mut me = Self { features, encoder, decoder, vocab, blank };
        me.recognize(&vec![0.0; 16_000])?; // warm-up: the first run of a shape takes long
        Ok(me)
    }

    /// The text of 16 kHz mono audio.
    pub fn recognize(&mut self, audio: &[f32]) -> Result<String, String> {
        let e = self.encode(audio)?;
        self.decode(&e)
    }

    /// The features and the encoder's output of 16 kHz mono audio.
    pub fn encode(&mut self, audio: &[f32]) -> Result<Encoded, String> {
        // features: [1, 128, T]
        let wave = Array2::from_shape_vec((1, audio.len()), audio.to_vec()).map_err(err("shape"))?;
        let lens = Array1::from_vec(vec![audio.len() as i64]);
        let out = self
            .features
            .run(ort::inputs![
                "waveforms" => OrtTensor::from_array(wave).map_err(err("features"))?,
                "waveforms_lens" => OrtTensor::from_array(lens).map_err(err("features"))?,
            ])
            .map_err(err("features"))?;
        let feats = out["features"].try_extract_array::<f32>().map_err(err("features"))?;
        let feat_len = out["features_lens"].try_extract_array::<i64>().map_err(err("features"))?[0];
        let (bands, frames) = (feats.shape()[1], feats.shape()[2]);
        let feats: Vec<f32> = feats.iter().copied().collect();
        drop(out);

        // encoder: [1, 1024, T/8]
        let out = self.encoder.run(&feats, bands, frames, feat_len)?;
        let (enc_data, dim, t_out, enc_len) = (out.data, out.dim, out.t_out, out.len);
        Ok(Encoded { features: feats, bands, frames, data: enc_data, dim, len: enc_len.min(t_out), t_out })
    }

    /// The text of an encoder's output, by greedy TDT decoding.
    pub fn decode(&mut self, e: &Encoded) -> Result<String, String> {
        let (enc_data, dim, t_out, enc_len) = (&e.data, e.dim, e.t_out, e.len);
        // decoder and joint network, frame by frame
        let vocab_size = self.vocab.len();
        let blank = self.blank;
        // the decoder's state, and the one its last step gave: kept only when that step emitted a token
        let zeros = || Array3::<f32>::zeros((2, 1, SUBSAMPLING_STATES));
        let state = std::cell::RefCell::new((zeros(), zeros()));
        let next_state = std::cell::RefCell::new((zeros(), zeros()));
        let mut failure = None;
        let decoder = &mut self.decoder;
        let tokens = tdt_greedy(
            enc_len,
            blank,
            MAX_TOKENS_PER_STEP,
            |prev, t| {
                let frame: Vec<f32> = (0..dim).map(|c| enc_data[c * t_out + t]).collect();
                let run = (|| -> Result<Step, String> {
                    let out = decoder
                        .run(ort::inputs![
                            "encoder_outputs" => OrtTensor::from_array(Array3::from_shape_vec((1, dim, 1), frame).unwrap()).map_err(err("decoder"))?,
                            "targets" => OrtTensor::from_array(Array2::from_elem((1, 1), prev as i32)).map_err(err("decoder"))?,
                            "target_length" => OrtTensor::from_array(Array1::from_elem(1, 1i32)).map_err(err("decoder"))?,
                            "input_states_1" => OrtTensor::from_array(state.borrow().0.clone()).map_err(err("decoder"))?,
                            "input_states_2" => OrtTensor::from_array(state.borrow().1.clone()).map_err(err("decoder"))?,
                        ])
                        .map_err(err("decoder"))?;
                    let o: Vec<f32> =
                        out["outputs"].try_extract_array::<f32>().map_err(err("decoder"))?.iter().copied().collect();
                    let s1 = out["output_states_1"].try_extract_array::<f32>().map_err(err("decoder"))?;
                    let s2 = out["output_states_2"].try_extract_array::<f32>().map_err(err("decoder"))?;
                    let mut next = next_state.borrow_mut();
                    next.0.as_slice_mut().unwrap().copy_from_slice(s1.as_slice().unwrap());
                    next.1.as_slice_mut().unwrap().copy_from_slice(s2.as_slice().unwrap());
                    let skip = argmax_of(&o[vocab_size..]);
                    Ok(Step { logits: o[..vocab_size].to_vec(), skip })
                })();
                run.unwrap_or_else(|e| {
                    failure = Some(e);
                    Step { logits: vec![0.0; 0], skip: usize::MAX / 4 }
                })
            },
            || *state.borrow_mut() = next_state.borrow().clone(),
        );
        if let Some(e) = failure {
            return Err(e);
        }
        let pieces: Vec<&str> = tokens.iter().map(|&t| self.vocab[t].as_str()).collect();
        Ok(detokenize(&pieces).trim().to_string())
    }
}

/// The tokens of vocab.txt by their number, and the number of the blank.
pub(crate) fn vocab(model: &Path) -> Result<(Vec<String>, usize), String> {
    let vocab_text = std::fs::read_to_string(model.join("vocab.txt")).map_err(err("vocab"))?;
    let mut vocab = Vec::new();
    for line in vocab_text.lines() {
        let (token, id) = line.rsplit_once(' ').ok_or("vocab: a line without its number")?;
        let id: usize = id.parse().map_err(err("vocab"))?;
        if vocab.len() <= id {
            vocab.resize(id + 1, String::new());
        }
        vocab[id] = token.to_string();
    }
    let blank = vocab.iter().position(|t| t == "<blk>").ok_or("vocab: no <blk>")?;
    Ok((vocab, blank))
}

/// The models' folder and the OpenVINO runtime of the tutor's venv, from voice/.
/// The encoder OpenVINO compiles: the int8 file rewritten over DequantizeLinear (requant), made once next to it.
/// OpenVINO turns the dynamically quantized weights into f32 (2.4 GB compiled, 6.9 GB at load); over
/// DequantizeLinear it keeps them int8 (FullyConnectedCompressed: 0.84 GB compiled, 2 GB at load, twice as fast).
pub fn encoder_file(model: &Path) -> Result<PathBuf, String> {
    let made = model.join("encoder-model.dequantize.onnx");
    if made.exists() {
        return Ok(made);
    }
    let mut m = requant::read(&model.join("encoder-model.int8.onnx"))?;
    requant::rewrite(&mut m)?;
    let bytes = protobuf::Message::write_to_bytes(&m).map_err(err("encoder"))?;
    // written whole under another name first: a start stopped halfway leaves no broken encoder behind
    let part = model.join("encoder-model.dequantize.onnx.part");
    std::fs::write(&part, bytes).map_err(err("encoder"))?;
    std::fs::rename(&part, &made).map_err(err("encoder"))?;
    Ok(made)
}

pub fn default_paths(voice: &Path) -> (PathBuf, PathBuf) {
    (voice.join("models/parakeet-tdt-0.6b-v3-int8"), voice.join(".venv/Lib/site-packages/openvino/libs"))
}
