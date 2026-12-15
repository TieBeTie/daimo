//! Recognition inside the core, as voice/stt_cpu.py did it in Python: Parakeet on a thread of its own, the phrase
//! cut at its inner pauses of 1.2 s and more, with overlapping windows for continuous speech. Finished pieces are
//! recognised once while the tail grows, and my terms are written back in their own spelling ("Рмс Норм" -> RMSNorm).
//!
//! Pieces in a voice that is not mine (someone talking to me, a video) are left out before recognition, by the
//! print of the voice (asr::speaker); the menu turns this on and off.
//!
//! The cores follow Live: while it runs, the slow ones, so that the fast ones stay with it ("cpu_stt_cores_live"),
//! otherwise the fast ones ("cpu_stt_cores"). Whether Live runs is asked of the table of sockets, not of nvidia-smi.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use asr::speaker::{similarity, VoicePrint};
use asr::whisper::{Whisper, WhisperCfg};
use asr::{Cores, Parakeet};
use audio::spans::{speech_spans, Span, VadOptions};
use audio::vad::Silero;
use regex::Regex;

use crate::listen::{my_print, Nets, Recognise, VoiceSetup};
use crate::log::say_log;

mod chunks;
mod load;
mod watch;

pub struct HearingCfg {
    pub model: PathBuf,
    pub openvino: PathBuf,
    pub cache: PathBuf,
    pub vad_model: PathBuf,
    /// Some: Whisper is set up; the phrases go to it while the chosen model (nets.ear) is a Whisper one
    pub whisper: Option<WhisperCfg>,
    pub cores: Cores,
    pub cores_live: Cores,
    pub threads: u32,
    pub cut_ms: f64,
    /// stt_reload_late_s: a phrase that waited longer for the model loaded again is late
    pub reload_late_s: f64,
    /// stt_resident: the model stays in memory while F9 is on, whatever the scheduler would do (preload.rs)
    pub resident: bool,
    /// "stt_replace": a regular expression (whole word, any case) -> the term
    pub replace: Vec<(Regex, String)>,
    pub live_port: u16,
    /// pieces in another voice than mine are left out while nets.speaker is on; None: every voice is mine
    pub voice: Option<VoiceSetup>,
    pub nets: Arc<Nets>,
    /// one recognition longer than this is stuck: the watchdog reports it, gives it up and restarts a server that
    /// does not answer (config.json stt_stuck_s)
    pub stuck_s: f64,
    /// the processes that own the card when they run (config.json gpu_owners)
    pub gpu_owners: Vec<String>,
    /// the build has CUDA and its libraries load: Parakeet may run on candle on the card
    pub card_possible: bool,
    /// what the scheduler and the blocks of Parakeet tell each other of the card
    pub card_share: Arc<crate::gpu::CardShare>,
    /// the share of the card's memory kept free (preload.reserve_fraction.card)
    pub card_reserve: f64,
    /// the language of the person (config.json locale), for a server that is asked in it
    pub language: String,
    /// Daimo's scheduler of its models (preload.rs): the recogniser is its unit parakeet (a server of the person's
    /// own too) or whisper
    pub preload: Arc<crate::preload::Preload>,
}

/// What recognition and its watchdog share: the call in flight, the card, the server's process and port.
#[derive(Default)]
struct Shared {
    /// the blocks of Parakeet's encoder in the scheduler, and a way to tell it of them; None: no such units
    blocks: Mutex<Option<(offload::run::Notifier, Arc<[usize]>)>>,
    slot: watch::Slot,
    card: Mutex<Option<crate::gpu::Card>>,
    server: Mutex<Option<(u32, u16)>>,
}

impl Shared {
    /// Parakeet on candle has loaded or left: the scheduler loads its blocks (those the card has room for) or lets
    /// them go, as the memory of a block goes with the engine.
    fn tell_blocks(&self, loaded: bool) {
        if let Some((scheduler, units)) = self.blocks.lock().unwrap().as_mut() {
            for &unit in units.iter() {
                scheduler.notify(if loaded { offload::run::Event::On { unit } } else { offload::run::Event::Off { unit } });
            }
        }
    }

    fn look(&self, own: &[u32]) -> Option<crate::gpu::Look> {
        let mut card = self.card.lock().unwrap();
        if card.is_none() {
            *card = crate::gpu::Card::open();
        }
        card.as_ref().map(|c| c.look(own))
    }
}

/// The engine of the moment: one of the two, loaded and unloaded with the microphone.
enum Engine {
    Parakeet(Parakeet),
    /// the same Parakeet on candle, on the card (asr::CandleParakeet): 0.07 s a phrase against OpenVINO's 0.44
    Candle(asr::CandleParakeet),
    Whisper(Whisper),
    /// a server of the person's own (config.json models.ear, engine wyoming), asked in their language
    Wyoming(wyoming::Server, String),
}

impl Engine {
    /// One call. A warming server may take the time of a start (whisper_load_timeout_s) instead of a call's.
    fn recognize(&mut self, audio: &[f32], warming: bool) -> Result<String, String> {
        match self {
            Engine::Parakeet(m) => m.recognize(audio),
            Engine::Candle(m) => m.recognize(audio),
            Engine::Wyoming(server, language) => {
                wyoming::transcribe(server, &wyoming::Audio { rate: audio::mic::RATE, samples: audio.to_vec() }, Some(language))
            }
            Engine::Whisper(m) => {
                let timeout = warming.then_some(m.load_timeout);
                m.recognize_within(audio, timeout)
            }
        }
    }

    /// The warm-up after a start, `secs` of silence; None for an engine that has none (Parakeet compiles at its load).
    fn warm_up(&mut self, secs: f64) -> Option<Result<(), String>> {
        match self {
            Engine::Parakeet(_) | Engine::Candle(_) | Engine::Wyoming(..) => None,
            Engine::Whisper(m) => Some(m.warm_up(secs)),
        }
    }

    fn name(&self) -> &'static str {
        match self {
            Engine::Parakeet(_) | Engine::Candle(_) => "parakeet",
            Engine::Whisper(_) => "whisper",
            Engine::Wyoming(..) => "wyoming",
        }
    }

    fn pid(&self) -> Option<u32> {
        match self {
            Engine::Whisper(m) => Some(m.pid()),
            Engine::Parakeet(_) | Engine::Candle(_) | Engine::Wyoming(..) => None,
        }
    }
}

enum Job {
    /// F9 on: phrases are heard, the print of my voice loads
    Arm,
    /// F9 off
    Unload,
    Text,
}

/// The engine in memory, loaded by the scheduler's owner of its unit (preload.rs) or again by a phrase after it broke.
struct Loaded {
    engine: Engine,
    unit: usize,
    /// where it runs: the card by its name, or "CPU"
    device: String,
    gpu: bool,
}

