//! Against voice/echo.py on a phrase of mine with a 220 Hz tone played over it, 40 samples late.

use std::path::PathBuf;

use audio::echo::{gcc_offset, Dtln, SHIFT};
use serde_json::Value;

fn voice() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../voice")
}

/// The network on candle, and the published graphs through LiteRT.
fn both() -> [(&'static str, Dtln); 2] {
    let models = voice().join("models/dtln_aec");
    let litert = voice().join(".venv/Lib/site-packages/ai_edge_litert/libLiteRt.dll");
    [("candle", Dtln::candle(&models.join("dtln_aec_128.safetensors")).unwrap()), ("LiteRT", Dtln::lite(&models, &litert).unwrap())]
}

fn floats(v: &Value) -> Vec<f32> {
    v.as_array().unwrap().iter().map(|x| x.as_f64().unwrap() as f32).collect()
}

#[test]
fn the_same_output_as_echo_py() {
    let f: Value = serde_json::from_str(include_str!("fixtures/dtln.json")).unwrap();
    let (mic, refs, want) = (floats(&f["mic"]), floats(&f["ref"]), floats(&f["out"]));
    for (name, mut net) in both() {
        // the second time after a reset: nothing of the first is left
        for _ in 0..2 {
            net.reset();
            let mut got = Vec::new();
            for (m, r) in mic.chunks(SHIFT).zip(refs.chunks(SHIFT)) {
                got.extend(net.block(m, r).unwrap());
            }
            assert_eq!(got.len(), want.len());
            let worst = got.iter().zip(&want).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
            eprintln!("MEASURE {name}: differs by up to {worst}");
            assert!(worst < 1e-4, "{name} differs by up to {worst}");
        }
    }
}

#[test]
fn a_block_is_well_under_its_8_ms() {
    let block = vec![0.01f32; SHIFT];
    for (name, mut net) in both() {
        let per = (0..6)
            .map(|_| {
                let t0 = std::time::Instant::now();
                for _ in 0..500 {
                    net.block(&block, &block).unwrap();
                }
                t0.elapsed().as_secs_f64() * 1000.0 / 500.0
            })
            .fold(f64::MAX, f64::min);
        eprintln!("MEASURE {name}: {per:.3} ms a block of 8 ms");
        assert!(per < 2.0, "{name}: {per}");
    }
}

#[test]
fn the_offset_of_an_echo_is_found() {
    // a noise played, heard 140 ms later at 0.4 of its loudness, over a little room noise
    let mut seed = 7u64;
    let mut rnd = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((seed >> 33) as f32 / (1u64 << 31) as f32) - 0.5
    };
    let n = 32_000;
    let refs: Vec<f32> = (0..n).map(|_| rnd() * 0.2).collect();
    let mic: Vec<f32> = (0..n).map(|i| if i >= 2240 { refs[i - 2240] * 0.4 } else { 0.0 } + rnd() * 0.02).collect();
    let (lag, sure) = gcc_offset(&mic, &refs, 9600);
    assert_eq!(lag, 2240);
    assert!(sure > 26.0, "{sure}");
    let silence: Vec<f32> = (0..n).map(|_| rnd() * 0.02).collect();
    assert!(gcc_offset(&silence, &refs, 9600).1 < 12.0, "no echo: not sure");
}
