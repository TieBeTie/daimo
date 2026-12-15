//! The encoder on OpenVINO's C API itself. The openvino crate compiles only a model already read into memory, and
//! that way OpenVINO's cache of compiled models is not looked up: 5.2 s on every load. Compiled from the file, as
//! Python's `core.compile_model(path)` does, the cache is used.

use std::ffi::{c_void, CString};
use std::path::Path;

use openvino_sys as sys;
use sys::{
    ov_compiled_model_t, ov_core_t, ov_element_type_e, ov_infer_request_t, ov_shape_t, ov_status_e, ov_tensor_t,
};

fn ok(what: &str, s: ov_status_e) -> Result<(), String> {
    if s == ov_status_e::OK {
        Ok(())
    } else {
        Err(format!("OpenVINO {what}: {s:?}"))
    }
}

fn cstr(s: &str) -> CString {
    CString::new(s).unwrap()
}

pub struct OvEncoder {
    core: *mut ov_core_t,
    compiled: *mut ov_compiled_model_t,
    request: *mut ov_infer_request_t,
}

unsafe impl Send for OvEncoder {}

/// The output of one run: [dim, t_out] and how many of its frames are the audio's.
pub struct Out {
    pub data: Vec<f32>,
    pub dim: usize,
    pub t_out: usize,
    pub len: usize,
}

struct Tensor(*mut ov_tensor_t);

impl Drop for Tensor {
    fn drop(&mut self) {
        unsafe { sys::ov_tensor_free(self.0) }
    }
}

fn shape(dims: &[i64]) -> Result<ov_shape_t, String> {
    let mut s = ov_shape_t { rank: 0, dims: std::ptr::null_mut() };
    ok("shape", unsafe { sys::ov_shape_create(dims.len() as i64, dims.as_ptr(), &mut s) })?;
    Ok(s)
}

/// A tensor that owns its own copy of `data`.
fn tensor<T: Copy>(kind: ov_element_type_e, dims: &[i64], data: &[T]) -> Result<Tensor, String> {
    let mut s = shape(dims)?;
    let mut t = std::ptr::null_mut();
    let made = ok("tensor", unsafe { sys::ov_tensor_create(kind, s, &mut t) });
    unsafe { sys::ov_shape_free(&mut s) };
    made?;
    let t = Tensor(t);
    let mut p: *mut c_void = std::ptr::null_mut();
    ok("tensor data", unsafe { sys::ov_tensor_data(t.0, &mut p) })?;
    unsafe { std::ptr::copy_nonoverlapping(data.as_ptr(), p.cast::<T>(), data.len()) };
    Ok(t)
}

impl OvEncoder {
    pub fn new(model: &Path, cache: &Path, threads: u32, cores: &str) -> Result<Self, String> {
        Self::with(model, cache, threads, cores, &[])
    }

    /// With more properties of the CPU device (PERF_COUNT for the trace of the nodes).
    pub fn with(model: &Path, cache: &Path, threads: u32, cores: &str, extra: &[(&str, &str)]) -> Result<Self, String> {
        sys::library::load().map_err(|e| format!("OpenVINO: {e}"))?;
        let mut core = std::ptr::null_mut();
        ok("core", unsafe { sys::ov_core_create(&mut core) })?;
        let mut me = Self { core, compiled: std::ptr::null_mut(), request: std::ptr::null_mut() };
        let cpu = cstr("CPU");
        let cache = cache.to_string_lossy().to_string();
        let threads = threads.to_string();
        for (k, v) in [
            ("CACHE_DIR", cache.as_str()),
            ("INFERENCE_NUM_THREADS", threads.as_str()),
            ("SCHEDULING_CORE_TYPE", cores),
        ]
        .into_iter()
        .chain(extra.iter().copied())
        {
            let (k, v) = (cstr(k), cstr(v));
            ok("property", unsafe { sys::ov_core_set_property(me.core, cpu.as_ptr(), k.as_ptr(), v.as_ptr()) })?;
        }
        let path = cstr(&model.to_string_lossy());
        ok("compile", unsafe {
            sys::ov_core_compile_model_from_file(me.core, path.as_ptr(), cpu.as_ptr(), 0, &mut me.compiled)
        })?;
        ok("infer request", unsafe { sys::ov_compiled_model_create_infer_request(me.compiled, &mut me.request) })?;
        Ok(me)
    }

