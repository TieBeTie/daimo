//! Local speech instead of Microsoft's online service: Silero v5 (the `silero` crate, a candle port) inside the
//! tutor's own process, no server and no Python. One sentence comes back as one WAV chunk, which the player reads
//! like the service's mp3 chunks. The model loads when a local voice is chosen (and on F9), in the background.

use std::path::PathBuf;
use std::sync::{mpsc, Arc, Mutex};
use std::time::Instant;

use silero_v5_candle::Silero;

use crate::edge::{Request, TtsError};
use crate::speaker::Synth;

/// The Silero speaker for a voice name of config.json (its speakers: config.json `models.mouth`); older names still
/// work; "" for the online voice.
pub fn speaker_of(voice: &str) -> &str {
    match voice {
        "kseniya_gpu" | "kseniya_cpu" => "kseniya", // the Python server's names
        "vits_man_gpu" => "eugene",                  // its male voice
        v => v.strip_prefix("silero_").unwrap_or(v),
    }
}

pub struct LocalSynth {
    dir: PathBuf,
    /// "kseniya", "baya", ...; empty while the online voice is chosen
    voice: Mutex<String>,
    model: Mutex<Option<Arc<Silero>>>,
    log: Arc<dyn Fn(String) + Send + Sync>,
}

impl LocalSynth {
    /// `dir`: the model folder (config.json, the safetensors and the dictionaries).
    pub fn new(dir: PathBuf) -> Self {
        std::thread::spawn(crate::translit::warm);
        Self { dir, voice: Mutex::new(String::new()), model: Mutex::new(None), log: Arc::new(|_| {}) }
    }

    pub fn with_log(mut self, log: impl Fn(String) + Send + Sync + 'static) -> Self {
        self.log = Arc::new(log);
        self
    }

    /// The local voice in use; empty when the online one is.
    pub fn voice(&self) -> String {
        self.voice.lock().unwrap().clone()
    }

    /// Chooses a local voice without loading its model: at the start, while the microphone is off; F9 loads it.
    pub fn choose(&self, voice: &str) {
        *self.voice.lock().unwrap() = speaker_of(voice).to_string();
    }

    /// Whether the model is in memory now.
    pub fn loaded(&self) -> bool {
        self.model.lock().unwrap().is_some()
    }

    /// The microphone goes off: the model leaves the memory (a sentence still speaking keeps it until it ends).
    pub fn unload(&self) {
        if self.model.lock().unwrap().take().is_some() {
            (self.log)("silero: unloaded".into());
        }
    }

    /// Loads the model now (blocking): the scheduler's load of the unit.
    pub fn load(&self) -> Result<(), String> {
        self.model().map(|_| ()).map_err(|e| e.to_string())
    }

    /// Chooses a local voice ("" is the online one); the model loads in the background.
    pub fn set_voice(self: &Arc<Self>, voice: &str) {
        let speaker = speaker_of(voice).to_string();
        *self.voice.lock().unwrap() = speaker.clone();
        if speaker.is_empty() {
            return;
        }
        let me = self.clone();
        std::thread::spawn(move || {
            let _ = me.model();
        });
    }

    /// The model, loaded on first use (about a second); held until the microphone goes off.
    fn model(&self) -> Result<Arc<Silero>, TtsError> {
        let mut slot = self.model.lock().unwrap();
        if let Some(m) = slot.as_ref() {
            return Ok(m.clone());
        }
        let t = Instant::now();
        match Silero::load(&self.dir) {
            Ok(m) => {
                (self.log)(format!("silero: model loaded in {:.1}s from {}", t.elapsed().as_secs_f64(), self.dir.display()));
                let m = Arc::new(m);
                *slot = Some(m.clone());
                Ok(m)
            }
            Err(e) => {
                (self.log)(format!("silero: the model did not load from {}: {e}", self.dir.display()));
                Err(TtsError::Protocol(format!("local speech: {e}")))
            }
        }
    }

