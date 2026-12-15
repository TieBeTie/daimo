//! Turn-taking: when my phrase is over, when I cut in over the tutor, and whether a phrase is mine at all.
//!
//! No audio here and no clock: the caller ticks with the time and what the voice detector heard, keeps the audio
//! itself and cuts out the span an event names. So every rule can be tested as a list of ticks.

mod barge;
mod silence;
mod endpoint;
mod voice;

pub use barge::{Bar, Barge, BargeCfg};
pub use silence::Silence;
pub use endpoint::{Endpointer, Event, Pauses};
pub use voice::{is_echo, voice_level, EchoMatch, FloorCfg, VoiceFloor};
