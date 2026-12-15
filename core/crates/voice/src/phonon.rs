//! English speech inside the tutor's own process: Phonon 31m (the `ptts` crate), on the processor, q8 weights.
//! One streamed WAV per sentence, with the quiet tail withheld from playback.

use std::path::PathBuf;
use std::sync::{mpsc, Arc, Mutex};
use std::time::Instant;

use ptts::checkpoint::{Checkpoint, ResolveOptions};
use ptts::preprocess::Lang;
use ptts::synth::{DeviceKind, Quant, Synth};

use crate::edge::{Request, TtsError};
use crate::local::{append_pcm16, wav_open, PCM16_SCALE};

#[derive(Default)]
struct TailTrim {
    peak: f32,
    pending: Vec<f32>,
}

impl TailTrim {
    fn push(&mut self, pcm: &[f32], mut emit: impl FnMut(&[f32])) {
        // The midpoint in dB between the peak so far and one PCM step.
        // Compare squared amplitudes to avoid a square root per sample.
        let mut end = 0;
        for (i, sample) in pcm.iter().enumerate() {
            let level = sample.abs().min(1.0);
            self.peak = self.peak.max(level);
            if level * level > self.peak / PCM16_SCALE {
                end = i + 1;
            }
        }
        if end > 0 {
            if !self.pending.is_empty() {
                emit(&self.pending);
                self.pending.clear();
            }
            emit(&pcm[..end]);
        }
        self.pending.extend_from_slice(&pcm[end..]);
        // A pending suffix is an internal pause only if more sound follows.
    }
}

/// The head of a sentence before its first sound: Zoey opens each one with a click and some quiet. The threshold,
/// dB below full scale, is the config's (phonon_head_db).
struct HeadTrim {
    threshold: f32,
    started: bool,
}

impl HeadTrim {
    fn new(db: i32) -> Self {
        Self { threshold: 10f32.powf(db as f32 / 20.0), started: false }
    }

    fn cut<'a>(&mut self, pcm: &'a [f32]) -> &'a [f32] {
        if self.started {
            return pcm;
        }
        match pcm.iter().position(|x| x.abs() > self.threshold) {
            Some(i) => {
                self.started = true;
                &pcm[i..]
            }
            None => &[],
        }
    }
}

/// Where the model runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Processor,
    /// the NVIDIA card, through ptts's CUDA backend (cargo feature `cuda`)
    Card,
}

pub struct PhononSynth {
    dir: PathBuf,
    voice: String,
    /// the loaded model and where it runs
    model: Mutex<Option<(Arc<Synth>, Place)>>,
    /// the loaded model runs on the card: kept beside the slot, which a load holds to its end, for those who must
    /// not wait (the scheduler asks at each plan)
    on_card: std::sync::atomic::AtomicBool,
    /// the card did not start once (no CUDA libraries, no driver): the processor from then on
    card_failed: std::sync::atomic::AtomicBool,
    log: Arc<dyn Fn(String) + Send + Sync>,
    /// where the model should run now: asked at each load and while it is loaded (the caller decides)
    placer: Arc<dyn Fn() -> Place + Send + Sync>,
    /// the threshold of the head of a sentence, dB (config.json phonon_head_db); None: the head is not cut
    head_db: Option<Arc<std::sync::atomic::AtomicI32>>,
}

impl PhononSynth {
    /// `dir`: the model folder (config.json, model.q8.gguf, tokenizer.json, voices/); `voice`: a file of voices/ without its extension.
    pub fn new(dir: PathBuf, voice: &str) -> Self {
        Self {
            dir,
            voice: voice.to_string(),
            model: Mutex::new(None),
            on_card: std::sync::atomic::AtomicBool::new(false),
            card_failed: std::sync::atomic::AtomicBool::new(false),
            log: Arc::new(|_| {}),
            placer: Arc::new(|| Place::Processor),
            head_db: None,
        }
    }

    pub fn with_log(mut self, log: impl Fn(String) + Send + Sync + 'static) -> Self {
        self.log = Arc::new(log);
        self
    }

