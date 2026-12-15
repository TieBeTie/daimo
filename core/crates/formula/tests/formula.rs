//! The reference is texo_reference.py (ocr-lab/scripts): Python preprocessing, greedy decoding with the no-cache
//! decoder on CPU. Fixtures are in tests/fixtures. Every number comes from config.json.

use std::path::{Path, PathBuf};

use formula::{preprocess, Config, Formula, Vocab};
use serde_json::Value;

const CROPS: &str = "C:/Users/ramaf/ocr-lab/data/quick";

fn here() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn config() -> Config {
    Config::load(&here().join("config.json")).expect("config.json").on(cfg!(feature = "cuda"))
}

fn reference() -> Value {
    let text = std::fs::read_to_string(here().join("tests/fixtures/reference.json")).expect("reference.json");
    serde_json::from_str(&text).unwrap()
}

fn crop(name: &str) -> image::RgbImage {
    image::open(Path::new(CROPS).join(name)).expect("crop").to_rgb8()
}

#[test]
fn a_missing_key_is_an_error_not_a_default() {
    let mut v: Value = serde_json::from_str(&std::fs::read_to_string(here().join("config.json")).unwrap()).unwrap();
    v.as_object_mut().unwrap().remove("mean");
    let err = Config::from_json(&v).err().expect("must fail");
    assert!(err.contains("\"mean\""), "{err}");
}

#[test]
fn the_shipped_config_reads() {
    let c = config();
    assert_eq!(c.image_size, 384);
    assert_eq!((c.bos_token_id, c.eos_token_id, c.pad_token_id), (0, 2, 1));
    assert_eq!(c.provider, if cfg!(feature = "cuda") { "candle" } else { "cuda" });
}

#[test]
fn detokenize_gives_the_reference_text_for_the_reference_ids() {
    let c = config();
    let vocab = Vocab::load(&c.model_dir.join(&c.tokenizer_file)).unwrap();
    for (name, r) in reference().as_object().unwrap() {
        let ids: Vec<i64> = r["ids"].as_array().unwrap().iter().map(|x| x.as_i64().unwrap()).collect();
        assert_eq!(vocab.decode(&ids), r["latex"].as_str().unwrap(), "{name}");
    }
}

#[test]
fn preprocess_has_the_model_shape_and_pads_with_the_configured_value() {
    let c = config();
    let x = preprocess(&crop("p30_1.png"), &c);
    let s = c.image_size as usize;
    assert_eq!(x.len(), 3 * s * s);
    assert_eq!(&x[..s * s], &x[s * s..2 * s * s], "channels are replicated");
    let pad = (c.pad_value as f32 / 255.0 - c.mean) / c.std;
    assert!((x[0] - pad).abs() < 1e-6, "the corner of a wide crop is padding");
}

#[test]
fn preprocess_of_a_blank_image_does_not_panic() {
    let c = config();
    let x = preprocess(&image::RgbImage::from_pixel(50, 20, image::Rgb([255, 255, 255])), &c);
    assert_eq!(x.len(), 3 * (c.image_size as usize).pow(2));
}

#[test]
fn preprocess_matches_python_pixels() {
    let c = config();
    let s = (c.image_size as usize).pow(2);
    let bytes = std::fs::read(here().join("tests/fixtures/p30_0.png.pixels.f32")).unwrap();
    let want: Vec<f32> = bytes.chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect();
    assert_eq!(want.len(), s);
    let got = preprocess(&crop("p30_0.png"), &c);
    let mean_abs = got[..s].iter().zip(&want).map(|(a, b)| (a - b).abs()).sum::<f32>() / s as f32;
    // one gray level is 1/255/std = 0.023; the resizers differ by rounding only
    assert!(mean_abs < 0.05, "mean abs difference {mean_abs}");
}

