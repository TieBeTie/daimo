//! The speaker with a saved phrase in place of the service and a recorder in place of the speakers.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use voice::edge::{Request, TtsError};
use voice::speaker::{Event, Output, Speaker, Synth, Voices};

const PHRASE: &[u8] = include_bytes!("fixtures/check.mp3");

#[test]
fn readiness_gates_audio_and_cancellation_releases_the_gate() {
    let r = rig(1, 0);
    let (started, waiting) = mpsc::channel();
    r.speaker.say_when_ready("Here is the note.", vec![], vec![Box::new(move |cancelled| {
        started.send(()).unwrap();
        while !cancelled() { thread::sleep(Duration::from_millis(1)); }
        Err("cancelled".into())
    })]);
    waiting.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(r.out.pushed.load(Ordering::SeqCst), 0, "nothing before readiness");
    r.speaker.stop(false);
    assert!(wait_quiet(&r.speaker, Duration::from_secs(2)) < Duration::from_millis(100));
    assert_eq!(r.out.pushed.load(Ordering::SeqCst), 0, "nothing after cancellation");
}

#[test]
fn readiness_failure_drops_the_explanation_and_reports_its_reason() {
    let r=rig(1,0);
    r.speaker.say_when_ready("Here is the note.",vec![],vec![Box::new(|_|Err("viewer rejected the target".into()))]);
    wait_quiet(&r.speaker,Duration::from_secs(3));
    assert_eq!(r.out.pushed.load(Ordering::SeqCst),0);
    assert!(r.events.lock().unwrap().iter().any(|e|matches!(e,Event::Failed(why) if why=="viewer rejected the target")));
}

#[test]
fn corrupt_audio_does_not_trigger_navigation_readiness() {
    struct Corrupt;
    impl Synth for Corrupt {
        fn synth(&self,_:Request)->mpsc::Receiver<Result<Vec<u8>,TtsError>> {
            let(tx,rx)=mpsc::channel();tx.send(Ok(vec![1,2,3])).unwrap();rx
        }
    }
    let shown=Arc::new(AtomicUsize::new(0));let seen=shown.clone();
    let speaker=Speaker::new(Box::new(Corrupt),Box::new(||Arc::new(voice::speaker::Silent::default())),
        Voices{ru:"r".into(),ru_spare:"r".into(),en:"e".into()},speaker_cfg(0),Box::new(|_|{}));
    speaker.say_when_ready("Here.",vec![],vec![Box::new(move |_|{seen.fetch_add(1,Ordering::SeqCst);Ok(())})]);
    wait_quiet(&speaker,Duration::from_secs(3));assert_eq!(shown.load(Ordering::SeqCst),0);
}

#[test]
fn ready_event_precedes_the_matching_audio_at_both_speech_rates() {
    for rate in [0, 100] {
        let r = rig(1, 0);
        r.speaker.set_rate(rate);
        let ready = Arc::new(AtomicUsize::new(0));
        let seen = ready.clone();
        r.speaker.say_when_ready("Here is the note.", vec![], vec![Box::new(move |_| {
            thread::sleep(Duration::from_millis(20));
            seen.store(1, Ordering::SeqCst);
            Ok(())
        })]);
        wait_quiet(&r.speaker, Duration::from_secs(3));
        assert_eq!(ready.load(Ordering::SeqCst), 1);
        assert!(r.out.pushed.load(Ordering::SeqCst) > 0);
        // the voice always speaks at its normal speed; the player stretches it
        assert_eq!(r.asked.lock().unwrap()[0].rate_percent, 0);
    }
}