    /// One sentence: 48 kHz samples, with pauses after commas and the like.
    fn samples(&self, text: &str, voice: &str) -> Result<(Vec<f32>, u32), TtsError> {
        let model = self.model()?;
        let rate = model.sample_rate();
        let speaker = speaker_of(voice).to_string();
        let text = crate::translit::apply(text);
        let mut out = Vec::new();
        let mut piece = String::new();
        let mut say = |piece: &mut String, pause: u32, out: &mut Vec<f32>| -> Result<(), TtsError> {
            if piece.chars().any(char::is_alphanumeric) {
                let s = model.synthesize_text(piece.trim(), &speaker).map_err(|e| TtsError::Protocol(format!("local speech: {e}")))?;
                out.extend(s);
            }
            out.extend(std::iter::repeat(0.0).take((rate * pause / 1000) as usize));
            piece.clear();
            Ok(())
        };
        // Silero does not stop at marks by itself: the pause of each mark (config.json pauses_ms) goes after it, except
        // the piece's own last one, which the speaker waits out between pieces
        let end = text.trim_end().len();
        for (i, c) in text.char_indices() {
            piece.push(c);
            let pause = if i + c.len_utf8() >= end { 0 } else { crate::pauses::after(c) };
            if pause > 0 {
                say(&mut piece, pause, &mut out)?;
            }
        }
        say(&mut piece, 0, &mut out)?;
        Ok((out, rate))
    }

    /// One sentence as one WAV chunk.
    pub fn speak(self: &Arc<Self>, req: Request) -> mpsc::Receiver<Result<Vec<u8>, TtsError>> {
        let voice = self.voice();
        self.speak_as(req, &voice)
    }

    /// The same, by the given voice instead of the chosen one.
    pub fn speak_as(self: &Arc<Self>, req: Request, voice: &str) -> mpsc::Receiver<Result<Vec<u8>, TtsError>> {
        let (tx, rx) = mpsc::channel();
        let me = self.clone();
        let voice = voice.to_string();
        std::thread::spawn(move || {
            let t = Instant::now();
            let result = me.samples(&req.text, &voice).and_then(|(s, rate)| {
                if s.iter().all(|v| *v == 0.0) {
                    return Err(TtsError::NoAudio);
                }
                (me.log)(format!("silero: {:.2}s of speech in {:.2}s", s.len() as f64 / f64::from(rate), t.elapsed().as_secs_f64()));
                Ok(wav(&s, rate))
            });
            let _ = tx.send(result);
        });
        rx
    }
}

/// 16-bit mono WAV, what the player's decoder reads besides mp3.
pub(crate) fn wav(samples: &[f32], rate: u32) -> Vec<u8> {
    let mut o = wav_header(rate, (samples.len() * 2) as u32);
    append_pcm16(&mut o, samples);
    o
}

/// The header of a WAV whose length is not known yet: the player reads its samples until the stream ends, so the
/// chunks of a streamed sentence follow it as bare samples ([`append_pcm16`]).
pub(crate) fn wav_open(rate: u32) -> Vec<u8> {
    wav_header(rate, u32::MAX - 36)
}

pub(crate) const PCM16_SCALE: f32 = i16::MAX as f32;

/// Append 16-bit samples with no header.
pub(crate) fn append_pcm16(out: &mut Vec<u8>, samples: &[f32]) {
    out.extend(samples.iter().flat_map(|v| ((v.clamp(-1.0, 1.0) * PCM16_SCALE) as i16).to_le_bytes()));
}

fn wav_header(rate: u32, n: u32) -> Vec<u8> {
    let mut o = Vec::with_capacity(44);
    o.extend_from_slice(b"RIFF");
    o.extend_from_slice(&(36 + n).to_le_bytes());
    o.extend_from_slice(b"WAVEfmt ");
    o.extend_from_slice(&16u32.to_le_bytes());
    o.extend_from_slice(&1u16.to_le_bytes()); // PCM
    o.extend_from_slice(&1u16.to_le_bytes()); // mono
    o.extend_from_slice(&rate.to_le_bytes());
    o.extend_from_slice(&(rate * 2).to_le_bytes());
    o.extend_from_slice(&2u16.to_le_bytes());
    o.extend_from_slice(&16u16.to_le_bytes());
    o.extend_from_slice(b"data");
    o.extend_from_slice(&n.to_le_bytes());
    o
}

/// The online service, or the local model when a local voice is chosen.
/// A voice of a Wyoming server (config.json models.mouth, engine wyoming): its id in the menu, the server and the
/// name of the voice there, None for the server's first.
#[derive(Debug, Clone, PartialEq)]
pub struct ServerVoice {
    pub id: String,
    pub server: wyoming::Server,
    pub name: Option<String>,
}