    /// The threshold of the head of each sentence, dB below full scale (config.json phonon_head_db), read at each
    /// sentence so that a change is heard from the next one. Without it the head stays as the model made it.
    pub fn with_head_db(mut self, db: Arc<std::sync::atomic::AtomicI32>) -> Self {
        self.head_db = Some(db);
        self
    }

    /// Who says where the model runs: asked at each load, and while the model is loaded, so that it leaves the card
    /// the moment the card is wanted elsewhere.
    pub fn placed_by(mut self, placer: impl Fn() -> Place + Send + Sync + 'static) -> Self {
        self.placer = Arc::new(placer);
        self
    }

    /// Whether the loaded model runs on the card. It does not wait for a load in flight: until that ends the answer
    /// is the one before it.
    pub fn on_card(&self) -> bool {
        self.on_card.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// The slot gets `model` (None: it leaves), and `on_card` goes with it.
    fn put(&self, slot: &mut Option<(Arc<Synth>, Place)>, model: Option<(Arc<Synth>, Place)>) -> bool {
        self.on_card.store(matches!(model, Some((_, Place::Card))), std::sync::atomic::Ordering::SeqCst);
        std::mem::replace(slot, model).is_some()
    }

    /// Where the model runs if loaded now: the placer's word, unless this build has no card or the card failed.
    fn wanted(&self) -> Place {
        let card_possible = cfg!(feature = "cuda") && !self.card_failed.load(std::sync::atomic::Ordering::SeqCst);
        match (self.placer)() {
            Place::Card if card_possible => Place::Card,
            _ => Place::Processor,
        }
    }

    /// Whether the model is in memory now.
    pub fn loaded(&self) -> bool {
        self.model.lock().unwrap().is_some()
    }

    /// The microphone goes off: the model leaves the memory.
    pub fn unload(&self) {
        if self.put(&mut self.model.lock().unwrap(), None) {
            (self.log)("phonon: unloaded".into());
        }
    }

    /// The model, loaded on first use where the placer puts it, and held until the microphone goes off; loaded again
    /// when the placer moves it. A card that does not start leaves it on the processor for good.
    pub fn model(&self) -> Result<Arc<Synth>, TtsError> {
        let mut slot = self.model.lock().unwrap();
        let want = self.wanted();
        match slot.as_ref() {
            Some((m, at)) if *at == want => return Ok(m.clone()),
            Some((_, at)) => {
                (self.log)(format!("phonon: moves from the {} to the {}", name(*at), name(want)));
                self.put(&mut slot, None);
            }
            None => {}
        }
        let loaded = match self.load(want) {
            Err(e) if want == Place::Card => {
                self.card_failed.store(true, std::sync::atomic::Ordering::SeqCst);
                (self.log)(format!("phonon: the card did not start ({e}): the processor from now on"));
                self.load(Place::Processor).map(|m| (m, Place::Processor))
            }
            other => other.map(|m| (m, want)),
        };
        match loaded {
            Ok((m, at)) => {
                let m = Arc::new(m);
                self.put(&mut slot, Some((m.clone(), at)));
                Ok(m)
            }
            Err(e) => {
                (self.log)(format!("phonon: the model did not load from {}: {e}", self.dir.display()));
                Err(TtsError::Protocol(format!("phonon: {e}")))
            }
        }
    }

    /// Loads and warms the model on `place`.
    fn load(&self, place: Place) -> ptts::Result<Synth> {
        let t = Instant::now();
        let checkpoint = Checkpoint::locate(&self.dir.to_string_lossy(), ResolveOptions { quant: Quant::Q80, weights: None })?;
        let device = if place == Place::Card { DeviceKind::Cuda } else { DeviceKind::Cpu };
        let mut builder = checkpoint.builder(Lang::En).device(device).voice(self.voice.clone());
        for (name, path) in &checkpoint.voices {
            builder = builder.add_voice(name.clone(), path.clone());
        }
        let model = builder.build()?;
        // the first sentence of a fresh model is several times slower to start: one unheard sentence, the voice's own
        // name, warms it here, at the load, instead of on the first sentence heard
        model.say(&self.voice)?;
        (self.log)(format!("phonon: model loaded and warmed on the {} in {:.1}s from {}", name(place), t.elapsed().as_secs_f64(), self.dir.display()));
        Ok(model)
    }

    /// One sentence: 24 kHz samples.
    pub fn samples(&self, text: &str) -> Result<(Vec<f32>, u32), TtsError> {
        let model = self.model()?;
        let pcm = model.say(text).map_err(|e| TtsError::Protocol(format!("phonon: {e}")))?;
        Ok((pcm, model.sample_rate()))
    }

    /// One sentence as WAV chunks, each sent the moment the decoder has it: the first sound does not wait for the end.
    pub fn speak(self: &Arc<Self>, req: Request) -> mpsc::Receiver<Result<Vec<u8>, TtsError>> {
        let (tx, rx) = mpsc::channel();
        let me = self.clone();
        std::thread::spawn(move || {
            let t = Instant::now();
            let model = match me.model() {
                Ok(m) => m,
                Err(e) => {
                    let _ = tx.send(Err(e));
                    return;
                }
            };
            let rate = model.sample_rate();
            let stream = match model.stream(&req.text) {
                Ok(s) => s,
                Err(e) => {
                    let _ = tx.send(Err(TtsError::Protocol(format!("phonon: {e}"))));
                    return;
                }
            };
            let (mut samples, mut first) = (0usize, None);
            let mut trim = TailTrim::default();
            // the threshold as it is now: a change from the menu or by voice is heard from the next sentence
            let mut head = me.head_db.as_ref().map(|db| HeadTrim::new(db.load(std::sync::atomic::Ordering::Relaxed)));
            for chunk in stream {
                match chunk {
                    Ok(pcm) => {
                        let mut bytes = Vec::new();
                        let pcm = match head.as_mut() {
                            Some(head) => head.cut(&pcm),
                            None => &pcm[..],
                        };
                        trim.push(pcm, |part| {
                            // The player reads one WAV for the whole sentence.
                            if first.is_none() && bytes.is_empty() {
                                bytes = wav_open(rate);
                            }
                            append_pcm16(&mut bytes, part);
                            samples += part.len();
                        });
                        if bytes.is_empty() {
                            continue;
                        }
                        first.get_or_insert_with(|| t.elapsed());
                        if tx.send(Ok(bytes)).is_err() {
                            return; // the sentence was dropped: leaving the loop stops the generation
                        }
                    }
                    Err(e) => {
                        let _ = tx.send(Err(TtsError::Protocol(format!("phonon: {e}"))));
                        return;
                    }
                }
            }
            match first {
                None => {
                    let _ = tx.send(Err(TtsError::NoAudio));
                }
                Some(first) => (me.log)(format!(
                    "phonon: {:.2}s of speech, first sound after {:.2}s, all in {:.2}s",
                    samples as f64 / f64::from(rate),
                    first.as_secs_f64(),
                    t.elapsed().as_secs_f64()
                )),
            }
        });
        rx
    }
}

fn name(place: Place) -> &'static str {
    match place {
        Place::Processor => "processor",
        Place::Card => "card",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tail_trim_sends_speech_immediately_and_preserves_internal_pauses_across_chunks() {
        let mut trim = TailTrim::default();
        let mut sent = Vec::new();
        trim.push(&[0.2, 0.0002], |part| sent.extend_from_slice(part));
        assert_eq!(sent, [0.2]);
        trim.push(&[0.0, -0.0001], |part| sent.extend_from_slice(part));
        assert_eq!(sent, [0.2]);
        trim.push(&[-0.06, 0.0003], |part| sent.extend_from_slice(part));
        trim.push(&[0.0], |part| sent.extend_from_slice(part));
        drop(trim);
        assert_eq!(sent, [0.2, 0.0002, 0.0, -0.0001, -0.06]);
    }

    /// Zoey's sentence opens with a click (about −40 dB) and 0.1–0.15 s of quiet: everything before the first sample
    /// above the threshold goes, across chunks, and nothing after it.
    #[test]
    fn head_trim_drops_the_click_and_the_quiet_before_the_first_sound_above_the_threshold() {
        let mut head = HeadTrim::new(-38);
        assert_eq!(head.cut(&[0.01, 0.0005, -0.0004]), &[] as &[f32], "the click and the quiet");
        assert_eq!(head.cut(&[0.0003, -0.05, 0.0002, 0.02]), &[-0.05, 0.0002, 0.02]);
        assert_eq!(head.cut(&[0.0001, 0.03]), &[0.0001, 0.03], "after the first sound nothing is cut");
    }

    /// The samples Zoey sends for a sentence, read back from the WAV chunks.
    fn spoken(p: &Arc<PhononSynth>, text: &str) -> (Vec<f32>, usize) {
        let mut bytes = Vec::new();
        for chunk in p.speak(Request { text: text.into(), voice: String::new(), rate_percent: 0 }) {
            bytes.extend(chunk.expect("audio"));
        }
        let rate = p.model().expect("model").sample_rate();
        let pcm = bytes[wav_open(rate).len()..].chunks_exact(2).map(|b| f32::from(i16::from_le_bytes([b[0], b[1]])) / PCM16_SCALE).collect();
        (pcm, rate as usize)
    }

    /// With the threshold in the config (phonon_head_db), a sentence of Zoey starts with her voice: its first 10 ms window
    /// is already above the threshold, where before the click came 0.1–0.15 s of quiet (pauses inside words stay).
    #[test]
    #[cfg_attr(debug_assertions, ignore = "run the real model with cargo test --release")]
    fn zoey_starts_with_her_voice_not_with_quiet() {
        let Some(dir) = zoey_dir() else { return };
        let _alone = alone();
        let head = Arc::new(std::sync::atomic::AtomicI32::new(-38));
        let p = Arc::new(PhononSynth::new(dir, "Zoey").with_head_db(head));
        for text in ["Got it,", "you have one coming up.", "What would you like to do?"] {
            let (pcm, rate) = spoken(&p, text);
            let quiet_head = pcm.chunks(rate / 100).take_while(|w| 20.0 * w.iter().fold(1e-9f32, |a, x| a.max(x.abs())).log10() < -38.0).count();
            assert_eq!(quiet_head, 0, "{text:?}: 10 ms windows of quiet before her voice");
        }
    }

    /// The tests that run the model take turns: a sentence timed while another test synthesizes would time the
    /// contention for the processor, not the model.
    fn alone() -> std::sync::MutexGuard<'static, ()> {
        static ALONE: Mutex<()> = Mutex::new(());
        ALONE.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The first sound of a sentence, seconds after it was asked.
    fn first_sound(p: &Arc<PhononSynth>, text: &str) -> f64 {
        let t = Instant::now();
        let mut rx = p.speak(Request { text: text.into(), voice: String::new(), rate_percent: 0 }).into_iter();
        rx.next().expect("a chunk").expect("audio");
        let first = t.elapsed().as_secs_f64();
        rx.for_each(drop);
        first
    }

    /// The first sentence after the model is loaded starts as quickly as the next ones: the load warms the model
    /// (2026-12-04: 0.84 s to the first sound of the first sentence, 0.14 s for the second one).
    #[test]
    #[cfg_attr(debug_assertions, ignore = "a time limit: cargo test --release")]
    fn the_first_sentence_after_loading_starts_as_quickly_as_the_next() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../voice/models/phonon-31m-en");
        if !dir.exists() {
            return;
        }
        let p = Arc::new(PhononSynth::new(dir, "Zoey"));
        let _alone = alone();
        let _ = p.model().expect("model");
        let text = "Okay, I will leave it.";
        let cold = first_sound(&p, text);
        let warm: Vec<f64> = (0..3).map(|_| first_sound(&p, text)).collect();
        let warm = warm.iter().copied().fold(f64::MAX, f64::min);
        eprintln!("first sound: first sentence {cold:.3}s, the next ones {warm:.3}s");
        assert!(cold < 2.0 * warm, "the first sentence was cold: {cold:.3}s against {warm:.3}s");
    }

