//! Holo-3.1 (H company, Qwen3.5 with a vision encoder) through the DLLs of llama.cpp: the screenshot and the question go
//! in as one prompt, the answer is JSON `{"x":…,"y":…}` on a scale of `coordinate_scale`, read greedily token by token
//! the way llama-server does at temperature 0. Every number is in the holo.json of the model's folder; a missing key is
//! an error, there are no defaults in code.

use std::ffi::{c_void, CString};
use std::path::Path;
use std::time::Instant;

use image::RgbImage;
use serde_json::Value;

use crate::config::extend_path;
use crate::llama::{Api, Batch, InputText, Pos, Token};
use crate::{Found, Runtime};

/// The numbers of a Holo model, from the holo.json of its folder.
#[derive(Clone, Debug)]
pub struct HoloConfig {
    pub model_file: String,
    /// The vision encoder and its projector into the language model (llama.cpp's mmproj).
    pub mmproj_file: String,
    /// The folder, under the model's, of the llama.cpp release the model runs on (llama.dll, mtmd.dll, ggml and its
    /// backends): the model brings its own runtime.
    pub library_dir: String,
    /// The whole prompt, chat template included, with `{image}` where the screenshot goes and `{target}` the phrase.
    pub prompt: String,
    /// The fewest and the most tokens the screenshot becomes: fewer is faster and less exact. Qwen-VL models point
    /// worse below 1024 (llama.cpp's warning, issue 16842).
    pub image_min_tokens: i32,
    pub image_max_tokens: i32,
    pub context: u32,
    /// The tokens of the prompt given to the model at once (logical and physical batch of llama.cpp).
    pub batch: u32,
    pub ubatch: u32,
    pub max_tokens: usize,
    /// The coordinates of the answer run from 0 to this across the screenshot.
    pub coordinate_scale: f32,
}

impl HoloConfig {
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let v: Value = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        Self::from_json(&v)
    }

    pub fn from_json(cfg: &Value) -> Result<Self, String> {
        let miss = |k: &str| format!("holo.json: \"{k}\" is missing or has the wrong type");
        let text = |k: &str| cfg[k].as_str().map(String::from).ok_or(miss(k));
        let uint = |k: &str| cfg[k].as_u64().ok_or(miss(k));
        let prompt = text("prompt")?;
        for place in ["{image}", "{target}"] {
            if !prompt.contains(place) {
                return Err(format!("holo.json: \"prompt\" has no {place}"));
            }
        }
        Ok(Self {
            model_file: text("model_file")?,
            mmproj_file: text("mmproj_file")?,
            library_dir: text("library_dir")?,
            prompt,
            image_min_tokens: uint("image_min_tokens")? as i32,
            image_max_tokens: uint("image_max_tokens")? as i32,
            context: uint("context")? as u32,
            batch: uint("batch")? as u32,
            ubatch: uint("ubatch")? as u32,
            max_tokens: uint("max_tokens")? as usize,
            coordinate_scale: cfg["coordinate_scale"].as_f64().ok_or(miss("coordinate_scale"))? as f32,
        })
    }
}

/// The point of an answer `{"x":…,"y":…}` in pixels of a `w`×`h` screenshot; None without both coordinates.
pub fn json_point(text: &str, scale: f32, w: u32, h: u32) -> Option<(f32, f32)> {
    let v: Value = serde_json::from_str(text.trim()).ok()?;
    let (x, y) = (v["x"].as_f64()? as f32, v["y"].as_f64()? as f32);
    Some((x / scale * w as f32, y / scale * h as f32))
}

pub struct Holo {
    cfg: HoloConfig,
    api: Api,
    model: *mut c_void,
    ctx: *mut c_void,
    mtmd: *mut c_void,
    vocab: *const c_void,
    n_vocab: usize,
    marker: String,
}

// SAFETY: the handles are used by one thread at a time (every method takes &mut self or reads only the vocabulary).
unsafe impl Send for Holo {}

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

fn c_path(p: &Path) -> Result<CString, String> {
    CString::new(p.to_string_lossy().as_bytes()).map_err(|e| e.to_string())
}

