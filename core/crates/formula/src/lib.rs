//! Formula recognition in the core: Texo (20M parameters, image to LaTeX) on the video card through onnxruntime,
//! without Python. The CUDA provider is the default, TensorRT is optional (`"provider": "tensorrt"`), `"cpu"`
//! turns the card off, `"candle"` runs the published safetensors on candle (net.rs), the encoder on the card and the
//! decoder on the processor. Two graphs: the encoder (one image to 2048-wide states) and the merged decoder with a key/value
//! cache, run by greedy decoding. Every number (sizes, mean, std, token ids, time limit) is in config.json; a
//! missing key is an error, there are no defaults in code. The reference is ocr-lab/scripts/bench_texo_raw.py.

mod config;
mod engine;
mod net;
mod preprocess;
mod vocab;
mod worker;

pub use config::Config;
pub use engine::{Formula, Recognition};
pub use preprocess::preprocess;
pub use vocab::Vocab;
pub use worker::Worker;