/// The recogniser's engine, shared by the hearing thread and the scheduler's loader threads; the count of its loads
/// tells the hearing thread when its pieces were heard by another engine.
#[derive(Default)]
struct Ear {
    loaded: Mutex<Option<Loaded>>,
    loads: std::sync::atomic::AtomicU64,
}

struct PendingText {
    id: u64,
    audio: Vec<f32>,
    done: mpsc::Sender<(u64, String)>,
}

fn queue_text(jobs: &mpsc::Sender<Job>, pending: &Mutex<Option<PendingText>>, id: u64, audio: Vec<f32>, done: mpsc::Sender<(u64, String)>) {
    let mut slot = pending.lock().unwrap();
    let previous = slot.replace(PendingText { id, audio, done });
    if let Some(old) = previous {
        let _ = old.done.send((old.id, String::new()));
    } else if jobs.send(Job::Text).is_err() {
        if let Some(item) = slot.take() { let _ = item.done.send((item.id, String::new())); }
    }
}

/// Recognition on its own thread. Load and unload with the microphone (F9), as the Python server did.
pub struct Hearing {
    jobs: Mutex<mpsc::Sender<Job>>,
    pending: Arc<Mutex<Option<PendingText>>>,
    nets: Arc<Nets>,
    cfg: Arc<HearingCfg>,
    ear: Arc<Ear>,
    /// F9's ring into the scheduler: its loads, switches and unloads
    ctl: Mutex<offload::run::Notifier>,
    /// stt_resident: the engine is kept in memory from F9 on until it goes off
    keeps: Arc<offload::keep::Keeps>,
    /// F9's uses, each a batch of its own, counted down from the top so as not to meet a phrase's id
    turns: std::sync::atomic::AtomicU64,
}

/// Compiles "stt_replace" of config.json; a pattern that does not compile is left out and said.
pub fn replacements(table: &serde_json::Map<String, serde_json::Value>) -> Vec<(Regex, String)> {
    table
        .iter()
        .filter_map(|(pattern, term)| match Regex::new(&format!(r"(?i)(?:^|\b)(?:{pattern})(?:\b|$)")) {
            Ok(r) => Some((r, term.as_str().unwrap_or_default().to_string())),
            Err(e) => {
                say_log("stt", &format!("stt_replace {pattern:?} left out: {e}"));
                None
            }
        })
        .collect()
}

/// My terms as Parakeet hears them, back in their own spelling. Keys are matched whole-word, in any case.
pub fn replace_terms(text: &str, table: &[(Regex, String)]) -> String {
    table.iter().fold(text.to_string(), |t, (r, term)| r.replace_all(&t, term.as_str()).into_owned())
}

impl Hearing {
    pub fn spawn(cfg: HearingCfg) -> Arc<Self> {
        let cfg = Arc::new(cfg);
        let (tx, rx) = mpsc::channel();
        let nets = cfg.nets.clone();
        let pending = Arc::new(Mutex::new(None));
        let worker_pending = pending.clone();
        let shared = Arc::new(Shared::default());
        let (watched, queue, stuck, owners, watch_nets) = (shared.clone(), pending.clone(), Duration::from_secs_f64(cfg.stuck_s.max(0.1)), cfg.gpu_owners.clone(), nets.clone());
        // the watchdog: a call longer than stt_stuck_s is reported with what is known, given up, and a server that does
        // not answer is stopped, so that the next phrase starts it again. A warming server (watch.rs) is only written
        // down: it answers and compiles, its phrase waits for the text.
        let cpus = std::thread::available_parallelism().map_or(1, |n| n.get());
        std::thread::Builder::new().name("hearing-watch".into()).spawn(move || loop {
            std::thread::sleep((stuck / 4).min(Duration::from_millis(500)));
            let waiting = usize::from(queue.lock().unwrap().is_some());
            let server = *watched.server.lock().unwrap();
            let Some((verdict, mut event)) = watched.slot.check(stuck, waiting, cpus, |gpu| {
                let own = [std::process::id()].into_iter().chain(server.map(|(pid, _)| pid)).collect::<Vec<_>>();
                let look = gpu.then(|| watched.look(&own)).flatten();
                let mut facts = crate::gpu::stuck_facts(server.map(|(pid, _)| pid), look.as_ref(), &owners);
                facts["server_answers"] = serde_json::json!(server.is_none_or(|(_, port)| {
                    std::net::TcpStream::connect_timeout(&std::net::SocketAddr::from(([127, 0, 0, 1], port)), Duration::from_millis(300)).is_ok()
                }));
                facts
            }) else { continue };
            if verdict == watch::Verdict::Warming {
                say_log("stt", &format!("warming, the phrase waits: {event}"));
                crate::journal::jlog("stt_warming", event);
                continue;
            }
            if let (false, Some((pid, _))) = (event["server_answers"].as_bool().unwrap_or(true), server) {
                event["restarted"] = serde_json::json!(stop_process(pid));
            }
            say_log("stt", &format!("stuck: {event}"));
            crate::journal::jlog("stt_stuck", event);
            watch_nets.stt_stuck.store(true, Ordering::SeqCst);
        }).unwrap();
        let ear = Arc::new(Ear::default());
        // the scheduler loads and unloads each unit of the recogniser on its own threads
        let port = cfg.whisper.as_ref().map(|w| w.port);
        for name in ["parakeet", "whisper"] {
            let Some(unit) = cfg.preload.unit(name) else { continue };
            let (c, e, s) = (cfg.clone(), ear.clone(), shared.clone());
            let (e2, s2) = (ear.clone(), shared.clone());
            let owner = offload::owners::Owner::new(move || load_into(&c, &s, port, &e, unit), move || unload_from(&e2, &s2, unit));
            if let Err(e) = cfg.preload.own(name, owner) {
                say_log("stt", &format!("the scheduler has no {name}: {e}"));
            }
        }
        // with Parakeet on candle each block of its encoder is a unit of its own: the scheduler holds as many as its
        // statistics and the card's room say, a phrase reads the others itself
        let block_bytes = asr::CandleParakeet::block_bytes(&cfg.model).ok().and_then(|b| b.first().copied()).unwrap_or(0);
        for i in 0..block_units(&cfg.preload).len() {
            let (e, e2) = (ear.clone(), ear.clone());
            let (share, each) = (cfg.card_share.clone(), block_bytes);
            let block = move |ear: &Ear, hold: bool| -> Result<(), String> {
                let mut loaded = ear.loaded.lock().unwrap();
                let done = match loaded.as_mut().map(|l| &mut l.engine) {
                    Some(Engine::Candle(_)) if hold && share.taken.load(Ordering::SeqCst) => Err("the card has its owner".into()),
                    Some(Engine::Candle(m)) if hold => m.hold(i),
                    Some(Engine::Candle(m)) => m.let_go(i),
                    _ if hold => Err("Parakeet is not on candle".into()),
                    _ => Ok(()),
                };
                let held = match loaded.as_ref().map(|l| &l.engine) {
                    Some(Engine::Candle(m)) => m.resident() as u64,
                    _ => 0,
                };
                share.blocks.store(held * each, Ordering::SeqCst);
                done
            };
            let leave = block.clone();
            let owner = offload::owners::Owner::new(move || block(&e, true), move || {
                if let Err(e) = leave(&e2, false) {
                    say_log("stt", &format!("block {i} of Parakeet did not leave: {e}"));
                }
            });
            if let Err(e) = cfg.preload.own(&format!("parakeet.{i}"), owner) {
                say_log("stt", &format!("the scheduler has no block {i}: {e}"));
            }
        }
        let units = block_units(&cfg.preload);
        if !units.is_empty() {
            *shared.blocks.lock().unwrap() = Some((cfg.preload.notifier(), units.into()));
        }
        let ctl = Mutex::new(cfg.preload.notifier());
        let ears = cfg.preload.notifier();
        let (worker_cfg, worker_ear) = (cfg.clone(), ear.clone());
        std::thread::Builder::new().name("hearing".into()).spawn(move || run(worker_cfg, rx, worker_pending, shared, worker_ear, ears)).unwrap();
        let keeps = cfg.preload.keeps();
        Arc::new(Self { jobs: Mutex::new(tx), pending, nets, cfg, ear, ctl, keeps, turns: u64::MAX.into() })
    }