/// One sentence from a Wyoming server, as WAV like Silero's.
pub fn server_speak(voice: &ServerVoice, text: &str) -> Result<Vec<u8>, TtsError> {
    let audio = wyoming::synthesize(&voice.server, text, voice.name.as_deref()).map_err(TtsError::Protocol)?;
    if audio.samples.iter().all(|v| *v == 0.0) {
        return Err(TtsError::NoAudio);
    }
    Ok(wav(&audio.samples, audio.rate))
}

pub struct SwitchSynth {
    pub online: Box<dyn Synth>,
    /// a server's voice chosen: every sentence goes there, before the local and the online ones
    pub server: Arc<Mutex<Option<ServerVoice>>>,
    pub local: Arc<LocalSynth>,
    /// the English voice: when a local voice is chosen, English sentences go here, Russian ones to Silero
    pub english: Option<Arc<crate::phonon::PhononSynth>>,
    /// the menu's switch for the English voice
    pub english_on: Arc<std::sync::atomic::AtomicBool>,
    /// the voices' handles in Daimo's scheduler (app/src/preload.rs): when the local models load and leave
    pub preload: Arc<VoiceUses>,
    /// the count of sentences: each sentence is its own batch of uses
    pub sentences: std::sync::atomic::AtomicU64,
    /// the Silero voice for Russian sentences while Zoey is chosen (config.json `voice_ru_local`)
    pub russian_voice: String,
}

/// The voices' handles in the scheduler: two rings of their own (the sentences' waits, which block while a model
/// loads, and the hints, which never block), the unit of each local model and the signal of a sentence soon to come.
pub struct VoiceUses {
    pub waits: Mutex<offload::run::Notifier>,
    pub hints: Mutex<offload::run::Notifier>,
    pub silero: usize,
    pub zoey: usize,
    pub soon: u32,
    /// the scheduler's holds: Silero is kept in memory between `load_model` (F9 on) and `unload_model` (F9 off). With
    /// little free RAM the scheduler took it out after every phrase and loaded it for the next one (2026-12-12: 55
    /// loads in an hour), for 60 MB
    pub keeps: Arc<offload::keep::Keeps>,
}

impl SwitchSynth {
    /// The unit of the local voice that says the next sentence.
    fn unit(&self, voice: &str, text: &str) -> usize {
        if english_for(voice, text, self.english.is_some(), self.english_on.load(std::sync::atomic::Ordering::SeqCst)) {
            self.preload.zoey
        } else {
            self.preload.silero
        }
    }
}

/// Which voice says a sentence while a local voice is chosen: Zoey says the English ones, Silero the Russian ones
/// (2026-12-14: Russian read by the English voice was transliteration).
fn english_for(local_voice: &str, text: &str, has_english: bool, on: bool) -> bool {
    has_english && on && !local_voice.is_empty() && !crate::speaker::is_russian(text)
}

/// The Silero voice for a sentence: while Zoey is chosen, the Russian voice of the config (`voice_ru_local`) says what
/// she cannot, else the chosen one.
fn silero_voice<'a>(chosen: &'a str, russian: &'a str, zoey_chosen: bool) -> &'a str {
    if zoey_chosen && !russian.is_empty() { russian } else { chosen }
}

