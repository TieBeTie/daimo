//! Offline measurement: the answer of a model arrives word by word at a given speed, and three ways of cutting it into
//! pieces for Phonon are compared by the first sound (from the first word), by the end of playback and by the gaps in
//! playback. The synthesis of a piece starts when the piece is complete and the previous one is synthesized, as in the
//! speaker; playback is simulated on the timeline (a piece starts playing when it is first heard and the previous one
//! has ended).
//! `cargo run --release -p voice --example phonon_feed`
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use voice::edge::Request;
use voice::phonon::PhononSynth;

const ANSWER: &str = "Sure, I can open that file for you right now. It is the attention block, and the rotary embedding is applied before the softmax. If you want, we can change the shape of the query and check the result together. Tell me which step you would like to start with.";

/// Duration in seconds of a WAV chunk (16-bit mono, the header from `local::wav`).
/// Duration in seconds of a chunk at 24 kHz: the first one of a sentence carries the 44-byte WAV header.
fn seconds(wav: &[u8]) -> f64 {
    let header = if wav.starts_with(b"RIFF") { 44 } else { 0 };
    (wav.len().saturating_sub(header) / 2) as f64 / 24_000.0
}

#[derive(Clone, Copy, PartialEq)]
enum Cut {
    /// every sentence the moment it is complete
    Sentences,
    /// the first sentence, then everything that arrived meanwhile up to the last complete sentence
    FirstThenRest,
    /// the whole answer when it has arrived
    Whole,
}

/// When each word arrived, seconds after the first one.
fn arrivals(words: &[&str], per_second: f64) -> Vec<f64> {
    (0..words.len()).map(|i| i as f64 / per_second).collect()
}

fn ends_sentence(w: &str) -> bool {
    w.ends_with(['.', '!', '?'])
}

/// The pieces as (text, the second its last word arrived) for a way of cutting, given that synthesis of the previous
/// piece finished at `free` seconds: decided one piece at a time by `next`.
fn next(cut: Cut, words: &[&str], at: &[f64], from: usize, free: f64, first: bool) -> Option<(String, usize, f64)> {
    let n = words.len();
    if from >= n {
        return None;
    }
    let end = match cut {
        Cut::Whole => n,
        Cut::Sentences => (from..n).find(|&i| ends_sentence(words[i]))? + 1,
        Cut::FirstThenRest if first => (from..n).find(|&i| ends_sentence(words[i]))? + 1,
        Cut::FirstThenRest => {
            // all complete sentences that have arrived by `free`; when there is none yet, the next complete one
            let arrived = (from..n).filter(|&i| at[i] <= free && ends_sentence(words[i])).last();
            match arrived {
                Some(i) => i + 1,
                None => (from..n).find(|&i| ends_sentence(words[i]))? + 1,
            }
        }
    };
    let ready = at[end - 1];
    Some((words[from..end].join(" "), end, ready))
}

/// (first sound, the end of playback, the number of gaps, seconds of silence in gaps), all from the first word.
fn run(p: &Arc<PhononSynth>, cut: Cut, per_second: f64) -> (f64, f64, usize, f64) {
    let words: Vec<&str> = ANSWER.split_whitespace().collect();
    let at = arrivals(&words, per_second);
    let t = Instant::now();
    let (mut from, mut first) = (0, true);
    let (mut first_sound, mut play_end, mut gaps, mut silence) = (None::<f64>, 0.0f64, 0usize, 0.0f64);
    let mut free = 0.0f64;
    while let Some((text, end, ready)) = next(cut, &words, &at, from, free, first) {
        // wait on the clock until the piece is complete
        let now = t.elapsed().as_secs_f64();
        if ready > now {
            std::thread::sleep(Duration::from_secs_f64(ready - now));
        }
        let rx = p.speak(Request { text, voice: String::new(), rate_percent: 0 });
        for chunk in rx {
            let a = t.elapsed().as_secs_f64();
            let d = seconds(&chunk.expect("chunk"));
            match first_sound {
                None => {
                    first_sound = Some(a);
                    play_end = a + d;
                }
                Some(_) if a > play_end => {
                    gaps += 1;
                    silence += a - play_end;
                    play_end = a + d;
                }
                Some(_) => play_end += d,
            }
        }
        free = t.elapsed().as_secs_f64();
        from = end;
        first = false;
    }
    (first_sound.unwrap_or(0.0), play_end, gaps, silence)
}

fn main() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../voice/models/phonon-31m-en");
    let p = Arc::new(PhononSynth::new(dir, "Zoey"));
    let _ = p.model().expect("model");
    let _ = run(&p, Cut::Whole, 1000.0); // warm up
    println!("| words per second | cut | first sound s | end of playback s | gaps | silence in gaps s |");
    println!("|---|---|---|---|---|---|");
    for rate in [2.0, 6.0, 20.0, 1000.0] {
        for (name, cut) in [("by sentences", Cut::Sentences), ("first, then the rest", Cut::FirstThenRest), ("whole at the end", Cut::Whole)] {
            let (f, end, gaps, silence) = run(&p, cut, rate);
            println!("| {rate} | {name} | {f:.2} | {end:.1} | {gaps} | {silence:.2} |");
        }
    }
}
