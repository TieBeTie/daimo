//! The print of a voice on candle (safetensors of requant's onnx-weights) against the same network on onnxruntime.

use std::path::PathBuf;
use std::time::Instant;

use asr::speaker::{similarity, VoicePrint};

fn voice() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../voice")
}

#[test]
fn candle_gives_the_print_of_onnxruntime() {
    let model = voice().join("models/speaker/3dspeaker_speech_campplus_sv_zh_en_16k-common_advanced.onnx");
    let mut theirs = VoicePrint::load(&model).unwrap();
    let mut ours = VoicePrint::load(&model.with_extension("safetensors")).unwrap();
    let bytes = std::fs::read(voice().join("bench/takes/02.wav")).unwrap();
    let audio: Vec<f32> =
        bytes[44..].chunks_exact(2).map(|b| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32768.0).collect();
    // one hundred frames of the second half and less, exactly a hundred, more
    for samples in [720, 8_000, 16_000, 32_240, 40_000, audio.len()] {
        let x = &audio[..samples.min(audio.len())];
        let (a, b) = (ours.print(x).unwrap().unwrap(), theirs.print(x).unwrap().unwrap());
        assert_eq!(a.len(), b.len());
        let best = |v: &mut VoicePrint| {
            (0..5)
                .map(|_| {
                    let t = Instant::now();
                    v.print(x).unwrap();
                    t.elapsed().as_secs_f64() * 1e3
                })
                .fold(f64::MAX, f64::min)
        };
        let like = similarity(&a, &b);
        eprintln!("{samples} samples: cosine {like:.7}, candle {:.1} ms, onnxruntime {:.1} ms", best(&mut ours), best(&mut theirs));
        assert!(like > 0.99999, "{samples} samples: {like}");
    }
    assert!(ours.print(&audio[..399]).unwrap().is_none());
}
