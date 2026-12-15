//! The watchdog of recognition: one call that takes longer than config.json `stt_stuck_s` is written to the journal
//! as `stt_stuck` with what is known at that moment (numbers only, so it reaches the author with share «numbers»),
//! its phrase is given up (the listener gets an empty text and the green centre goes out), the server is restarted
//! when it does not answer, and the person hears one short phrase (nets.stt_stuck, said by the main loop).
//!
//! A server is warming from its start until its first call in time: on a card without SASS of its own the driver
//! compiles the PTX of ggml-cuda.dll at the first calls, seconds of the processor. A long call of a warming server
//! that answers and computes is `stt_warming`: the phrase waits for its text, nothing is restarted or said.
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

/// The recognition going on now.
pub struct InFlight {
    pub id: u64,
    pub started: Instant,
    pub audio_s: f64,
    /// the card or the processor
    pub gpu: bool,
    /// the processor time of the server when the call began, ms
    pub cpu_ms: Option<u64>,
    pub done: mpsc::Sender<(u64, String)>,
    /// the watchdog wrote it down (stuck or warming), and whether it gave the phrase up
    reported: bool,
    given_up: bool,
}

/// What the watchdog found of a long call.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Verdict {
    Stuck,
    Warming,
}

/// The server computed during the wait: its processor time grew by at least an even share of the machine's
/// processors over the wait (a server that only waits on its port grows by almost nothing).
pub fn computing(cpu_begin: Option<u64>, cpu_now: Option<u64>, waited: Duration, cpus: usize) -> bool {
    match (cpu_begin, cpu_now) {
        (Some(a), Some(b)) => b.saturating_sub(a) as f64 >= waited.as_secs_f64() * 1000.0 / cpus.max(1) as f64,
        _ => false,
    }
}

/// One slot for the call in flight, shared by the thread of recognition and the watchdog, and whether the server of
/// the moment is warming.
#[derive(Default)]
pub struct Slot {
    call: Mutex<Option<InFlight>>,
    warming: AtomicBool,
}

impl Slot {
    /// A server has started: warming until its first call in time.
    pub fn started(&self) {
        self.warming.store(true, Ordering::SeqCst);
    }

    pub fn warming(&self) -> bool {
        self.warming.load(Ordering::SeqCst)
    }

    /// A call begins: the watchdog watches it from now.
    pub fn begin(&self, id: u64, audio_s: f64, gpu: bool, cpu_ms: Option<u64>, done: mpsc::Sender<(u64, String)>) {
        *self.call.lock().unwrap() =
            Some(InFlight { id, started: Instant::now(), audio_s, gpu, cpu_ms, done, reported: false, given_up: false });
    }

    /// The call ended: false when the watchdog gave it up meanwhile (its text then goes nowhere). A call the watchdog
    /// did not write down was in time: the server is warm.
    pub fn end(&self) -> bool {
        let Some(f) = self.call.lock().unwrap().take() else { return false };
        if !f.reported {
            self.warming.store(false, Ordering::SeqCst);
        }
        !f.given_up
    }

