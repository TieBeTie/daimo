//! Smart Turn v3.2 (voice/models/smart-turn-v3) on a phrase of mine (voice/bench/takes/02.wav): the same log-mel
//! as transformers.WhisperFeatureExtractor(chunk_length=8) and the same score as onnxruntime in Python
//! (fixtures/take02-smart-turn.json).

use std::path::PathBuf;

use audio::smart_turn::{features, SmartTurn, FRAMES, MELS};
use serde_json::Value;

fn voice() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../voice")
}

fn take() -> Vec<f32> {
    let bytes = std::fs::read(voice().join("bench/takes/02.wav")).unwrap();
    bytes[44..].chunks_exact(2).map(|b| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32768.0).collect()
}

fn golden() -> Vec<Value> {
    serde_json::from_str::<Value>(include_str!("fixtures/take02-smart-turn.json")).unwrap().as_array().unwrap().clone()
}

#[test]
fn the_log_mel_is_whispers() {
    let audio = take();
    for g in golden() {
        let n = g["samples"].as_u64().unwrap() as usize;
        let f = features(&audio[..n]);
        assert_eq!(f.len(), MELS * FRAMES);
        let sum: f64 = f.iter().map(|&x| f64::from(x)).sum();
        let want = g["sum"].as_f64().unwrap();
        assert!((sum - want).abs() < 1e-3 * (MELS * FRAMES) as f64 * 1e-2, "{n}: sum {sum} vs {want}");
        let corner = g["corner"].as_array().unwrap();
        for (i, (m, t)) in [(0, 0), (40, 400), (79, 799)].into_iter().enumerate() {
            let want = corner[i].as_f64().unwrap() as f32;
            assert!((f[m * FRAMES + t] - want).abs() < 1e-3, "{n}: mel {m} frame {t}: {} vs {want}", f[m * FRAMES + t]);
        }
    }
}

#[test]
fn the_score_is_the_one_of_python() {
    let audio = take();
    let mut st = SmartTurn::new(&voice().join("models/smart-turn-v3/smart-turn-v3.2-cpu.onnx")).unwrap();
    for g in golden() {
        let n = g["samples"].as_u64().unwrap() as usize;
        let s = st.score(&audio[..n]).unwrap();
        let want = g["score"].as_f64().unwrap() as f32;
        assert!((s - want).abs() < 1e-3, "{n}: {s} vs {want}");
    }
}