    /// Unloaded and loaded again (the scheduler's unload, app/src/preload.rs), the model is warm again too.
    #[test]
    #[cfg_attr(debug_assertions, ignore = "a time limit: cargo test --release")]
    fn a_model_loaded_again_is_warm_again() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../voice/models/phonon-31m-en");
        if !dir.exists() {
            return;
        }
        let p = Arc::new(PhononSynth::new(dir, "Zoey"));
        let _alone = alone();
        let _ = p.model().expect("model");
        let text = "Sure, I can open that.";
        let warm = (0..3).map(|_| first_sound(&p, text)).fold(f64::MAX, f64::min);
        p.unload();
        let _ = p.model().expect("model again");
        let cold = first_sound(&p, text);
        eprintln!("first sound after the reload {cold:.3}s, warm {warm:.3}s");
        assert!(cold < 2.0 * warm, "cold after the reload: {cold:.3}s against {warm:.3}s");
    }

    /// After a pause in the talk (the person thinks, the model answers), the next sentence starts as quickly as one
    /// right after another (2026-12-04 live: loaded 77 s before, the first sentence after the pause took 0.84 s).
    #[test]
    #[cfg_attr(debug_assertions, ignore = "a time limit: cargo test --release")]
    fn a_sentence_after_a_pause_starts_as_quickly_as_one_after_another() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../voice/models/phonon-31m-en");
        if !dir.exists() {
            return;
        }
        let p = Arc::new(PhononSynth::new(dir, "Zoey"));
        let _alone = alone();
        let _ = p.model().expect("model");
        let text = "Okay, I will leave it.";
        let warm = (0..3).map(|_| first_sound(&p, text)).fold(f64::MAX, f64::min);
        std::thread::sleep(std::time::Duration::from_secs(8));
        let after = first_sound(&p, text);
        eprintln!("first sound after 8 s of quiet {after:.3}s, one after another {warm:.3}s");
        assert!(after < 2.0 * warm, "cold after the pause: {after:.3}s against {warm:.3}s");
    }

    fn zoey_dir() -> Option<PathBuf> {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../voice/models/phonon-31m-en");
        dir.exists().then_some(dir)
    }

    /// A placer the test moves: Card while `card` holds true.
    fn movable(card: &Arc<std::sync::atomic::AtomicBool>) -> impl Fn() -> Place + Send + Sync + 'static {
        let card = card.clone();
        move || if card.load(std::sync::atomic::Ordering::SeqCst) { Place::Card } else { Place::Processor }
    }

    /// Placed on the card, Zoey loads there and speaks from it, much quicker to her first sound than the processor
    /// (2026-12-04, RTX 4060 Laptop: 0.005 s against 0.08 s).
    #[test]
    #[cfg(feature = "cuda")]
    #[cfg_attr(debug_assertions, ignore = "a time limit: cargo test --release")]
    fn zoey_placed_on_the_card_speaks_from_it() {
        let Some(dir) = zoey_dir() else { return };
        let _alone = alone();
        let card = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let p = Arc::new(PhononSynth::new(dir, "Zoey").placed_by(movable(&card)));
        let _ = p.model().expect("model on the processor");
        let text = "Sure, I can open that.";
        let processor = (0..3).map(|_| first_sound(&p, text)).fold(f64::MAX, f64::min);
        assert!(!p.on_card());
        card.store(true, std::sync::atomic::Ordering::SeqCst);
        let _ = p.model().expect("model on the card");
        assert!(p.on_card(), "placed on the card, loaded on the processor");
        let on_card = (0..3).map(|_| first_sound(&p, text)).fold(f64::MAX, f64::min);
        eprintln!("first sound: card {on_card:.4}s, processor {processor:.4}s");
        assert!(on_card < processor, "the card {on_card:.4}s is not quicker than the processor {processor:.4}s");
    }

    /// 2026-12-13: Daimo's scheduler asks `on_card` at each plan, for the card's room. The question waited for the
    /// slot, which a load holds to its end, so the scheduler stood still for the whole load of Zoey and the recogniser
    /// asked for at the same moment began its own load only after it (the journal of that day: Whisper waited
    /// 4.195 s = 0.666 s of Zoey + 3.529 s of its own, and 8.105 s = 1.174 s + 6.930 s). The answer comes while the
    /// model still loads.
    #[test]
    fn where_zoey_runs_is_answered_while_she_loads() {
        let Some(dir) = zoey_dir() else { return };
        let _alone = alone();
        let (at_end, seen) = std::sync::mpsc::channel::<()>();
        let (answer, answered) = std::sync::mpsc::channel::<()>();
        let (at_end, answered) = (Mutex::new(at_end), Mutex::new(answered));
        let in_time = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let told = in_time.clone();
        // the load's last line is written with the slot still held: the load stays there until the answer comes
        let p = Arc::new(PhononSynth::new(dir, "Zoey").with_log(move |line| {
            if line.contains("model loaded") {
                let _ = at_end.lock().unwrap().send(());
                told.store(answered.lock().unwrap().recv_timeout(std::time::Duration::from_secs(3)).is_ok(), std::sync::atomic::Ordering::SeqCst);
            }
        }));
        let loading = std::thread::spawn({
            let p = p.clone();
            move || p.model().map(|_| ()).map_err(|e| e.to_string())
        });
        seen.recv().expect("the load came to its end");
        assert!(!p.on_card(), "the model is not in its slot yet");
        let _ = answer.send(());
        loading.join().unwrap().expect("model");
        assert!(in_time.load(std::sync::atomic::Ordering::SeqCst), "the question waited for the load to end");
    }

    /// A build without CUDA has no card: placed there, Zoey speaks from the processor.
    #[test]
    #[cfg(not(feature = "cuda"))]
    fn without_cuda_zoey_placed_on_the_card_speaks_from_the_processor() {
        let Some(dir) = zoey_dir() else { return };
        let _alone = alone();
        let p = Arc::new(PhononSynth::new(dir, "Zoey").placed_by(|| Place::Card));
        let _ = p.model().expect("model");
        assert!(p.loaded() && !p.on_card());
        assert!(first_sound(&p, "Yes, I can.") >= 0.0);
    }

    fn check_zoey_tail(text: &str) {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../voice/models/phonon-31m-en");
        if !dir.exists() {
            return;
        }
        let p = Arc::new(PhononSynth::new(dir, "Zoey"));
        let _alone = alone();
        let model = p.model().expect("model");
        let source = model.say(text).expect("raw PCM");
        let rate = f64::from(model.sample_rate());
        let start = Instant::now();
        let mut stream = p.speak(Request { text: text.into(), voice: String::new(), rate_percent: 0 }).into_iter();
        let first = stream.next().expect("first WAV chunk").expect("audio");
        let first_ms = start.elapsed().as_secs_f64() * 1_000.0;
        assert!(first.starts_with(b"RIFF"));
        let pcm_bytes = first.len() - wav_open(model.sample_rate()).len()
            + stream.map(|chunk| chunk.expect("audio").len()).sum::<usize>();
        let samples = pcm_bytes / std::mem::size_of::<i16>();
        let removed = (source.len() as f64 - samples as f64) / rate;
        eprintln!("{text:?}: {:.3}s → {:.3}s, removed {removed:.3}s, first chunk {first_ms:.1}ms",
            source.len() as f64 / rate, samples as f64 / rate);
        assert!(removed >= 0.45, "Zoey's quiet tail still plays");
        let analysis_window = model.sample_rate() as usize / 100;
        let last_loud = source.chunks(analysis_window).rposition(|window| {
            window.iter().map(|x| x * x).sum::<f32>() / window.len() as f32 > 0.000_1
        }).expect("speech");
        assert!(samples >= (last_loud + 1) * analysis_window,
            "keep the last audible part of the sentence");
    }

    #[test]
    #[cfg_attr(debug_assertions, ignore = "run the real model with cargo test --release")]
    fn zoey_drops_the_quiet_tail_of_a_short_sentence() {
        check_zoey_tail("Yes, I can.");
    }

    #[test]
    #[cfg_attr(debug_assertions, ignore = "run the real model with cargo test --release")]
    fn zoey_keeps_the_end_of_speech_but_drops_the_tail_after_it() {
        check_zoey_tail("Sure, I can open that for you right now, and then we can look at the code.");
    }

    #[test]
    #[cfg_attr(debug_assertions, ignore = "run the real model with cargo test --release")]
    fn zoey_drops_the_quiet_tail_of_the_first_comma_piece() {
        check_zoey_tail("Sure,");
    }

    /// The real model, when it is there: a sentence in well under its own length, in the voice of Zoey.
    #[test]
    #[cfg_attr(debug_assertions, ignore = "a time limit: cargo test --release")]
    fn the_model_speaks_english_fast() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../voice/models/phonon-31m-en");
        if !dir.exists() {
            return;
        }
        let p = PhononSynth::new(dir, "Zoey");
        let _alone = alone();
        let _ = p.model().expect("model");
        let t = Instant::now();
        let (s, rate) = p.samples("Sure, I can open that for you right now.").expect("speech");
        let secs = s.len() as f64 / f64::from(rate);
        eprintln!("{secs:.2}s of speech in {:?}", t.elapsed());
        assert_eq!(rate, 24_000);
        assert!(secs > 1.5 && t.elapsed().as_secs_f64() < secs, "{secs}s in {:?}", t.elapsed());
    }

    /// The first sound of a sentence comes long before the end of its synthesis.
    #[test]
    fn the_first_chunk_comes_before_the_sentence_is_done() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../voice/models/phonon-31m-en");
        if !dir.exists() {
            return;
        }
        let p = Arc::new(PhononSynth::new(dir, "Zoey"));
        let _alone = alone();
        let _ = p.model().expect("model");
        let t = Instant::now();
        let rx = p.speak(Request { text: "Sure, I can open that for you right now, and then we can look at the code.".into(), voice: String::new(), rate_percent: 0 });
        let mut at = Vec::new();
        for chunk in rx {
            let chunk = chunk.expect("chunk");
            assert_eq!(chunk.starts_with(b"RIFF"), at.is_empty(), "one header, on the first chunk only");
            at.push(t.elapsed().as_secs_f64());
        }
        eprintln!("chunks at {at:?}");
        assert!(at.len() > 1, "one chunk only: {at:?}");
        assert!(at[0] < at[at.len() - 1] / 2.0, "the first chunk was late: {at:?}");
    }

    /// The player reads the chunks of a sentence as one stream: all of it must decode, not the first chunk only
    /// (2026-11-19: every chunk was a WAV of its own, the player stopped after the first 80 ms and Zoey was silent).
    #[test]
    fn the_whole_sentence_decodes_in_the_player() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../voice/models/phonon-31m-en");
        if !dir.exists() {
            return;
        }
        let p = Arc::new(PhononSynth::new(dir, "Zoey"));
        let _alone = alone();
        let text = "Sure, I can open that for you right now, and then we can look at the code.";
        let (expected, rate) = p.samples(text).expect("speech");
        let expected = expected.len() as f64 / f64::from(rate);
        let rx = p.speak(Request { text: text.into(), voice: String::new(), rate_percent: 0 });
        let bytes: Vec<u8> = rx.into_iter().flat_map(|c| c.expect("chunk")).collect();
        let mut got = 0usize;
        let mut got_rate = 0;
        crate::player::decode_mp3_rated(std::io::Cursor::new(bytes), |x, r| {
            got += x.len();
            got_rate = r;
            true
        })
        .expect("decodes");
        let secs = got as f64 / f64::from(got_rate);
        assert!(secs > 0.7 * expected, "decoded {secs:.2}s of about {expected:.2}s");
    }
}
