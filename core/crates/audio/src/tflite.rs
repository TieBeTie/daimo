//! TensorFlow Lite through its C API, loaded at run time from the libLiteRt.dll that the ai-edge-litert package
//! already brought into the tutor's venv: the same runtime that runs DTLN-aec in echo.py, without converting the
//! model and without a second copy of the library.

use std::ffi::{c_char, c_int, c_void, CString};
use std::path::Path;
use std::sync::Arc;

use libloading::{Library, Symbol};

type Ptr = *mut c_void;

struct Api {
    _lib: Library,
    model_create: unsafe extern "C" fn(*const c_char) -> Ptr,
    model_delete: unsafe extern "C" fn(Ptr),
    options_create: unsafe extern "C" fn() -> Ptr,
    options_threads: unsafe extern "C" fn(Ptr, i32),
    options_delete: unsafe extern "C" fn(Ptr),
    interp_create: unsafe extern "C" fn(Ptr, Ptr) -> Ptr,
    interp_delete: unsafe extern "C" fn(Ptr),
    allocate: unsafe extern "C" fn(Ptr) -> c_int,
    invoke: unsafe extern "C" fn(Ptr) -> c_int,
    input_count: unsafe extern "C" fn(Ptr) -> i32,
    output_count: unsafe extern "C" fn(Ptr) -> i32,
    input: unsafe extern "C" fn(Ptr, i32) -> Ptr,
    output: unsafe extern "C" fn(Ptr, i32) -> Ptr,
    byte_size: unsafe extern "C" fn(Ptr) -> usize,
    copy_from: unsafe extern "C" fn(Ptr, *const c_void, usize) -> c_int,
    copy_to: unsafe extern "C" fn(Ptr, *mut c_void, usize) -> c_int,
}

unsafe impl Send for Api {}
unsafe impl Sync for Api {}

impl Api {
    fn load(dll: &Path) -> Result<Self, String> {
        unsafe {
            let lib = Library::new(dll).map_err(|e| format!("{}: {e}", dll.display()))?;
            macro_rules! sym {
                ($n:literal) => {{
                    let s: Symbol<_> = lib.get($n).map_err(|e| format!("{}: {e}", String::from_utf8_lossy($n)))?;
                    *s
                }};
            }
            Ok(Self {
                model_create: sym!(b"TfLiteModelCreateFromFile"),
                model_delete: sym!(b"TfLiteModelDelete"),
                options_create: sym!(b"TfLiteInterpreterOptionsCreate"),
                options_threads: sym!(b"TfLiteInterpreterOptionsSetNumThreads"),
                options_delete: sym!(b"TfLiteInterpreterOptionsDelete"),
                interp_create: sym!(b"TfLiteInterpreterCreate"),
                interp_delete: sym!(b"TfLiteInterpreterDelete"),
                allocate: sym!(b"TfLiteInterpreterAllocateTensors"),
                invoke: sym!(b"TfLiteInterpreterInvoke"),
                input_count: sym!(b"TfLiteInterpreterGetInputTensorCount"),
                output_count: sym!(b"TfLiteInterpreterGetOutputTensorCount"),
                input: sym!(b"TfLiteInterpreterGetInputTensor"),
                output: sym!(b"TfLiteInterpreterGetOutputTensor"),
                byte_size: sym!(b"TfLiteTensorByteSize"),
                copy_from: sym!(b"TfLiteTensorCopyFromBuffer"),
                copy_to: sym!(b"TfLiteTensorCopyToBuffer"),
                _lib: lib,
            })
        }
    }
}

/// One model with its interpreter. Inputs and outputs are float32 tensors, numbered as the model lists them (the
/// order of get_input_details in Python).
pub struct Interpreter {
    api: Arc<Api>,
    model: Ptr,
    interp: Ptr,
    /// the length of each input and output, in floats
    pub inputs: Vec<usize>,
    pub outputs: Vec<usize>,
}

unsafe impl Send for Interpreter {}

/// The library, loaded once and shared by the interpreters made from it.
#[derive(Clone)]
pub struct Runtime(Arc<Api>);

impl Runtime {
    pub fn load(dll: &Path) -> Result<Self, String> {
        Api::load(dll).map(|a| Self(Arc::new(a)))
    }

    pub fn interpreter(&self, model: &Path, threads: i32) -> Result<Interpreter, String> {
        let api = self.0.clone();
        let path = CString::new(model.to_string_lossy().as_bytes()).map_err(|e| e.to_string())?;
        unsafe {
            let m = (api.model_create)(path.as_ptr());
            if m.is_null() {
                return Err(format!("cannot read {}", model.display()));
            }
            let o = (api.options_create)();
            (api.options_threads)(o, threads);
            let i = (api.interp_create)(m, o);
            (api.options_delete)(o);
            if i.is_null() || (api.allocate)(i) != 0 {
                (api.model_delete)(m);
                return Err(format!("cannot prepare {}", model.display()));
            }
            let inputs = (0..(api.input_count)(i)).map(|k| (api.byte_size)((api.input)(i, k)) / 4).collect();
            let outputs = (0..(api.output_count)(i)).map(|k| (api.byte_size)((api.output)(i, k)) / 4).collect();
            Ok(Interpreter { api, model: m, interp: i, inputs, outputs })
        }
    }
}

impl Interpreter {
    pub fn set(&mut self, k: usize, data: &[f32]) {
        assert_eq!(data.len(), self.inputs[k], "input {k}");
        unsafe {
            (self.api.copy_from)((self.api.input)(self.interp, k as i32), data.as_ptr().cast(), data.len() * 4);
        }
    }

    pub fn invoke(&mut self) -> Result<(), String> {
        match unsafe { (self.api.invoke)(self.interp) } {
            0 => Ok(()),
            s => Err(format!("invoke failed ({s})")),
        }
    }

    pub fn get(&self, k: usize, out: &mut [f32]) {
        assert_eq!(out.len(), self.outputs[k], "output {k}");
        unsafe {
            (self.api.copy_to)((self.api.output)(self.interp, k as i32), out.as_mut_ptr().cast(), out.len() * 4);
        }
    }
}

impl Drop for Interpreter {
    fn drop(&mut self) {
        unsafe {
            (self.api.interp_delete)(self.interp);
            (self.api.model_delete)(self.model);
        }
    }
}
