//! Where to click: a GUI grounding model finds the element a phrase names on a screenshot. Holo-3.1 runs through the
//! DLLs of llama.cpp (holo.rs, llama.rs), without Python. Every number of the model is in the holo.json of its folder;
//! a missing key is an error, there are no defaults in code.

mod config;
mod holo;
pub mod llama;

pub use config::{Found, Runtime};
pub use holo::{json_point, Holo, HoloConfig};
