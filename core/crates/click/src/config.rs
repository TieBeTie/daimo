use std::path::PathBuf;

/// Where the model runs: "cuda" or "cpu", with folders of DLLs that go in front of PATH.
#[derive(Clone, Debug)]
pub struct Runtime {
    pub provider: String,
    pub cuda_device_id: i32,
    pub dll_dirs: Vec<PathBuf>,
}

/// The folders go in front of PATH, where llama.cpp looks for its backends and CUDA.
pub(crate) fn extend_path(rt: &Runtime) {
    if rt.dll_dirs.is_empty() {
        return;
    }
    let old = std::env::var_os("PATH").unwrap_or_default();
    let mut dirs: Vec<_> = rt.dll_dirs.iter().map(|d| d.as_os_str().to_owned()).collect();
    dirs.extend(std::env::split_paths(&old).map(|p| p.into_os_string()));
    if let Ok(joined) = std::env::join_paths(dirs) {
        std::env::set_var("PATH", joined);
    }
}

/// What the model answered for one screenshot.
#[derive(Clone, Debug)]
pub struct Found {
    /// In pixels of the screenshot; None when the answer held no point.
    pub point: Option<(f32, f32)>,
    /// The answer's tokens.
    pub ids: Vec<i64>,
    pub prep_ms: f64,
    pub encoder_ms: f64,
    pub decode_ms: f64,
    pub total_ms: f64,
}