    /// F9 on: the chosen engine loads through the scheduler (blocking: up to a few seconds, the compiled encoder of
    /// Parakeet is cached); with stt_resident it is kept until F9 goes off. F9 off while it still loads wins: the
    /// engine leaves once loaded, and nothing is kept.
    pub fn load(&self) -> Result<(), String> {
        self.jobs.lock().unwrap().send(Job::Arm).map_err(|e| e.to_string())?;
        let unit = unit_of(&self.cfg)?;
        let turn = self.turns.fetch_sub(1, Ordering::SeqCst);
        if self.cfg.resident {
            self.keeps.want(unit);
            self.keeps.hold(unit, turn)?;
        } else {
            drop(self.ctl.lock().unwrap().wait(unit, turn)?);
        }
        Ok(())
    }

    /// The menu picked the other engine: the loaded one leaves and the chosen one loads (blocking, like `load`).
    /// Parakeet to Parakeet stays; Whisper to Whisper is a change of device (card or processor) and loads again.
    pub fn switch(&self) -> Result<(), String> {
        let Some((old, name)) = self.ear.loaded.lock().unwrap().as_ref().map(|l| (l.unit, l.engine.name())) else {
            return Ok(()); // nothing loaded: the next F9 loads the chosen one
        };
        let chosen = self.nets.ear.get();
        let parakeet = self.cfg.whisper.is_none() || chosen.engine == crate::local_models::Engine::Parakeet;
        if name == "parakeet" && parakeet && chosen.server().is_none() {
            return Ok(());
        }
        self.keeps.release(old);
        self.ctl.lock().unwrap().notify(offload::run::Event::Off { unit: old });
        while self.ear.loaded.lock().unwrap().is_some() {
            std::thread::sleep(Duration::from_millis(10)); // until the scheduler has unloaded it (a phrase may hold it)
        }
        self.load()
    }

    /// Whisper is the chosen engine (and is set up), not Parakeet.
    pub fn whisper(&self) -> bool {
        self.nets.ear.whisper()
    }

    /// F9 off: the recogniser leaves the memory through the scheduler.
    pub fn unload(&self) {
        let _ = self.jobs.lock().unwrap().send(Job::Unload);
        let mut ctl = self.ctl.lock().unwrap();
        for name in ["parakeet", "whisper"] {
            if let Some(unit) = self.cfg.preload.unit(name) {
                self.keeps.release(unit);
                ctl.notify(offload::run::Event::Off { unit });
            }
        }
    }

}

impl Recognise for Hearing {
    fn ask(&self, id: u64, audio: Vec<f32>, done: mpsc::Sender<(u64, String)>) {
        queue_text(&self.jobs.lock().unwrap(), &self.pending, id, audio, done);
    }

    fn speech_started(&self) {
        crate::journal::turn_begins(); // the lines from here on are those of this phrase and its answer
        self.ctl.lock().unwrap().notify(offload::run::Event::Signal(crate::preload::Signal::SpeechStart as u32));
    }
}

fn hash(piece: &[f32]) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for x in piece {
        x.to_bits().hash(&mut h);
    }
    h.finish()
}

/// The engine of the model chosen (nets.ear): a server of the person's own, Whisper, or, when Whisper is not set up,
/// Parakeet.
fn start_engine(cfg: &HearingCfg) -> Result<(Engine, String), String> {
    let chosen = cfg.nets.ear.get();
    if let Some(server) = chosen.server() {
        let what = format!("{} over Wyoming at {}", chosen.label, server.address);
        return Ok((Engine::Wyoming(server, cfg.language.clone()), what));
    }
    match cfg.whisper.as_ref().filter(|_| cfg.nets.ear.whisper()) {
        Some(w) => {
            // the device as the menu has it now: the same model on the card or on the processor
            let mut w = w.clone();
            if cfg.nets.whisper_cpu.load(Ordering::SeqCst) {
                w.device = "cpu".into();
            } else if w.device == "cpu" {
                w.device = "auto".into();
            }
            let place = if w.device == "cpu" { "on the processor" } else { "on the card" };
            Whisper::spawn(&w).map(|m| (Engine::Whisper(m), format!("Whisper {place} ({})", w.device)))
        }
        None => {
            let scheduled = !block_units(&cfg.preload).is_empty();
            if let Some(m) = candle_on_card(&cfg.model, cfg.card_possible, &cfg.gpu_owners, cfg.card_reserve, scheduled) {
                return Ok((Engine::Candle(m), "Parakeet on candle on the card".into()));
            }
            let cores = if crate::session::live_listening(cfg.live_port) { cfg.cores_live } else { cfg.cores };
            Parakeet::load(&cfg.model, &cfg.openvino, &cfg.cache, cores, cfg.threads)
                .map(|m| (Engine::Parakeet(m), format!("Parakeet in the core ({cores:?} cores)")))
        }
    }
}

/// The units of the blocks of Parakeet's encoder, in order (config.json preload.units parakeet.0 to parakeet.23);
/// none unless the config names all of them.
fn block_units(preload: &crate::preload::Preload) -> Vec<usize> {
    let units: Vec<usize> = (0..asr::conformer::LAYERS).filter_map(|i| preload.unit(&format!("parakeet.{i}"))).collect();
    if units.len() == asr::conformer::LAYERS { units } else { vec![] }
}

