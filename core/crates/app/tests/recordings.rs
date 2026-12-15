//! My own recordings in noise (voice/test-audio/2026-11-19, texts in texts.md) through the tutor's path of hearing:
//! Silero VAD in ticks, the endpointer, recognition, and the voice check (CAM++). Two ways of ending: the whole file
//! with its silences, and the microphone closed (F6) right after the last word. Heavy: models are loaded.
//!     cargo test --release -p app --test recordings -- --ignored --nocapture --test-threads=1
use std::path::{Path, PathBuf};

use asr::speaker::{similarity, VoicePrint};
use asr::whisper::{Whisper, WhisperCfg};
use asr::{default_paths, Cores, Parakeet};
use audio::spans::{speech_spans, VadOptions, WINDOW};
use audio::smart_turn::SmartTurn;
use audio::vad::Silero;
use turn::{Endpointer, Event, Pauses};

const RATE: f64 = 16_000.0;
const TAIL: f64 = 1.2; // as in listen.rs
const NOW: f64 = 0.15; // as in listen.rs

fn voice() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../voice").canonicalize().unwrap()
}

fn dir() -> PathBuf {
    voice().join("test-audio/2026-11-19")
}

fn wav(p: &Path) -> Vec<f32> {
    let b = std::fs::read(p).unwrap();
    b[44..].chunks_exact(2).map(|x| f32::from(i16::from_le_bytes([x[0], x[1]])) / 32768.0).collect()
}

/// The reference texts: the paragraph under each "pN.wav" line of texts.md.
fn truth(n: usize) -> String {
    let t = std::fs::read_to_string(dir().join("texts.md")).unwrap();
    let mut lines = t.lines().skip_while(|l| !l.starts_with(&format!("p{n}.wav")));
    lines.next();
    lines.take_while(|l| !l.trim().is_empty()).collect::<Vec<_>>().join(" ").replace("...", " ")
}

fn words(s: &str) -> Vec<String> {
    s.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(String::from).collect()
}

/// Word errors by Levenshtein distance over words, and the number of words in the truth.
fn wer(truth: &str, got: &str) -> (usize, usize) {
    let (a, b) = (words(truth), words(got));
    let mut d: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut prev = d[0];
        d[0] = i;
        for j in 1..=b.len() {
            let cur = d[j];
            d[j] = (prev + usize::from(a[i - 1] != b[j - 1])).min(d[j] + 1).min(d[j - 1] + 1);
            prev = cur;
        }
    }
    (d[b.len()], a.len())
}

fn config() -> serde_json::Value {
    serde_json::from_str(&std::fs::read_to_string(voice().join("config.json")).unwrap()).unwrap()
}

fn endpointer(cfg: &serde_json::Value) -> Endpointer {
    Endpointer::new(Pauses { wait: cfg["turn_wait_ms"].as_f64().unwrap() / 1000.0 })
}

/// Whether the detector hears voice at the end of the probabilities so far: the rule of listen.rs `Audio::voiced`.
fn voiced(probs: &[f32]) -> bool {
    let windows = ((TAIL * RATE) as usize / WINDOW).min(probs.len());
    if windows * WINDOW < (0.3 * RATE) as usize {
        return false;
    }
    let p = &probs[probs.len() - windows..];
    let len = windows * WINDOW;
    let o = VadOptions { threshold: 0.5, min_speech_ms: 120.0, min_silence_ms: 100.0, speech_pad_ms: 0.0 };
    speech_spans(p, len, &o).last().is_some_and(|s| s.end + (NOW * RATE) as usize >= len)
}

/// The phrases sent for a recording, as the tutor hears it in ticks of `tick` seconds. `close`: the microphone is
/// closed when the audio ends (F6), else the audio runs on with two seconds of silence. Each recognition is answered
/// at once (the real one takes a fraction of a second more).
fn hear(audio: &[f32], close: bool, cfg: &serde_json::Value, recognize: &mut dyn FnMut(&[f32]) -> String) -> Vec<(String, f64, f64)> {
    let mut vad = Silero::new(&voice().join(".venv/Lib/site-packages/faster_whisper/assets/silero_vad_v6.onnx")).unwrap();
    let mut ep = endpointer(cfg);
    let mut net = SmartTurn::new(&voice().join("models/smart-turn-v3/smart-turn-v3.2-cpu.onnx")).unwrap();
    let tick = cfg["barge_tick_ms"].as_u64().filter(|ms| *ms > 0).map_or(WINDOW as f64 / RATE, |ms| ms as f64 / 1000.0);
    let mut all: Vec<f32> = audio.to_vec();
    if !close {
        all.extend(std::iter::repeat_n(0.0, (2.0 * RATE) as usize));
    }
    let (mut probs, mut fed, mut sent) = (Vec::new(), 0usize, Vec::new());
    let mut handle = |evs: Vec<Event>, ep: &mut Endpointer, now: f64, all: &[f32], sent: &mut Vec<(String, f64, f64)>| {
        let mut evs = evs;
        while let Some(ev) = evs.pop() {
            match ev {
                Event::Transcribe { id, from, to } => {
                    let a = ((from.max(0.0) * RATE) as usize).min(all.len());
                    let b = ((to * RATE) as usize).min(all.len());
                    let text = recognize(&all[a..b]);
                    evs.extend(ep.transcribed(now, id, text));
                }
                Event::Judge { id, from, to } => {
                    let a = ((from.max(0.0) * RATE) as usize).min(all.len());
                    let b = ((to * RATE) as usize).min(all.len());
                    // the net's own boundary, as turn_net.rs
                    let finished = net.score(&all[a..b]).unwrap() >= 0.5;
                    evs.extend(ep.judged(now, id, finished));
                }
                Event::Send { text, from, to, .. } => sent.push((text, from, to)),
                _ => {}
            }
        }
    };
    let mut now = 0.0;
    while fed < all.len() {
        now += tick;
        let upto = ((now * RATE) as usize).min(all.len());
        while (probs.len() + 1) * WINDOW <= upto {
            let w = probs.len() * WINDOW;
            probs.push(vad.prob(&all[w..w + WINDOW]).unwrap());
        }
        fed = upto;
        let evs = ep.tick(now, voiced(&probs));
        handle(evs, &mut ep, now, &all, &mut sent);
    }
    if close {
        let evs = ep.finish(now);
        handle(evs, &mut ep, now, &all, &mut sent);
    }
    sent
}