/// The screenshot and the question as llama.cpp's chunks (text, image, text); freed with the value.
struct Chunks<'a> {
    api: &'a Api,
    chunks: *mut c_void,
    bitmap: *mut c_void,
}

impl Drop for Chunks<'_> {
    fn drop(&mut self) {
        // SAFETY: both were made by mtmd and are freed once.
        unsafe {
            (self.api.mtmd_input_chunks_free)(self.chunks);
            (self.api.mtmd_bitmap_free)(self.bitmap);
        }
    }
}

impl Holo {
    /// The model of the folder `dir` (its holo.json names the rest) with the llama.cpp DLLs of its `library_dir`;
    /// on the card when `rt.provider` is "cuda". `rt.dll_dirs` go in front of PATH.
    pub fn new(dir: &Path, rt: &Runtime) -> Result<Self, String> {
        let gpu = match rt.provider.as_str() {
            "cuda" => true,
            "cpu" => false,
            p => return Err(format!("holo: provider \"{p}\", expected cuda or cpu")),
        };
        let cfg = HoloConfig::load(&dir.join("holo.json"))?;
        let lib = dir.join(&cfg.library_dir);
        extend_path(rt);
        let api = Api::load(&lib)?;
        // SAFETY: calls of the C API in the order of its examples; every returned handle is checked before use.
        unsafe {
            let mut mp = (api.model_default_params)();
            mp.n_gpu_layers = if gpu { -1 } else { 0 };
            mp.main_gpu = rt.cuda_device_id;
            let model = (api.model_load_from_file)(c_path(&dir.join(&cfg.model_file))?.as_ptr(), mp);
            if model.is_null() {
                return Err(format!("holo: llama.cpp did not load {}", cfg.model_file));
            }
            let mut cp = (api.context_default_params)();
            cp.n_ctx = cfg.context;
            cp.n_batch = cfg.batch;
            cp.n_ubatch = cfg.ubatch;
            cp.n_seq_max = 1;
            cp.no_perf = true;
            let ctx = (api.init_from_model)(model, cp);
            if ctx.is_null() {
                (api.model_free)(model);
                return Err("holo: llama.cpp made no context".into());
            }
            let mut tp = (api.mtmd_context_params_default)();
            tp.use_gpu = gpu;
            tp.print_timings = false;
            tp.image_min_tokens = cfg.image_min_tokens;
            tp.image_max_tokens = cfg.image_max_tokens;
            let mtmd = (api.mtmd_init_from_file)(c_path(&dir.join(&cfg.mmproj_file))?.as_ptr(), model, tp);
            if mtmd.is_null() {
                (api.free)(ctx);
                (api.model_free)(model);
                return Err(format!("holo: llama.cpp did not load {}", cfg.mmproj_file));
            }
            let vocab = (api.model_get_vocab)(model);
            let n_vocab = (api.vocab_n_tokens)(vocab) as usize;
            let marker = std::ffi::CStr::from_ptr((api.mtmd_default_marker)()).to_string_lossy().into_owned();
            Ok(Self { cfg, api, model, ctx, mtmd, vocab, n_vocab, marker })
        }
    }