/// Parakeet's safetensors (asr's onnx-weights, run offline) are in the model's folder.
fn candle_files(model: &std::path::Path) -> bool {
    ["encoder.safetensors", "decoder_joint.safetensors", "features.safetensors"].iter().all(|f| model.join(f).exists())
}

/// Parakeet on candle on the card, where the build has CUDA, its libraries load, its safetensors are there and the
/// card is free (no process of gpu_owners, free memory above the reserve). It recognises a second of silence before
/// it is taken, so that a card candle's kernels do not run on falls back to OpenVINO at the load, not at a phrase.
/// On the processor OpenVINO stays: there candle is slower on long phrases (1.21 s against 0.86).
/// `scheduled`: the config gives its blocks units (block_units), which load them; else all stay loaded.
fn candle_on_card(model: &std::path::Path, possible: bool, owners: &[String], reserve: f64, scheduled: bool) -> Option<asr::CandleParakeet> {
    if !possible || !candle_files(model) {
        return None;
    }
    let free = crate::gpu::Card::open().is_some_and(|c| crate::gpu::card_free(&c.look(&[std::process::id()]), owners, reserve));
    if !free {
        return None;
    }
    let tried = asr::candle_device(true).and_then(|dev| {
        let mut m = asr::CandleParakeet::load(model, &dev)?;
        if scheduled {
            m.keep(0)?;
        }
        m.recognize(&[0.0; audio::mic::RATE as usize])?;
        Ok(m)
    });
    tried.map_err(|e| say_log("stt", &format!("candle on the card did not start, OpenVINO instead: {e}"))).ok()
}

/// Stops a server that does not answer: the call waiting on it fails at once and the next phrase starts it again.
fn stop_process(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};
    // SAFETY: a handle that is closed again
    unsafe {
        let h = OpenProcess(PROCESS_TERMINATE, 0, pid);
        if h.is_null() {
            return false;
        }
        let done = TerminateProcess(h, 1) != 0;
        CloseHandle(h);
        done
    }
}

/// The scheduler's unit of the engine chosen: whisper for Whisper, parakeet for Parakeet and a server of the person's
/// own.
fn unit_of(cfg: &HearingCfg) -> Result<usize, String> {
    let whisper = cfg.whisper.is_some() && cfg.nets.ear.whisper() && cfg.nets.ear.get().server().is_none();
    let name = if whisper { "whisper" } else { "parakeet" };
    cfg.preload.unit(name).ok_or_else(|| format!("config.json preload.units has no {name}"))
}

/// The scheduler's load of `unit`: the chosen engine starts, unless it is in memory already.
fn load_into(cfg: &HearingCfg, shared: &Shared, port: Option<u16>, ear: &Ear, unit: usize) -> Result<(), String> {
    if ear.loaded.lock().unwrap().as_ref().is_some_and(|l| l.unit == unit) {
        return Ok(());
    }
    if unit_of(cfg)? != unit {
        return Err("not the engine chosen in the menu".into());
    }
    let (engine, device, gpu) = load_engine(cfg, shared, port)?;
    ear.loads.fetch_add(1, Ordering::SeqCst);
    let candle = matches!(engine, Engine::Candle(_));
    *ear.loaded.lock().unwrap() = Some(Loaded { engine, unit, device, gpu });
    if candle {
        shared.tell_blocks(true);
    }
    Ok(())
}

/// The scheduler's unload of `unit`.
fn unload_from(ear: &Ear, shared: &Shared, unit: usize) {
    let mut loaded = ear.loaded.lock().unwrap();
    if loaded.as_ref().is_some_and(|l| l.unit == unit) {
        let l = loaded.take().unwrap();
        if matches!(l.engine, Engine::Candle(_)) {
            shared.tell_blocks(false);
        }
        *shared.server.lock().unwrap() = None;
        say_log("stt", &format!("{} unloaded", l.engine.name()));
        crate::journal::jlog("stt_unload", serde_json::json!({"engine": l.engine.name()}));
    }
}

/// Starts the engine of the menu and warms Whisper on the card before the first phrase. stt_device and stt_load go
/// to the journal.
fn load_engine(cfg: &HearingCfg, shared: &Shared, port: Option<u16>) -> Result<(Engine, String, bool), String> {
    let whisper = cfg.whisper.as_ref().filter(|_| cfg.nets.ear.whisper());
    let (cache, warmup_s) = (whisper.and_then(|w| w.cuda_cache.clone()), whisper.map_or(0.0, |w| w.warmup_s));
    let warm = |(m, what): &mut (Engine, String)| if what.contains("processor") { None } else { m.warm_up(warmup_s) };
    let ((m, what), facts) = load::measured(|| start_engine(cfg), warm, cache.as_deref())?;
    let (device, gpu) = started(&m, &what, shared, port);
    let fields = facts.fields();
    say_log("stt", &format!("{what}, loaded in {:.1}s: {fields}", facts.cost_s()));
    crate::journal::jlog("stt_load", fields);
    Ok((m, device, gpu))
}

/// The engine has started: the device it runs on and why, with what was done to put speech first, to the journal.
fn started(m: &Engine, what: &str, shared: &Shared, port: Option<u16>) -> (String, bool) {
    let gpu = (matches!(m, Engine::Whisper(_)) && !what.contains("processor")) || matches!(m, Engine::Candle(_));
    let device = match m {
        Engine::Wyoming(server, _) => server.address.clone(),
        _ if gpu => shared.look(&[]).map_or("GPU".into(), |l| l.name),
        _ => "CPU".into(),
    };
    *shared.server.lock().unwrap() = m.pid().zip(port);
    if gpu {
        shared.slot.started(); // warming until its first call in time (watch.rs)
    }
    let mut fields = serde_json::json!({"engine": m.name(), "device": device, "gpu": gpu, "why": what});
    if let Engine::Whisper(w) = m {
        fields["process_priority_set"] = serde_json::json!(w.raised.process.is_ok());
        fields["gpu_priority_set"] = serde_json::json!(w.raised.gpu.is_ok());
        let notes: Vec<String> = [&w.raised.process, &w.raised.gpu].iter().filter_map(|r| r.as_ref().err().cloned()).collect();
        if !notes.is_empty() {
            say_log("stt", &format!("speech first: {}", notes.join("; ")));
            fields["priority_note"] = serde_json::json!(notes.join("; "));
        }
    }
    crate::journal::jlog("stt_device", fields);
    (device, gpu)
}

