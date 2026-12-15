//! Parakeet on candle, no ONNX: the features (mel), the encoder (conformer) and the transducer (prediction and joint
//! networks) read from the safetensors onnx-weights wrote next to the ONNX files, decoded by the same TDT rule.

use std::cell::RefCell;
use std::path::Path;

use candle_core::Device;

use crate::conformer::Encoder;
use crate::decode::{argmax_of, detokenize, tdt_greedy, Step};
use crate::mel::Mel;
use crate::transducer::Decoder;

const MAX_TOKENS_PER_STEP: usize = 10;

pub struct CandleParakeet {
    mel: Mel,
    encoder: Encoder,
    decoder: Decoder,
    vocab: Vec<String>,
    blank: usize,
    _last: card::GiveBack,
}

impl CandleParakeet {
    /// model: the folder with features.safetensors, encoder.safetensors, decoder_joint.safetensors and vocab.txt.
    pub fn load(model: &Path, device: &Device) -> Result<Self, String> {
        let (vocab, blank) = crate::model::vocab(model)?;
        let mut me = Self {
            mel: Mel::load(&model.join("features.safetensors"))?,
            encoder: Encoder::load(&model.join("encoder.safetensors"), device)?,
            decoder: Decoder::load(&model.join("decoder_joint.safetensors"), device)?,
            vocab,
            blank,
            _last: card::GiveBack(device.clone()),
        };
        me.recognize(&vec![0.0; 16_000])?; // warm-up, as the ONNX Parakeet does
        Ok(me)
    }

    /// The Q8_0 files beside the model's int8 safetensors, once, offline: at install or when the model is fetched.
    pub fn prepare(model: &Path) -> Result<(), String> {
        Encoder::prepare(&model.join("encoder.safetensors"))?;
        Decoder::prepare(&model.join("decoder_joint.safetensors"))
    }

    /// The encoder's first k blocks held loaded, the others read for each phrase (conformer::Encoder::keep).
    pub fn keep(&mut self, k: usize) -> Result<(), String> {
        self.encoder.keep(k)
    }

    /// Block i of the encoder loaded, as a unit of the scheduler of its own (conformer::Encoder::hold).
    pub fn hold(&mut self, i: usize) -> Result<(), String> {
        self.encoder.hold(i)
    }

    /// How many blocks of the encoder are loaded.
    pub fn resident(&self) -> usize {
        self.encoder.resident()
    }

    /// Block i of the encoder let go.
    pub fn let_go(&mut self, i: usize) -> Result<(), String> {
        self.encoder.let_go(i)
    }

    /// The bytes of each encoder block of the model in `model`: what holding it costs.
    pub fn block_bytes(model: &Path) -> Result<Vec<u64>, String> {
        crate::conformer::block_bytes(&model.join("encoder.safetensors"))
    }

    /// The text of 16 kHz mono audio.
    pub fn recognize(&mut self, audio: &[f32]) -> Result<String, String> {
        let e = self.encoder.forward(&self.mel.features(audio))?;
        let frames = self.decoder.project(&e.data, e.len)?;
        let vocab_size = self.vocab.len();
        let d = &self.decoder;
        // the committed state, and the prediction of the last token over it with the state it leaves: computed once
        // for each committed state, as it changes only when a token is emitted
        let state = RefCell::new(d.start()?);
        let predicted = RefCell::new(None);
        let mut failure = None;
        let tokens = tdt_greedy(
            e.len,
            self.blank,
            MAX_TOKENS_PER_STEP,
            |prev, t| {
                let run = || -> Result<Step, String> {
                    if predicted.borrow().is_none() {
                        *predicted.borrow_mut() = Some(d.predict(prev, &state.borrow())?);
                    }
                    let p = predicted.borrow();
                    let frame = frames.narrow(0, t, 1).map_err(crate::conformer::err)?;
                    let o = d.joint(&frame, &p.as_ref().unwrap().0)?;
                    Ok(Step { logits: o[..vocab_size].to_vec(), skip: argmax_of(&o[vocab_size..]) })
                };
                run().unwrap_or_else(|e| {
                    failure = Some(e);
                    Step { logits: vec![], skip: usize::MAX / 4 }
                })
            },
            || {
                if let Some((_, next)) = predicted.borrow_mut().take() {
                    *state.borrow_mut() = next;
                }
            },
        );
        if let Some(e) = failure {
            return Err(e);
        }
        let pieces: Vec<&str> = tokens.iter().map(|&t| self.vocab[t].as_str()).collect();
        Ok(detokenize(&pieces).trim().to_string())
    }
}

pub use card::device as candle_device;

#[cfg(test)]
mod tests {
    use super::*;

    /// Where CandleParakeet::load spends its time. TUTOR_CUDA=1 for the card.
    #[test]
    #[ignore = "loads the 650 MB model"]
    fn profile_of_the_load() {
        let m = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../voice/models/parakeet-tdt-0.6b-v3-int8");
        let clock = std::time::Instant::now;
        let t = clock();
        let dev = candle_device(std::env::var_os("TUTOR_CUDA").is_some()).unwrap();
        let device = t.elapsed().as_secs_f64();
        let t = clock();
        let encoder = Encoder::load(&m.join("encoder.safetensors"), &dev).unwrap();
        let enc = t.elapsed().as_secs_f64();
        let t = clock();
        let decoder = Decoder::load(&m.join("decoder_joint.safetensors"), &dev).unwrap();
        let dec = t.elapsed().as_secs_f64();
        let (vocab, blank) = crate::model::vocab(&m).unwrap();
        let mut p = CandleParakeet { mel: Mel::load(&m.join("features.safetensors")).unwrap(), encoder, decoder, vocab, blank, _last: card::GiveBack(Device::Cpu) };
        let t = clock();
        p.recognize(&vec![0.0; 16_000]).unwrap();
        let warm = t.elapsed().as_secs_f64();
        let t = clock();
        p.recognize(&vec![0.0; 16_000]).unwrap();
        let again = t.elapsed().as_secs_f64();
        eprintln!("device {device:.2} s, encoder {enc:.2} s, decoder {dec:.2} s, warm-up {warm:.2} s, again {again:.2} s");
    }
}
