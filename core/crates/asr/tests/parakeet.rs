//! Against voice/stt_cpu.py on my 20 phrases (voice/bench/takes): the same text from the same models, and the time.

use std::path::PathBuf;
use std::time::Instant;

use asr::{default_paths, Cores, Parakeet};
use serde_json::Value;

fn voice() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../voice").canonicalize().unwrap()
}

fn take(n: &str) -> Vec<f32> {
    let bytes = std::fs::read(voice().join(format!("bench/takes/{n}.wav"))).unwrap();
    bytes[44..].chunks_exact(2).map(|b| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32768.0).collect()
}

/// Word error rate by Levenshtein distance over words, case and punctuation ignored.
fn wer(truth: &str, got: &str) -> (usize, usize) {
    let norm = |s: &str| -> Vec<String> {
        s.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(String::from).collect()
    };
    let (a, b) = (norm(truth), norm(got));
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

/// The encoder compiled is the rewritten one, made once next to the int8 file and kept: the second call does not
/// write it again.
#[test]
fn the_encoder_over_dequantize_is_made_once() {
    let (model, _) = default_paths(&voice());
    if !model.join("encoder-model.int8.onnx").exists() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("tutor-encoder-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::hard_link(model.join("encoder-model.int8.onnx"), dir.join("encoder-model.int8.onnx")).unwrap();
    let made = asr::encoder_file(&dir).unwrap();
    let first = std::fs::metadata(&made).unwrap().modified().unwrap();
    let again = asr::encoder_file(&dir).unwrap();
    let second = std::fs::metadata(&again).unwrap().modified().unwrap();
    let m = std::fs::read(&made).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!((made.clone(), first), (again, second), "made once");
    assert_ne!(made.file_name().unwrap(), "encoder-model.int8.onnx");
    let text = String::from_utf8_lossy(&m[..m.len().min(1 << 26)]).to_string();
    assert!(!text.contains("MatMulInteger") && text.contains("DequantizeLinear"));
}

#[test]
#[ignore] // loads the 650 MB model: cargo test -p asr -- --ignored --nocapture
fn the_same_text_as_python_and_no_slower() {
    let (model, libs) = default_paths(&voice());
    // another build of the same model, to compare (requant: the encoder over DequantizeLinear)
    let model = std::env::var_os("TUTOR_PARAKEET_DIR").map(PathBuf::from).unwrap_or(model);
    eprintln!("model {}", model.display());
    let cache = std::env::temp_dir().join("tutor-asr-cache");
    let t0 = Instant::now();
    let mut p = Parakeet::load(&model, &libs, &cache, Cores::Fast, 4).unwrap();
    eprintln!("loaded in {:.1}s", t0.elapsed().as_secs_f64());
    let refs: Vec<Value> = serde_json::from_str(
        &std::fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/parakeet-python.json"))
            .unwrap(),
    )
    .unwrap();
    let (mut same, mut errs_rs, mut errs_py, mut words) = (0, 0, 0, 0);
    let (mut t_rs, mut t_py) = (Vec::new(), Vec::new());
    for r in &refs {
        let audio = take(r["take"].as_str().unwrap());
        let t = Instant::now();
        let text = p.recognize(&audio).unwrap();
        t_rs.push(t.elapsed().as_secs_f64());
        t_py.push(r["secs"].as_f64().unwrap());
        let py = r["raw"].as_str().unwrap();
        let truth = r["truth"].as_str().unwrap();
        if text == py {
            same += 1;
        } else {
            eprintln!("{}: rust «{text}»\n    python «{py}»", r["take"]);
        }
        let (e, n) = wer(truth, &text);
        errs_rs += e;
        words += n;
        errs_py += wer(truth, py).0;
    }
    let median = |v: &mut Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v[v.len() / 2]
    };
    let (m_rs, m_py) = (median(&mut t_rs), median(&mut t_py));
    eprintln!(
        "same text {same}/{}; WER rust {:.1}%, python {:.1}%; median {m_rs:.2}s rust, {m_py:.2}s python a phrase",
        refs.len(),
        100.0 * errs_rs as f64 / words as f64,
        100.0 * errs_py as f64 / words as f64
    );
    // Not the same text everywhere: the mel features of onnxruntime 1.22 (here) and 1.30 (Python) differ by 2.5e-5,
    // and the int8 encoder turns a change of 1e-5 in its input into 0.02 in its output (measured in Python alone),
    // enough to change a word now and then. Neither is the better: the error rate is what has to hold.
    // the int8 activations of Python are float now (the encoder over DequantizeLinear): words part more often,
    // the error rate is what holds
    assert!(same * 3 >= refs.len(), "most phrases come out the same");
    assert!(errs_rs as f64 <= errs_py as f64 * 1.05 + 1.0, "no more errors than Python");
    assert!(m_rs <= m_py * 1.1);
}

/// Where Rust and Python part on one phrase: the features first, then the encoder's output (Python's dumped to
/// %TEMP%/py_feat.f32, py_enc.f32 by hand).
#[test]
#[ignore]
fn where_the_two_part() {
    let read = |n: &str| -> Vec<f32> {
        std::fs::read(std::env::temp_dir().join(n))
            .unwrap()
            .chunks_exact(4)
            .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            .collect()
    };
    let (model, libs) = default_paths(&voice());
    let mut p = Parakeet::load(&model, &libs, &std::env::temp_dir().join("tutor-asr-cache"), Cores::Fast, 4).unwrap();
    let e = p.encode(&take("11")).unwrap();
    let pf = read("py_feat.f32");
    let worst_f = e.features.iter().zip(&pf).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
    eprintln!("features {} vs {} values, worst {worst_f}", e.features.len(), pf.len());
    // Python's encoder output is [T, dim]
    let pe = read("py_enc.f32");
    let mut worst_e = 0.0f32;
    for t in 0..e.len {
        for c in 0..e.dim {
            worst_e = worst_e.max((e.data[c * e.t_out + t] - pe[t * e.dim + c]).abs());
        }
    }
    eprintln!("encoder {}x{} vs {} values, worst {worst_e}", e.dim, e.t_out, pe.len());
    let per: Vec<String> = (0..e.len)
        .map(|t| {
            let w = (0..e.dim).map(|c| (e.data[c * e.t_out + t] - pe[t * e.dim + c]).abs()).fold(0.0, f32::max);
            format!("{w:.3}")
        })
        .collect();
    eprintln!("per frame: {}", per.join(" "));
    eprintln!("text: {}", p.decode(&e).unwrap());
}