/// Daimo's voice output off (the headphones of the main window): a sentence is not asked of the service and nothing
/// plays, what waits on it (its cue) still happens; on again, it speaks.
#[test]
fn a_muted_speaker_says_nothing_and_still_does_what_the_sentence_waits_for() {
    let r = rig(1, 0);
    r.speaker.set_muted(true);
    let done = Arc::new(AtomicUsize::new(0));
    let seen = done.clone();
    r.speaker.say("Here is the note.", vec![Box::new(move || { seen.fetch_add(1, Ordering::SeqCst); })]);
    wait_quiet(&r.speaker, Duration::from_secs(3));
    assert_eq!(done.load(Ordering::SeqCst), 1, "the cue ran");
    assert!(r.asked.lock().unwrap().is_empty() && r.out.pushed.load(Ordering::SeqCst) == 0, "nothing said");
    r.speaker.set_muted(false);
    r.speaker.say("Here is the note.", vec![]);
    wait_quiet(&r.speaker, Duration::from_secs(3));
    assert!(!r.asked.lock().unwrap().is_empty(), "on again: it speaks");
}

#[test]
fn standalone_visual_cue_reports_idle_after_execution() {
    let r = rig(1, 0);
    r.speaker.say("", vec![Box::new(|| {})]);
    assert!(r.events.lock().unwrap().iter().any(|e| matches!(e, Event::Idle)));
}

#[test]
fn a_failed_sentence_does_not_show_its_speech_cue() {
    let r = rig(1, 10);
    let shown = Arc::new(AtomicUsize::new(0));
    let seen = shown.clone();
    r.speaker.say(
        "Here is the code.",
        vec![Box::new(move || {
            seen.fetch_add(1, Ordering::SeqCst);
        })],
    );
    wait_quiet(&r.speaker, Duration::from_secs(5));
    assert_eq!(shown.load(Ordering::SeqCst), 0);
}

/// Sends the saved phrase in chunks after `delay`; the first `fail` requests get no audio.
struct FakeSynth {
    delay: Duration,
    /// delays of the first requests, in milliseconds, before `delay` applies
    first_delays: Mutex<Vec<u64>>,
    fail: AtomicUsize,
    asked: Arc<Mutex<Vec<Request>>>,
}

impl Synth for FakeSynth {
    fn synth(&self, req: Request) -> mpsc::Receiver<Result<Vec<u8>, TtsError>> {
        self.asked.lock().unwrap().push(req);
        let (tx, rx) = mpsc::channel();
        let failing = self.fail.try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1)).is_ok();
        let mut first = self.first_delays.lock().unwrap();
        let delay = if first.is_empty() { self.delay } else { Duration::from_millis(first.remove(0)) };
        thread::spawn(move || {
            thread::sleep(delay);
            if failing {
                let _ = tx.send(Err(TtsError::NoAudio));
                return;
            }
            for c in PHRASE.chunks(1440) {
                if tx.send(Ok(c.to_vec())).is_err() {
                    return;
                }
            }
        });
        rx
    }
}

/// Plays ten times faster than real time, so the tests are quick but playback still takes time.
struct FakeOutput {
    queued: Mutex<(f64, Instant)>, // seconds queued at the instant
    pushed: AtomicUsize,
}

const SPEEDUP: f64 = 10.0;

impl Output for FakeOutput {
    fn rate(&self) -> u32 {
        48_000
    }
    fn push(&self, samples: &[f32]) {
        let q = self.queued();
        *self.queued.lock().unwrap() = (q + samples.len() as f64 / 48_000.0, Instant::now());
        self.pushed.fetch_add(samples.len(), Ordering::SeqCst);
    }
    fn queued(&self) -> f64 {
        let (q, at) = *self.queued.lock().unwrap();
        (q - at.elapsed().as_secs_f64() * SPEEDUP).max(0.0)
    }
    fn clear(&self) {
        *self.queued.lock().unwrap() = (0.0, Instant::now());
    }
}

struct Rig {
    speaker: Speaker,
    events: Arc<Mutex<Vec<Event>>>,
    asked: Arc<Mutex<Vec<Request>>>,
    out: Arc<FakeOutput>,
}

fn rig(delay_ms: u64, fail: usize) -> Rig {
    rig_with(delay_ms, fail, vec![])
}