#[test]
fn recognition_matches_the_python_reference() {
    let mut c = config();
    c.time_limit_ms = 600_000; // the cold run is slow and this test is about the tokens
    let mut f = Formula::new(c).expect("session");
    let reference = reference();
    // p30_1 is exact. On p09_1 the GPU (TF32 maths) and the other resizer flip a near tie late in the line
    // (\overline against \sqrt), so the tokens before the flip must be the same and the line must still end.
    for (name, exact, same_prefix) in [("p30_1.png", true, 0), ("p09_1.png", false, 45)] {
        let got = f.recognize(&crop(name)).unwrap();
        let want: Vec<i64> = reference[name]["ids"].as_array().unwrap().iter().map(|x| x.as_i64().unwrap()).collect();
        if exact {
            assert_eq!(got.ids, want, "{name}: {}", got.latex);
            assert_eq!(got.latex, reference[name]["latex"].as_str().unwrap());
        } else {
            assert_eq!(got.ids[..same_prefix], want[..same_prefix], "{name}: {}", got.latex);
            assert_eq!(*got.ids.last().unwrap(), f.config().eos_token_id, "{name} did not end");
        }
    }
}

#[test]
#[cfg_attr(debug_assertions, ignore = "a time limit: cargo test --release")]
fn a_warm_recognition_is_inside_the_time_limit() {
    let c = config();
    let limit = c.time_limit_ms;
    let mut f = Formula::new(c).expect("session");
    let img = crop("p30_1.png");
    f.recognize(&img).unwrap();
    let r = f.recognize(&img).unwrap();
    assert!(!r.truncated);
    assert!(r.total_ms < limit as f64, "{} ms", r.total_ms);
}

#[test]
fn the_time_limit_cuts_the_decoding_and_says_so() {
    let mut c = config();
    c.time_limit_ms = 0;
    let mut f = Formula::new(c).expect("session");
    let r = f.recognize(&crop("p30_1.png")).unwrap();
    assert!(r.truncated);
}

/// "candle" needs the card: where there is none the recognizer runs on onnxruntime as before.
#[test]
fn candle_without_the_card_is_onnxruntime() {
    let mut c = config();
    c.provider = "candle".into();
    assert_eq!(c.clone().on(false).provider, "cuda");
    assert_eq!(c.on(true).provider, "candle");
    let mut c = config();
    c.provider = "cpu".into();
    assert_eq!(c.on(false).provider, "cpu");
}

/// On the card candle gives the tokens of onnxruntime on every crop, and is not slower.
#[cfg(feature = "cuda")]
#[test]
fn candle_gives_the_tokens_of_onnxruntime_and_the_card_back() {
    let with = |provider: &str| {
        let mut c = config();
        (c.provider, c.time_limit_ms) = (provider.into(), 600_000);
        Formula::new(c).expect(provider)
    };
    let dev = card::device(true).unwrap();
    let free = || dev.as_cuda_device().unwrap().cuda_stream().context().mem_get_info().unwrap().0 as i64 >> 20;
    let before = free();
    let mut candle = with("candle");
    let mut crops: Vec<_> = std::fs::read_dir(CROPS).unwrap().flatten().map(|e| e.file_name().into_string().unwrap()).filter(|n| n.ends_with(".png")).collect();
    crops.sort();
    let mut run = |f: &mut Formula| -> Vec<(Vec<i64>, f64)> {
        crops
            .iter()
            .map(|n| {
                let img = crop(n);
                f.recognize(&img).unwrap();
                let mut warm: Vec<_> = (0..5).map(|_| f.recognize(&img).unwrap()).collect();
                warm.sort_by(|a, b| a.total_ms.total_cmp(&b.total_ms));
                (warm[2].ids.clone(), warm[2].total_ms)
            })
            .collect()
    };
    let ours = run(&mut candle);
    let held = before - free();
    drop(candle);
    let left = before - free();
    let theirs = run(&mut with("cuda"));
    for ((n, a), b) in crops.iter().zip(&ours).zip(&theirs) {
        eprintln!("{n}: {} tokens, candle {:.0} ms, onnxruntime {:.0} ms", a.0.len(), a.1, b.1);
        assert_eq!(a.0, b.0, "{n}");
    }
    eprintln!("the card: {held} MiB held, {left} MiB after it is dropped");
    assert!(left <= 32, "{left} MiB left on the card");
    let total = |v: &[(Vec<i64>, f64)]| v.iter().map(|r| r.1).sum::<f64>();
    assert!(total(&ours) < total(&theirs), "{} ms against {} ms", total(&ours), total(&theirs));
}