fn run(cfg: Arc<HearingCfg>, jobs: mpsc::Receiver<Job>, pending: Arc<Mutex<Option<PendingText>>>, shared: Arc<Shared>, ear: Arc<Ear>, mut ears: offload::run::Notifier) {
    let port = cfg.whisper.as_ref().map(|w| w.port);
    let blocks: Arc<[usize]> = block_units(&cfg.preload).into();
    let mut vad = match Silero::new(&cfg.vad_model) {
        Ok(v) => Some(v),
        Err(e) => {
            say_log("stt", &format!("no voice detector to cut phrases: {e}"));
            None
        }
    };
    let mut pieces: HashMap<u64, String> = HashMap::new(); // the pieces of the phrase being said, by their audio
                                                           // my voice print and the model that makes prints: in memory only while the menu has it on and Parakeet is loaded
    let (mut voice, mut voice_failed): (Option<(VoicePrint, Vec<f32>)>, bool) = (None, false);
    let mut sync_voice = |voice: &mut Option<(VoicePrint, Vec<f32>)>, wanted: bool| {
        if !wanted {
            if voice.take().is_some() {
                say_log("speaker", "off, unloaded");
            }
            return;
        }
        let Some(v) = cfg.voice.as_ref().filter(|_| voice.is_none() && !voice_failed) else { return };
        match VoicePrint::load(&v.model).and_then(|mut vp| Ok((my_print(&mut vp, v)?, vp))) {
            Ok((me, vp)) => *voice = Some((vp, me)),
            Err(e) => {
                say_log("speaker", &format!("off, every voice is taken for mine: {e}"));
                voice_failed = true;
            }
        }
    };
    // armed: F9 is on, so a phrase waits for its model (the scheduler loads it if it left)
    let mut armed = false;
    // how long a phrase waited for the model loaded again
    let mut reload = offload::lateness::Lateness::new(cfg.reload_late_s);
    // the loads of the engine the pieces were heard by
    let mut heard_by = 0;
    while let Ok(job) = jobs.recv() {
        match job {
            Job::Arm => {
                armed = true;
                sync_voice(&mut voice, cfg.nets.speaker.load(Ordering::SeqCst));
            }
            Job::Unload => {
                armed = false;
                sync_voice(&mut voice, false);
                pieces.clear();
            }
            Job::Text => {
                let Some(PendingText { id, audio, done }) = pending.lock().unwrap().take() else { continue };
                let unit = match unit_of(&cfg) {
                    Ok(unit) if armed => unit,
                    _ => {
                        let _ = done.send((id, String::new()));
                        continue;
                    }
                };
                let (t, there) = (Instant::now(), ear.loaded.lock().unwrap().as_ref().is_some_and(|l| l.unit == unit));
                // the pieces of one phrase are one batch of uses
                let _guard = match ears.wait(unit, id) {
                    Ok(guard) => guard,
                    Err(e) => {
                        say_log("stt", &format!("did not load: {e}"));
                        let _ = done.send((id, String::new()));
                        continue;
                    }
                };
                if !there {
                    reload.record(t.elapsed().as_secs_f64());
                    say_log("stt", &format!("{} of {} reloads late, {:.1}s waited in all", reload.late, reload.requests, reload.wait_s_total));
                }
                // an engine that broke while held: it starts again here
                if let Err(e) = load_into(&cfg, &shared, port, &ear, unit) {
                    say_log("stt", &format!("did not load again: {e}"));
                }
                // Parakeet on candle: the phrase uses its blocks, and reads those not held itself. The scheduler learns
                // of the use and holds as many as the card has room for
                if ear.loaded.lock().unwrap().as_ref().is_some_and(|l| matches!(l.engine, Engine::Candle(_))) {
                    ears.used(&blocks, id);
                }
                let loads = ear.loads.load(Ordering::SeqCst);
                if loads != heard_by {
                    heard_by = loads;
                    pieces.clear();
                }
                let mut slot = ear.loaded.lock().unwrap();
                let Some(Loaded { engine: m, device, gpu, .. }) = slot.as_mut() else {
                    let _ = done.send((id, String::new()));
                    continue;
                };
                let (device, on_gpu) = (device.clone(), *gpu);
                let engine = m.name();
                let t0 = Instant::now();
                let cpu_ms = m.pid().and_then(|pid| crate::gpu::process_facts(pid).1);
                shared.slot.begin(id, audio.len() as f64 / 16_000.0, on_gpu, cpu_ms, done.clone());
                let mut broken = false;
                let parts = cut(vad.as_mut(), &audio, cfg.cut_ms);
                let (mut texts, mut fresh, mut fresh_secs) = (Vec::new(), 0, 0.0);
                let keys: Vec<_> = parts.iter().map(|p| hash(&audio[p.start..p.end])).collect();
                // Keep finished windows, discard old versions of the growing tail and older phrases.
                pieces.retain(|key, _| keys.contains(key));
                let check = cfg.nets.speaker.load(Ordering::SeqCst);
                sync_voice(&mut voice, check);
                for (chunk, &key) in parts.iter().zip(&keys) {
                    let part = &audio[chunk.start..chunk.end];
                    if !pieces.contains_key(&key) {
                        // a piece in another voice: someone talking to me, a video. It is not recognised at all
                        if let (true, Some((vp, me)), Some(v)) = (check, voice.as_mut(), cfg.voice.as_ref()) {
                            if part.len() as f64 >= v.min_s * 16_000.0 {
                                if let Ok(Some(p)) = vp.print(part) {
                                    let like = similarity(&p, me);
                                    #[cfg(feature = "debug")]
                                    crate::journal::jlog(
                                        "voice",
                                        serde_json::json!({"like": like, "dur": part.len() as f64 / 16_000.0}),
                                    );
                                    if like < v.min {
                                        say_log(
                                            "speaker",
                                            &format!(
                                                "not you ({like:.2} under {:.2}): a piece of {:.1}s left out",
                                                v.min,
                                                part.len() as f64 / 16_000.0
                                            ),
                                        );
                                        pieces.insert(key, String::new());
                                        texts.push((String::new(), chunk.overlap));
                                        continue;
                                    }
                                }
                            }
                        }
                        let text = m.recognize(part, shared.slot.warming()).unwrap_or_else(|e| {
                            say_log("stt", &format!("failed: {e}"));
                            broken |= m.pid().is_some_and(|pid| !crate::gpu::process_facts(pid).0);
                            String::new()
                        });
                        pieces.insert(key, text);
                        fresh += 1;
                        fresh_secs += part.len() as f64 / 16_000.0;
                    }
                    texts.push((pieces[&key].clone(), chunk.overlap));
                }
                let text = replace_terms(&chunks::stitch(&texts), &cfg.replace);
                let secs = audio.len() as f64 / 16_000.0;
                say_log(
                    "timing",
                    &format!(
                        "transcribed {secs:.1}s of audio in {:.2}s ({}, {fresh} of {} pieces new, {fresh_secs:.1}s newly decoded)",
                        t0.elapsed().as_secs_f64(),
                        engine,
                        parts.len()
                    ),
                );
                let ms = t0.elapsed().as_secs_f64() * 1000.0;
                let own = [std::process::id()].into_iter().chain(m.pid()).collect::<Vec<_>>();
                let look = on_gpu.then(|| shared.look(&own)).flatten();
                let mut fields = crate::gpu::recognition_fields(&device, ms, look.as_ref(), &cfg.gpu_owners);
                fields["text"] = serde_json::json!(text);
                fields["dur"] = serde_json::json!((secs * 10.0).round() / 10.0);
                fields["engine"] = serde_json::json!(format!("{engine}-rust"));
                crate::journal::jlog("stt", fields);
                if shared.slot.end() {
                    let _ = done.send((id, text));
                } else {
                    say_log("stt", "the watchdog gave this phrase up: its late text goes nowhere");
                }
                if broken {
                    // the server is gone (stopped by the watchdog or ended): the next phrase starts it again
                    say_log("stt", &format!("{engine} is gone, it starts again at the next phrase"));
                    *shared.server.lock().unwrap() = None;
                    slot.take();
                }
            }
        }
    }
}

