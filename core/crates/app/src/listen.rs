//! Hands-free listening: a thread of its own ticks every 0.2 s, takes what the microphone recorded, runs the voice
//! detector on the new windows only, and lets the endpointer decide when my phrase is over. Recognition runs on the
//! Python server meanwhile, so a tick never waits for it.
//!
//! The clock is the audio's own: seconds of samples since the microphone opened. A tick that comes late (the
//! processor is busy with Live) loses nothing; it only sees more audio at once.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use asr::speaker::{mean_print, VoicePrint};
use audio::echo::{Dtln, EchoCanceller};
use audio::loopback::Loopback;
use audio::mic::{Mic, RATE};
use audio::spans::{speech_spans, VadOptions, WINDOW};
use audio::vad::Silero;
use turn::{is_echo, voice_level, Barge, BargeCfg, Endpointer, Event, Pauses, VoiceFloor};
use voice::speaker::Speaker;

use crate::log::say_log;

/// The windows of hearing, seconds unless named otherwise (config.json hear_*, vad_*, echo_*).
#[derive(Debug, Clone, Copy)]
pub struct Windows {
    /// the newest audio the detector's verdict "voice now" looks at
    pub tail_s: f64,
    /// ...and that the barge-in check looks at
    pub probe_s: f64,
    /// the voice must reach this close to the end of the tail to count as going on
    pub now_s: f64,
    /// less sound than this is never a voice
    pub min_s: f64,
    /// how the detector's probabilities become spans of speech
    pub vad: VadOptions,
    /// how long a phrase cut off by closing the microphone may take to be recognised before it is given up
    pub close_wait_s: f64,
    /// the tutor's own words of this long ago are compared with a phrase heard, to drop its echo ...
    pub echo_recent_s: f64,
    /// ... while it speaks and this long after it stopped
    pub echo_after_s: f64,
    /// how a phrase is judged the tutor's echo
    pub echo: turn::EchoMatch,
    /// the loudness of a phrase is that of its second-loudest piece this long
    pub voice_piece_s: f64,
    /// the silence of the room is measured over this long of it
    pub silence_s: f64,
    /// whether a voice must rise over the silence measured (else over barge_min_rms)
    pub silence_floor: bool,
    /// whether a cut-in must reach the floor of my phrases (config.json barge_voice_floor)
    pub barge_voice_floor: bool,
    /// quiet phrases in a row before I am told once to speak louder (config.json quiet_tell_after, 0 never)
    pub quiet_tell_after: usize,
}

/// What the listener hands on.
#[derive(Debug, Clone, PartialEq)]
pub enum Heard {
    /// Voice detected, before transcription is available.
    VoiceStarted,
    /// a phrase of mine is over: send it
    Phrase(String),
    /// I cut in over the tutor: drop its answer
    CutIn,
    /// no microphone could be opened: said once until one opens
    NoMic(String),
    /// my phrases keep coming under the floor of my voice: I am told once to speak louder or raise the microphone
    TooQuiet,
}

/// Phrases recognised but dropped as quieter than my voice, in a row. After `after` of them I am told once (a tester
/// spoke ten phrases under the floor and heard nothing, 2026-11-26); a phrase that goes through ends the run.
#[derive(Debug, Default)]
pub struct QuietRun {
    after: usize,
    count: usize,
    told: bool,
}

impl QuietRun {
    pub fn new(after: usize) -> Self {
        Self { after, ..Self::default() }
    }

    /// A phrase was dropped as too quiet: true once, when I am to be told now.
    pub fn quiet(&mut self) -> bool {
        if self.after == 0 || self.told {
            return false;
        }
        self.count += 1;
        self.told = self.count >= self.after;
        self.told
    }

    /// A phrase of mine went through.
    pub fn heard(&mut self) {
        self.count = 0;
    }
}

/// Whether a voice heard over the tutor is too quiet to be my cut-in: under the floor of my phrases, as a phrase that
/// quiet is not sent either. `floor` 0: my voice is not known yet, everything cuts in as before.
pub fn under_my_voice(on: bool, probe_level: f64, floor: f64) -> bool {
    on && floor > 0.0 && probe_level < floor
}

/// What the tray shows of the listener.
#[derive(Debug, Default, Clone, Copy)]
pub struct Shown {
    pub level: f32,
    pub voice_at: Option<Instant>,
    /// when the print of the voice heard last was mine (only my voice is on)
    pub me_at: Option<Instant>,
    pub barge_at: Option<Instant>,
    pub held: bool,
    /// the voice detector lets my voice through and the phrase is recorded (the green centre)
    pub vad: bool,
    /// audio is with recognition (the dark-green centre)
    pub transcribing: bool,
    /// the echo canceller: None off, Some(true) at work, Some(false) resting (headphones)
    pub echo: Option<bool>,
}

