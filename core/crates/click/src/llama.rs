//! The part of llama.cpp's C API that Holo needs, loaded at run time from the DLLs of an official llama.cpp release
//! (llama.dll, mtmd.dll, ggml.dll and the backends beside them), so Daimo needs neither CMake nor a CUDA build of its
//! own. The structs copy llama.h and mtmd.h of release b13171 field by field: their sizes and offsets are checked
//! against a C probe of those headers (D:/Experiments/clicks/probe) in the tests below. Another release may move a
//! field: then the probe is run again on its headers and the numbers here follow it.

use std::ffi::{c_char, c_void, CStr, CString};
use std::path::Path;

pub type Token = i32;
pub type Pos = i32;
type Callback = Option<unsafe extern "C" fn()>;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ModelParams {
    pub devices: *mut c_void,
    pub tensor_buft_overrides: *const c_void,
    pub n_gpu_layers: i32,
    pub split_mode: i32,
    pub load_mode: i32,
    pub lazy_mode: i32,
    pub main_gpu: i32,
    pub tensor_split: *const f32,
    pub progress_callback: Callback,
    pub progress_callback_user_data: *mut c_void,
    pub kv_overrides: *const c_void,
    pub vocab_only: bool,
    pub check_tensors: bool,
    pub use_extra_bufts: bool,
    pub no_host: bool,
    pub no_alloc: bool,
    pub load_mtp: bool,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ContextParams {
    pub n_ctx: u32,
    pub n_batch: u32,
    pub n_ubatch: u32,
    pub n_seq_max: u32,
    pub n_rs_seq: u32,
    pub n_outputs_max: u32,
    pub n_outputs_max_per_seq: u32,
    pub n_threads: i32,
    pub n_threads_batch: i32,
    pub ctx_type: i32,
    pub rope_scaling_type: i32,
    pub pooling_type: i32,
    pub attention_type: i32,
    pub flash_attn_type: i32,
    pub rope_freq_base: f32,
    pub rope_freq_scale: f32,
    pub yarn_ext_factor: f32,
    pub yarn_attn_factor: f32,
    pub yarn_beta_fast: f32,
    pub yarn_beta_slow: f32,
    pub yarn_orig_ctx: u32,
    pub cb_eval: Callback,
    pub cb_eval_user_data: *mut c_void,
    pub type_k: i32,
    pub type_v: i32,
    pub moe_cache_size: usize,
    pub moe_cache_cpu_share: f32,
    pub abort_callback: Callback,
    pub abort_callback_data: *mut c_void,
    pub embeddings: bool,
    pub offload_kqv: bool,
    pub no_perf: bool,
    pub op_offload: bool,
    pub swa_full: bool,
    pub kv_unified: bool,
    pub samplers: *mut c_void,
    pub n_samplers: usize,
    pub ctx_other: *mut c_void,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct MtmdParams {
    pub use_gpu: bool,
    pub device: *mut c_void,
    pub print_timings: bool,
    pub n_threads: i32,
    pub image_marker: *const c_char,
    pub media_marker: *const c_char,
    pub flash_attn_type: i32,
    pub warmup: bool,
    pub image_min_tokens: i32,
    pub image_max_tokens: i32,
    pub cb_eval: Callback,
    pub cb_eval_user_data: *mut c_void,
    pub batch_max_tokens: i32,
    pub progress_callback: Callback,
    pub progress_callback_user_data: *mut c_void,
}

#[repr(C)]
pub struct InputText {
    pub text: *const c_char,
    pub text_len: usize,
    pub add_special: bool,
    pub parse_special: bool,
}

#[repr(C)]
pub struct Batch {
    pub n_tokens: i32,
    pub token: *mut Token,
    pub embd: *mut f32,
    pub pos: *mut Pos,
    pub n_seq_id: *mut i32,
    pub seq_id: *mut *mut i32,
    pub logits: *mut i8,
}

type LogCallback = unsafe extern "C" fn(level: i32, text: *const c_char, user: *mut c_void);

/// ggml's levels: 0 none, 1 debug, 2 info, 3 warn, 4 error, 5 the rest of the last line.
unsafe extern "C" fn errors_only(level: i32, text: *const c_char, _: *mut c_void) {
    if level == 4 && !text.is_null() {
        eprint!("llama.cpp: {}", CStr::from_ptr(text).to_string_lossy());
    }
}

/// The functions, copied out of the DLLs, which stay loaded as long as this lives.
pub struct Api {
    pub model_default_params: unsafe extern "C" fn() -> ModelParams,
    pub model_load_from_file: unsafe extern "C" fn(*const c_char, ModelParams) -> *mut c_void,
    pub model_free: unsafe extern "C" fn(*mut c_void),
    pub model_get_vocab: unsafe extern "C" fn(*const c_void) -> *const c_void,
    pub vocab_n_tokens: unsafe extern "C" fn(*const c_void) -> i32,
    pub vocab_is_eog: unsafe extern "C" fn(*const c_void, Token) -> bool,
    pub token_to_piece: unsafe extern "C" fn(*const c_void, Token, *mut c_char, i32, i32, bool) -> i32,
    pub context_default_params: unsafe extern "C" fn() -> ContextParams,
    pub init_from_model: unsafe extern "C" fn(*mut c_void, ContextParams) -> *mut c_void,
    pub free: unsafe extern "C" fn(*mut c_void),
    pub get_memory: unsafe extern "C" fn(*const c_void) -> *mut c_void,
    pub memory_clear: unsafe extern "C" fn(*mut c_void, bool),
    pub decode: unsafe extern "C" fn(*mut c_void, Batch) -> i32,
    pub get_logits_ith: unsafe extern "C" fn(*mut c_void, i32) -> *mut f32,
    pub mtmd_default_marker: unsafe extern "C" fn() -> *const c_char,
    pub mtmd_context_params_default: unsafe extern "C" fn() -> MtmdParams,
    pub mtmd_init_from_file: unsafe extern "C" fn(*const c_char, *const c_void, MtmdParams) -> *mut c_void,
    pub mtmd_free: unsafe extern "C" fn(*mut c_void),
    pub mtmd_bitmap_init: unsafe extern "C" fn(u32, u32, *const u8) -> *mut c_void,
    pub mtmd_bitmap_free: unsafe extern "C" fn(*mut c_void),
    pub mtmd_input_chunks_init: unsafe extern "C" fn() -> *mut c_void,
    pub mtmd_input_chunks_free: unsafe extern "C" fn(*mut c_void),
    pub mtmd_tokenize: unsafe extern "C" fn(*const c_void, *mut c_void, *const InputText, *const *const c_void, usize) -> i32,
    pub mtmd_helper_get_n_tokens: unsafe extern "C" fn(*const c_void) -> usize,
    pub mtmd_helper_eval_chunks: unsafe extern "C" fn(*mut c_void, *mut c_void, *const c_void, Pos, i32, i32, bool, *mut Pos) -> i32,
    _libs: Vec<libloading::Library>,
}

fn open(dir: &Path, name: &str) -> Result<libloading::Library, String> {
    let path = dir.join(name);
    // SAFETY: the DLLs of a llama.cpp release; their DllMain does no more than the C runtime's.
    #[cfg(windows)]
    let lib = unsafe {
        use libloading::os::windows::{Library, LOAD_LIBRARY_SEARCH_DEFAULT_DIRS, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR};
        Library::load_with_flags(&path, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS).map(libloading::Library::from)
    };
    #[cfg(not(windows))]
    let lib = unsafe { libloading::Library::new(&path) };
    lib.map_err(|e| format!("{}: {e}", path.display()))
}

macro_rules! sym {
    ($lib:expr, $name:literal) => {
        // SAFETY: the type is the one of the header of the release named at the top of this file.
        *unsafe { $lib.get(concat!($name, "\0").as_bytes()) }.map_err(|e| format!("{}: {e}", $name))?
    };
}

impl Api {
    /// The libraries of `dir`, with every backend of the folder (CUDA, the CPU variants) registered.
    pub fn load(dir: &Path) -> Result<Self, String> {
        // ggml loads its backends by full path, and Windows looks for what they need (libomp, cudart, cublas) along
        // PATH, not beside them: the folder goes in front of PATH.
        let old = std::env::var_os("PATH").unwrap_or_default();
        let dirs = std::iter::once(dir.to_path_buf()).chain(std::env::split_paths(&old));
        std::env::set_var("PATH", std::env::join_paths(dirs).map_err(|e| e.to_string())?);
        let ggml = open(dir, if cfg!(windows) { "ggml.dll" } else { "libggml.so" })?;
        let llama = open(dir, if cfg!(windows) { "llama.dll" } else { "libllama.so" })?;
        let mtmd = open(dir, if cfg!(windows) { "mtmd.dll" } else { "libmtmd.so" })?;
        let load_all: unsafe extern "C" fn(*const c_char) = sym!(ggml, "ggml_backend_load_all_from_path");
        let log_set: unsafe extern "C" fn(Option<LogCallback>, *mut c_void) = sym!(llama, "llama_log_set");
        let mtmd_log_set: unsafe extern "C" fn(Option<LogCallback>, *mut c_void) = sym!(mtmd, "mtmd_log_set");
        let helper_log_set: unsafe extern "C" fn(Option<LogCallback>, *mut c_void) = sym!(mtmd, "mtmd_helper_log_set");
        let backend_init: unsafe extern "C" fn() = sym!(llama, "llama_backend_init");
        let folder = CString::new(dir.to_string_lossy().as_bytes()).map_err(|e| e.to_string())?;
        // SAFETY: plain calls of the C API with valid arguments.
        unsafe {
            log_set(Some(errors_only), std::ptr::null_mut());
            mtmd_log_set(Some(errors_only), std::ptr::null_mut());
            helper_log_set(Some(errors_only), std::ptr::null_mut());
            load_all(folder.as_ptr());
            backend_init();
        }
        Ok(Self {
            model_default_params: sym!(llama, "llama_model_default_params"),
            model_load_from_file: sym!(llama, "llama_model_load_from_file"),
            model_free: sym!(llama, "llama_model_free"),
            model_get_vocab: sym!(llama, "llama_model_get_vocab"),
            vocab_n_tokens: sym!(llama, "llama_vocab_n_tokens"),
            vocab_is_eog: sym!(llama, "llama_vocab_is_eog"),
            token_to_piece: sym!(llama, "llama_token_to_piece"),
            context_default_params: sym!(llama, "llama_context_default_params"),
            init_from_model: sym!(llama, "llama_init_from_model"),
            free: sym!(llama, "llama_free"),
            get_memory: sym!(llama, "llama_get_memory"),
            memory_clear: sym!(llama, "llama_memory_clear"),
            decode: sym!(llama, "llama_decode"),
            get_logits_ith: sym!(llama, "llama_get_logits_ith"),
            mtmd_default_marker: sym!(mtmd, "mtmd_default_marker"),
            mtmd_context_params_default: sym!(mtmd, "mtmd_context_params_default"),
            mtmd_init_from_file: sym!(mtmd, "mtmd_init_from_file"),
            mtmd_free: sym!(mtmd, "mtmd_free"),
            mtmd_bitmap_init: sym!(mtmd, "mtmd_bitmap_init"),
            mtmd_bitmap_free: sym!(mtmd, "mtmd_bitmap_free"),
            mtmd_input_chunks_init: sym!(mtmd, "mtmd_input_chunks_init"),
            mtmd_input_chunks_free: sym!(mtmd, "mtmd_input_chunks_free"),
            mtmd_tokenize: sym!(mtmd, "mtmd_tokenize"),
            mtmd_helper_get_n_tokens: sym!(mtmd, "mtmd_helper_get_n_tokens"),
            mtmd_helper_eval_chunks: sym!(mtmd, "mtmd_helper_eval_chunks"),
            _libs: vec![mtmd, llama, ggml],
        })
    }
}

#[cfg(all(test, target_pointer_width = "64"))]
mod tests {
    use std::mem::{offset_of, size_of};

    use super::*;

    /// The numbers printed by probe.c compiled with MSVC x64 against the headers of b13171.
    #[test]
    fn the_structs_have_the_layout_of_the_headers_of_the_release() {
        assert_eq!(size_of::<ModelParams>(), 80);
        assert_eq!(offset_of!(ModelParams, n_gpu_layers), 16);
        assert_eq!(offset_of!(ModelParams, main_gpu), 32);
        assert_eq!(offset_of!(ModelParams, tensor_split), 40);
        assert_eq!(offset_of!(ModelParams, kv_overrides), 64);
        assert_eq!(offset_of!(ModelParams, vocab_only), 72);
        assert_eq!(offset_of!(ModelParams, load_mtp), 77);

        assert_eq!(size_of::<ContextParams>(), 176);
        assert_eq!(offset_of!(ContextParams, n_ctx), 0);
        assert_eq!(offset_of!(ContextParams, n_batch), 4);
        assert_eq!(offset_of!(ContextParams, n_ubatch), 8);
        assert_eq!(offset_of!(ContextParams, n_seq_max), 12);
        assert_eq!(offset_of!(ContextParams, n_threads), 28);
        assert_eq!(offset_of!(ContextParams, flash_attn_type), 52);
        assert_eq!(offset_of!(ContextParams, rope_freq_base), 56);
        assert_eq!(offset_of!(ContextParams, cb_eval), 88);
        assert_eq!(offset_of!(ContextParams, type_k), 104);
        assert_eq!(offset_of!(ContextParams, moe_cache_size), 112);
        assert_eq!(offset_of!(ContextParams, abort_callback), 128);
        assert_eq!(offset_of!(ContextParams, embeddings), 144);
        assert_eq!(offset_of!(ContextParams, no_perf), 146);
        assert_eq!(offset_of!(ContextParams, kv_unified), 149);
        assert_eq!(offset_of!(ContextParams, samplers), 152);
        assert_eq!(offset_of!(ContextParams, ctx_other), 168);

        assert_eq!(size_of::<MtmdParams>(), 96);
        assert_eq!(offset_of!(MtmdParams, use_gpu), 0);
        assert_eq!(offset_of!(MtmdParams, device), 8);
        assert_eq!(offset_of!(MtmdParams, print_timings), 16);
        assert_eq!(offset_of!(MtmdParams, n_threads), 20);
        assert_eq!(offset_of!(MtmdParams, media_marker), 32);
        assert_eq!(offset_of!(MtmdParams, flash_attn_type), 40);
        assert_eq!(offset_of!(MtmdParams, warmup), 44);
        assert_eq!(offset_of!(MtmdParams, image_max_tokens), 52);
        assert_eq!(offset_of!(MtmdParams, batch_max_tokens), 72);
        assert_eq!(offset_of!(MtmdParams, progress_callback_user_data), 88);

        assert_eq!(size_of::<InputText>(), 24);
        assert_eq!(offset_of!(InputText, add_special), 16);
        assert_eq!(offset_of!(InputText, parse_special), 17);

        assert_eq!(size_of::<Batch>(), 56);
        assert_eq!(offset_of!(Batch, token), 8);
        assert_eq!(offset_of!(Batch, logits), 48);
    }
}