impl Synth for SwitchSynth {
    fn synth(&self, req: Request) -> mpsc::Receiver<Result<Vec<u8>, TtsError>> {
        if let Some(server) = self.server.lock().unwrap().clone() {
            let (tx, rx) = mpsc::channel();
            std::thread::spawn(move || {
                let _ = tx.send(server_speak(&server, &req.text));
            });
            return rx;
        }
        let voice = self.local.voice();
        if voice.is_empty() {
            self.online.synth(req)
        } else {
            // the sentence waits for its model through the scheduler and holds it in memory until it is spoken
            let unit = self.unit(&voice, &req.text);
            let batch = self.sentences.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let (uses, local, english) = (self.preload.clone(), self.local.clone(), self.english.clone());
            let (russian, zoey_chosen) = (self.russian_voice.clone(), self.english.is_some() && self.english_on.load(std::sync::atomic::Ordering::SeqCst));
            let (tx, rx) = mpsc::channel();
            std::thread::spawn(move || {
                let guard = uses.waits.lock().unwrap().wait(unit, batch);
                let _guard = match guard {
                    Ok(g) => g,
                    Err(e) => {
                        let _ = tx.send(Err(TtsError::Protocol(format!("the voice model did not load: {e}"))));
                        return;
                    }
                };
                // kept from the first sentence it says with the microphone on, whichever voice F9 found chosen
                if unit == uses.silero {
                    let _ = uses.keeps.hold(unit, batch);
                }
                let inner = match english {
                    Some(en) if unit == uses.zoey => en.speak(req),
                    _ => local.speak_as(req, silero_voice(&voice, &russian, zoey_chosen)),
                };
                for m in inner {
                    if tx.send(m).is_err() {
                        break;
                    }
                }
            });
            rx
        }
    }
    fn warm(&self) {
        if self.local.voice().is_empty() {
            self.online.warm();
        } else {
            self.preload.hints.lock().unwrap().notify(offload::run::Event::Signal(self.preload.soon));
        }
    }
    fn load_model(&self) {
        let voice = self.local.voice();
        self.preload.keeps.want(self.preload.silero);
        if !voice.is_empty() {
            let unit = self.unit(&voice, "");
            self.preload.hints.lock().unwrap().prefetch(unit);
            if unit == self.preload.silero {
                let (uses, batch) = (self.preload.clone(), self.sentences.fetch_add(1, std::sync::atomic::Ordering::SeqCst));
                std::thread::spawn(move || uses.keeps.hold(unit, batch));
            }
        }
    }
    fn unload_model(&self) {
        self.preload.keeps.release(self.preload.silero);
        let mut hints = self.preload.hints.lock().unwrap();
        hints.notify(offload::run::Event::Off { unit: self.preload.silero });
        hints.notify(offload::run::Event::Off { unit: self.preload.zoey });
    }
    fn cancel(&self) {
        self.online.cancel();
    }
}

#[cfg(test)]
mod memory_tests {
    use super::*;

