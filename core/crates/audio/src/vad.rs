//! Silero's voice detector (silero_vad_v6.onnx, the one faster-whisper ships), one window of 512 samples at a time
//! with its state kept. The Python tutor ran it over the last 1.2 s of audio from scratch at every tick, 37 windows
//! for the 3 new ones; here each window is run once.

use std::path::Path;

use ndarray::{Array2, Array3};
use ort::session::Session;
use ort::value::Tensor;

use crate::spans::WINDOW;

const CONTEXT: usize = 64;

pub struct Silero(Engine);

enum Engine {
    Onnx(Onnx),
    Candle(Box<crate::silero_net::Net>),
}

struct Onnx {
    session: Session,
    h: Array3<f32>,
    c: Array3<f32>,
    context: [f32; CONTEXT],
}

impl Onnx {
    fn new(model: &Path) -> ort::Result<Self> {
        let session = Session::builder()?.with_intra_threads(1)?.with_inter_threads(1)?.commit_from_file(model)?;
        Ok(Self { session, h: Array3::zeros((1, 1, 128)), c: Array3::zeros((1, 1, 128)), context: [0.0; CONTEXT] })
    }

    fn reset(&mut self) {
        self.h.fill(0.0);
        self.c.fill(0.0);
        self.context = [0.0; CONTEXT];
    }

    fn prob(&mut self, window: &[f32]) -> ort::Result<f32> {
        let mut input = Vec::with_capacity(CONTEXT + WINDOW);
        input.extend_from_slice(&self.context);
        input.extend_from_slice(window);
        self.context.copy_from_slice(&window[WINDOW - CONTEXT..]);
        let input = Array2::from_shape_vec((1, CONTEXT + WINDOW), input).expect("shape");
        let outputs = self.session.run(ort::inputs![
            "input" => Tensor::from_array(input)?,
            "h" => Tensor::from_array(self.h.clone())?,
            "c" => Tensor::from_array(self.c.clone())?,
        ])?;
        let p = outputs[0].try_extract_array::<f32>()?.iter().copied().next().unwrap_or(0.0);
        let h = outputs[1].try_extract_array::<f32>()?;
        let c = outputs[2].try_extract_array::<f32>()?;
        self.h.as_slice_mut().unwrap().copy_from_slice(h.as_slice().unwrap());
        self.c.as_slice_mut().unwrap().copy_from_slice(c.as_slice().unwrap());
        Ok(p)
    }
}

impl Silero {
    /// A .safetensors file (requant's onnx-weights) runs on candle, an .onnx one on onnxruntime.
    pub fn new(model: &Path) -> Result<Self, String> {
        let said = |e: String| format!("{}: {e}", model.display());
        Ok(Self(if model.extension().is_some_and(|e| e == "safetensors") {
            Engine::Candle(Box::new(crate::silero_net::Net::load(model).map_err(|e| said(e.to_string()))?))
        } else {
            Engine::Onnx(Onnx::new(model).map_err(|e| said(e.to_string()))?)
        }))
    }

    /// A new stream: the state of the last one is forgotten.
    pub fn reset(&mut self) {
        match &mut self.0 {
            Engine::Onnx(n) => n.reset(),
            Engine::Candle(n) => n.reset(),
        }
    }

    /// The probability that this window of 512 samples (16 kHz) holds voice.
    pub fn prob(&mut self, window: &[f32]) -> Result<f32, String> {
        assert_eq!(window.len(), WINDOW);
        match &mut self.0 {
            Engine::Onnx(n) => n.prob(window).map_err(|e| e.to_string()),
            Engine::Candle(n) => n.prob(window).map_err(|e| e.to_string()),
        }
    }

    /// Every window of a whole recording, zero-padded to a full window, from a fresh state: what faster-whisper
    /// computes for get_speech_timestamps.
    pub fn probs(&mut self, audio: &[f32]) -> Result<Vec<f32>, String> {
        self.reset();
        let mut padded = audio.to_vec();
        padded.resize(audio.len() + (WINDOW - audio.len() % WINDOW), 0.0);
        padded.chunks_exact(WINDOW).map(|w| self.prob(w)).collect()
    }
}