/// The networks the menu turns on and off while the tutor runs (config.json echo_cancel, speaker_check).
pub struct Nets {
    pub echo: AtomicBool,
    pub speaker: AtomicBool,
    /// the model of recognition, a row of config.json models.ear: config.json stt
    pub ear: crate::local_models::Chosen,
    /// Whisper on the processor instead of the card: config.json whisper_device "cpu", picked in the menu
    pub whisper_cpu: AtomicBool,
    /// Smart Turn decides that a phrase is finished (config.json smart_turn)
    pub smart_turn: AtomicBool,
    /// the silence after which a phrase goes anyway, ms (config.json turn_wait_ms)
    pub turn_wait_ms: AtomicI32,
    /// the microphone chosen in the menu (config.json mic_device), None: the default of Windows; a new choice sets
    /// mic_changed and the microphone is opened again between phrases
    pub mic_device: Mutex<Option<String>>,
    pub mic_changed: AtomicBool,
    /// a calibration of «Записать мой голос» waits for a repeat: the audio of the next phrase goes to this take
    pub capture: Mutex<Option<PathBuf>>,
    /// the watchdog of recognition gave a stuck phrase up: the main loop tells the person once (say.stt_stuck)
    pub stt_stuck: AtomicBool,
}

impl Nets {
    /// The pause that ends a phrase, as the settings have it now.
    fn pauses(&self) -> Pauses {
        Pauses { wait: f64::from(self.turn_wait_ms.load(Ordering::SeqCst)) / 1000.0 }
    }
}

pub struct ListenCfg {
    /// voice/models/smart-turn-v3: the end-of-turn net (turn_net.rs)
    pub turn_model: PathBuf,
    pub barge: BargeCfg,
    pub windows: Windows,
    pub barge_in: bool,
    pub floor: VoiceFloor,
    pub levels_file: PathBuf,
    pub vad_model: PathBuf,
    /// takes the speakers out of the microphone while nets.echo is on, or None (a replay)
    pub echo: Option<EchoSetup>,
    pub nets: Arc<Nets>,
    /// checks that a cut-in is my voice while nets.speaker is on (its own copy of the net: the recogniser may be busy)
    pub voice: Option<VoiceSetup>,
    /// each phrase sent is kept here as <date>/<time>.wav with its text in <time>.txt (config.json record_input)
    #[cfg(feature = "debug")]
    pub record: Option<PathBuf>,
    /// a recording played in place of the microphone (--replay)
    pub replay: Option<PathBuf>,
}

pub struct EchoSetup {
    /// libLiteRt.dll of the ai-edge-litert package, for a folder of models without the safetensors
    pub litert: PathBuf,
    /// voice/models/dtln_aec
    pub models: PathBuf,
    pub lead_ms: f64,
    pub offset_ms: f64,
}

/// Who is speaking (asr::speaker): a piece of a phrase of `min_s` and more whose print is less like mine than `min`
/// is left out (hearing.rs). My print is the mean of my recorded phrases, kept in `cache` once made.
#[derive(Clone)]
pub struct VoiceSetup {
    pub model: PathBuf,
    /// the folder `takes` is counted from (voice/)
    pub base: PathBuf,
    /// config.json speaker_takes: which recordings of mine make the print, e.g. "recordings/*/*.wav"
    pub takes: String,
    pub cache: PathBuf,
    /// the state folder: the takes of «Записать мой голос» (voice_print.rs) come before `takes` once they exist
    pub own: PathBuf,
    pub min: f32,
    pub min_s: f64,
    /// while I speak, my voice is checked every `live_every` seconds on the last `min_s` of sound, and the ring turns
    /// pink while it is mine (config.json speaker_live_ms; 0 does not check)
    pub live_every: f64,
}

/// The files `pattern` names under `base`, sorted: its parts are separated by "/", a part "*" is any folder, "*.wav"
/// any file of that ending, anything else a name.
pub fn takes_files(base: &std::path::Path, pattern: &str) -> Vec<PathBuf> {
    let mut paths = vec![base.to_path_buf()];
    let parts: Vec<&str> = pattern.split('/').filter(|p| !p.is_empty()).collect();
    for (i, part) in parts.iter().enumerate() {
        let last = i + 1 == parts.len();
        paths = paths
            .iter()
            .flat_map(|dir| match part.strip_prefix('*') {
                None => vec![dir.join(part)],
                Some(end) => std::fs::read_dir(dir)
                    .map(|r| r.flatten().map(|e| e.path()).collect::<Vec<_>>())
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|p| if last { p.is_file() } else { p.is_dir() })
                    .filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().ends_with(end)))
                    .collect(),
            })
            .filter(|p| p.exists())
            .collect();
    }
    paths.sort();
    paths
}

/// Where my print is made from: the takes of «Записать мой голос» in the state folder once there are any, else the
/// recordings of config.json speaker_takes.
pub fn print_source(v: &VoiceSetup) -> (&std::path::Path, &str) {
    if takes_files(&v.own, crate::voice_print::TAKES_PATTERN).is_empty() {
        (&v.base, &v.takes)
    } else {
        (&v.own, crate::voice_print::TAKES_PATTERN)
    }
}

/// The print kept in the cache, if it was made from these takes.
pub fn cached_print(text: &str, takes: &str) -> Option<Vec<f32>> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    if v["takes"].as_str() != Some(takes) {
        return None;
    }
    v["print"].as_array()?.iter().map(|x| x.as_f64().map(|f| f as f32)).collect()
}

