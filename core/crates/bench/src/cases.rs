//! The cases the speed gate times, each one piece of the hot path on fixed input, so that two versions see the same
//! work. A light case loads nothing big and may run beside a working Daimo; a heavy one loads a recogniser and may
//! not (a test once held its model for 30 minutes and Daimo froze).

use std::path::{Path, PathBuf};
use std::time::Instant;

/// One piece of work, run again and again.
pub trait Case {
    fn run(&mut self) -> Result<(), String>;
}

/// The cases that load no model of recognition.
pub const LIGHT: [&str; 5] = ["reply", "endpointer", "bus", "vad", "tts"];
/// The cases that load one: not while Daimo runs.
pub const HEAVY: [&str; 2] = ["parakeet", "pipeline"];

/// The case of this name over the files of `voice` (voice/config.json, the takes of voice/bench/takes, the models).
pub fn make(name: &str, voice: &Path) -> Result<Box<dyn Case>, String> {
    Ok(match name {
        "reply" => Box::new(ReplyCase(REPLY)),
        "endpointer" => Box::new(EndpointerCase(turn_wait(voice)?)),
        "bus" => Box::new(BusCase::new()?),
        "vad" => Box::new(VadCase::new(voice)?),
        "parakeet" => Box::new(ParakeetCase::new(voice)?),
        "tts" => Box::new(TtsCase::new(voice)?),
        "pipeline" => Box::new(PipelineCase::new(voice)?),
        other => return Err(format!("no case named \"{other}\": light {LIGHT:?}, heavy {HEAVY:?}")),
    })
}

/// An answer of the model with speech, a pause and two markers, fed as the stream gives it: a few letters at a time.
const REPLY: &str = "Смотри, [[goto: obsidian | C:/Notes | RoPE.md:12]] здесь поворот применяется к запросам и ключам, \
    до скалярного произведения. Угол растёт с позицией, поэтому разность позиций входит в результат только через \
    разность углов. [[remember 4s: угол растёт с позицией]] Это и есть относительность: сдвиг обеих позиций на одно и \
    то же число не меняет произведение. Дальше посмотрим, как это выглядит в коде, и проверим на маленьком примере.";
/// Letters per delta of the stream (the provider's chunks are of this order).
const DELTA_CHARS: usize = 7;

struct ReplyCase(&'static str);

impl Case for ReplyCase {
    fn run(&mut self) -> Result<(), String> {
        let mut r = speech::Reply::new();
        let chars: Vec<char> = self.0.chars().collect();
        let mut out = 0;
        for piece in chars.chunks(DELTA_CHARS) {
            out += r.feed(&piece.iter().collect::<String>(), false).len();
        }
        out += r.finish().len();
        std::hint::black_box(out);
        Ok(())
    }
}

/// The end of a phrase as the listener sees it: a second of voice, then silence, tick by tick, the recogniser and
/// the end-of-turn net answering at once.
struct EndpointerCase(f64);

/// Ticks of the listener in a second (config.json loop_tick_ms is of this order) and the length of the phrase.
const TICKS_PER_S: usize = 50;
const VOICE_S: f64 = 1.0;
const SILENCE_S: f64 = 1.0;

impl Case for EndpointerCase {
    fn run(&mut self) -> Result<(), String> {
        let mut ep = turn::Endpointer::new(turn::Pauses { wait: self.0 });
        let (dt, total) = (1.0 / TICKS_PER_S as f64, ((VOICE_S + SILENCE_S) * TICKS_PER_S as f64) as usize);
        let mut sent = false;
        for i in 0..total {
            let now = i as f64 * dt;
            let mut events = ep.tick(now, now < VOICE_S);
            while let Some(e) = events.pop() {
                match e {
                    turn::Event::Transcribe { id, .. } => events.extend(ep.transcribed(now, id, "открой заметку".into())),
                    turn::Event::Judge { id, .. } => events.extend(ep.judged(now, id, true)),
                    turn::Event::Send { .. } => sent = true,
                    _ => {}
                }
            }
        }
        sent.then_some(()).ok_or_else(|| "the phrase never ended".into())
    }
}

fn standard(voice: &Path) -> Result<serde_json::Value, String> {
    let p = voice.join("config.json");
    serde_json::from_str(&std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))?).map_err(|e| format!("{}: {e}", p.display()))
}