    /// A voice of the person's own server reads a sentence like Silero: WAV at the server's rate.
    #[test]
    fn a_server_voice_gives_a_wav_of_its_audio() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = l.local_addr().unwrap().to_string();
        std::thread::spawn(move || {
            for _ in 0..2 {
                let (s, _) = l.accept().unwrap();
                let mut w = s.try_clone().unwrap();
                let e = wyoming::read(&mut std::io::BufReader::new(s)).unwrap().unwrap();
                let f = serde_json::json!({"rate": 22050, "width": 2, "channels": 1});
                let silent = e.data["text"] == "тихо";
                wyoming::write(&mut w, &wyoming::Event::new("audio-start", f.clone())).unwrap();
                let pcm: Vec<u8> = [if silent { 0i16 } else { 16384 }, 0].iter().flat_map(|x| x.to_le_bytes()).collect();
                wyoming::write(&mut w, &wyoming::Event { kind: "audio-chunk".into(), data: f, payload: pcm }).unwrap();
                wyoming::write(&mut w, &wyoming::Event::new("audio-stop", serde_json::json!({}))).unwrap();
            }
        });
        let voice = ServerVoice { id: "irina".into(), server: wyoming::Server { address, timeout: std::time::Duration::from_secs(5) }, name: Some("ru_RU-irina".into()) };
        assert_eq!(server_speak(&voice, "Привет").unwrap(), wav(&[0.5, 0.0], 22050));
        assert!(matches!(server_speak(&voice, "тихо"), Err(TtsError::NoAudio)), "silence is no speech, as with Silero");
    }

    fn models() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../voice/models")
    }

    #[test]
    fn a_voice_chosen_with_the_microphone_off_loads_nothing_and_the_off_switch_unloads_it() {
        let local = Arc::new(LocalSynth::new(models().join("silero-v5-ru")));
        local.choose("baya");
        assert_eq!(local.voice(), "baya");
        assert!(!local.loaded(), "the microphone is off: the model waits for F9");
        let _ = local.model();
        assert!(local.loaded());
        local.unload();
        assert!(!local.loaded(), "off: out of memory");
        let english = crate::phonon::PhononSynth::new(models().join("phonon-31m-en"), "Zoey");
        let _ = english.model();
        english.unload();
        assert!(!english.loaded());
    }

    /// The voices under a scheduler as Daimo has them (app/src/preload.rs): units silero (0) and zoey (1), loaded and
    /// unloaded by the models themselves on the scheduler's threads.
    fn scheduled(local: &Arc<LocalSynth>, english: &Arc<crate::phonon::PhononSynth>) -> (offload::run::Offload, Arc<VoiceUses>, Arc<std::sync::atomic::AtomicUsize>, Arc<std::sync::atomic::AtomicIsize>) {
        use offload::owners::{Owner, Owners};
        let plan = offload::planner::PlanCfg {
            gaps: offload::chance::GapsCfg { window: 8, half_life: f64::INFINITY, warm_after: 2 },
            load_window: 4,
            load_estimate: offload::stats::Estimate::Median,
            default_load_s: 1.0,
            spare: 1.5,
            rent_s_per_gib: vec![0.0],
        };
        let cfg = offload::run::RunCfg { plan, ring: 64, spin_us: 100, poll_s: 0.05, loaders: 1 };
        let unit = |_| offload::planner::UnitCfg { bytes: 1 << 20, pool: 0, head: None };
        let room = Arc::new(std::sync::atomic::AtomicIsize::new(1 << 40));
        let owners = Arc::new(Owners::new(2, vec![{ let r = room.clone(); Box::new(move || r.load(std::sync::atomic::Ordering::SeqCst)) }]));
        let loads = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let (l, n) = (local.clone(), loads.clone());
        owners.own(0, Owner::new(move || { n.fetch_add(1, std::sync::atomic::Ordering::SeqCst); l.load() }, { let l = local.clone(); move || l.unload() })).unwrap();
        let (e, f) = (english.clone(), english.clone());
        owners.own(1, Owner::new(move || e.model().map(|_| ()).map_err(|x| x.to_string()), move || f.unload())).unwrap();
        let off = offload::run::Offload::start(cfg, (0..2).map(unit).collect(), owners).unwrap();
        let uses = Arc::new(VoiceUses { waits: Mutex::new(off.notifier()), hints: Mutex::new(off.notifier()), silero: 0, zoey: 1, soon: 1, keeps: Arc::new(off.keeps()) });
        (off, uses, loads, room)
    }

    struct Mute;
    impl Synth for Mute {
        fn synth(&self, _req: Request) -> mpsc::Receiver<Result<Vec<u8>, TtsError>> {
            mpsc::channel().1
        }
    }

    fn switch(local: &Arc<LocalSynth>, english: &Arc<crate::phonon::PhononSynth>, uses: Arc<VoiceUses>) -> SwitchSynth {
        SwitchSynth {
            online: Box::new(Mute),
            server: Arc::new(Mutex::new(None)),
            local: local.clone(),
            english: Some(english.clone()),
            english_on: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            preload: uses,
            sentences: Default::default(),
            russian_voice: "xenia".into(),
        }
    }

    fn until(what: impl Fn() -> bool) -> bool {
        let t = Instant::now();
        while !what() && t.elapsed().as_secs() < 30 {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        what()
    }

    fn sentence(text: &str) -> Request {
        Request { text: text.into(), voice: String::new(), rate_percent: 0 }
    }

    /// A sentence of a local voice waits for its model through the scheduler: the owner loads it once, the second
    /// sentence finds it in memory.
    #[test]
    fn a_sentence_of_a_local_voice_loads_its_model_through_the_scheduler_once() {
        let local = Arc::new(LocalSynth::new(models().join("silero-v5-ru")));
        local.choose("baya");
        let english = Arc::new(crate::phonon::PhononSynth::new(models().join("phonon-31m-en"), "Zoey"));
        let (_off, uses, loads, _room) = scheduled(&local, &english);
        let s = switch(&local, &english, uses);
        assert!(s.synth(sentence("Привет.")).recv().unwrap().is_ok());
        assert!(s.synth(sentence("Ещё раз.")).recv().unwrap().is_ok());
        assert_eq!(loads.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert!(local.loaded());
    }

    /// F9 off: both voice models leave the memory; F9 on: the chosen one comes up before the first sentence.
    #[test]
    fn f9_off_unloads_the_voice_models_and_f9_on_loads_the_chosen_one() {
        let local = Arc::new(LocalSynth::new(models().join("silero-v5-ru")));
        local.choose("baya");
        let english = Arc::new(crate::phonon::PhononSynth::new(models().join("phonon-31m-en"), "Zoey"));
        let (_off, uses, loads, room) = scheduled(&local, &english);
        let s = switch(&local, &english, uses);
        s.load_model();
        assert!(until(|| local.loaded()), "F9 on: Silero comes up with no sentence yet");
        assert_eq!(loads.load(std::sync::atomic::Ordering::SeqCst), 1, "through the scheduler");
        // 2026-12-12: 15.7 GB of RAM nearly full, Silero left after every phrase and came back 55 times in an hour. While
        // the microphone is on it stays, whatever the memory: it is a unit in use
        room.store(-(1 << 40), std::sync::atomic::Ordering::SeqCst);
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(s.synth(sentence("Память кончилась.")).recv().unwrap().is_ok());
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(local.loaded(), "kept while the microphone is on");
        assert_eq!(loads.load(std::sync::atomic::Ordering::SeqCst), 1);
        room.store(1 << 40, std::sync::atomic::Ordering::SeqCst);
        s.unload_model();
        assert!(until(|| !local.loaded()), "F9 off: out of memory");
        assert!(!english.loaded());
        s.load_model();
        assert!(until(|| local.loaded()), "F9 on again: Silero comes up again");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_voice_names_map_to_silero_speakers() {
        assert_eq!(speaker_of("kseniya_gpu"), "kseniya");
        assert_eq!(speaker_of("vits_man_gpu"), "eugene");
        assert_eq!(speaker_of("silero_baya"), "baya");
        assert_eq!(speaker_of(""), "");
    }

    #[test]
    fn the_chosen_local_voice_reads_every_sentence() {
        assert!(english_for("baya", "Sure, I can open that.", true, true));
        assert!(!english_for("baya", "Открываю заметку.", true, true), "a Russian sentence never goes to the English voice");
        assert!(english_for("baya", "Open the note about RoPE, пожалуйста.", true, true), "mostly English stays with Zoey");
        assert!(!english_for("baya", "Открываю заметку.", true, false), "Silero chosen: Silero reads everything");
        assert!(!english_for("", "Sure, I can open that.", true, true), "the online voice is chosen");
        assert!(!english_for("baya", "Sure, I can open that.", false, true), "no English model");
        assert!(!english_for("baya", "Sure, I can open that.", true, false), "Phonon switched off in the menu");
    }

    #[test]
    fn a_russian_sentence_of_zoey_is_said_by_the_configured_russian_voice() {
        assert_eq!(silero_voice("baya", "xenia", true), "xenia", "Zoey chosen: the Russian one is the configured voice");
        assert_eq!(silero_voice("baya", "xenia", false), "baya", "Silero chosen: its own voice says everything");
        assert_eq!(silero_voice("baya", "", true), "baya", "no Russian voice configured: the chosen one");
    }

    #[test]
    fn a_wav_chunk_decodes_in_the_player() {
        let rate = 48_000;
        let s: Vec<f32> = (0..4800).map(|i| (i as f32 * 0.05).sin() * 0.5).collect();
        let bytes = wav(&s, rate);
        let mut got = 0;
        let r = crate::player::decode_mp3_rated(std::io::Cursor::new(bytes), |x, r| {
            assert_eq!(r, rate, "rate");
            got += x.len();
            true
        });
        assert!(r.is_ok() && got > 4000, "{r:?} {got}");
    }

    /// The real model, when it is there: a sentence in well under its own length.
    #[test]
    #[cfg_attr(debug_assertions, ignore = "a time limit: cargo test --release")]
    fn the_model_speaks_fast() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../voice/models/silero-v5-ru");
        if !dir.exists() {
            return;
        }
        let l = Arc::new(LocalSynth::new(dir));
        l.set_voice("kseniya");
        let _ = l.model().expect("model");
        let t = Instant::now();
        let (s, rate) = l.samples("Привет, это проверка голоса: RoPE 3D и 25%.", "baya").expect("speech");
        let secs = s.len() as f64 / f64::from(rate);
        assert!(secs > 1.5 && t.elapsed().as_secs_f64() < secs, "{secs}s in {:?}", t.elapsed());
    }
}