fn rig_with(delay_ms: u64, fail: usize, first_delays: Vec<u64>) -> Rig {
    let events = Arc::new(Mutex::new(Vec::new()));
    let asked = Arc::new(Mutex::new(Vec::new()));
    let out = Arc::new(FakeOutput { queued: Mutex::new((0.0, Instant::now())), pushed: AtomicUsize::new(0) });
    let (e, o) = (events.clone(), out.clone());
    let speaker = Speaker::new(
        Box::new(FakeSynth {
            delay: Duration::from_millis(delay_ms),
            fail: AtomicUsize::new(fail),
            first_delays: Mutex::new(first_delays),
            asked: asked.clone(),
        }),
        Box::new(move || o.clone() as Arc<dyn Output>),
        Voices { ru: "ru-main".into(), ru_spare: "ru-spare".into(), en: "en".into() },
        speaker_cfg(100),
        Box::new(move |ev| e.lock().unwrap().push(ev)),
    );
    Rig { speaker, events, asked, out }
}

fn wait_quiet(s: &Speaker, limit: Duration) -> Duration {
    let t0 = Instant::now();
    while s.is_speaking() && t0.elapsed() < limit {
        thread::sleep(Duration::from_millis(2));
    }
    t0.elapsed()
}

fn playing(events: &[Event]) -> Vec<String> {
    events.iter().filter_map(|e| if let Event::Playing(t) = e { Some(t.clone()) } else { None }).collect()
}

#[test]
fn sentences_play_in_order_and_it_falls_silent() {
    let r = rig(30, 0);
    for t in ["Первое предложение.", "Второе предложение.", "Третье."] {
        r.speaker.say(t, vec![]);
    }
    assert!(r.speaker.is_speaking());
    wait_quiet(&r.speaker, Duration::from_secs(10));
    let ev = r.events.lock().unwrap().clone();
    assert_eq!(playing(&ev), ["Первое предложение.", "Второе предложение.", "Третье."]);
    assert_eq!(ev.last(), Some(&Event::Idle));
    assert!(r.out.pushed.load(Ordering::SeqCst) > 48_000, "the phrase was decoded and resampled to 48 kHz");
}

#[test]
fn no_audio_is_asked_again_with_the_spare_voice() {
    let r = rig(5, 1);
    r.speaker.say("Проверь размерность.", vec![]);
    wait_quiet(&r.speaker, Duration::from_secs(10));
    let voices: Vec<String> = r.asked.lock().unwrap().iter().map(|q| q.voice.clone()).collect();
    assert_eq!(voices, ["ru-main", "ru-spare"]);
    let ev = r.events.lock().unwrap().clone();
    assert!(ev.iter().any(|e| matches!(e, Event::Retry { attempt: 2, .. })));
    assert_eq!(playing(&ev).len(), 1);
}

#[test]
fn english_goes_to_the_english_voice() {
    let r = rig(5, 0);
    r.speaker.say("Check the shape after reshape.", vec![]);
    wait_quiet(&r.speaker, Duration::from_secs(10));
    assert_eq!(r.asked.lock().unwrap()[0].voice, "en");
}

#[test]
fn a_cut_in_mid_sentence_silences_at_once_and_is_remembered() {
    let r = rig(5, 0);
    r.speaker.say("Это длинное предложение.", vec![]);
    r.speaker.say("И ещё одно.", vec![]);
    while r.speaker.now_playing().is_none() {
        thread::sleep(Duration::from_millis(1));
    }
    thread::sleep(Duration::from_millis(20));
    let t0 = Instant::now();
    r.speaker.stop(true);
    assert_eq!(r.out.queued(), 0.0, "nothing left in the speakers");
    let took = wait_quiet(&r.speaker, Duration::from_secs(5));
    assert!(took < Duration::from_millis(100), "silent after {:?}", t0.elapsed());
    let cut = r.speaker.pop_interrupt().expect("remembered");
    assert_eq!(cut.playing.as_deref(), Some("Это длинное предложение."));
    assert_eq!(cut.unplayed, ["И ещё одно."]);
    assert!(r.speaker.pop_interrupt().is_none(), "given once");
}