/// The audio up to the end of the last speech the detector finds: the microphone closed right after the last word.
fn cut_after_speech(audio: &[f32]) -> Vec<f32> {
    let mut vad = Silero::new(&voice().join(".venv/Lib/site-packages/faster_whisper/assets/silero_vad_v6.onnx")).unwrap();
    let probs = vad.probs(audio).unwrap();
    let o = VadOptions { threshold: 0.5, min_speech_ms: 120.0, min_silence_ms: 100.0, speech_pad_ms: 0.0 };
    let end = speech_spans(&probs, probs.len() * WINDOW, &o).last().map_or(audio.len(), |s| s.end);
    audio[..(end + (0.1 * RATE) as usize).min(audio.len())].to_vec()
}

fn print_of_me(vp: &mut VoicePrint) -> Vec<f32> {
    let home = std::env::var("USERPROFILE").unwrap();
    let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(Path::new(&home).join(".tutor-mcp/voice-print.json")).unwrap()).unwrap();
    let _ = vp;
    v["print"].as_array().unwrap().iter().map(|x| x.as_f64().unwrap() as f32).collect()
}

struct Row {
    engine: &'static str,
    n: usize,
    ending: &'static str,
    phrases: usize,
    errors: usize,
    words: usize,
    last_words_kept: bool,
    like: f32,
}

fn run_all() -> Vec<Row> {
    let cfg = config();
    let v = voice();
    let mut wcfg = WhisperCfg::from_config(&v, &cfg).unwrap();
    wcfg.port += 7; // beside the tutor's own server, never in its place
    let mut whisper = Whisper::spawn(&wcfg).unwrap();
    let (model, libs) = default_paths(&v);
    let mut parakeet = Parakeet::load(&model, &libs, &std::env::temp_dir().join("tutor-asr-cache"), Cores::Fast, 4).unwrap();
    let mut vp = VoicePrint::load(&v.join("models/speaker/3dspeaker_speech_campplus_sv_zh_en_16k-common_advanced.onnx")).unwrap();
    let me = print_of_me(&mut vp);
    let mut rows = Vec::new();
    for n in 1..=5 {
        let full = wav(&dir().join(format!("p{n}.wav")));
        let t = truth(n);
        let tail: Vec<String> = words(&t).into_iter().rev().take(2).collect();
        let like = vp.print(&full).unwrap().map_or(f32::NAN, |p| similarity(&p, &me));
        for (engine, close) in [("whisper", false), ("whisper", true)] {
            let audio = if close { cut_after_speech(&full) } else { full.clone() };
            let mut rec: Box<dyn FnMut(&[f32]) -> String> = if engine == "whisper" {
                Box::new(|a: &[f32]| whisper.recognize(a).unwrap_or_default())
            } else {
                Box::new(|a: &[f32]| parakeet.recognize(a).unwrap_or_default())
            };
            let sent = hear(&audio, close, &cfg, &mut *rec);
            let text: String = sent.iter().map(|s| s.0.as_str()).collect::<Vec<_>>().join(" ");
            let (errors, words_n) = wer(&t, &text);
            let got = words(&text);
            let last_words_kept = tail.iter().all(|w| got.contains(w));
            eprintln!("p{n} {engine} {}: {} phrases: {text}", if close { "F6" } else { "pause" }, sent.len());
            rows.push(Row { engine, n, ending: if close { "F6 сразу после слов" } else { "пауза" }, phrases: sent.len(), errors, words: words_n, last_words_kept, like });
        }
    }
    rows
}

#[test]
#[ignore] // loads Whisper, Parakeet and CAM++
fn my_noisy_recordings_are_heard_whole() {
    if !dir().join("p1.wav").exists() {
        return;
    }
    let rows = run_all();
    println!("| запись | движок | конец | фраз | ошибок в словах | последние слова | сходство с моим голосом |");
    println!("|---|---|---|---|---|---|---|");
    for r in &rows {
        println!(
            "| p{} | {} | {} | {} | {}/{} ({:.0}%) | {} | {:.2} |",
            r.n, r.engine, r.ending, r.phrases, r.errors, r.words, 100.0 * r.errors as f64 / r.words as f64,
            if r.last_words_kept { "есть" } else { "потеряны" }, r.like
        );
    }
    // nothing is lost: every recording, ended either way, goes out with its last words
    for r in &rows {
        assert!(r.phrases > 0, "p{} {} {}: nothing was sent", r.n, r.engine, r.ending);
        assert!(r.last_words_kept, "p{} {} {}: the last words were lost", r.n, r.engine, r.ending);
    }
}
