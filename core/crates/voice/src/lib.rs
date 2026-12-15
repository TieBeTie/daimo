//! The tutor's voice: [`edge`] asks Microsoft's online speech service for mp3, [`player`] plays it.

pub mod drm;
mod drm_consts;
pub mod edge;
pub mod eq;
pub mod local;
pub mod phonon;
pub mod filler;
pub mod pauses;
pub mod phonetic;
pub mod translit;
pub mod player;
pub mod speaker;
pub mod stretch;
pub mod trace;