#[test]
fn a_cut_in_before_any_sound_lets_go_at_once() {
    let r = rig(3000, 0); // the service is slow today
    r.speaker.say("Это предложение.", vec![]);
    thread::sleep(Duration::from_millis(50));
    r.speaker.stop(false);
    assert!(wait_quiet(&r.speaker, Duration::from_secs(5)) < Duration::from_millis(100));
    assert!(playing(&r.events.lock().unwrap()).is_empty());
}

#[test]
fn a_cue_runs_when_its_sentence_begins_to_sound() {
    let r = rig(200, 0);
    let shown = Arc::new(Mutex::new(None));
    let s = shown.clone();
    let t0 = Instant::now();
    r.speaker.say("Вот здесь.", vec![Box::new(move || *s.lock().unwrap() = Some(t0.elapsed()))]);
    thread::sleep(Duration::from_millis(100));
    assert!(shown.lock().unwrap().is_none(), "not before its sound");
    wait_quiet(&r.speaker, Duration::from_secs(5));
    assert!(shown.lock().unwrap().unwrap() >= Duration::from_millis(200));
}

#[test]
fn speaking_again_after_a_cut_in_works() {
    let r = rig(5, 0);
    r.speaker.say("Первое.", vec![]);
    r.speaker.stop(false);
    r.speaker.say("Второе после перебивания.", vec![]);
    wait_quiet(&r.speaker, Duration::from_secs(10));
    assert_eq!(playing(&r.events.lock().unwrap()), ["Второе после перебивания."]);
}

/// Speakers that were unplugged: what is pushed never plays, and they say they are no longer the output.
struct GoneOutput;

impl Output for GoneOutput {
    fn rate(&self) -> u32 {
        48_000
    }
    fn push(&self, _: &[f32]) {}
    fn queued(&self) -> f64 {
        5.0
    }
    fn clear(&self) {}
    fn is_current(&self) -> bool {
        false
    }
}

#[test]
fn unplugged_speakers_do_not_hang_it_and_the_new_output_is_opened() {
    let fresh = Arc::new(FakeOutput { queued: Mutex::new((0.0, Instant::now())), pushed: AtomicUsize::new(0) });
    let opened = Arc::new(AtomicUsize::new(0));
    let (f, n) = (fresh.clone(), opened.clone());
    let speaker = Speaker::new(
        Box::new(FakeSynth {
            delay: Duration::from_millis(1),
            fail: AtomicUsize::new(0),
            first_delays: Mutex::new(vec![]),
            asked: Arc::new(Mutex::new(Vec::new())),
        }),
        Box::new(move || match n.fetch_add(1, Ordering::SeqCst) {
            0 => Arc::new(GoneOutput) as Arc<dyn Output>,
            _ => f.clone() as Arc<dyn Output>,
        }),
        Voices { ru: "ru-main".into(), ru_spare: "ru-spare".into(), en: "en".into() },
        speaker_cfg(100),
        Box::new(|_| {}),
    );
    speaker.say("Первое.", vec![]);
    speaker.say("Второе.", vec![]);
    let waited = wait_quiet(&speaker, Duration::from_secs(10));
    assert!(waited < Duration::from_secs(3), "waited {waited:?} for speakers that are gone");
    assert!(fresh.pushed.load(Ordering::SeqCst) > 0, "the next sentence went to the output that is there now");
}

/// The speaker settings the tests were written for: the standard config of 2026-11-21, at this speed.
fn speaker_cfg(rate_percent: i32) -> voice::speaker::SpeakerCfg {
    voice::speaker::SpeakerCfg { rate_percent, attempts: 3, said_keep_s: 60.0, interrupt_keep_s: 180.0, echo_tail_s: 0.3, sound_trace: false }
}