/// My print from the cache, else made from the takes (16 kHz, 16 bit .wav) and kept.
pub fn my_print(vp: &mut VoicePrint, v: &VoiceSetup) -> Result<Vec<f32>, String> {
    let (base, takes) = print_source(v);
    if let Some(p) = std::fs::read_to_string(&v.cache).ok().and_then(|s| cached_print(&s, takes)) {
        return Ok(p);
    }
    let mut prints = Vec::new();
    for f in takes_files(base, takes) {
        let bytes = std::fs::read(&f).map_err(|e| e.to_string())?;
        let audio: Vec<f32> = bytes
            .get(44..)
            .unwrap_or_default()
            .chunks_exact(2)
            .map(|b| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32768.0)
            .collect();
        if let Some(p) = vp.print(&audio)? {
            prints.push(p);
        }
    }
    if prints.is_empty() {
        return Err(format!("no phrases of mine in {}", base.join(takes).display()));
    }
    let me = mean_print(&prints);
    let _ = std::fs::write(&v.cache, serde_json::json!({"takes": takes, "print": me}).to_string());
    say_log("speaker", &format!("my voice print made of {} phrases ({takes})", prints.len()));
    Ok(me)
}

/// Recognition, asked by the listener: id and audio in, (id, text) back on `done`.
pub trait Recognise: Send + Sync {
    fn ask(&self, id: u64, audio: Vec<f32>, done: mpsc::Sender<(u64, String)>);
    /// The voice detector heard speech start: a phrase to recognise is coming.
    fn speech_started(&self) {}
}

pub struct Listener {
    pub open: Arc<AtomicBool>,
    pub shown: Arc<Mutex<Shown>>,
}

impl Listener {
    pub fn spawn(
        cfg: ListenCfg,
        speaker: Speaker,
        stt: Arc<dyn Recognise>,
        out: tokio::sync::mpsc::UnboundedSender<Heard>,
        open: bool,
    ) -> Self {
        let open = Arc::new(AtomicBool::new(open));
        let shown = Arc::new(Mutex::new(Shown::default()));
        let (o, s) = (open.clone(), shown.clone());
        std::thread::Builder::new()
            .name("listen".into())
            .spawn(move || {
                if let Err(e) = run(cfg, speaker, stt, out, &o, &s) {
                    say_log("listen", &format!("stopped: {e}"));
                }
            })
            .unwrap();
        Self { open, shown }
    }
}

struct Audio {
    samples: Vec<f32>,
    base: usize,     // the number of the first kept sample, counted from the opening of the microphone
    probs: Vec<f32>, // one per window of 512 since the opening
    pending: usize,  // samples not yet in a window
}

impl Audio {
    fn new() -> Self {
        Self { samples: Vec::new(), base: 0, probs: Vec::new(), pending: 0 }
    }

    fn total(&self) -> usize {
        self.base + self.samples.len()
    }

    fn now(&self) -> f64 {
        self.total() as f64 / f64::from(RATE)
    }

    fn slice(&self, from: f64, to: f64) -> Vec<f32> {
        let a = ((from * f64::from(RATE)) as usize).max(self.base) - self.base;
        let b = ((to * f64::from(RATE)) as usize).clamp(self.base, self.total()) - self.base;
        self.samples[a.min(b)..b].to_vec()
    }

    /// Drops what lies before `from`, keeping a little.
    fn keep_from(&mut self, from: f64) {
        let first = ((from - 1.0).max(0.0) * f64::from(RATE)) as usize;
        if first > self.base + RATE as usize * 5 {
            let n = first - self.base;
            self.samples.drain(..n);
            self.base = first;
        }
    }

    /// Whether the detector hears voice at the end of the last `secs`.
    fn voiced(&self, secs: f64, w: &Windows) -> bool {
        let windows = ((secs * f64::from(RATE)) as usize / WINDOW).min(self.probs.len());
        if windows * WINDOW < (w.min_s * f64::from(RATE)) as usize {
            return false;
        }
        let probs = &self.probs[self.probs.len() - windows..];
        let len = windows * WINDOW;
        speech_spans(probs, len, &w.vad).last().is_some_and(|s| s.end + (w.now_s * f64::from(RATE)) as usize >= len)
    }
}

/// Whether my voice is checked again now: at once the first time, then once in each interval of `every` seconds.
fn voice_check_due(last: Option<f64>, now: f64, every: f64) -> bool {
    last.is_none_or(|t| now - t >= every - 1e-9)
}

/// Only my voice, the first barrier before recognition: the endpointer hears a voice only once its print was found
/// mine in this phrase. Until then nothing is recognised; when it is, the phrase begins where the voice began.
#[derive(Debug, Default)]
pub struct Gate {
    /// the print was mine in the phrase being heard
    confirmed: bool,
    /// when the voice not yet found mine began
    voice_from: Option<f64>,
}

impl Gate {
    /// The voice was found mine elsewhere (a cut-in checked by the barge-in).
    pub fn confirm(&mut self) {
        self.confirmed = true;
    }