/// Prefer inner pauses of `cut_ms` and more. Long spans get bounded overlapping windows so their finished prefix
/// stays cacheable even without a pause. Only the growing tail needs recognition again.
fn cut(vad: Option<&mut Silero>, audio: &[f32], cut_ms: f64) -> Vec<chunks::Chunk> {
    let whole = || chunks::bounded(&[Span { start: 0, end: audio.len() }]);
    let Some(vad) = vad else { return whole() };
    let Ok(probs) = vad.probs(audio) else { return whole() };
    let o = VadOptions { threshold: 0.5, min_speech_ms: 120.0, min_silence_ms: cut_ms, speech_pad_ms: 200.0 };
    let spans = speech_spans(&probs, audio.len(), &o);
    if spans.is_empty() {
        return whole();
    }
    chunks::bounded(&spans)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The standard config gives each of the 24 blocks of Parakeet's encoder a unit of its own on the card, in order.
    #[test]
    fn each_block_of_parakeet_is_a_unit_on_the_card() {
        let cfg = crate::config::Config::default();
        let preload = crate::preload::Preload::start(&cfg.preload, |_| 1 << 20, || 0).unwrap();
        let units = block_units(&preload);
        assert_eq!(units.len(), asr::conformer::LAYERS);
        assert_eq!(units, (0..asr::conformer::LAYERS).map(|i| preload.unit(&format!("parakeet.{i}")).unwrap()).collect::<Vec<_>>());
        assert!((0..asr::conformer::LAYERS).all(|i| cfg.preload.units[&format!("parakeet.{i}")] == crate::preload::Pool::Card));
    }

    /// Parakeet goes to candle only where its safetensors are (asr's onnx-weights, run offline): a folder of only
    /// the ONNX export stays with OpenVINO.
    #[test]
    fn parakeet_is_on_candle_only_where_its_safetensors_are() {
        let dir = std::env::temp_dir().join(format!("tutor-candle-files-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(!candle_files(&dir), "the ONNX export alone");
        for f in ["encoder.safetensors", "decoder_joint.safetensors"] {
            std::fs::write(dir.join(f), b"").unwrap();
        }
        assert!(!candle_files(&dir), "no features.safetensors");
        std::fs::write(dir.join("features.safetensors"), b"").unwrap();
        assert!(candle_files(&dir));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A model of the person's own over Wyoming recognises like the others: the phrase goes to its server, in the
    /// language of the person, and the text comes back trimmed.
    #[test]
    fn a_wyoming_server_recognises_a_phrase() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = l.local_addr().unwrap().to_string();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let (s, _) = l.accept().unwrap();
            let mut w = s.try_clone().unwrap();
            let mut r = std::io::BufReader::new(s);
            let mut language = None;
            while let Some(e) = wyoming::read(&mut r).unwrap() {
                if e.kind == "transcribe" {
                    language = e.data["language"].as_str().map(String::from);
                }
                if e.kind == "audio-stop" {
                    break;
                }
            }
            wyoming::write(&mut w, &wyoming::Event::new("transcript", serde_json::json!({"text": " добрый день "}))).unwrap();
            tx.send(language).unwrap();
        });
        let mut e = Engine::Wyoming(wyoming::Server { address, timeout: Duration::from_secs(5) }, "ru".into());
        assert_eq!(e.recognize(&[0.0; 1600], false), Ok("добрый день".into()));
        assert_eq!(rx.recv().unwrap().as_deref(), Some("ru"));
        assert_eq!((e.name(), e.pid(), e.warm_up(1.0).is_none()), ("wyoming", None, true));
    }


    /// On a build with cuda and a free card, Parakeet on candle loads, recognises a recorded phrase as the bench
    /// does, and says it is on the card.
    #[cfg(feature = "cuda")]
    #[test]
    #[ignore = "loads the 650 MB model onto the card"]
    fn parakeet_runs_on_candle_on_a_free_card() {
        let voice = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../voice").canonicalize().unwrap();
        let model = voice.join("models/parakeet-tdt-0.6b-v3-int8");
        let take = voice.join("bench/takes/01.wav");
        let bytes = std::fs::read(&take).unwrap();
        let audio: Vec<f32> = bytes[44..].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0).collect();
        let card_possible = crate::gpu::libraries_present(&crate::cuda_late_libraries());
        assert!(card_possible, "the CUDA libraries load");
        let mut m = candle_on_card(&model, card_possible, &[], 0.125, false).expect("on the card");
        let text = m.recognize(&audio).unwrap();
        eprintln!("{text}");
        assert!(!text.trim().is_empty());
    }

    #[test]
    #[ignore] // TUTOR_ASR_REPLAY=<recorded wav> cargo test -p app long_recording_replay -- --ignored --nocapture
    fn long_recording_replay() {
        let path = std::env::var_os("TUTOR_ASR_REPLAY").expect("set TUTOR_ASR_REPLAY to a 16 kHz PCM16 recording");
        let bytes = std::fs::read(path).unwrap();
        assert_eq!(&bytes[..4], b"RIFF");
        assert_eq!(&bytes[36..40], b"data");
        assert_eq!(u32::from_le_bytes(bytes[24..28].try_into().unwrap()), 16_000);
        let audio: Vec<f32> = bytes[44..].chunks_exact(2)
            .take(52 * 16_000).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0).collect();
        let voice = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../voice").canonicalize().unwrap();
        let (model, libs) = asr::default_paths(&voice);
        let mut model = Parakeet::load(&model, &libs, &std::env::temp_dir().join("tutor-asr-cache"), Cores::Fast, 4).unwrap();
        let t0 = Instant::now();
        let baseline = model.recognize(&audio).unwrap();
        eprintln!("WHOLE {:.2}s: {baseline}", t0.elapsed().as_secs_f64());
        let mut vad = Silero::new(&voice.join(".venv/Lib/site-packages/faster_whisper/assets/silero_vad_v6.onnx")).unwrap();
        let mut cache = HashMap::new();
        for seconds in [8, 16, 24, 32, 40, 48, 52] {
            let audio = &audio[..audio.len().min(seconds * 16_000)];
            let t0 = Instant::now();
            let parts = cut(Some(&mut vad), audio, 1200.0);
            let mut texts = Vec::new();
            let mut fresh_secs = 0.0;
            for part in &parts {
                assert!(part.end - part.start <= 12 * 16_000);
                let wave = &audio[part.start..part.end];
                let key = hash(wave);
                if !cache.contains_key(&key) {
                    fresh_secs += wave.len() as f64 / 16_000.0;
                    cache.insert(key, model.recognize(wave).unwrap());
                }
                texts.push((cache[&key].clone(), part.overlap));
            }
            let text = chunks::stitch(&texts);
            assert!(!text.is_empty());
            eprintln!("PREFIX {seconds}s: {:.2}s, newly decoded {fresh_secs:.1}s, {} pieces: {text}",
                t0.elapsed().as_secs_f64(), parts.len());
        }
    }

    /// A Wyoming server that answers `text` to every phrase, at its address.
    fn server(text: &'static str) -> String {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = l.local_addr().unwrap().to_string();
        std::thread::spawn(move || {
            for s in l.incoming().flatten() {
                let mut w = s.try_clone().unwrap();
                let mut r = std::io::BufReader::new(s);
                while let Ok(Some(e)) = wyoming::read(&mut r) {
                    if e.kind == "audio-stop" {
                        let _ = wyoming::write(&mut w, &wyoming::Event::new("transcript", serde_json::json!({"text": text})));
                        break;
                    }
                }
            }
        });
        address
    }

    /// The recogniser of a phrase at `address` under a scheduler with the units of the standard config.
    fn heard_by(address: String, resident: bool) -> (Arc<Hearing>, Arc<crate::preload::Preload>) {
        let cfg = crate::config::Config::default();
        let preload = Arc::new(crate::preload::Preload::start(&cfg.preload, |_| 1 << 20, || 0).unwrap());
        let model = crate::local_models::LocalModel {
            id: "own".into(),
            label: "own".into(),
            engine: crate::local_models::Engine::Wyoming,
            files: String::new(),
            cache: String::new(),
            voices: vec![],
            address,
            timeout_s: 5.0,
        };
        let h = Hearing::spawn(heard_cfg(model, resident, preload.clone()));
        (h, preload)
    }

    /// The hearing of a test with `model` chosen, with no files and no card.
    fn heard_cfg(model: crate::local_models::LocalModel, resident: bool, preload: Arc<crate::preload::Preload>) -> HearingCfg {
        let cfg = crate::config::Config::default();
        let id = model.id.clone();
        let nets = Arc::new(Nets {
            echo: false.into(),
            speaker: false.into(),
            ear: crate::local_models::Chosen::of(&crate::local_models::Models { ear: vec![model], ..Default::default() }, &id).unwrap(),
            whisper_cpu: false.into(),
            smart_turn: true.into(),
            turn_wait_ms: cfg.turn_wait_ms.into(),
            mic_device: Mutex::new(None),
            mic_changed: false.into(),
            capture: Mutex::new(None),
            stt_stuck: false.into(),
        });
        let none = PathBuf::from("no such model");
        HearingCfg {
            model: none.clone(),
            openvino: none.clone(),
            cache: none.clone(),
            vad_model: none,
            whisper: None,
            cores: Cores::Any,
            cores_live: Cores::Any,
            threads: 1,
            cut_ms: cfg.cpu_stt_cut_ms,
            reload_late_s: cfg.stt_reload_late_s,
            resident,
            replace: vec![],
            live_port: 0,
            voice: None,
            nets,
            stuck_s: 30.0,
            gpu_owners: vec![],
            card_possible: false,
            card_share: Arc::default(),
            card_reserve: 0.125,
            language: "ru".into(),
            preload,
        }
    }

    fn until(what: impl Fn() -> bool) -> bool {
        let t = Instant::now();
        while !what() && t.elapsed().as_secs() < 10 {
            std::thread::sleep(Duration::from_millis(10));
        }
        what()
    }

    /// F9 loads the recogniser through the scheduler, a phrase is heard by it, F9 off unloads it there and a phrase
    /// after it is not heard.
    #[test]
    fn the_recogniser_loads_and_leaves_through_the_scheduler() {
        let (h, preload) = heard_by(server("добрый день"), false);
        h.load().unwrap();
        assert!(preload.resident("parakeet"), "F9 on: the unit of the recogniser is in memory");
        let (done, heard) = mpsc::channel();
        h.ask(1, vec![0.0; 1600], done.clone());
        assert_eq!(heard.recv_timeout(Duration::from_secs(10)).unwrap(), (1, "добрый день".into()));
        h.unload();
        assert!(until(|| !preload.resident("parakeet")), "F9 off: out of memory");
        h.ask(2, vec![0.0; 1600], done.clone());
        assert_eq!(heard.recv_timeout(Duration::from_secs(10)).unwrap(), (2, String::new()));
        h.load().unwrap();
        assert!(preload.resident("parakeet"), "F9 on again: in memory again");
        h.ask(3, vec![0.0; 1600], done);
        assert_eq!(heard.recv_timeout(Duration::from_secs(10)).unwrap(), (3, "добрый день".into()));
    }

    /// Daimo's own path on the card: F9, then the recorded phrases through the scheduler, with room on the card for
    /// TUTOR_ROOM blocks (24 when not given). Prints the time of F9, of the first phrase, of the others, and the
    /// blocks held after each stage.
    #[cfg(feature = "cuda")]
    #[test]
    #[ignore = "loads the 650 MB model onto the card"]
    fn measure_parakeet_through_the_scheduler() {
        use std::sync::{atomic::AtomicBool, OnceLock};
        let voice = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../voice").canonicalize().unwrap();
        let model = voice.join("models/parakeet-tdt-0.6b-v3-int8");
        let cfg = crate::config::Config::default();
        let sizes = asr::CandleParakeet::block_bytes(&model).unwrap();
        let blocks = std::env::var("TUTOR_ROOM").ok().map_or(24, |r| r.parse::<u64>().unwrap());
        let room = blocks * sizes[0] + (1 << 20);
        let at: Arc<OnceLock<Arc<crate::preload::Preload>>> = Arc::default();
        let (share, video) = (Arc::new(crate::gpu::CardShare::default()), Arc::new(AtomicBool::new(false)));
        let (share2, video2) = (share.clone(), video.clone());
        let held = |p: &crate::preload::Preload| (0..24).filter(|i| p.resident(&format!("parakeet.{i}"))).count() as u64;
        let (seen, each) = (at.clone(), sizes[0]);
        let bytes = |name: &str| name.strip_prefix("parakeet.").map_or(1 << 20, |i| sizes[i.parse::<usize>().unwrap()]);
        let preload = Arc::new(
            crate::preload::Preload::start(&cfg.preload, bytes, move || {
                let mut look = crate::gpu::Look { name: "card".into(), free_mb: None, used_mb: None, util_percent: None, others: vec![] };
                if video2.load(Ordering::SeqCst) {
                    look.others.push("C:/lab/wan.exe".into());
                    return share2.room(&look, &["wan.exe".into()], 0.125, 0);
                }
                share2.room(&look, &["wan.exe".into()], 0.125, 0);
                room as isize - seen.get().map_or(0, |p| held(p) * each) as isize
            }).unwrap(),
        );
        let _ = at.set(preload.clone());
        let ear: crate::local_models::LocalModel = serde_json::from_value(serde_json::json!({"id": "parakeet", "label": "Parakeet", "engine": "parakeet", "files": "m", "cache": "c"})).unwrap();
        let h = Hearing::spawn(HearingCfg {
            model,
            card_possible: crate::gpu::libraries_present(&crate::cuda_late_libraries()),
            card_share: share,
            ..heard_cfg(ear, false, preload.clone())
        });
        let free = || crate::gpu::Card::open().unwrap().look(&[]).free_mb.unwrap();
        let before = free();
        let t = Instant::now();
        h.load().unwrap();
        eprintln!("MEASURE room {blocks}: F9 {:.2} s, blocks {}", t.elapsed().as_secs_f64(), held(&preload));
        assert_eq!(h.ear.loaded.lock().unwrap().as_ref().unwrap().device.contains("CPU"), false, "on the card");
        std::thread::sleep(Duration::from_millis(1500)); // a person speaks later than this after F9
        let in_engine = || match &h.ear.loaded.lock().unwrap().as_ref().unwrap().engine {
            Engine::Candle(m) => m.resident() as u64,
            _ => panic!("not on candle"),
        };
        eprintln!("MEASURE 1.5 s after F9 blocks {} ({} in the engine), the card {} MiB", held(&preload), in_engine(), before - free());
        assert_eq!(in_engine(), held(&preload), "the scheduler and the engine hold the same blocks");
        let (done, texts) = mpsc::channel();
        let mut times = vec![];
        for i in 1..=20u64 {
            let wav = std::fs::read(voice.join(format!("bench/takes/{i:02}.wav"))).unwrap();
            let audio: Vec<f32> = wav[44..].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0).collect();
            let t = Instant::now();
            h.ask(i, audio, done.clone());
            let (id, text) = texts.recv_timeout(Duration::from_secs(30)).expect("the phrase is heard");
            assert!(id == i && !text.is_empty(), "phrase {i}: {text:?}");
            times.push(t.elapsed().as_secs_f64());
            assert!(held(&preload) <= blocks, "{} blocks with room for {blocks}", held(&preload));
            std::thread::sleep(Duration::from_millis(300));
            if i == 1 {
                eprintln!("MEASURE first phrase {:.3} s, blocks {}", times[0], held(&preload));
            }
        }
        let rest = &times[1..];
        eprintln!("MEASURE the others {:.3} s each, longest {:.3} s, blocks {}", rest.iter().sum::<f64>() / rest.len() as f64, rest.iter().cloned().fold(0.0, f64::max), held(&preload));
        eprintln!("MEASURE the card {} MiB", before - free());
        let hear = |id: u64| {
            let wav = std::fs::read(voice.join("bench/takes/01.wav")).unwrap();
            let audio: Vec<f32> = wav[44..].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0).collect();
            let t = Instant::now();
            h.ask(id, audio, done.clone());
            assert!(!texts.recv_timeout(Duration::from_secs(30)).unwrap().1.is_empty());
            t.elapsed().as_secs_f64()
        };
        let t = Instant::now();
        video.store(true, Ordering::SeqCst);
        assert!(until(|| held(&preload) == 0), "the video runs: {} blocks stay", held(&preload));
        let left = t.elapsed().as_secs_f64();
        std::thread::sleep(Duration::from_millis(200));
        eprintln!("MEASURE the video started: no blocks after {left:.2} s, the card {} MiB, a phrase {:.3} s", before - free(), hear(101));
        std::thread::sleep(Duration::from_millis(1500));
        assert_eq!(held(&preload), 0, "no block comes back while the video runs");
        video.store(false, Ordering::SeqCst);
        hear(102);
        std::thread::sleep(Duration::from_millis(2500));
        eprintln!("MEASURE the video ended: blocks {}, a phrase {:.3} s", held(&preload), hear(103));
        h.unload();
        assert!(until(|| !preload.resident("parakeet") && held(&preload) == 0), "F9 off: {} blocks left", held(&preload));
        std::thread::sleep(Duration::from_millis(500));
        eprintln!("MEASURE F9 off: the card {} MiB", before as i64 - free() as i64);
    }

    #[test]
    fn pending_recognitions_keep_only_the_latest_audio() {
        let (jobs, worker) = mpsc::channel();
        let pending = Mutex::new(None);
        let (done, results) = mpsc::channel();
        queue_text(&jobs, &pending, 1, vec![1.0], done.clone());
        queue_text(&jobs, &pending, 2, vec![1.0, 2.0], done.clone());
        queue_text(&jobs, &pending, 3, vec![1.0, 2.0, 3.0], done);
        assert!(matches!(worker.try_recv(), Ok(Job::Text)));
        assert!(worker.try_recv().is_err(), "only one wake is queued");
        let item = pending.lock().unwrap().take().unwrap();
        assert_eq!((item.id, item.audio), (3, vec![1.0, 2.0, 3.0]), "the newest recording still contains the earlier speech");
        assert_eq!(results.try_recv().unwrap(), (1, String::new()));
        assert_eq!(results.try_recv().unwrap(), (2, String::new()));
    }

    #[test]
    fn terms_back_in_their_spelling() {
        let mut t = serde_json::Map::new();
        t.insert(r"рмс ?норм\w*".into(), "RMSNorm".into());
        t.insert(r"софт ?макс\w*".into(), "softmax".into());
        t.insert(r"(".into(), "broken".into());
        let table = replacements(&t);
        assert_eq!(table.len(), 2, "the broken pattern is left out");
        assert_eq!(
            replace_terms("Почему Рмс Норма даёт не ту форму, а софтмакс нет", &table),
            "Почему RMSNorm даёт не ту форму, а softmax нет"
        );
        assert_eq!(replace_terms("нормальный", &table), "нормальный", "whole words only");
    }
}
