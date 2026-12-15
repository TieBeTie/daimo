use std::borrow::Cow;
use std::time::Instant;

use image::RgbImage;
use ort::execution_providers::{CUDAExecutionProvider, TensorRTExecutionProvider};
use ort::session::builder::GraphOptimizationLevel;
use ort::session::{Session, SessionInputValue};
use ort::value::{DynValue, Tensor};

use crate::{preprocess, Config, Vocab};

/// One recognized crop.
#[derive(Clone, Debug)]
pub struct Recognition {
    pub latex: String,
    /// Token ids from the start token to the end token (when it came).
    pub ids: Vec<i64>,
    /// The time limit or the token limit stopped the decoding before the end token.
    pub truncated: bool,
    pub prep_ms: f64,
    pub encoder_ms: f64,
    pub decode_ms: f64,
    /// From the crop to the text: preprocessing, encoder and decoding.
    pub total_ms: f64,
}

pub struct Formula {
    cfg: Config,
    vocab: Vocab,
    nets: Nets,
}

enum Nets {
    Onnx { encoder: Session, decoder: Session },
    // the card's memory goes back after the networks are dropped: the last field
    Candle { encoder: crate::net::Encoder, decoder: crate::net::Decoder, dev: candle_core::Device, _last: card::GiveBack },
}

fn es<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

/// The CUDA/cuDNN folders from config.json go in front of PATH, where the provider DLLs look for their libraries.
fn extend_path(cfg: &Config) {
    let old = std::env::var_os("PATH").unwrap_or_default();
    let mut dirs: Vec<_> = cfg.dll_dirs.iter().map(|d| d.as_os_str().to_owned()).collect();
    dirs.extend(std::env::split_paths(&old).map(|p| p.into_os_string()));
    if let Ok(joined) = std::env::join_paths(dirs) {
        std::env::set_var("PATH", joined);
    }
}

/// The same greedy decoding on candle: the tokens, whether a limit cut them, the encoder's and the decoder's ms.
fn on_candle(
    cfg: &Config,
    encoder: &crate::net::Encoder,
    decoder: &crate::net::Decoder,
    dev: &candle_core::Device,
    pixels: &[f32],
    start: Instant,
    time_limit_ms: u64,
) -> candle_core::Result<(Vec<i64>, bool, f64, f64)> {
    let (t, size) = (Instant::now(), cfg.image_size as usize);
    let hidden = encoder.forward(&candle_core::Tensor::from_slice(pixels, (3, size, size), dev)?)?.to_device(&candle_core::Device::Cpu)?;
    let encoder_ms = ms(t);
    let t = Instant::now();
    let mut state = decoder.start(&hidden)?;
    let mut ids = vec![cfg.bos_token_id];
    let mut truncated = false;
    for step in 0..cfg.max_tokens {
        let next = decoder.step(&mut state, ids[step])?;
        ids.push(next);
        if next == cfg.eos_token_id {
            break;
        }
        if step + 1 == cfg.max_tokens || start.elapsed().as_millis() as u64 >= time_limit_ms {
            truncated = true;
            break;
        }
    }
    Ok((ids, truncated, encoder_ms, ms(t)))
}

impl Formula {
    pub fn new(cfg: Config) -> Result<Self, String> {
        let vocab = Vocab::load(&cfg.model_dir.join(&cfg.tokenizer_file))?;
        if cfg.provider == "candle" {
            let dev = card::device(true)?;
            let (encoder, decoder) =
                crate::net::load(&cfg.model_dir.join(&cfg.weights_file), cfg.num_heads, &dev, &candle_core::Device::Cpu).map_err(es)?;
            let _last = card::GiveBack(dev.clone());
            return Ok(Self { cfg, vocab, nets: Nets::Candle { encoder, decoder, dev, _last } });
        }
        extend_path(&cfg);
        // TensorRT takes the encoder only: the decoder's cache grows every step, a shape TensorRT would rebuild for.
        let encoder = Self::session(&cfg, &cfg.encoder_file, cfg.provider == "tensorrt")?;
        let decoder = Self::session(&cfg, &cfg.decoder_file, false)?;
        Ok(Self { cfg, vocab, nets: Nets::Onnx { encoder, decoder } })
    }

    fn session(cfg: &Config, file: &str, tensorrt: bool) -> Result<Session, String> {
        let mut b = Session::builder().map_err(es)?.with_optimization_level(GraphOptimizationLevel::Level3).map_err(es)?;
        if cfg.provider != "cpu" {
            let cuda = CUDAExecutionProvider::default().with_device_id(cfg.cuda_device_id).build().error_on_failure();
            b = if tensorrt {
                std::fs::create_dir_all(&cfg.tensorrt_cache_dir).map_err(es)?;
                let trt = TensorRTExecutionProvider::default()
                    .with_device_id(cfg.cuda_device_id)
                    .with_engine_cache(true)
                    .with_engine_cache_path(cfg.tensorrt_cache_dir.to_string_lossy())
                    .with_fp16(cfg.tensorrt_fp16)
                    .build()
                    .error_on_failure();
                b.with_execution_providers([trt, cuda]).map_err(es)?
            } else {
                b.with_execution_providers([cuda]).map_err(es)?
            };
        }
        b.commit_from_file(cfg.model_dir.join(file)).map_err(es)
    }