    /// One tick: `mine` is the result of a voice check made now, if one was; `on`: the check is on and works.
    /// Returns whether the endpointer hears voice now, and where a phrase is to begin.
    pub fn step(&mut self, now: f64, voiced: bool, mine: Option<bool>, in_phrase: bool, on: bool) -> (bool, Option<f64>) {
        if !on {
            return (voiced, None);
        }
        if !in_phrase && !voiced {
            self.confirmed = false; // the phrase was sent or dropped: the next one is checked again
        }
        if !voiced && !self.confirmed {
            self.voice_from = None;
        } else if voiced && self.voice_from.is_none() {
            self.voice_from = Some(now);
        }
        let mut begin = None;
        if voiced && mine == Some(true) && !self.confirmed {
            self.confirmed = true;
            if !in_phrase {
                begin = Some(self.voice_from.unwrap_or(now));
            }
        }
        (voiced && self.confirmed, begin)
    }
}


fn make_echo(e: &EchoSetup) -> Result<EchoCanceller, String> {
    let net = Dtln::new(&e.models, &e.litert)?;
    Ok(EchoCanceller::new(net, e.lead_ms, e.offset_ms, Box::new(|m| say_log("echo", m))))
}

/// Records the speakers for the echo canceller, which counts the samples from the moment both streams open.
fn start_loopback(ec: &mut EchoCanceller, restarted: &Arc<AtomicBool>) -> Option<Loopback> {
    ec.reset();
    let (refs, r) = (ec.refs.clone(), restarted.clone());
    let started = Loopback::start(
        move |x| refs.lock().unwrap().feed(x),
        move |name| {
            r.store(true, Ordering::SeqCst);
            say_log("echo", &format!("the output is now {name}, its sound is recorded from here on"));
        },
    );
    match started {
        Ok(l) => {
            say_log(
                "echo",
                &format!("the speakers are taken out of the microphone, their sound comes from {}", Loopback::device()),
            );
            Some(l)
        }
        Err(e) => {
            say_log("echo", &format!("the speakers' sound is not recorded: {e}"));
            None
        }
    }
}

