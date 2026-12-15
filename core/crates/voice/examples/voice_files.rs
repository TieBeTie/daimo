//! The tutor's own voices into files, for a blind listening test against other models: each line of a text file said
//! by the local Silero voice (as the tutor says it, with its transliteration and pauses) or by the online service.
//!   cargo run --release -p voice --example voice_files -- <phrases.txt> <out dir> <voice> [<name>]
//! voice: a Silero speaker ("baya", "kseniya", ...) or a service voice ("en-US-AndrewNeural"). Files: <name><n>.wav|.mp3

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use voice::edge::{self, Request};
use voice::local::LocalSynth;

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (phrases, out, voice) = (&args[0], PathBuf::from(&args[1]), &args[2]);
    let name = args.get(3).cloned().unwrap_or_else(|| voice.clone());
    std::fs::create_dir_all(&out).unwrap();
    let lines: Vec<String> =
        std::fs::read_to_string(phrases).unwrap().lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect();
    let online = voice.contains("Neural");
    let local = (!online).then(|| {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../voice/models/silero-v5-ru");
        let s = Arc::new(LocalSynth::new(dir));
        s.set_voice(voice);
        s
    });
    for (i, text) in lines.iter().enumerate() {
        let req = Request { text: text.clone(), voice: voice.clone(), rate_percent: 0 };
        let t = Instant::now();
        let (bytes, ext) = match &local {
            Some(s) => (s.speak(req).recv().unwrap().unwrap(), "wav"),
            None => {
                let mut rx = edge::stream(req, Duration::from_secs(15));
                let mut mp3 = Vec::new();
                while let Some(c) = rx.recv().await {
                    mp3.extend(c.unwrap());
                }
                (mp3, "mp3")
            }
        };
        std::fs::write(out.join(format!("{name}{}.{ext}", i + 1)), bytes).unwrap();
        println!("{name} {}: {:.2}s", i + 1, t.elapsed().as_secs_f64());
    }
}