    /// features: [bands, frames] of which `len` are the audio's.
    pub fn run(&mut self, features: &[f32], bands: usize, frames: usize, len: i64) -> Result<Out, String> {
        let signal = tensor(ov_element_type_e::F32, &[1, bands as i64, frames as i64], features)?;
        let length = tensor(ov_element_type_e::I64, &[1], &[len])?;
        let (a, l) = (cstr("audio_signal"), cstr("length"));
        unsafe {
            ok("input", sys::ov_infer_request_set_tensor(self.request, a.as_ptr(), signal.0))?;
            ok("input", sys::ov_infer_request_set_tensor(self.request, l.as_ptr(), length.0))?;
            ok("infer", sys::ov_infer_request_infer(self.request))?;
        }
        let get = |name: &str| -> Result<Tensor, String> {
            let n = cstr(name);
            let mut t = std::ptr::null_mut();
            ok("output", unsafe { sys::ov_infer_request_get_tensor(self.request, n.as_ptr(), &mut t) })?;
            Ok(Tensor(t))
        };
        let out = get("outputs")?;
        let mut s = ov_shape_t { rank: 0, dims: std::ptr::null_mut() };
        ok("output shape", unsafe { sys::ov_tensor_get_shape(out.0, &mut s) })?;
        let dims: Vec<i64> = unsafe { std::slice::from_raw_parts(s.dims, s.rank as usize) }.to_vec();
        unsafe { sys::ov_shape_free(&mut s) };
        let (dim, t_out) = (dims[1] as usize, dims[2] as usize);
        let mut p: *mut c_void = std::ptr::null_mut();
        ok("output data", unsafe { sys::ov_tensor_data(out.0, &mut p) })?;
        let data = unsafe { std::slice::from_raw_parts(p.cast::<f32>(), dim * t_out) }.to_vec();
        let lens = get("encoded_lengths")?;
        ok("output data", unsafe { sys::ov_tensor_data(lens.0, &mut p) })?;
        let enc_len = unsafe { *p.cast::<i64>() } as usize;
        Ok(Out { data, dim, t_out, len: enc_len.min(t_out) })
    }
}

impl OvEncoder {
    #[cfg_attr(not(test), allow(dead_code))]
    /// The nodes of the last run as the plugin ran them: (name, type, kernel, microseconds). Needs PERF_COUNT=YES.
    pub fn trace(&self) -> Result<Vec<(String, String, String, i64)>, String> {
        let mut list = sys::ov_profiling_info_list_t { profiling_infos: std::ptr::null_mut(), size: 0 };
        ok("profiling", unsafe { sys::ov_infer_request_get_profiling_info(self.request, &mut list) })?;
        let s = |p: *const std::os::raw::c_char| unsafe { std::ffi::CStr::from_ptr(p) }.to_string_lossy().into_owned();
        let out = unsafe { std::slice::from_raw_parts(list.profiling_infos, list.size) }
            .iter()
            .map(|i| (s(i.node_name), s(i.node_type), s(i.exec_type), i.real_time))
            .collect();
        unsafe { sys::ov_profiling_info_list_free(&mut list) };
        Ok(out)
    }
}

impl Drop for OvEncoder {
    fn drop(&mut self) {
        unsafe {
            if !self.request.is_null() {
                sys::ov_infer_request_free(self.request);
            }
            if !self.compiled.is_null() {
                sys::ov_compiled_model_free(self.compiled);
            }
            sys::ov_core_free(self.core);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Which kernels the encoder runs, by node type and kernel, with their time: f32 or int8 matrix products.
    /// TUTOR_PARAKEET_DIR: another build of the model (requant). cargo test -p asr --release trace -- --ignored --nocapture
    #[test]
    #[ignore = "loads the 650 MB model"]
    fn trace_of_the_encoder() {
        let voice = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../voice");
        let (model, libs) = crate::default_paths(&voice);
        let model = std::env::var_os("TUTOR_PARAKEET_DIR").map(std::path::PathBuf::from).unwrap_or(model);
        let mut path = std::env::var_os("PATH").unwrap_or_default();
        path = std::env::join_paths(std::iter::once(libs.clone()).chain(std::env::split_paths(&path))).unwrap();
        std::env::set_var("PATH", path);
        let cache = std::env::temp_dir().join(format!("tutor-ov-trace-{}", model.file_name().unwrap().to_string_lossy()));
        let mut e = OvEncoder::with(&model.join("encoder-model.int8.onnx"), &cache, 4, "PCORE_ONLY", &[("PERF_COUNT", "YES")]).unwrap();
        let frames = 300;
        let feat: Vec<f32> = (0..128 * frames).map(|i| ((i * 7919) % 1000) as f32 / 1000.0 - 0.5).collect();
        e.run(&feat, 128, frames, frames as i64).unwrap();
        let t = e.trace().unwrap();
        let mut by: std::collections::BTreeMap<(String, String), (usize, i64)> = Default::default();
        for (_, ty, kernel, us) in &t {
            let x = by.entry((ty.clone(), kernel.clone())).or_default();
            x.0 += 1;
            x.1 += us;
        }
        let mut rows: Vec<_> = by.into_iter().collect();
        rows.sort_by_key(|r| -r.1 .1);
        for ((ty, kernel), (n, us)) in rows.iter().take(25) {
            eprintln!("{n:4} x {ty:24} {kernel:36} {:8.1} ms", *us as f64 / 1000.0);
        }
        let blob: u64 = std::fs::read_dir(&cache).unwrap().flatten().map(|f| f.metadata().unwrap().len()).sum();
        eprintln!("compiled blob {} MB in {}", blob >> 20, cache.display());
    }
}