    pub fn config(&self) -> &Config {
        &self.cfg
    }

    /// Greedy decoding of one crop. Stops at the end token, at `max_tokens`, or when `time_limit_ms` has passed.
    pub fn recognize(&mut self, img: &RgbImage) -> Result<Recognition, String> {
        let limit = self.cfg.time_limit_ms;
        self.recognize_within(img, limit)
    }

    /// The same, with the time limit given for this run (the warming up runs without the usual one).
    pub fn recognize_within(&mut self, img: &RgbImage, time_limit_ms: u64) -> Result<Recognition, String> {
        let start = Instant::now();
        let cfg = self.cfg.clone();
        let size = cfg.image_size as i64;
        let pixels = preprocess(img, &cfg);
        let prep_ms = ms(start);

        let (encoder, decoder) = match &mut self.nets {
            Nets::Candle { encoder, decoder, dev, .. } => {
                let (ids, truncated, encoder_ms, decode_ms) = on_candle(&cfg, encoder, decoder, dev, &pixels, start, time_limit_ms).map_err(es)?;
                return Ok(Recognition { latex: self.vocab.decode(&ids), ids, truncated, prep_ms, encoder_ms, decode_ms, total_ms: ms(start) });
            }
            Nets::Onnx { encoder, decoder } => (encoder, decoder),
        };
        let t = Instant::now();
        let input = Tensor::from_array(([1, 3, size, size], pixels)).map_err(es)?;
        let mut out = encoder.run(ort::inputs!["pixel_values" => input]).map_err(es)?;
        let hidden: DynValue = out.remove("last_hidden_state").ok_or("encoder: no last_hidden_state")?;
        drop(out);
        let encoder_ms = ms(t);

        let t = Instant::now();
        let (layers, heads, dim) = (cfg.num_layers, cfg.num_heads as i64, cfg.head_dim as i64);
        // key and value of each layer: the decoder's own (grows) and the one over the encoder states (fixed)
        let mut own: Vec<DynValue> = Vec::new();
        let mut cross: Vec<DynValue> = Vec::new();
        for _ in 0..layers * 2 {
            // the first step runs the branch without cache; the graph still wants the inputs (a raw tensor cannot be empty), they are not read
            own.push(Tensor::from_array(([1, heads, 1, dim], vec![0f32; (heads * dim) as usize])).map_err(es)?.into_dyn());
            cross.push(Tensor::from_array(([1, heads, 1, dim], vec![0f32; (heads * dim) as usize])).map_err(es)?.into_dyn());
        }
        let kv = ["key", "value"];
        let mut ids = vec![cfg.bos_token_id];
        let mut truncated = false;
        for step in 0..cfg.max_tokens {
            let last = *ids.last().unwrap();
            let first = step == 0;
            let mut inputs: Vec<(Cow<str>, SessionInputValue)> = vec![
                ("input_ids".into(), Tensor::from_array(([1i64, 1], vec![last])).map_err(es)?.into()),
                ("encoder_hidden_states".into(), (&hidden).into()),
                ("use_cache_branch".into(), Tensor::from_array(([1i64], vec![!first])).map_err(es)?.into()),
            ];
            for l in 0..layers {
                for (k, name) in kv.iter().enumerate() {
                    inputs.push((format!("past_key_values.{l}.decoder.{name}").into(), (&own[l * 2 + k]).into()));
                    inputs.push((format!("past_key_values.{l}.encoder.{name}").into(), (&cross[l * 2 + k]).into()));
                }
            }
            let mut out = decoder.run(inputs).map_err(es)?;
            let next = {
                let (shape, logits) = out["logits"].try_extract_tensor::<f32>().map_err(es)?;
                let vocab = *shape.last().ok_or("decoder: logits without shape")? as usize;
                let row = &logits[logits.len() - vocab..];
                row.iter().enumerate().fold((0, f32::MIN), |b, (i, &v)| if v > b.1 { (i, v) } else { b }).0 as i64
            };
            for l in 0..layers {
                for (k, name) in kv.iter().enumerate() {
                    own[l * 2 + k] =
                        out.remove(format!("present.{l}.decoder.{name}")).ok_or("decoder: present.decoder missing")?;
                    if first {
                        cross[l * 2 + k] =
                            out.remove(format!("present.{l}.encoder.{name}")).ok_or("decoder: present.encoder missing")?;
                    }
                }
            }
            ids.push(next);
            if next == cfg.eos_token_id {
                break;
            }
            if step + 1 == cfg.max_tokens || start.elapsed().as_millis() as u64 >= time_limit_ms {
                truncated = true;
                break;
            }
        }
        let decode_ms = ms(t);
        Ok(Recognition { latex: self.vocab.decode(&ids), ids, truncated, prep_ms, encoder_ms, decode_ms, total_ms: ms(start) })
    }
}