/// The phrase as a 16 kHz 16-bit wav and its text beside it, in a folder of the day.
#[cfg(feature = "debug")]
fn keep(dir: &std::path::Path, phrase: &[f32], text: &str) {
    let now = chrono::Local::now();
    let day = dir.join(now.format("%Y-%m-%d").to_string());
    let stem = day.join(now.format("%H-%M-%S").to_string());
    let data: Vec<u8> = phrase.iter().flat_map(|&x| ((x.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()).collect();
    let mut wav = Vec::with_capacity(44 + data.len());
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&1u16.to_le_bytes()); // mono
    wav.extend_from_slice(&RATE.to_le_bytes());
    wav.extend_from_slice(&(RATE * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&(data.len() as u32).to_le_bytes());
    wav.extend_from_slice(&data);
    let saved = std::fs::create_dir_all(&day)
        .and_then(|_| std::fs::write(stem.with_extension("wav"), &wav))
        .and_then(|_| std::fs::write(stem.with_extension("txt"), text));
    if let Err(e) = saved {
        say_log("record", &format!("the phrase was not kept: {e}"));
    }
}

fn rms(x: &[f32]) -> f64 {
    if x.is_empty() {
        return 0.0;
    }
    (x.iter().map(|&v| f64::from(v) * f64::from(v)).sum::<f64>() / x.len() as f64).sqrt()
}

fn run(
    mut cfg: ListenCfg,
    speaker: Speaker,
    stt: Arc<dyn Recognise>,
    out: tokio::sync::mpsc::UnboundedSender<Heard>,
    open: &AtomicBool,
    shown: &Mutex<Shown>,
) -> Result<(), String> {
    let w = cfg.windows;
    let mut vad = Silero::new(&cfg.vad_model).map_err(|e| e.to_string())?;
    // loaded only while the menu has it on: off, it holds no memory at all
    let mut echo: Option<EchoCanceller> = None;
    let mut echo_failed = false;
    let restarted = Arc::new(AtomicBool::new(false));
    let mut loopback: Option<Loopback> = None;
    let (done_tx, done_rx) = mpsc::channel::<(u64, String)>();
    let (judged_tx, judged_rx) = mpsc::channel::<(u64, bool)>();
    let judge = {
        let nets = cfg.nets.clone();
        crate::turn_net::spawn(cfg.turn_model.clone(), move || nets.smart_turn.load(Ordering::SeqCst), judged_tx)
    };
    let mut mic: Option<Mic> = None;
    let mut told_no_mic = false; // «no microphone» is said once, until one opens
    let mut audio = Audio::new();
    let mut ep = Endpointer::new(cfg.nets.pauses());
    let mut barge = Barge::new(cfg.barge);
    // the silence of this microphone, heard while nobody speaks: the level a voice must rise over
    let mut silence = turn::Silence::new(cfg.barge.false_alarm, cfg.barge.ticks(w.silence_s) as usize);
    let mut waiting = 0usize; // transcriptions asked and not answered
    let mut was_voiced = false;
    // where the voice heard over the tutor began, for the delay of a cut-in (metrics::barge)
    let mut voice_from: Option<f64> = None;
    // my print and the net that checks a cut-in: in memory only while the microphone is open and the menu has it on
    let (mut voice, mut voice_failed): (Option<(VoicePrint, Vec<f32>)>, bool) = (None, false);
    // the microphone was closed in the middle of a phrase: no new sound, the phrase is recognised and sent first
    let mut closing: Option<Instant> = None;
    let mut voice_checked: Option<f64> = None; // when my voice was last checked for the pink ring
    let mut voiced_since: Option<f64> = None; // when the voice heard now began
    let mut gate = Gate::default();
    let mut quiet_run = QuietRun::new(w.quiet_tell_after);
    loop {
        std::thread::sleep(Duration::from_millis(cfg.barge.tick_ms));
        let mut finished = Vec::new();
        if !open.load(Ordering::SeqCst) && mic.is_some() && (ep.in_phrase() || waiting > 0) && closing.is_none_or(|t| t.elapsed().as_secs_f64() < w.close_wait_s) {
            if closing.is_none() {
                closing = Some(Instant::now());
                finished = ep.finish(audio.now());
                say_log("mic", "closed in a phrase: sending what was said");
            }
        } else if !open.load(Ordering::SeqCst) {
            closing = None;
            was_voiced = false;
            if mic.take().is_some() {
                (echo, loopback) = (None, None); // nothing of the microphone's stays in memory
                voice = None;
                say_log("mic", "closed");
            }
            continue;
        }
        // another microphone chosen in the menu: opened again, but never in the middle of a phrase
        if mic.is_some() && !ep.in_phrase() && cfg.nets.mic_changed.swap(false, Ordering::SeqCst) {
            mic = None;
            (echo, loopback) = (None, None);
        }
        if mic.is_none() {
            let opened = match &cfg.replay {
                Some(p) => Mic::from_wav(p),
                None => Mic::open_named(cfg.nets.mic_device.lock().unwrap().clone()),
            };
            match opened {
                Ok(m) => {
                    told_no_mic = false;
                    say_log("mic", &format!("listening on {}", m.device));
                    mic = Some(m);
                    audio = Audio::new();
                    vad.reset();
                    ep = Endpointer::new(cfg.nets.pauses());
                    if let Some(ec) = echo.as_mut() {
                        loopback = start_loopback(ec, &restarted);
                    }
                }
                Err(e) => {
                    say_log("mic", &format!("cannot open: {e}"));
                    if !std::mem::replace(&mut told_no_mic, true) {
                        let _ = out.send(Heard::NoMic(e.to_string()));
                    }
                    std::thread::sleep(Duration::from_secs(2));
                    continue;
                }
            }
        }
        // the menu's switch: the network and the recording of the speakers are made or dropped whole
        let echo_on = cfg.nets.echo.load(Ordering::SeqCst);
        if !echo_on && echo.is_some() {
            (echo, loopback) = (None, None);
            say_log("echo", "off, unloaded");
        } else if echo_on && echo.is_none() && !echo_failed {
            if let Some(setup) = cfg.echo.as_ref() {
                match make_echo(setup) {
                    Ok(mut ec) => {
                        loopback = start_loopback(&mut ec, &restarted);
                        echo = Some(ec);
                    }
                    Err(e) => {
                        say_log("echo", &format!("off, the microphone hears the speakers too: {e}"));
                        echo_failed = true;
                    }
                }
            }
        }
        if !cfg.nets.speaker.load(Ordering::SeqCst) {
            voice = None;
        } else if voice.is_none() && !voice_failed {
            if let Some(v) = cfg.voice.as_ref() {
                match VoicePrint::load(&v.model).and_then(|mut vp| Ok((my_print(&mut vp, v)?, vp))) {
                    Ok((me, vp)) => voice = Some((vp, me)),
                    Err(e) => {
                        say_log("barge", &format!("no voice check, every loud voice cuts in: {e}"));
                        voice_failed = true;
                    }
                }
            }
        }
        let raw = if closing.is_some() { Vec::new() } else { mic.as_ref().unwrap().take() };
        if restarted.swap(false, Ordering::SeqCst) {
            if let Some(ec) = echo.as_mut() {
                ec.reference_restarted();
            }
        }
        let new = match echo.as_mut().filter(|_| loopback.is_some()) {
            Some(ec) => match ec.clean(&raw) {
                Ok(c) => c,
                Err(e) => {
                    say_log("echo", &format!("failed, off until restart: {e}"));
                    (echo, echo_failed) = (None, true);
                    raw
                }
            },
            None => raw,
        };
        shown.lock().unwrap().echo = echo.as_ref().map(|e| e.active);
        let level = rms(&new);
        audio.samples.extend_from_slice(&new);
        audio.pending += new.len();
        while audio.pending >= WINDOW {
            let end = audio.samples.len() - (audio.pending - WINDOW);
            let p = vad.prob(&audio.samples[end - WINDOW..end]).map_err(|e| e.to_string())?;
            audio.probs.push(p);
            audio.pending -= WINDOW;
        }
        let now = audio.now();
        let mut events = finished;

        if !speaker.is_speaking() && !ep.in_phrase() && !audio.voiced(w.probe_s, &w) {
            silence.heard(level);
            if let Some(floor) = silence.floor().filter(|_| w.silence_floor) {
                barge.set_floor(floor);
            }
        }
        if closing.is_none() && speaker.is_speaking() && cfg.barge_in && !barge.cut() {
            let audible = speaker.now_playing().is_some();
            let voiced = audio.voiced(w.probe_s, &w);
            if voiced {
                voice_from.get_or_insert(now);
            } else if let Some(start) = voice_from.take() {
                say_log("barge", &format!("voice ended without a cut-in: audible={audible}, duration={:.2}s, echo={:.4}, floor={:.4}", now - start, barge.echo_level(), barge.floor_level()));
            }
            match barge.tick(audible, level, voiced, ep.in_phrase()) {
                Some(how) => {
                    let probe = audio.slice(now - w.probe_s, now);
                    let (reached, floor) = (voice_level(&probe, w.voice_piece_s), cfg.floor.floor());
                    if under_my_voice(w.barge_voice_floor, reached, floor) {
                        // far quieter than my phrases: someone else in the room, the tutor goes on and nothing is noted
                        say_log("barge", &format!("under your voice ({how}, level {reached:.4} under {floor:.4})"));
                        crate::journal::jlog("barge", serde_json::json!({"how": how, "level": reached, "floor": floor, "under_voice": true}));
                        barge.drop_candidate();
                        ep.reset(now);
                        update(shown, level, false, false, waiting);
                        continue;
                    }
                    let like = voice
                        .as_mut()
                        .and_then(|(vp, me)| vp.print(&probe).ok().flatten().map(|p| asr::speaker::similarity(&p, me)));
                    if !barge.confirm(like) {
                        say_log("barge", &format!("not you ({:.2}, {how}, level {level:.3})", like.unwrap_or(f32::NAN)));
                        crate::journal::jlog("barge", serde_json::json!({"like": like, "how": how, "level": level}));
                        ep.reset(now);
                        update(shown, level, false, false, waiting);
                        continue;
                    }
                    say_log("barge", &format!("you cut in ({how}, level {level:.3}, voice {})", like.map_or("not checked".into(), |l| format!("{l:.2}"))));
                    let after_voice_s = now - voice_from.take().unwrap_or(now);
                    crate::journal::jlog(
                        "cut_in",
                        serde_json::json!({"how": how, "after_voice_s": after_voice_s, "like": like, "level": level, "bar": format!("{:?}", cfg.barge.bar), "silence_floor": w.silence_floor}),
                    );
                    shown.lock().unwrap().barge_at = Some(Instant::now());
                    gate.confirm(); // the cut-in was checked for my voice already
                    speaker.stop(true);
                    let _ = out.send(Heard::CutIn);
                    if !ep.in_phrase() {
                        ep.begin(now - w.probe_s, now); // my first words are in the probe
                    }
                }
                None => {
                    ep.reset(now); // not accumulating the tutor's own voice as if it were mine
                    update(shown, level, false, false, waiting);
                    continue;
                }
            }
        } else if closing.is_none() && !speaker.is_speaking() {
            voice_from = None;
            barge.silent();
        }

        let voiced = audio.voiced(w.tail_s, &w);
        if voiced && !was_voiced {
            let _ = out.send(Heard::VoiceStarted);
            stt.speech_started();
        }
        was_voiced = voiced;
        if voiced {
            shown.lock().unwrap().voice_at = Some(Instant::now());
        }
        // only my voice, the first barrier: after `min_s` of voice its print is checked while I speak, the ring is pink
        // while it is mine, and the endpointer hears nothing of a phrase until it was found mine once
        let gate_on = voice.is_some() && cfg.voice.as_ref().is_some_and(|v| v.live_every > 0.0);
        let mut mine = None;
        if !voiced {
            (voice_checked, voiced_since) = (None, None);
        } else if let (Some((vp, me)), Some(v)) = (voice.as_mut(), cfg.voice.as_ref()) {
            let since = *voiced_since.get_or_insert(now);
            if v.live_every > 0.0 && now - since >= v.min_s && voice_check_due(voice_checked, now, v.live_every) {
                voice_checked = Some(now);
                let like = vp.print(&audio.slice(now - v.min_s, now)).ok().flatten().map(|p| asr::speaker::similarity(&p, me));
                if let Some(like) = like {
                    mine = Some(like >= v.min);
                    shown.lock().unwrap().me_at = (like >= v.min).then(Instant::now);
                }
            }
        }
        let (heard, begin) = gate.step(now, voiced, mine, ep.in_phrase(), gate_on);
        if closing.is_none() {
            if let Some(from) = begin {
                say_log("speaker", "your voice: the phrase goes to recognition");
                ep.begin(from - w.probe_s, now); // the detector says voice a little after it began
            }
            ep.set_pauses(cfg.nets.pauses());
            events.extend(ep.tick(now, heard));
        }
        while let Ok((id, text)) = done_rx.try_recv() {
            waiting = waiting.saturating_sub(1);
            events.extend(ep.transcribed(now, id, text));
        }
        while let Ok((id, finished)) = judged_rx.try_recv() {
            events.extend(ep.judged(now, id, finished));
        }
        for ev in events {
            match ev {
                Event::Transcribe { id, from, to } => {
                    waiting += 1;
                    stt.ask(id, audio.slice(from, to), done_tx.clone());
                }
                Event::Judge { id, from, to } => {
                    let _ = judge.send((id, audio.slice(from, to)));
                }
                Event::Held { text } => {
                    say_log("you", &format!("{text} ..."));
                    crate::journal::jlog("held", serde_json::json!({"text": text}));
                }
                Event::Dropped => {}
                Event::Send { text, from, to, voice_end } => {
                    crate::journal::jlog("end", serde_json::json!({"after_voice_s": now - voice_end}));
                    let phrase = audio.slice(from, to);
                    let level = voice_level(&phrase, w.voice_piece_s);
                    let floor = cfg.floor.floor();
                    if text.split_whitespace().count() >= 2 {
                        cfg.floor.remember(level);
                        let _ = std::fs::write(&cfg.levels_file, serde_json::to_string(cfg.floor.levels()).unwrap());
                    }
                    let echo_window = speaker.is_speaking() || speaker.quiet_for().as_secs_f64() < w.echo_after_s;
                    if level < floor {
                        say_log("quiet", &format!("not sent, level {level:.3} is under {floor:.3}: {text}"));
                        crate::journal::jlog(
                            "quiet",
                            serde_json::json!({"text": text, "level": level, "floor": floor}),
                        );
                        // the tutor's own echo is quiet too: only a phrase heard in its silence counts
                        if !echo_window && quiet_run.quiet() {
                            say_log("quiet", "told once: speak louder or raise the microphone");
                            crate::journal::jlog("quiet_told", serde_json::json!({"level": level, "floor": floor}));
                            let _ = out.send(Heard::TooQuiet);
                        }
                        continue;
                    }
                    let recent = speaker.recent(Duration::from_secs_f64(w.echo_recent_s));
                    let recent: Vec<&str> = recent.iter().map(String::as_str).collect();
                    if echo_window && is_echo(&text, &recent, &w.echo) {
                        say_log("echo", &format!("ignored, the tutor's own voice: {text}"));
                        crate::journal::jlog("echo", serde_json::json!({"text": text}));
                        continue;
                    }
                    #[cfg(feature = "debug")]
                    if let Some(dir) = &cfg.record {
                        keep(dir, &phrase, &text);
                    }
                    if let Some(take) = crate::voice_print::save_capture(&cfg.nets.capture, &phrase) {
                        say_log("speaker", &format!("a take of my voice: {}", take.display()));
                    }
                    quiet_run.heard();
                    let wall = crate::journal::now();
                    crate::marks::pending(wall - (now - voice_end), wall);
                    let _ = out.send(Heard::Phrase(text));
                }
            }
        }
        audio.keep_from(ep.phrase_start());
        update(shown, level, ep.holding(), ep.in_phrase() && !ep.holding(), waiting);
    }
}

/// What the icon shows of the hearing: the level, a phrase held, the voice recorded now, audio with recognition.
fn update(shown: &Mutex<Shown>, level: f64, held: bool, recording: bool, waiting: usize) {
    let mut s = shown.lock().unwrap();
    s.level = level as f32;
    s.held = held;
    s.vad = recording;
    s.transcribing = waiting > 0;
}

#[cfg(test)]
mod print_tests {
    use super::*;

    #[test]
    fn the_takes_are_the_wav_files_the_pattern_names_a_star_being_any_folder() {
        let d = tempfile::tempdir().unwrap();
        for f in ["recordings/2026-11-09/a.wav", "recordings/2026-11-10/b.wav", "recordings/2026-11-10/b.txt"] {
            std::fs::create_dir_all(d.path().join(f).parent().unwrap()).unwrap();
            std::fs::write(d.path().join(f), b"").unwrap();
        }
        std::fs::write(d.path().join("recordings/old-raw.wav"), b"").unwrap(); // before the echo canceller: not mine alone
        let names: Vec<String> = takes_files(d.path(), "recordings/*/*.wav")
            .iter()
            .map(|p| p.strip_prefix(d.path()).unwrap().to_string_lossy().replace('\\', "/"))
            .collect();
        assert_eq!(names, ["recordings/2026-11-09/a.wav", "recordings/2026-11-10/b.wav"]);
    }

    #[test]
    fn a_print_cached_from_other_takes_is_made_again() {
        let cached = serde_json::json!({"takes": "bench/takes/*.wav", "print": [0.5, 0.5]}).to_string();
        assert_eq!(cached_print(&cached, "bench/takes/*.wav"), Some(vec![0.5, 0.5]));
        assert_eq!(cached_print(&cached, "recordings/*/*.wav"), None);
        assert_eq!(cached_print("[0.5, 0.5]", "recordings/*/*.wav"), None, "the old cache did not say whose takes");
    }
}

#[cfg(all(test, feature = "debug"))]
mod tests {
    use super::*;

    #[test]
    fn a_kept_phrase_is_a_16_khz_wav_with_its_text_beside_it() {
        let d = tempfile::tempdir().unwrap();
        let phrase: Vec<f32> = (0..1600).map(|i| if i % 2 == 0 { 0.5 } else { -2.0 }).collect();
        keep(d.path(), &phrase, "Почему RMSNorm?");
        let day = std::fs::read_dir(d.path()).unwrap().next().unwrap().unwrap().path();
        let mut files: Vec<PathBuf> = std::fs::read_dir(&day).unwrap().map(|e| e.unwrap().path()).collect();
        files.sort();
        assert_eq!(files.len(), 2, "a wav and a txt");
        let wav = std::fs::read(&files[1].with_extension("wav")).unwrap();
        assert_eq!(&wav[..4], b"RIFF");
        assert_eq!(wav.len(), 44 + 2 * phrase.len());
        assert_eq!(u32::from_le_bytes(wav[24..28].try_into().unwrap()), 16_000);
        let first = i16::from_le_bytes([wav[44], wav[45]]);
        let second = i16::from_le_bytes([wav[46], wav[47]]);
        assert_eq!((first, second), (16_383, -32_767), "scaled, and clipped at full scale");
        assert_eq!(std::fs::read_to_string(files[1].with_extension("txt")).unwrap(), "Почему RMSNorm?");
    }
}

#[cfg(test)]
mod live_voice_tests {
    use super::voice_check_due;

    #[test]
    fn my_voice_is_checked_while_i_speak_once_in_each_interval() {
        assert!(voice_check_due(None, 1.0, 0.4), "the first time at once");
        assert!(!voice_check_due(Some(1.0), 1.3, 0.4));
        assert!(voice_check_due(Some(1.0), 1.4, 0.4));
    }
}

#[cfg(test)]
mod gate_tests {
    use super::Gate;

    /// (heard by the endpointer, a phrase to begin at) for each tick of 0.2 s: `voiced`, `mine` from the voice check.
    fn run(gate: &mut Gate, ticks: &[(bool, Option<bool>)], in_phrase: &mut bool) -> Vec<(bool, Option<f64>)> {
        ticks
            .iter()
            .enumerate()
            .map(|(i, &(voiced, mine))| {
                let r = gate.step(0.2 * (i + 1) as f64, voiced, mine, *in_phrase, true);
                if r.1.is_some() {
                    *in_phrase = true;
                }
                r
            })
            .collect()
    }

    #[test]
    fn a_voice_never_found_mine_never_reaches_the_endpointer() {
        let (mut g, mut p) = (Gate::default(), false);
        let out = run(&mut g, &[(true, None), (true, None), (true, Some(false)), (true, Some(false)), (false, None)], &mut p);
        assert!(out.iter().all(|&(heard, begin)| !heard && begin.is_none()), "{out:?}");
    }

    #[test]
    fn once_mine_the_phrase_begins_where_the_voice_began_and_goes_on_through_its_pauses() {
        let (mut g, mut p) = (Gate::default(), false);
        let out = run(&mut g, &[(false, None), (true, None), (true, Some(true)), (false, None), (true, None)], &mut p);
        assert_eq!(out[2], (true, Some(0.4)), "begun at the first voiced tick, the words before the check are kept");
        assert_eq!(out[3], (false, None));
        assert_eq!(out[4], (true, None), "a pause inside the phrase does not ask for the check again");
    }

    #[test]
    fn the_next_phrase_needs_my_voice_again() {
        let (mut g, mut p) = (Gate::default(), false);
        run(&mut g, &[(true, Some(true))], &mut p);
        p = false; // sent: the endpointer is out of the phrase
        let out = run(&mut g, &[(false, None), (true, None), (true, Some(false))], &mut p);
        assert!(out.iter().all(|&(heard, _)| !heard), "{out:?}");
    }

    /// A tester's phrases came at 0.0005 to 0.0097 under a floor of 0.008 to 0.011, ten times, and nothing was said.
    #[test]
    fn quiet_phrases_in_a_row_are_told_once() {
        use super::QuietRun;
        let mut run = QuietRun::new(2);
        assert!(!run.quiet());
        run.heard();
        assert!(!run.quiet(), "a phrase that went through ends the run");
        assert!(run.quiet(), "the second in a row: told now");
        assert!(!run.quiet() && !run.quiet(), "once only");
        let mut never = QuietRun::new(0);
        assert!(!never.quiet() && !never.quiet());
    }

    /// The other tester talked with people in the room: cut-ins at 0.0005 stopped the tutor and it said «вы меня
    /// перебили» 27 times. A voice under the floor of my phrases does not cut in.
    #[test]
    fn a_voice_far_under_mine_does_not_cut_in() {
        use super::under_my_voice;
        let floor = 0.3 * 0.02; // voice_rel_level of a median phrase of 0.02
        assert!(under_my_voice(true, 0.0005, floor));
        assert!(!under_my_voice(true, 0.015, floor), "a real cut-in at my level");
        assert!(!under_my_voice(true, 0.0005, 0.0), "my voice unknown yet: as before");
        assert!(!under_my_voice(false, 0.0005, floor), "the switch off: as before");
    }

    #[test]
    fn a_cut_in_already_checked_is_mine() {
        let mut g = Gate::default();
        g.confirm();
        assert_eq!(g.step(1.0, true, None, true, true), (true, None));
    }

    #[test]
    fn with_the_check_off_every_voice_is_heard() {
        let mut g = Gate::default();
        assert_eq!(g.step(1.0, true, None, false, false), (true, None));
    }
}