fn turn_wait(voice: &Path) -> Result<f64, String> {
    standard(voice)?["turn_wait_ms"].as_f64().map(|ms| ms / 1000.0).ok_or_else(|| "voice/config.json has no turn_wait_ms".into())
}

/// The first piece Daimo would speak of the answer.
fn first_piece(answer: &str) -> Result<String, String> {
    let mut r = speech::Reply::new();
    let mut out = Vec::new();
    for piece in answer.chars().collect::<Vec<char>>().chunks(DELTA_CHARS) {
        out.extend(r.feed(&piece.iter().collect::<String>(), false));
        if let Some(text) = out.iter().find_map(|o| match o {
            speech::Out::Say { text, .. } if !text.trim().is_empty() => Some(text.clone()),
            _ => None,
        }) {
            return Ok(text);
        }
    }
    out.extend(r.finish());
    out.into_iter()
        .find_map(|o| match o {
            speech::Out::Say { text, .. } if !text.trim().is_empty() => Some(text),
            _ => None,
        })
        .ok_or_else(|| "the answer has nothing to speak".into())
}

/// The local voice of the standard config (Silero v5, the voice `tts`) over the first piece of the answer.
struct TtsCase {
    tts: silero_v5_candle::Silero,
    voice: String,
    piece: String,
}

impl TtsCase {
    fn new(voice: &Path) -> Result<Self, String> {
        let chosen = standard(voice)?["tts"].as_str().ok_or("voice/config.json has no tts")?.to_string();
        // the same name Daimo gives the model for the voice of the config
        let name = voice::local::speaker_of(&chosen).to_string();
        let tts = silero_v5_candle::Silero::load(&voice.join("models/silero-v5-ru")).map_err(|e| e.to_string())?;
        Ok(TtsCase { tts, voice: name, piece: first_piece(REPLY)? })
    }

    fn speak(&self, text: &str) -> Result<usize, String> {
        Ok(self.tts.synthesize(text, &self.voice).map_err(|e| e.to_string())?.len())
    }
}

impl Case for TtsCase {
    fn run(&mut self) -> Result<(), String> {
        std::hint::black_box(self.speak(&self.piece)?);
        Ok(())
    }
}

/// The whole path in one process, as one phrase goes through Daimo: the voice detector window by window over a take
/// and a second of silence after it, the end of the phrase, Parakeet on the phrase, the answer streamed and cut,
/// and the local voice's first piece. The model is the fixed answer: its time is the provider's, not Daimo's.
struct PipelineCase {
    vad: VadCase,
    stt: ParakeetCase,
    tts: TtsCase,
    wait: f64,
    threshold: f32,
    audio: Vec<f32>,
}

impl PipelineCase {
    fn new(voice: &Path) -> Result<Self, String> {
        let threshold = standard(voice)?["vad_threshold"].as_f64().ok_or("voice/config.json has no vad_threshold")? as f32;
        let mut audio = first_take(voice)?;
        audio.extend(std::iter::repeat_n(0.0, (SILENCE_S * RATE as f64) as usize));
        Ok(PipelineCase { vad: VadCase::new(voice)?, stt: ParakeetCase::new(voice)?, tts: TtsCase::new(voice)?, wait: turn_wait(voice)?, threshold, audio })
    }
}

