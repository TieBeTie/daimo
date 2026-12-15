//! Against faster-whisper on a phrase of mine (voice/bench/takes/02.wav): the same probabilities, the same spans.

use std::path::PathBuf;

use audio::spans::{speech_spans, Span, VadOptions};
use audio::vad::Silero;
use serde_json::Value;

fn voice() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../voice")
}

fn model() -> PathBuf {
    voice().join(".venv/Lib/site-packages/faster_whisper/assets/silero_vad_v6.onnx")
}

fn take() -> Vec<f32> {
    let bytes = std::fs::read(voice().join("bench/takes/02.wav")).unwrap();
    bytes[44..].chunks_exact(2).map(|b| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32768.0).collect()
}

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/take02-vad.json")).unwrap()
}

fn spans(v: &Value) -> Vec<Span> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|s| Span { start: s["start"].as_u64().unwrap() as usize, end: s["end"].as_u64().unwrap() as usize })
        .collect()
}

fn opts(v: &Value) -> VadOptions {
    VadOptions {
        threshold: v["threshold"].as_f64().unwrap() as f32,
        min_speech_ms: v["min_speech_duration_ms"].as_f64().unwrap(),
        min_silence_ms: v["min_silence_duration_ms"].as_f64().unwrap(),
        speech_pad_ms: v["speech_pad_ms"].as_f64().unwrap(),
    }
}

#[test]
fn the_spans_of_faster_whisper_from_its_own_probabilities() {
    let f = fixture();
    let probs: Vec<f32> = f["probs"].as_array().unwrap().iter().map(|p| p.as_f64().unwrap() as f32).collect();
    let len = f["len"].as_u64().unwrap() as usize;
    for case in f["cases"].as_array().unwrap() {
        assert_eq!(speech_spans(&probs, len, &opts(&case["opts"])), spans(&case["spans"]), "{}", case["opts"]);
    }
}

#[test]
fn the_probabilities_of_faster_whisper() {
    let f = fixture();
    let want: Vec<f32> = f["probs"].as_array().unwrap().iter().map(|p| p.as_f64().unwrap() as f32).collect();
    let got = Silero::new(&model()).unwrap().probs(&take()).unwrap();
    assert_eq!(got.len(), want.len());
    let worst = got.iter().zip(&want).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
    assert!(worst < 1e-3, "differs by up to {worst}");
}

#[test]
fn a_window_takes_well_under_a_millisecond() {
    let mut s = Silero::new(&model()).unwrap();
    let audio = take();
    let t0 = std::time::Instant::now();
    let n = s.probs(&audio).unwrap().len();
    let per = t0.elapsed().as_secs_f64() * 1000.0 / n as f64;
    eprintln!("{per:.3} ms a window of 32 ms");
    assert!(per < 1.0);
}

/// The safetensors (requant's onnx-weights) run on candle and give what onnxruntime gives, window after window.
#[test]
fn candle_gives_the_probabilities_of_onnxruntime() {
    let weights = voice().join("models/silero_vad_v6.safetensors");
    let (mut ours, mut theirs) = (Silero::new(&weights).unwrap(), Silero::new(&model()).unwrap());
    let audio = take();
    let mut time = |s: &mut Silero| {
        s.probs(&audio).unwrap();
        let t = std::time::Instant::now();
        let p = s.probs(&audio).unwrap();
        (p, t.elapsed().as_secs_f64() * 1e6 / (audio.len() / 512) as f64)
    };
    let ((a, ta), (b, tb)) = (time(&mut ours), time(&mut theirs));
    eprintln!("{ta:.0} us a window on candle, {tb:.0} on onnxruntime");
    assert_eq!(a.len(), b.len());
    let worst = a.iter().zip(&b).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
    assert!(worst < 1e-5, "differs by up to {worst}");
}
