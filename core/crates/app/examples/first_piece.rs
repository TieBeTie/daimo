//! The first piece of a reply cut three ways with the real Chunker, said by the real local voice, as files for the ear:
//! after one word, after three words, and at the first comma (the old rule). Each file is the first piece, then the
//! wait for the rest (the old drain asks for the rest only when the first piece has finished, so the wait is the time
//! the voice takes for it, measured here), then the rest.
//!   cargo run --release -p app --example first_piece -- <out dir> <voice> "<reply text>"

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use speech::Chunker;
use voice::edge::Request;
use voice::local::LocalSynth;

fn say(synth: &Arc<LocalSynth>, voice: &str, text: &str) -> (Vec<u8>, f64) {
    let t = Instant::now();
    let wav = synth
        .speak(Request { text: text.to_string(), voice: voice.to_string(), rate_percent: 0 })
        .recv()
        .unwrap()
        .unwrap();
    (wav, t.elapsed().as_secs_f64())
}

/// The 44-byte header of a PCM wav, with the sizes of `data` bytes; the format fields come from `like`.
fn wav(like: &[u8], data: &[u8]) -> Vec<u8> {
    let mut w = like[..44].to_vec();
    w[4..8].copy_from_slice(&(36 + data.len() as u32).to_le_bytes());
    w[40..44].copy_from_slice(&(data.len() as u32).to_le_bytes());
    w.extend_from_slice(data);
    w
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (out, voice, reply) = (PathBuf::from(&args[0]), &args[1], &args[2]);
    std::fs::create_dir_all(&out).unwrap();
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../voice/models/silero-v5-ru");
    let synth = Arc::new(LocalSynth::new(dir));
    synth.set_voice(voice);
    say(&synth, voice, "Прогрев."); // the first call warms the model
    for (name, words) in [("1_one_word", 1), ("2_three_words", 3), ("3_up_to_comma", 0)] {
        let mut c = Chunker::new();
        c.set_first_words(words);
        c.set_whole(true);
        // the reply arrives word by word, as a stream
        let mut pieces = Vec::new();
        for w in reply.split_inclusive(' ') {
            pieces.extend(c.feed(w));
        }
        pieces.extend(c.flush());
        let (first, rest) = (pieces[0].trim().to_string(), pieces[1..].join("").trim().to_string());
        let (w1, _) = say(&synth, voice, &first);
        let (w2, wait) = say(&synth, voice, &rest);
        let rate = u32::from_le_bytes([w1[24], w1[25], w1[26], w1[27]]) as f64;
        let gap = vec![0u8; ((wait * rate) as usize) * 2];
        let mut data = w1[44..].to_vec();
        data.extend_from_slice(&gap);
        data.extend_from_slice(&w2[44..]);
        std::fs::write(out.join(format!("{name}.wav")), wav(&w1, &data)).unwrap();
        println!("{name}: first piece «{first}», then a wait of {wait:.2}s, then «{rest}»");
    }
}