impl Case for PipelineCase {
    fn run(&mut self) -> Result<(), String> {
        self.vad.vad.reset();
        let probs = self.vad.vad.probs(&self.audio).map_err(|e| e.to_string())?;
        let window_s = audio::spans::WINDOW as f64 / RATE as f64;
        let mut ep = turn::Endpointer::new(turn::Pauses { wait: self.wait });
        let at = |s: f64| ((s * RATE as f64) as usize).min(self.audio.len());
        for (i, p) in probs.iter().enumerate() {
            let now = (i + 1) as f64 * window_s;
            let mut events = ep.tick(now, *p >= self.threshold);
            while let Some(e) = events.pop() {
                match e {
                    turn::Event::Transcribe { id, from, to } => {
                        let text = self.stt.model.recognize(&self.audio[at(from)..at(to)])?;
                        events.extend(ep.transcribed(now, id, text));
                    }
                    turn::Event::Judge { id, .. } => events.extend(ep.judged(now, id, true)),
                    turn::Event::Send { .. } => {
                        let piece = first_piece(REPLY)?;
                        std::hint::black_box(self.tts.speak(&piece)?);
                        return Ok(());
                    }
                    _ => {}
                }
            }
        }
        Err("the phrase of the take never ended".into())
    }
}

/// The journal's path: records of a turn pushed from one thread and drained, as the consumer does.
struct BusCase {
    bus: std::sync::Arc<bus::Bus>,
}

/// Records of one run: about one turn of the listener, the recogniser and the model.
const BUS_RECORDS: usize = 256;

impl BusCase {
    fn new() -> Result<Self, String> {
        let cfg = bus::MetricsCfg::parse(&serde_json::json!({"on": true, "core": "any", "queue": BUS_RECORDS, "flush_ms": 1, "window": 1,
            "groups": {"turn": true, "hearing": true, "sound": true, "memory": true, "handoff": true, "voice_likeness": true}}))?;
        Ok(BusCase { bus: bus::Bus::new(&cfg) })
    }
}

impl Case for BusCase {
    fn run(&mut self) -> Result<(), String> {
        for i in 0..BUS_RECORDS {
            self.bus.emit(bus::Group::Hearing, "stt", i as f64, serde_json::json!({"compute_ms": i, "dur": 1.5}));
        }
        let n = self.bus.drain().len();
        (n == BUS_RECORDS).then_some(()).ok_or_else(|| format!("{n} of {BUS_RECORDS} records came out"))
    }
}

/// The voice detector over the first second of a take, window by window.
struct VadCase {
    vad: audio::vad::Silero,
    second: Vec<f32>,
}

const RATE: usize = 16_000;

impl VadCase {
    fn new(voice: &Path) -> Result<Self, String> {
        let model = [voice.join("models/silero_vad_v6.onnx"), voice.join(".venv/Lib/site-packages/faster_whisper/assets/silero_vad_v6.onnx")]
            .into_iter()
            .find(|p| p.is_file())
            .ok_or("no silero_vad_v6.onnx in voice/models or the venv")?;
        let vad = audio::vad::Silero::new(&model).map_err(|e| e.to_string())?;
        let take = first_take(voice)?;
        Ok(VadCase { vad, second: take.into_iter().take(RATE).collect() })
    }
}

impl Case for VadCase {
    fn run(&mut self) -> Result<(), String> {
        self.vad.reset();
        let p = self.vad.probs(&self.second).map_err(|e| e.to_string())?;
        std::hint::black_box(p);
        Ok(())
    }
}

/// Parakeet on the whole first take, as Daimo recognises a phrase.
struct ParakeetCase {
    model: asr::Parakeet,
    take: Vec<f32>,
}

impl ParakeetCase {
    fn new(voice: &Path) -> Result<Self, String> {
        let (model, libs) = asr::default_paths(voice);
        let cache = std::env::temp_dir().join("daimo-bench-parakeet-cache");
        // the plan of app::cpu::resolve with no topology known: every core, one thread less than the processors
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get() as u32).saturating_sub(1).max(1);
        let model = asr::Parakeet::load(&model, &libs, &cache, asr::Cores::Any, threads)?;
        Ok(ParakeetCase { model, take: first_take(voice)? })
    }
}

