//! Plays nothing itself: while something plays on the speakers, compares the microphone before and after the echo
//! canceller. `cargo run -p audio --example echo_probe -- <seconds>`; nothing is saved or sent anywhere.

use std::path::PathBuf;
use std::time::Duration;

use audio::echo::{Dtln, EchoCanceller};
use audio::loopback::Loopback;
use audio::mic::Mic;

fn rms(x: &[f32]) -> f32 {
    if x.is_empty() {
        0.0
    } else {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }
}

fn main() {
    let secs: u64 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(8);
    let voice = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../voice");
    let net = Dtln::new(&voice.join("models/dtln_aec"), &voice.join(".venv/Lib/site-packages/ai_edge_litert/libLiteRt.dll")).unwrap();
    let mut ec = EchoCanceller::new(net, 25.0, 145.0, Box::new(|m| println!("echo: {m}")));
    let mic = Mic::open().unwrap();
    ec.reset();
    let refs = ec.refs.clone();
    let _lb = Loopback::start(move |x| refs.lock().unwrap().feed(x), |_| {}).unwrap();
    println!("mic {}, speakers {}", mic.device, Loopback::device());
    let (mut raw_all, mut clean_all, mut ref_levels) = (Vec::new(), Vec::new(), Vec::new());
    for _ in 0..secs * 5 {
        std::thread::sleep(Duration::from_millis(200));
        let raw = mic.take();
        let clean = ec.clean(&raw).unwrap();
        ref_levels.push(ec.refs.lock().unwrap().level());
        raw_all.extend(raw);
        clean_all.extend(clean);
    }
    let n = raw_all.len().min(clean_all.len());
    println!(
        "raw rms {:.4}, cleaned rms {:.4} ({:.1} dB), speakers rms {:.4}, network {}, offset {:.0} ms, sure {:.0}",
        rms(&raw_all[..n]),
        rms(&clean_all[..n]),
        20.0 * (rms(&clean_all[..n]) / rms(&raw_all[..n]).max(1e-9)).log10(),
        ref_levels.iter().sum::<f32>() / ref_levels.len() as f32,
        if ec.active { "at work" } else { "resting" },
        ec.offset_ms(),
        ec.last_sure
    );
}
