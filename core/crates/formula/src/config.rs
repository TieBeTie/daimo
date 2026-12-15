use std::path::{Path, PathBuf};

use serde_json::Value;

/// Everything the recognizer needs, read from config.json.
#[derive(Clone, Debug)]
pub struct Config {
    pub model_dir: PathBuf,
    pub encoder_file: String,
    pub decoder_file: String,
    pub tokenizer_file: String,
    /// The published safetensors, for candle.
    pub weights_file: String,
    /// "candle", "cuda", "tensorrt" or "cpu".
    pub provider: String,
    pub cuda_device_id: i32,
    /// Folders with the CUDA/cuDNN DLLs, put in front of PATH before the session is made.
    pub dll_dirs: Vec<PathBuf>,
    pub tensorrt_cache_dir: PathBuf,
    pub tensorrt_fp16: bool,
    pub image_size: u32,
    pub mean: f32,
    pub std: f32,
    /// Pixels darker than this (after stretching the contrast to 0..255) count as ink.
    pub ink_threshold: f32,
    pub pad_value: u8,
    pub bos_token_id: i64,
    pub eos_token_id: i64,
    pub pad_token_id: i64,
    pub max_tokens: usize,
    pub time_limit_ms: u64,
    pub num_layers: usize,
    pub num_heads: usize,
    pub head_dim: usize,
    pub bench_runs: usize,
    /// Runs on a made-up crop when the worker loads: the graphs and the CUDA kernels get built, then the first real crop is hot.
    pub warmup_runs: usize,
    /// The time limit of those runs: the first one is slow (seconds), and a cut run would not finish the warming.
    pub warmup_time_limit_ms: u64,
}

impl Config {
    /// candle only where the card can run it (`card`: a build with CUDA and its libraries there), else onnxruntime.
    pub fn on(mut self, card: bool) -> Self {
        if self.provider == "candle" && !card {
            self.provider = "cuda".into();
        }
        self
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let v: Value = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        Self::from_json(&v)
    }

    pub fn from_json(cfg: &Value) -> Result<Self, String> {
        let miss = |k: &str| format!("config.json: \"{k}\" is missing or has the wrong type");
        let text = |k: &str| cfg[k].as_str().map(String::from).ok_or(miss(k));
        let int = |k: &str| cfg[k].as_i64().ok_or(miss(k));
        let uint = |k: &str| cfg[k].as_u64().ok_or(miss(k));
        let float = |k: &str| cfg[k].as_f64().ok_or(miss(k));
        let flag = |k: &str| cfg[k].as_bool().ok_or(miss(k));
        let dirs = cfg["dll_dirs"].as_array().ok_or(miss("dll_dirs"))?;
        let dll_dirs =
            dirs.iter().map(|d| d.as_str().map(PathBuf::from).ok_or(miss("dll_dirs"))).collect::<Result<_, _>>()?;
        let provider = text("provider")?;
        if !["candle", "cuda", "tensorrt", "cpu"].contains(&provider.as_str()) {
            return Err(format!("config.json: \"provider\" is \"{provider}\", expected candle, cuda, tensorrt or cpu"));
        }
        Ok(Self {
            model_dir: PathBuf::from(text("model_dir")?),
            encoder_file: text("encoder_file")?,
            decoder_file: text("decoder_file")?,
            tokenizer_file: text("tokenizer_file")?,
            weights_file: text("weights_file")?,
            provider,
            cuda_device_id: int("cuda_device_id")? as i32,
            dll_dirs,
            tensorrt_cache_dir: PathBuf::from(text("tensorrt_cache_dir")?),
            tensorrt_fp16: flag("tensorrt_fp16")?,
            image_size: uint("image_size")? as u32,
            mean: float("mean")? as f32,
            std: float("std")? as f32,
            ink_threshold: float("ink_threshold")? as f32,
            pad_value: uint("pad_value")? as u8,
            bos_token_id: int("bos_token_id")?,
            eos_token_id: int("eos_token_id")?,
            pad_token_id: int("pad_token_id")?,
            max_tokens: uint("max_tokens")? as usize,
            time_limit_ms: uint("time_limit_ms")?,
            num_layers: uint("num_layers")? as usize,
            num_heads: uint("num_heads")? as usize,
            head_dim: uint("head_dim")? as usize,
            bench_runs: uint("bench_runs")? as usize,
            warmup_runs: uint("warmup_runs")? as usize,
            warmup_time_limit_ms: uint("warmup_time_limit_ms")?,
        })
    }
}
