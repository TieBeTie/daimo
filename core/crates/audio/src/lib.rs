//! The microphone and the voice detector.
//!
//! [`mic`] records the default input as 16 kHz mono into a buffer nothing else holds; [`vad`] runs Silero window by
//! window; [`spans`] turns its probabilities into spans of speech by faster-whisper's rules.

pub mod devices;
mod dtln_net;
pub mod echo;
pub mod loopback;
pub mod mic;
mod silero_net;
pub mod smart_turn;
pub mod spans;
pub mod tflite;
pub mod vad;
