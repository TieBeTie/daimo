//! Holo-3.1 through the DLLs of llama.cpp: its holo.json is strict, its answer is read as llama-server reads it, and on
//! the screenshots of the reference it answers what llama-server (the same release, the same model) answered, up to the
//! near ties of a coordinate's last digit.
//! The reference is make_holo_fixtures.py (D:/Experiments/clicks).

use std::path::Path;

use click::{json_point, Holo, HoloConfig, Runtime};
use serde_json::{json, Value};

const MODEL: &str = "D:/Experiments/clicks/holo/Holo-3.1-0.8B";
const SHOTS: &str = "D:/Experiments/clicks/screenspot/images/screenspotv2_image";

fn config() -> Value {
    serde_json::from_str(&std::fs::read_to_string(Path::new(MODEL).join("holo.json")).unwrap()).unwrap()
}

#[test]
fn a_missing_key_of_holo_json_is_an_error_not_a_default() {
    for key in ["model_file", "mmproj_file", "library_dir", "prompt", "image_min_tokens", "image_max_tokens", "context", "batch", "ubatch", "max_tokens", "coordinate_scale"] {
        let mut cfg = config();
        cfg.as_object_mut().unwrap().remove(key);
        let err = HoloConfig::from_json(&cfg).unwrap_err();
        assert!(err.contains(key), "{key}: {err}");
    }
}

#[test]
fn a_prompt_without_the_place_of_the_image_or_the_target_is_refused() {
    for place in ["{image}", "{target}"] {
        let mut cfg = config();
        cfg["prompt"] = json!(cfg["prompt"].as_str().unwrap().replace(place, ""));
        assert!(HoloConfig::from_json(&cfg).unwrap_err().contains(place));
    }
}

#[test]
fn the_point_of_an_answer_is_its_share_of_the_scale_of_the_screenshot() {
    assert_eq!(json_point("{\"x\":500,\"y\":250}", 1000.0, 1920, 1080), Some((960.0, 270.0)));
    assert_eq!(json_point("{\"x\": 972, \"y\": 167}", 1000.0, 1000, 1000), Some((972.0, 167.0)));
}

#[test]
fn an_answer_without_both_coordinates_has_no_point() {
    assert_eq!(json_point("{\"x\":500}", 1000.0, 100, 100), None);
    assert_eq!(json_point("the close button", 1000.0, 100, 100), None);
}

#[test]
fn the_engine_answers_what_llama_server_answered() {
    let reference: Value = serde_json::from_str(include_str!("fixtures/holo/reference.json")).unwrap();
    // No folder of libraries from outside: the model's folder holds the llama.cpp release it runs on.
    let rt = Runtime { provider: "cuda".into(), cuda_device_id: 0, dll_dirs: vec![] };
    let mut holo = Holo::new(Path::new(MODEL), &rt).unwrap();
    let rows = reference["rows"].as_array().unwrap();
    let mut same = 0;
    for r in rows {
        let img = image::open(Path::new(SHOTS).join(r["image"].as_str().unwrap())).unwrap().to_rgb8();
        let target = r["target"].as_str().unwrap();
        // The server counts the prompt tokens it did not hold from the last request: at most the template's head.
        let (ours, server) = (holo.prompt_tokens(&img, target).unwrap(), r["prompt_n"].as_u64().unwrap() as usize);
        assert!(server <= ours && ours - server <= 4, "{target}: {ours} tokens, the server {server}");
        let found = holo.find(&img, target).unwrap();
        let text = holo.text(&found.ids);
        // The last digit of a coordinate is a near tie: on "close this window" the server's log-probabilities of 2, 6
        // and 7 are -2.257, -2.263 and -2.266, so a kernel's rounding picks another. Both points agree to 5 of 1000.
        let ours = json_point(&text, 1000.0, 1000, 1000).expect(&text);
        let server = json_point(r["text"].as_str().unwrap(), 1000.0, 1000, 1000).unwrap();
        same += ((ours.0 - server.0).abs() <= 5.0 && (ours.1 - server.1).abs() <= 5.0) as usize;
        eprintln!("{target}: {text} / {}", r["text"]);
    }
    assert_eq!(same, rows.len());
}