    /// One look of the watchdog: the call in flight longer than `stuck` is written down once, with the facts `facts`
    /// gathers (the server: server_answers, server_cpu_ms, the card) and the length of the queue. A stuck call is
    /// given up at once, a warming one goes on.
    pub fn check(&self, stuck: Duration, queue: usize, cpus: usize, facts: impl FnOnce(bool) -> Value) -> Option<(Verdict, Value)> {
        let mut slot = self.call.lock().unwrap();
        let f = slot.as_mut().filter(|f| !f.reported && f.started.elapsed() >= stuck)?;
        f.reported = true;
        let waited = f.started.elapsed();
        let mut event = json!({"waited_s": (waited.as_secs_f64() * 10.0).round() / 10.0, "audio_s": (f.audio_s * 10.0).round() / 10.0,
            "gpu": f.gpu, "queue": queue + 1});
        if let (Value::Object(e), Value::Object(more)) = (&mut event, facts(f.gpu)) {
            e.extend(more);
        }
        let cpu_now = event["server_cpu_ms"].as_u64();
        let answers = event["server_answers"].as_bool().unwrap_or(false);
        let verdict = if self.warming() && answers && computing(f.cpu_ms, cpu_now, waited, cpus) {
            event["cpu_grew_ms"] = json!(cpu_now.unwrap_or(0).saturating_sub(f.cpu_ms.unwrap_or(0)));
            Verdict::Warming
        } else {
            f.given_up = true;
            let _ = f.done.send((f.id, String::new()));
            Verdict::Stuck
        };
        Some((verdict, event))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    /// A fake recognizer slower than stt_stuck_s: the watchdog writes the event with numbers only, the listener gets
    /// an empty text at once, and the late text of the slow call goes nowhere. A fast call is never reported.
    #[test]
    fn a_stuck_recognition_is_reported_given_up_and_its_late_text_dropped() {
        let slot = Arc::new(Slot::default());
        let (done, heard) = mpsc::channel();
        let worker = {
            let slot = slot.clone();
            std::thread::spawn(move || {
                slot.begin(7, 2.5, true, None, done.clone());
                std::thread::sleep(Duration::from_millis(300)); // the fake slow recognizer
                let kept = slot.end();
                if kept {
                    let _ = done.send((7, "late text".into()));
                }
                kept
            })
        };
        std::thread::sleep(Duration::from_millis(50));
        assert!(slot.check(Duration::from_millis(150), 0, 12, |_| json!({})).is_none(), "not yet");
        std::thread::sleep(Duration::from_millis(120));
        let (verdict, event) = slot.check(Duration::from_millis(150), 1, 12, |gpu| json!({"server_alive": true, "free_vram_mb": 100, "gpu_checked": gpu})).expect("stuck");
        assert_eq!(verdict, Verdict::Stuck);
        assert_eq!((event["audio_s"].as_f64(), event["queue"].as_u64(), event["free_vram_mb"].as_u64()), (Some(2.5), Some(2), Some(100)));
        assert_eq!(crate::journal::kept(crate::journal::Share::Numbers, event.clone()).unwrap(), event, "only numbers and yes-no: it reaches the author");
        assert_eq!(heard.recv_timeout(Duration::from_millis(50)).unwrap(), (7, String::new()), "the phrase is given up at once");
        assert!(slot.check(Duration::from_millis(150), 0, 12, |_| json!({})).is_none(), "reported once");
        assert!(!worker.join().unwrap(), "the late text is dropped");
        assert!(heard.try_recv().is_err());
        let (done, _rx) = mpsc::channel();
        slot.begin(8, 1.0, false, None, done);
        assert!(slot.end(), "a call in time keeps its text");
    }

    /// The tester's RTX 2060 right after a start: the server answers on its port and burns the processor (the driver
    /// compiles PTX), the call is longer than stt_stuck_s. That is `stt_warming`: the phrase is not given up, its text
    /// arrives, and the server is not restarted. The first call in time ends the warming, after it the same wait is
    /// stuck. A server that answers but does not compute is stuck while warming too.
    #[test]
    fn a_server_compiling_its_kernels_after_a_start_is_warming_not_stuck() {
        let stuck = Duration::from_millis(100);
        let slot = Slot::default();
        slot.started();
        assert!(slot.warming());
        let (done, heard) = mpsc::channel();
        slot.begin(1, 0.7, true, Some(1_000), done.clone());
        std::thread::sleep(Duration::from_millis(130));
        let burning = |_| json!({"server_alive": true, "server_answers": true, "server_cpu_ms": 1_000 + 120});
        let (verdict, event) = slot.check(stuck, 1, 12, burning).expect("reported");
        assert_eq!(verdict, Verdict::Warming);
        assert_eq!(event["cpu_grew_ms"].as_u64(), Some(120));
        assert_eq!(crate::journal::kept(crate::journal::Share::Numbers, event.clone()).unwrap(), event);
        assert!(heard.try_recv().is_err(), "the phrase waits for its text");
        assert!(slot.check(stuck, 1, 12, burning).is_none(), "reported once");
        assert!(slot.end(), "its text goes on");
        assert!(slot.warming(), "a slow call does not end the warming");

        slot.begin(2, 1.0, true, Some(2_000), done.clone());
        std::thread::sleep(Duration::from_millis(130));
        let idle = |_| json!({"server_alive": true, "server_answers": true, "server_cpu_ms": 2_000});
        assert_eq!(slot.check(stuck, 0, 12, idle).unwrap().0, Verdict::Stuck, "it answers but computes nothing");
        assert_eq!(heard.try_recv().unwrap(), (2, String::new()));
        assert!(!slot.end());

        slot.begin(3, 1.0, true, Some(3_000), done.clone());
        assert!(slot.end());
        assert!(!slot.warming(), "a call in time: warm");
        slot.begin(4, 1.0, true, Some(4_000), done);
        std::thread::sleep(Duration::from_millis(130));
        let burning = |_| json!({"server_alive": true, "server_answers": true, "server_cpu_ms": 4_000 + 500});
        assert_eq!(slot.check(stuck, 0, 12, burning).unwrap().0, Verdict::Stuck, "warm: the old watchdog");
        assert!(computing(Some(0), Some(10), Duration::from_millis(120), 12));
        assert!(!computing(Some(0), Some(9), Duration::from_millis(120), 12), "less than an even share of 12 processors");
        assert!(!computing(None, Some(10), Duration::from_millis(120), 12));
    }
}
