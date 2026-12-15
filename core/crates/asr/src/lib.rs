//! Speech recognition in the core: NVIDIA Parakeet TDT 0.6B v3 (int8, the onnx-asr export in
//! voice/models/parakeet-tdt-0.6b-v3-int8), without Python.
//!
//! Three graphs: the features (nemo128.onnx, 128 mel bands, onnxruntime), the encoder (OpenVINO on the chosen cores:
//! 95 % of the time is here, and OpenVINO did it three times faster than onnxruntime), and the decoder with its
//! joint network (onnxruntime), run step by step by the TDT rule: each step gives a token and how many frames to
//! skip. The rules are onnx-asr's (asr.py `_AsrWithTransducerDecoding`, models/nemo.py `NemoConformerTdt`).

mod campplus;
pub mod conformer;
mod decode;
pub mod native;
pub mod transducer;
pub mod mel;
mod model;
mod ov;
pub mod speaker;
pub mod whisper;

pub use decode::{detokenize, tdt_greedy, Step};
pub use model::{default_paths, encoder_file, Cores, Encoded, Parakeet};
pub use native::{candle_device, CandleParakeet};