impl Case for ParakeetCase {
    fn run(&mut self) -> Result<(), String> {
        std::hint::black_box(self.model.recognize(&self.take)?);
        Ok(())
    }
}

/// Seconds of one run, `repeats` samples after `warmup` runs not timed; a sample runs the case as many times as it
/// takes to last `min_sample_s` and is divided by them.
pub fn measure(case: &mut dyn Case, warmup: usize, repeats: usize, min_sample_s: f64) -> Result<Vec<f64>, String> {
    for _ in 0..warmup {
        case.run()?;
    }
    // the batch doubles until it lasts a sample: a run of nanoseconds is below the grain of the clock alone
    let mut n = 1;
    loop {
        let t = Instant::now();
        for _ in 0..n {
            case.run()?;
        }
        if t.elapsed().as_secs_f64() >= min_sample_s {
            break;
        }
        n *= 2;
    }
    (0..repeats)
        .map(|_| {
            let t = Instant::now();
            for _ in 0..n {
                case.run()?;
            }
            Ok(t.elapsed().as_secs_f64() / n as f64)
        })
        .collect()
}

/// The first take of the bench, as 16 kHz samples.
fn first_take(voice: &Path) -> Result<Vec<f32>, String> {
    let wav: PathBuf = voice.join("bench/takes/01.wav");
    let (samples, rate) = crate::read_wav(&wav)?;
    if rate != 16_000 {
        return Err(format!("{}: {rate} Hz, the bench takes are 16 kHz", wav.display()));
    }
    Ok(samples)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn voice() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../voice")
    }

    #[test]
    fn every_light_case_runs() {
        for name in LIGHT {
            let mut c = make(name, &voice()).unwrap_or_else(|e| panic!("{name}: {e}"));
            c.run().unwrap_or_else(|e| panic!("{name}: {e}"));
        }
    }

    /// The whole path in one process: a take, the voice detector, the end of the phrase, Parakeet, the answer cut
    /// into pieces and the local voice's first piece.
    #[test]
    #[ignore = "loads Parakeet: run with Daimo closed (cargo test -p bench -- --ignored)"]
    fn the_pipeline_runs_from_a_take_to_the_first_sound() {
        let mut c = make("pipeline", &voice()).unwrap();
        c.run().unwrap();
    }

    #[test]
    fn an_unknown_case_is_an_error_that_names_it() {
        assert!(make("warp drive", &voice()).err().unwrap().contains("warp drive"));
    }

    #[test]
    fn a_measure_has_one_positive_time_per_repeat() {
        struct Spin(u64);
        impl Case for Spin {
            fn run(&mut self) -> Result<(), String> {
                self.0 = (0..10_000u64).fold(self.0, |a, x| a.wrapping_mul(31).wrapping_add(x));
                std::hint::black_box(self.0);
                Ok(())
            }
        }
        let t = measure(&mut Spin(1), 2, 5, 1e-9).unwrap();
        assert_eq!(t.len(), 5);
        assert!(t.iter().all(|s| *s > 0.0));
    }

    #[test]
    fn a_failing_run_stops_the_measure() {
        struct Broken;
        impl Case for Broken {
            fn run(&mut self) -> Result<(), String> {
                Err("no model".into())
            }
        }
        assert_eq!(measure(&mut Broken, 0, 3, 1e-9), Err("no model".into()));
    }

    #[test]
    fn a_fast_case_is_run_many_times_per_sample_and_timed_per_run() {
        struct Count(usize);
        impl Case for Count {
            fn run(&mut self) -> Result<(), String> {
                self.0 += 1;
                std::hint::black_box(&self.0);
                Ok(())
            }
        }
        let mut c = Count(0);
        let t = measure(&mut c, 0, 3, 0.002).unwrap();
        assert_eq!(t.len(), 3);
        assert!(c.0 > 300, "a run of nanoseconds is batched to 2 ms: {} runs", c.0);
        assert!(t.iter().all(|s| *s < 0.001), "each value is one run's time, not the batch's: {t:?}");
    }
}
