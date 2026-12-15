//! The model's answer as it streams in, turned into what to say and what to do.
//!
//! Three steps, each its own type: [`MarkerFilter`] takes the `[[...]]` markers out of the text (deltas may cut a
//! marker anywhere), [`Chunker`] cuts the speech into short pieces for the speech service, and [`Reply`] puts the two
//! together for one answer: an action goes out the moment its brackets close, and a `[[goto]]` written in the middle
//! of speech waits for the sentence after it, so that a place is shown with the words about it.

mod chunker;
mod clean;
mod marker;
mod reply;

pub use chunker::{rest_whole, set_rest_whole, Chunker};
pub use clean::clean_for_speech;
pub use marker::{Action, Cut, Hint, Marker, MarkerFilter, Piece, Shape, GRAMMAR};
pub use reply::{Out, Reply};
