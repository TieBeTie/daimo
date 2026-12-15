//! The end-of-turn net (Smart Turn v3.2, audio::smart_turn) on a thread of its own: listen.rs asks it with the audio
//! of the phrase when the voice stops and goes on ticking. Its answer comes back on a channel, as recognition's does.

use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Instant;

use audio::smart_turn::SmartTurn;

use crate::log::say_log;

/// The net's own decision boundary: its output is the probability that the phrase is finished.
const FINISHED: f32 = 0.5;

/// Asks of the net: the id of [`turn::Event::Judge`] and the audio of the phrase.
pub type Asks = mpsc::Sender<(u64, Vec<f32>)>;

/// Starts the net. Each ask is answered with (id, finished) on `done`. Asks that pile up while it works are skipped
/// but the newest: the endpointer forgets an old one anyway. A net that cannot load and a net switched off (`on`,
/// config.json smart_turn) answer «unfinished», so the phrase goes after turn_wait_ms: one way to end it, not two.
pub fn spawn(model: PathBuf, on: impl Fn() -> bool + Send + 'static, done: mpsc::Sender<(u64, bool)>) -> Asks {
    let (tx, rx) = mpsc::channel::<(u64, Vec<f32>)>();
    let _ = std::thread::Builder::new().name("smart-turn".into()).spawn(move || {
        let mut net = match SmartTurn::new(&model) {
            Ok(n) => Some(n),
            Err(e) => {
                say_log("turn", &format!("Smart Turn did not load from {}: {e}. A phrase goes after turn_wait_ms", model.display()));
                None
            }
        };
        while let Ok(mut ask) = rx.recv() {
            while let Ok(newer) = rx.try_recv() {
                ask = newer;
            }
            let (id, audio) = ask;
            let finished = match net.as_mut().filter(|_| on()).map(|n| {
                let t = Instant::now();
                n.score(&audio).map(|s| (s, t.elapsed().as_secs_f64() * 1000.0))
            }) {
                Some(Ok((s, ms))) => {
                    crate::journal::jlog("turn", serde_json::json!({"score": s, "ms": ms}));
                    say_log("turn", &format!("finished {s:.2} ({ms:.0} ms)"));
                    s >= FINISHED
                }
                Some(Err(e)) => {
                    say_log("turn", &format!("Smart Turn failed: {e}"));
                    false
                }
                None => false,
            };
            if done.send((id, finished)).is_err() {
                return;
            }
        }
    });
    tx
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    fn voice() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../voice")
    }

    /// A phrase of mine (voice/bench/takes/02.wav) heard whole: the net scores it 0.92 (audio's golden test).
    #[test]
    fn the_net_answers_each_ask_by_its_id() {
        let bytes = std::fs::read(voice().join("bench/takes/02.wav")).unwrap();
        let audio: Vec<f32> = bytes[44..].chunks_exact(2).map(|b| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32768.0).collect();
        let (done_tx, done_rx) = mpsc::channel();
        let on = Arc::new(AtomicBool::new(true));
        let switch = on.clone();
        let asks = spawn(voice().join("models/smart-turn-v3/smart-turn-v3.2-cpu.onnx"), move || switch.load(Ordering::SeqCst), done_tx);
        asks.send((7, audio.clone())).unwrap();
        assert_eq!(done_rx.recv_timeout(Duration::from_secs(10)).unwrap(), (7, true));
        // switched off in the settings: the same finished phrase waits for the pause, as without the net
        on.store(false, Ordering::SeqCst);
        asks.send((8, audio.clone())).unwrap();
        assert_eq!(done_rx.recv_timeout(Duration::from_secs(10)).unwrap(), (8, false));
        on.store(true, Ordering::SeqCst);
        asks.send((9, audio)).unwrap();
        assert_eq!(done_rx.recv_timeout(Duration::from_secs(10)).unwrap(), (9, true), "and on again without a restart");
    }

    #[test]
    fn without_the_net_every_phrase_waits() {
        let (done_tx, done_rx) = mpsc::channel();
        let asks = spawn(PathBuf::from("no-such-model.onnx"), || true, done_tx);
        asks.send((3, vec![0.0; 16_000])).unwrap();
        assert_eq!(done_rx.recv_timeout(Duration::from_secs(10)).unwrap(), (3, false));
    }
}
