//! The resident recognizer: loaded on its own thread, warmed up, kept hot. Every number comes from config.json.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use formula::{Config, Worker};

const CROPS: &str = "C:/Users/ramaf/ocr-lab/data/quick";

fn config() -> Config {
    Config::load(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("config.json")).expect("config.json").on(cfg!(feature = "cuda"))
}

fn wait_ready(w: &Worker) {
    let t = Instant::now();
    while !w.is_ready() {
        assert!(w.failure().is_none(), "load failed: {:?}", w.failure());
        assert!(t.elapsed() < Duration::from_secs(300), "never ready");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn spawn_returns_at_once_and_the_worker_says_when_it_is_ready() {
    let t = Instant::now();
    let w = Worker::spawn(config());
    assert!(t.elapsed() < Duration::from_millis(500), "spawn must not wait for the load");
    wait_ready(&w);
}

#[test]
#[cfg_attr(debug_assertions, ignore = "a time limit: cargo test --release")]
fn the_first_crop_after_the_warmup_is_inside_the_time_limit() {
    let c = config();
    let limit = c.time_limit_ms as f64;
    let w = Worker::spawn(c);
    wait_ready(&w);
    let r = w.recognize(&PathBuf::from(CROPS).join("p30_1.png")).expect("recognition");
    assert!(!r.truncated, "cut by the limit: {}", r.latex);
    assert!(r.total_ms < limit, "{} ms", r.total_ms);
    assert!(r.latex.contains("int"), "{}", r.latex);
}

#[test]
fn a_crop_that_is_not_there_is_an_error() {
    let w = Worker::spawn(config());
    wait_ready(&w);
    assert!(w.recognize(&PathBuf::from(CROPS).join("nope.png")).is_err());
}

#[test]
fn before_it_is_ready_it_says_so_instead_of_waiting() {
    let w = Worker::spawn(config());
    let err = w.recognize(&PathBuf::from(CROPS).join("p30_1.png")).err().expect("not ready yet");
    assert!(err.contains("loading"), "{err}");
}