    fn chunks(&self, img: &RgbImage, target: &str) -> Result<Chunks<'_>, String> {
        let prompt = self.cfg.prompt.replace("{image}", &self.marker).replace("{target}", target);
        let text = CString::new(prompt).map_err(|e| e.to_string())?;
        // SAFETY: the bitmap copies the bytes of the RGB screenshot, w×h×3; the chunks hold the tokenized prompt.
        unsafe {
            let bitmap = (self.api.mtmd_bitmap_init)(img.width(), img.height(), img.as_raw().as_ptr());
            let c = Chunks { api: &self.api, chunks: (self.api.mtmd_input_chunks_init)(), bitmap };
            let input = InputText { text: text.as_ptr(), text_len: text.as_bytes().len(), add_special: true, parse_special: true };
            let bitmaps = [c.bitmap as *const c_void];
            let rc = (self.api.mtmd_tokenize)(self.mtmd, c.chunks, &input, bitmaps.as_ptr(), 1);
            if rc != 0 {
                return Err(format!("holo: mtmd_tokenize returned {rc}"));
            }
            Ok(c)
        }
    }

    /// The tokens of the prompt of this screenshot and target, the image's included.
    pub fn prompt_tokens(&mut self, img: &RgbImage, target: &str) -> Result<usize, String> {
        let c = self.chunks(img, target)?;
        // SAFETY: valid chunks.
        Ok(unsafe { (self.api.mtmd_helper_get_n_tokens)(c.chunks) })
    }

    /// The answer's text from its tokens.
    pub fn text(&self, ids: &[i64]) -> String {
        let mut bytes = Vec::new();
        for &id in ids {
            let mut buf = [0u8; 64];
            // SAFETY: the buffer's length is passed; a negative result would be the length needed, never for a JSON piece.
            let n = unsafe { (self.api.token_to_piece)(self.vocab, id as Token, buf.as_mut_ptr().cast(), buf.len() as i32, 0, false) };
            if n > 0 {
                bytes.extend_from_slice(&buf[..n as usize]);
            }
        }
        String::from_utf8_lossy(&bytes).into_owned()
    }

    /// Where the element `target` names is on the screenshot. `encoder_ms` is the prompt (screenshot and question),
    /// `decode_ms` the answer.
    pub fn find(&mut self, img: &RgbImage, target: &str) -> Result<Found, String> {
        let t0 = Instant::now();
        let c = self.chunks(img, target)?;
        let prep_ms = ms(t0);
        let t1 = Instant::now();
        let mut n_past: Pos = 0;
        // SAFETY: the context holds one sequence (0), cleared before each screenshot.
        let rc = unsafe {
            (self.api.memory_clear)((self.api.get_memory)(self.ctx), true);
            (self.api.mtmd_helper_eval_chunks)(self.mtmd, self.ctx, c.chunks, 0, 0, self.cfg.batch as i32, true, &mut n_past)
        };
        drop(c);
        if rc != 0 {
            return Err(format!("holo: the prompt failed ({rc})"));
        }
        let encoder_ms = ms(t1);
        let t2 = Instant::now();
        let mut ids: Vec<i64> = Vec::new();
        let mut text = String::new();
        while ids.len() < self.cfg.max_tokens {
            // SAFETY: the logits of the last token of the last decode, n_vocab floats.
            let row = unsafe { std::slice::from_raw_parts((self.api.get_logits_ith)(self.ctx, -1), self.n_vocab) };
            let mut next: Token = 0;
            for (i, &v) in row.iter().enumerate() {
                if v > row[next as usize] {
                    next = i as Token;
                }
            }
            // SAFETY: a token of the vocabulary.
            if unsafe { (self.api.vocab_is_eog)(self.vocab, next) } {
                break;
            }
            ids.push(next as i64);
            text.push_str(&self.text(&[next as i64]));
            if json_point(&text, self.cfg.coordinate_scale, 1, 1).is_some() {
                break; // the JSON is closed: the end-of-turn token would add nothing
            }
            let (mut token, mut pos, mut n_seq, mut seq, mut logits) = (next, n_past, 1i32, 0i32, 1i8);
            let mut seq_ptr: *mut i32 = &mut seq;
            let batch = Batch { n_tokens: 1, token: &mut token, embd: std::ptr::null_mut(), pos: &mut pos, n_seq_id: &mut n_seq, seq_id: &mut seq_ptr, logits: &mut logits };
            // SAFETY: the batch points at locals that outlive the call.
            let rc = unsafe { (self.api.decode)(self.ctx, batch) };
            if rc != 0 {
                return Err(format!("holo: decoding failed ({rc})"));
            }
            n_past += 1;
        }
        let point = json_point(&text, self.cfg.coordinate_scale, img.width(), img.height());
        Ok(Found { point, ids, prep_ms, encoder_ms, decode_ms: ms(t2), total_ms: ms(t0) })
    }
}

impl Drop for Holo {
    fn drop(&mut self) {
        // SAFETY: each handle was made in new and is freed once, the users before what they use.
        unsafe {
            (self.api.mtmd_free)(self.mtmd);
            (self.api.free)(self.ctx);
            (self.api.model_free)(self.model);
        }
    }
}
