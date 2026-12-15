//! The queue of what the tutor says: each sentence is synthesised while the one before plays, and played in order.
//! A cut-in silences it at once, also before the service has sent any sound, and remembers where I cut in.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicI32, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::edge::{self, Request, TtsError};
use crate::player::{decode_mp3_rated, ChannelReader, Player, Resampler};

/// The voice plays as the model made it (48 kHz Silero is clean); the equalizer in eq.rs is kept but off.
const VOICE_EQ: bool = false;

/// Done the moment a sentence begins to sound: a place the tutor shows appears with the words about it.
pub type Cue = Box<dyn FnOnce() + Send>;
/// A command must report ready before its explanation can play. Cancellation is checked by the waiter.
pub type ReadyGate = Box<dyn FnOnce(&dyn Fn() -> bool) -> Result<(), String> + Send>;

/// Where the speakers' samples go. [`Player`] in the program, a recorder in the tests.
pub trait Output: Send + Sync {
    fn rate(&self) -> u32;
    fn push(&self, samples: &[f32]);
    /// seconds still queued
    fn queued(&self) -> f64;
    fn clear(&self);
    /// false once the device is gone or is no longer the default output: the speaker opens the output again
    fn is_current(&self) -> bool {
        true
    }
    /// the late calls of the card since the last time asked (trace.rs); none for outputs without a card
    fn take_late(&self) -> crate::trace::Late {
        crate::trace::Late::default()
    }
}

impl Output for Player {
    fn rate(&self) -> u32 {
        Player::rate(self)
    }
    fn push(&self, samples: &[f32]) {
        Player::push(self, samples)
    }
    fn queued(&self) -> f64 {
        Player::queued(self)
    }
    fn clear(&self) {
        Player::clear(self)
    }
    fn is_current(&self) -> bool {
        Player::is_current(self)
    }
    fn take_late(&self) -> crate::trace::Late {
        Player::take_late(self)
    }
}

/// Speakers that play nothing aloud but take as long as real ones (--silent): the timing of a talk is measured
/// without its sound in the room.
pub struct Silent {
    queued: std::sync::Mutex<(f64, Instant)>,
}

impl Default for Silent {
    fn default() -> Self {
        Self { queued: std::sync::Mutex::new((0.0, Instant::now())) }
    }
}

impl Output for Silent {
    fn rate(&self) -> u32 {
        48_000
    }
    fn push(&self, samples: &[f32]) {
        let q = self.queued();
        *self.queued.lock().unwrap() = (q + samples.len() as f64 / 48_000.0, Instant::now());
    }
    fn queued(&self) -> f64 {
        let (q, at) = *self.queued.lock().unwrap();
        (q - at.elapsed().as_secs_f64()).max(0.0)
    }
    fn clear(&self) {
        *self.queued.lock().unwrap() = (0.0, Instant::now());
    }
}

/// What turns a sentence into mp3 chunks. The online service in the program, a saved phrase in the tests.
pub trait Synth: Send + Sync {
    fn synth(&self, req: Request) -> mpsc::Receiver<Result<Vec<u8>, TtsError>>;
    /// Gets ready for a sentence that is soon to come.
    fn warm(&self) {}
    /// The microphone goes on (F9): a model-based voice loads now, in step with the recognition, not at the first sentence.
    fn load_model(&self) {}
    /// The microphone goes off (F9): a model-based voice leaves the memory, to load again at the next F9.
    fn unload_model(&self) {}
    fn cancel(&self) {}
}

type Dial = Arc<dyn Fn(Duration) -> futures_util::future::BoxFuture<'static,Result<edge::Socket,TtsError>> + Send + Sync>;

/// The online service, through a tokio runtime. Connecting takes 0.75–0.9 s of the 1.1 s to the first sound, the
/// request itself 0.3 s; so a connection is kept open ahead (while the model thinks, and while a sentence plays) and
/// the next request goes over it. The service drops one left idle for 30 s, never one of 20 s, and answers one of
/// 14 s as fast as a new one (2026-10-28); so the one kept is replaced every 10 s for as long as speech is expected.
pub struct EdgeSynth {
    rt: tokio::runtime::Handle,
    cfg: EdgeCfg,
    ready: Arc<Mutex<Ready>>,
    log: Arc<dyn Fn(String) + Send + Sync>,
    /// connections opened ahead that the service dropped before any sound
    failures: Arc<AtomicU32>,
    dial: Dial,
    lane: Arc<tokio::sync::Mutex<()>>,
    stopped: tokio::sync::watch::Sender<u64>,
}

/// How the connections to the online voice are kept (config.json edge_*).
#[derive(Debug, Clone, Copy)]
pub struct EdgeCfg {
    /// how long a request may take
    pub timeout: Duration,
    /// a connection older than this is not used
    pub fresh: Duration,
    /// the one kept is replaced when older than this
    pub renew: Duration,
    /// how long after a warm() speech is still expected; a tool call warms again
    pub expected: Duration,
    /// While Live ran, the service dropped connections opened ahead in most sentences (error 10054, 2026-10-28),
    /// never without Live; after this many drops a talk connects anew for each sentence, as before.
    pub give_up: u32,
    /// the wait before keeping a connection fresh again, after a failure and after a success
    pub retry_after: Duration,
    pub recheck: Duration,
}

#[derive(Default)]
struct Ready {
    /// a connection and when it was opened
    socket: Option<(Instant, edge::Socket)>,
    /// speech is expected until then; the connection is kept fresh till then
    wanted_until: Option<Instant>,
    refreshing: bool,
    generation: u64,
}

impl EdgeSynth {
    pub fn new(rt: tokio::runtime::Handle, cfg: EdgeCfg) -> Self {
        let(stopped,_)=tokio::sync::watch::channel(0);
        Self { rt, cfg, ready: Arc::default(), log: Arc::new(|_| {}), failures: Arc::default(),dial:Arc::new(|timeout|Box::pin(edge::connect(timeout))),lane:Arc::default(),stopped }
    }

    /// Where it says which connection a sentence went over.
    pub fn with_log(mut self, log: impl Fn(String) + Send + Sync + 'static) -> Self {
        self.log = Arc::new(log);
        self
    }
}

/// Refreshes an idle connection in the same lane as synthesis. The previous socket is closed before replacement.
async fn refresh(
    ready: Arc<Mutex<Ready>>, cfg: EdgeCfg, dial: Dial,
    lane: Arc<tokio::sync::Mutex<()>>, failures: Arc<AtomicU32>,
    generation: u64, mut stopped: tokio::sync::watch::Receiver<u64>,
) {
    let (timeout, give_up) = (cfg.timeout, cfg.give_up);
    loop {
        {
            let mut r=ready.lock().unwrap();
            if r.generation!=generation {return;}
            if failures.load(Ordering::SeqCst)>=give_up || r.wanted_until.is_none_or(|t|Instant::now()>t) {
                r.socket=None;r.refreshing=false;return;
            }
        }
        let renew=async {
            let _lease=lane.lock().await;
            let old={
                let mut r=ready.lock().unwrap();
                if r.generation!=generation || failures.load(Ordering::SeqCst)>=give_up
                    || r.wanted_until.is_none_or(|t|Instant::now()>t) {return Ok(());}
                if r.socket.as_ref().is_some_and(|(at,_)|at.elapsed()<=cfg.renew) {return Ok(());}
                r.socket.take()
            };
            // Release the old socket before connecting its replacement, never alongside it.
            if let Some((_,mut ws))=old {let _=tokio::time::timeout(timeout,ws.close(None)).await;}
            let ws=dial(timeout).await?;
            let mut r=ready.lock().unwrap();
            if r.generation==generation && failures.load(Ordering::SeqCst)<give_up
                && r.wanted_until.is_some_and(|t|Instant::now()<=t) {
                r.socket=Some((Instant::now(),ws));
            }
            Ok::<(),TtsError>(())
        };
        let pause=tokio::select! {
            _=stopped.changed()=>return,
            result=renew=>if result.is_err(){cfg.retry_after}else{cfg.recheck},
        };
        tokio::select! {_=stopped.changed()=>return,_=tokio::time::sleep(pause)=>{}}
    }
}

impl Synth for EdgeSynth {
    fn synth(&self, req: Request) -> mpsc::Receiver<Result<Vec<u8>, TtsError>> {
        let(tx,rx)=mpsc::channel();
        let (timeout,give_up,fresh)=(self.cfg.timeout,self.cfg.give_up,self.cfg.fresh);
        let(mut stopped,lane)=(self.stopped.subscribe(),self.lane.clone());
        let(failures,log,store,dial)=(self.failures.clone(),self.log.clone(),self.ready.clone(),self.dial.clone());
        self.warm();
        self.rt.spawn(async move {
            let work=async move {
                // Includes connecting, warm sockets and synthesis, not just sending SSML.
                let _lease=lane.lock().await;
                let ahead=failures.load(Ordering::SeqCst)<give_up;
                let ready=store.lock().unwrap().socket.take().filter(|(at,_)|ahead&&at.elapsed()<fresh);
                log(match &ready {
                    Some((at,_))=>format!("over a connection opened {:.1}s ago",at.elapsed().as_secs_f64()),
                    None=>"no connection ready, connecting".into(),
                });
                let mut opened_ahead=ready.is_some();
                let mut ws=match ready {Some((_,ws))=>Ok(ws),None=>dial(timeout).await};
                loop {
                    let(atx,mut chunks)=tokio::sync::mpsc::channel(64);
                    let req2=req.clone();
                    // This future is owned here. Cancelling or losing the receiver drops the socket as well.
                    let speech=async move {match ws {
                        Ok(ws)=>edge::speak(ws,&req2,&atx,timeout).await,
                        Err(error)=>Err(error),
                    }};
                    tokio::pin!(speech);
                    let(mut sounded,mut channel_open)=(false,true);
                    let result=loop {
                        tokio::select! {
                            result=&mut speech=>break result,
                            chunk=chunks.recv(),if channel_open=>match chunk {
                                Some(chunk)=>{
                                    sounded=true;
                                    if tx.send(chunk).is_err(){return;}
                                }
                                None=>channel_open=false,
                            }
                        }
                    };
                    while let Ok(chunk)=chunks.try_recv() {
                        sounded=true;
                        if tx.send(chunk).is_err(){return;}
                    }
                    let error=match result {Ok(())=>return,Err(error)=>error};
                    if opened_ahead&&!sounded {
                        opened_ahead=false;
                        if failures.fetch_add(1,Ordering::SeqCst)+1==give_up {
                            store.lock().unwrap().socket=None;
                            log(format!("connections opened ahead were dropped {give_up} times: one per sentence from now on"));
                        }else{
                            log(format!("the connection opened ahead was dropped ({error}), a new one"));
                        }
                        ws=dial(timeout).await;
                        continue;
                    }
                    let _=tx.send(Err(error));return;
                }
            };
            tokio::select! {_=stopped.changed()=>{},_=work=>{}}
        });
        rx
    }

    fn warm(&self) {
        if self.failures.load(Ordering::SeqCst)>=self.cfg.give_up {return;}
        let mut r=self.ready.lock().unwrap();
        r.wanted_until=r.wanted_until.max(Some(Instant::now()+self.cfg.expected));
        if !r.refreshing {
            r.refreshing=true;
            self.rt.spawn(refresh(self.ready.clone(),self.cfg,self.dial.clone(),
                self.lane.clone(),self.failures.clone(),r.generation,self.stopped.subscribe()));
        }
    }

    fn cancel(&self) {
        let mut r=self.ready.lock().unwrap();
        r.generation=r.generation.wrapping_add(1);
        r.wanted_until=None;r.socket=None;r.refreshing=false;
        self.stopped.send_modify(|generation|*generation=generation.wrapping_add(1));
    }
}

#[derive(Debug, Clone)]
pub struct Voices {
    pub ru: String,
    /// asked when the first voice sends no audio: one voice can fail while another answers
    pub ru_spare: String,
    pub en: String,
}

/// Russian when a third of the letters and more are Cyrillic.
pub fn is_russian(text: &str) -> bool {
    let cyr = text.chars().filter(|c| ('\u{400}'..='\u{4ff}').contains(c)).count();
    cyr * 3 > text.chars().count()
}

impl Voices {
    pub fn for_text(&self, text: &str) -> &str {
        if is_russian(text) {
            &self.ru
        } else {
            &self.en
        }
    }
}

/// What happened, for the log and the latency marks.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// the first audio of a sentence came, this long after the sentence was queued
    FirstAudio(Duration),
    /// a sentence began to sound
    Playing(String),
    Retry {
        attempt: u32,
        why: String,
    },
    Failed(String),
    /// the sentence went silent inside: gaps of the queue or late calls of the card (trace.rs), one line for the log
    Holes(String),
    /// the last queued sentence has this little left to sound (about one synthesis time, see `lead`): the text that
    /// gathered meanwhile may go now, so that it is ready when the sound runs out
    RunningDry,
    /// the last queued sentence has been said or dropped
    Idle,
}

/// Where I cut in: the sentence that was sounding, and those never said.
#[derive(Debug, Clone, PartialEq)]
pub struct Interrupt {
    pub playing: Option<String>,
    pub unplayed: Vec<String>,
    pub at: Instant,
}

struct Item {
    gen: u64,
    text: String,
    cues: Vec<Cue>,
    ready: Vec<ReadyGate>,
    /// what is said by itself while the gates wait long (voice/wait_phrases.json)
    filler: Option<crate::filler::Filler>,
    queued: Instant,
}

struct Clip {
    item: Item,
    chunks: mpsc::Receiver<Option<Vec<u8>>>, // None: the sentence failed or was cut, nothing more comes
}

struct Inner {
    synth: Box<dyn Synth>,
    output: Box<dyn Fn() -> Arc<dyn Output> + Send + Sync>,
    out: Mutex<Option<Arc<dyn Output>>>,
    voices: Voices,
    cfg: SpeakerCfg,
    rate_percent: AtomicI32,
    /// how loud the voice is played, percent of the recording (100: as it is), see `louder`
    volume_percent: AtomicU32,
    /// the voice output off: sentences are dropped, their cues still run
    muted: std::sync::atomic::AtomicBool,
    gen: AtomicU64,
    pending: AtomicUsize,
    texts: Mutex<VecDeque<Item>>,
    texts_cv: Condvar,
    clips: Mutex<VecDeque<Clip>>,
    clips_cv: Condvar,
    now_playing: Mutex<Option<String>>,
    interrupt: Mutex<Option<Interrupt>>,
    recent: Mutex<Vec<(Instant, String)>>,
    last_activity: Mutex<Instant>,
    /// the last synthesis times, seconds from a sentence queued to its first audio: a sliding window
    latencies: Mutex<VecDeque<f64>>,
    /// how the synthesis time is estimated, see `Lead`; none: the next piece is not asked for ahead
    lead: Mutex<Option<Lead>>,
    on_event: Box<dyn Fn(Event) + Send + Sync>,
}

/// How many sentences are synthesised ahead of the one playing. One: three at once made the service answer 6
/// sentences of 13 with no audio (2026-10-26).
const AHEAD: usize = 1;

/// When the next piece is asked for (config.json `drain_lead`): before the sound runs out by the synthesis time of a
/// sliding window of the last pieces, its longest ("guarded") or its median, as the load times of the offloading
/// calibration in wan-dit-lab, plus a spare.
#[derive(Debug, Clone, PartialEq)]
pub struct Lead {
    pub guarded: bool,
    pub window: usize,
    /// before any measurement
    pub default_s: f64,
    pub spare_s: f64,
}

impl Lead {
    fn of(&self, window: &VecDeque<f64>) -> f64 {
        if window.is_empty() {
            return self.default_s;
        }
        let mut v: Vec<f64> = window.iter().copied().collect();
        v.sort_by(|a, b| a.total_cmp(b));
        let t = if self.guarded { v[v.len() - 1] } else { v[v.len() / 2] };
        t + self.spare_s
    }
}

/// Scales the samples to `percent` of their level; what goes over full scale is cut, not wrapped.
fn louder(samples: &mut [f32], percent: u32) {
    if percent == 100 {
        return;
    }
    let gain = percent as f32 / 100.0;
    for x in samples {
        *x = (*x * gain).clamp(-1.0, 1.0);
    }
}
/// How the speaker plays (config.json rate_percent and speaker_*).
#[derive(Debug, Clone, Copy)]
pub struct SpeakerCfg {
    /// the speed at start, percent over the recording
    pub rate_percent: i32,
    /// how many times a sentence is asked of the service (the spare voice from the second on)
    pub attempts: u32,
    /// what was said lately is kept this long, s, to tell its echo
    pub said_keep_s: f64,
    /// where I cut in is kept this long, s, for "go on"
    pub interrupt_keep_s: f64,
    /// the echo of the room after the last word is played this long, fading, s
    pub echo_tail_s: f64,
    /// a debugging trace: each sentence with holes in its sound writes one line to the log (trace.rs)
    pub sound_trace: bool,
}

#[derive(Clone)]
pub struct Speaker(Arc<Inner>);

impl Speaker {
    /// output: opens the speakers when the first sentence needs them, again after a change of the default output.
    pub fn new(
        synth: Box<dyn Synth>,
        output: Box<dyn Fn() -> Arc<dyn Output> + Send + Sync>,
        voices: Voices,
        cfg: SpeakerCfg,
        on_event: Box<dyn Fn(Event) + Send + Sync>,
    ) -> Self {
        let inner = Arc::new(Inner {
            synth,
            output,
            out: Mutex::new(None),
            voices,
            cfg,
            rate_percent: AtomicI32::new(cfg.rate_percent),
            volume_percent: AtomicU32::new(100),
            muted: std::sync::atomic::AtomicBool::new(false),
            gen: AtomicU64::new(0),
            pending: AtomicUsize::new(0),
            texts: Mutex::new(VecDeque::new()),
            texts_cv: Condvar::new(),
            clips: Mutex::new(VecDeque::new()),
            clips_cv: Condvar::new(),
            now_playing: Mutex::new(None),
            interrupt: Mutex::new(None),
            recent: Mutex::new(Vec::new()),
            last_activity: Mutex::new(Instant::now()),
            latencies: Mutex::new(VecDeque::new()),
            lead: Mutex::new(None),
            on_event,
        });
        let s = inner.clone();
        thread::Builder::new().name("synth".into()).spawn(move || synth_loop(&s)).unwrap();
        let s = inner.clone();
        thread::Builder::new().name("play".into()).spawn(move || play_loop(&s)).unwrap();
        Self(inner)
    }

    pub fn set_rate(&self, percent: i32) {
        self.0.rate_percent.store(percent, Ordering::Relaxed);
    }

    /// The loudness of the voice from now on (the sentence being played too), percent: 100 as recorded, 0 silent.
    /// How far ahead of the end of the sound the next piece is asked for (config.json drain_lead).
    pub fn set_lead(&self, lead: Lead) {
        *self.0.lead.lock().unwrap() = Some(lead);
    }

    pub fn set_volume(&self, percent: u32) {
        self.0.volume_percent.store(percent, Ordering::Relaxed);
    }

    /// Daimo's voice output off (true) or on: off, a sentence is not said, what waits on it (its cues) still happens.
    pub fn set_muted(&self, muted: bool) {
        self.0.muted.store(muted, Ordering::SeqCst);
    }

    pub fn is_muted(&self) -> bool {
        self.0.muted.load(Ordering::SeqCst)
    }

    /// Queues a sentence. Cues with nothing to say, while nothing is queued, are done at once.
    pub fn say(&self, text: &str, cues: Vec<Cue>) {
        self.say_when_ready(text, cues, vec![]);
    }

    pub fn say_when_ready(&self, text: &str, cues: Vec<Cue>, ready: Vec<ReadyGate>) {
        self.say_when_ready_or_fill(text, cues, ready, None);
    }

    /// As `say_when_ready`; while the gates wait long, `filler` says its phrases ("Открываю wan-dit-lab.").
    pub fn say_when_ready_or_fill(&self, text: &str, mut cues: Vec<Cue>, ready: Vec<ReadyGate>, filler: Option<crate::filler::Filler>) {
        let muted = self.is_muted();
        let text = if muted { String::new() } else { text.trim().to_string() };
        let filler = filler.filter(|_| !muted);
        if ready.is_empty() && !cues.is_empty() && self.0.pending.load(Ordering::SeqCst) == 0 && text.is_empty() {
            for c in cues.drain(..) {
                c();
            }
            (self.0.on_event)(Event::Idle);
        }
        if text.is_empty() && cues.is_empty() && ready.is_empty() {
            return;
        }
        if !text.is_empty() {
            let mut r = self.0.recent.lock().unwrap();
            r.retain(|(t, _)| t.elapsed().as_secs_f64() < self.0.cfg.said_keep_s);
            r.push((Instant::now(), text.clone()));
        }
        self.0.pending.fetch_add(1, Ordering::SeqCst);
        let item = Item { gen: self.0.gen.load(Ordering::SeqCst), text, cues, ready, filler, queued: Instant::now() };
        self.0.texts.lock().unwrap().push_back(item);
        self.0.texts_cv.notify_one();
    }

    /// A sentence is soon to come (a message went to the model, it is using a tool): the voice gets ready for it.
    pub fn warm(&self) {
        self.0.synth.warm();
    }

    /// F9 on: loads the voice model in the background, side by side with the recognition engine.
    pub fn load_model(&self) {
        self.0.synth.load_model();
    }

    /// F9 off: the voice model leaves the memory.
    pub fn unload_model(&self) {
        self.0.synth.unload_model();
    }

    pub fn is_speaking(&self) -> bool {
        self.0.pending.load(Ordering::SeqCst) > 0
    }

    /// How many sentences are being said or wait for their turn.
    pub fn pending(&self) -> usize {
        self.0.pending.load(Ordering::SeqCst) as usize
    }

    pub fn now_playing(&self) -> Option<String> {
        self.0.now_playing.lock().unwrap().clone()
    }

    /// What the tutor said in the last `within`, oldest first: a phrase made of it is its own echo.
    pub fn recent(&self, within: Duration) -> Vec<String> {
        self.0.recent.lock().unwrap().iter().filter(|(t, _)| t.elapsed() < within).map(|(_, s)| s.clone()).collect()
    }

    /// Since when nothing has been said or queued.
    pub fn quiet_for(&self) -> Duration {
        if self.is_speaking() {
            Duration::ZERO
        } else {
            self.0.last_activity.lock().unwrap().elapsed()
        }
    }

    /// Silences the speech and drops everything queued. note: remember where I cut in, for the next message.
    pub fn stop(&self, note: bool) {
        let s = &self.0;
        s.gen.fetch_add(1, Ordering::SeqCst);
        s.synth.cancel();
        let mut unplayed = Vec::new();
        for clip in s.clips.lock().unwrap().drain(..) {
            unplayed.push(clip.item.text);
            done(s);
        }
        for item in s.texts.lock().unwrap().drain(..) {
            unplayed.push(item.text);
            done(s);
        }
        unplayed.retain(|t| !t.is_empty());
        if let Some(out) = s.out.lock().unwrap().as_ref() {
            out.clear(); // silent now, not when the player next looks
        }
        let playing = s.now_playing.lock().unwrap().clone();
        if note && (playing.is_some() || !unplayed.is_empty()) {
            *s.interrupt.lock().unwrap() = Some(Interrupt { playing, unplayed, at: Instant::now() });
        }
        s.clips_cv.notify_all();
    }

    /// Where I last cut in, once, if it was in the last three minutes.
    pub fn pop_interrupt(&self) -> Option<Interrupt> {
        self.0.interrupt.lock().unwrap().take().filter(|i| i.at.elapsed().as_secs_f64() < self.0.cfg.interrupt_keep_s)
    }
}

fn done(s: &Inner) {
    *s.last_activity.lock().unwrap() = Instant::now();
    if s.pending.fetch_sub(1, Ordering::SeqCst) == 1 {
        (s.on_event)(Event::Idle);
    }
}

fn synth_loop(s: &Arc<Inner>) {
    loop {
        let item = {
            let mut q = s.texts.lock().unwrap();
            loop {
                if let Some(i) = q.pop_front() {
                    break i;
                }
                q = s.texts_cv.wait(q).unwrap();
            }
        };
        if item.gen != s.gen.load(Ordering::SeqCst) {
            done(s);
            continue;
        }
        // wait for room: the sentence synthesised ahead is the next to play, no further
        {
            let mut c = s.clips.lock().unwrap();
            while c.len() >= AHEAD && item.gen == s.gen.load(Ordering::SeqCst) {
                c = s.clips_cv.wait_timeout(c, Duration::from_millis(50)).unwrap().0;
            }
        }
        if item.gen != s.gen.load(Ordering::SeqCst) {
            done(s);
            continue;
        }
        let (tx, rx) = mpsc::channel();
        let (gen, text, queued) = (item.gen, item.text.clone(), item.queued);
        s.clips.lock().unwrap().push_back(Clip { item, chunks: rx });
        s.clips_cv.notify_all();
        if text.is_empty() {
            let _ = tx.send(None);
            continue;
        }
        // one request at a time: two at once (this one still streaming, the next begun) made the service drop
        // connections; the player already has this clip and plays it as it fills
        fill(s, gen, &text, queued, &tx);
    }
}

type Chunks = mpsc::Receiver<Result<Vec<u8>, TtsError>>;

/// The first answer to a request, waited for in short steps so that a cut-in lets go at once. None: I cut in.
/// Only one request is ever open: a second one alongside, to race a slow answer, made the service drop both
/// connections (error 10054) in five sentences of eight (2026-10-27).
fn first_answer(s: &Inner, gen: u64, req: &Request) -> Option<(Result<Vec<u8>, TtsError>, Chunks)> {
    let rx = s.synth.synth(req.clone());
    loop {
        if gen != s.gen.load(Ordering::SeqCst) {
            return None;
        }
        match rx.recv_timeout(Duration::from_millis(20)) {
            Ok(first) => return Some((first, rx)),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return Some((Err(TtsError::NoAudio), rx)),
        }
    }
}

/// Asks the service for one sentence and passes its chunks on, again with the spare voice when it sends nothing.
fn fill(s: &Inner, gen: u64, text: &str, queued: Instant, tx: &mpsc::Sender<Option<Vec<u8>>>) {
    for attempt in 1..=s.cfg.attempts {
        let mut voice = s.voices.for_text(text).to_string();
        if attempt > 1 && voice == s.voices.ru {
            voice = s.voices.ru_spare.clone();
        }
        // every voice speaks at its normal speed: the speed is made while playing, by crate::stretch
        let req = Request { text: text.to_string(), voice, rate_percent: 0 };
        // the synthesis alone, from this request to its first audio: the wait in the queue behind the clip that is
        // playing is not the speech service's latency, and would make the drain lead as long as a whole clip
        let asked = Instant::now();
        let Some((first, rest)) = first_answer(s, gen, &req) else {
            let _ = tx.send(None);
            return;
        };
        let failure = match first {
            Err(e) => Some(e),
            Ok(data) => {
                let took = queued.elapsed();
                {
                    let mut w = s.latencies.lock().unwrap();
                    w.push_back(asked.elapsed().as_secs_f64());
                    let keep = s.lead.lock().unwrap().as_ref().map_or(1, |l| l.window.max(1));
                    while w.len() > keep {
                        w.pop_front();
                    }
                }
                (s.on_event)(Event::FirstAudio(took));
                if tx.send(Some(data)).is_err() {
                    return;
                }
                let mut failure = None;
                for chunk in rest {
                    if gen != s.gen.load(Ordering::SeqCst) {
                        let _ = tx.send(None);
                        return;
                    }
                    match chunk {
                        Ok(data) => {
                            if tx.send(Some(data)).is_err() {
                                return;
                            }
                        }
                        Err(e) => failure = Some(e),
                    }
                }
                if let Some(e) = failure {
                    // part of it was already played: asking again would say it twice
                    (s.on_event)(Event::Failed(e.to_string()));
                }
                break;
            }
        };
        let why = failure.map_or(TtsError::NoAudio.to_string(), |e| e.to_string());
        if attempt == s.cfg.attempts {
            (s.on_event)(Event::Failed(why));
        } else {
            // nothing played yet, so asking again cannot say a sentence twice
            (s.on_event)(Event::Retry { attempt: attempt + 1, why });
        }
    }
    let _ = tx.send(None);
}

fn play_loop(s: &Arc<Inner>) {
    // when the last piece stopped sounding, its answer and the pause it ends with
    let mut last_end: Option<(Instant, u64, u64)> = None;
    loop {
        let clip = {
            let mut q = s.clips.lock().unwrap();
            loop {
                if let Some(c) = q.pop_front() {
                    break c;
                }
                q = s.clips_cv.wait(q).unwrap();
            }
        };
        s.clips_cv.notify_all(); // room for the next sentence to be synthesised
        let Clip { item, chunks } = clip;
        let gen = item.gen;
        let said = item.text.clone();
        let live = || item.gen == s.gen.load(Ordering::SeqCst);
        // the first chunk, waited for in short steps so that a cut-in lets go at once
        let first = loop {
            if !live() {
                break None;
            }
            match chunks.recv_timeout(Duration::from_millis(20)) {
                Ok(c) => break c,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => break None,
            }
        };
        let mut cues = Some(item.cues);
        let mut ready = Some(item.ready);
        let mut filler = item.filler;
        if live() && item.text.is_empty() && !run_ready_gates(s,gen,ready.take().unwrap_or_default(),filler.take()) {
            done(s);
            continue;
        }
        if live() && item.text.is_empty() {
            for cue in cues.take().unwrap_or_default() {
                cue();
            }
        }
        if let (Some(first), true) = (first, live()) {
            // ready before the pause of the last piece is over: wait it out, as between marks inside one piece
            if let Some((at, g, ms)) = last_end.take() {
                let pause = Duration::from_millis(ms);
                if g == gen && at.elapsed() < pause {
                    thread::sleep(pause - at.elapsed());
                }
            }
            let out = {
                let mut slot = s.out.lock().unwrap();
                if slot.as_ref().is_some_and(|o| !o.is_current()) {
                    *slot = None; // unplugged, or headphones put on: the output that is there now
                }
                slot.get_or_insert_with(|| (s.output)()).clone()
            };
            let (btx, brx) = mpsc::channel();
            let _ = btx.send(first);
            let forward = thread::spawn(move || {
                for c in chunks.iter().map_while(|c| c) {
                    if btx.send(c).is_err() {
                        break;
                    }
                }
            });
            let mut resampler: Option<Resampler> = None;
            let speed = 1.0 + f64::from(s.rate_percent.load(Ordering::Relaxed)) / 100.0;
            let mut stretch: Option<crate::stretch::Stretch> = None;
            let mut stretched: Vec<f32> = Vec::new();
            let mut eq: Option<crate::eq::VoiceEq> = None;
            let mut eqbuf: Vec<f32> = Vec::new();
            let mut stream_rate = 24_000u32;
            // the trace of this sentence's sound: holes inside it go to the log (trace.rs)
            let (mut gaps, traced) = (crate::trace::Gaps::default(), Instant::now());
            let _ = out.take_late();
            let mut buf = Vec::new();
            let s2 = s.clone();
            let reader = ChannelReader::new(brx).until(move || gen != s2.gen.load(Ordering::SeqCst));
            let decoded = decode_mp3_rated(reader, |x, rate| {
                if gen != s.gen.load(Ordering::SeqCst) {
                    return false;
                }
                stream_rate = rate;
                buf.clear();
                eqbuf.clear();
                eqbuf.extend_from_slice(x);
                if VOICE_EQ {
                    eq.get_or_insert_with(|| crate::eq::VoiceEq::new(rate)).process(&mut eqbuf);
                }
                stretched.clear();
                stretch.get_or_insert_with(|| crate::stretch::Stretch::new(rate, speed)).push(&eqbuf, &mut stretched);
                resampler.get_or_insert_with(|| Resampler::new(rate, out.rate())).push(&stretched, &mut buf);
                if !buf.is_empty() {
                    if let Some(gates)=ready.take() {
                        if !run_ready_gates(s,gen,gates,filler.take()) { return false; }
                    }
                    if !live() { return false; }
                    if let Some(cues) = cues.take() {
                        for cue in cues {
                            cue();
                        }
                        if !live() {return false;}
                        *s.now_playing.lock().unwrap() = Some(item.text.clone());
                        (s.on_event)(Event::Playing(item.text.clone()));
                    }
                }
                louder(&mut buf, s.volume_percent.load(Ordering::Relaxed));
                out.push(&buf);
                if !buf.is_empty() {
                    gaps.pushed(traced.elapsed().as_secs_f64(), out.queued());
                }
                true
            });
            if let Err(why)=decoded {if live() {(s.on_event)(Event::Failed(why));}}
            else if live() {
                // the last window the stretch still holds
                if let (Some(st), Some(r), true) = (stretch.as_mut(), resampler.as_mut(), cues.is_none()) {
                    let (mut rest, mut b) = (Vec::new(), Vec::new());
                    st.finish(&mut rest);
                    r.push(&rest, &mut b);
                    louder(&mut b, s.volume_percent.load(Ordering::Relaxed));
                    out.push(&b);
                }
                // the echo still rings after the last word: play its tail, fading
                if let (Some(e), Some(r)) = (eq.as_mut(), resampler.as_mut()) {
                    buf.clear();
                    let tail = e.tail(stream_rate, s.cfg.echo_tail_s as _);
                    r.push(&tail, &mut buf);
                    louder(&mut buf, s.volume_percent.load(Ordering::Relaxed));
                    out.push(&buf);
                }
            }
            let mut checked = Instant::now();
            let mut dry = false;
            while out.queued() > 0.0 && gen == s.gen.load(Ordering::SeqCst) {
                if !dry && s.texts.lock().unwrap().is_empty() && s.clips.lock().unwrap().is_empty() {
                    let lead = s.lead.lock().unwrap().clone();
                    if lead.is_some_and(|l| out.queued() <= l.of(&s.latencies.lock().unwrap())) {
                        dry = true; // once per sentence: the next piece is asked for, not waited on
                        (s.on_event)(Event::RunningDry);
                    }
                }
                thread::sleep(Duration::from_millis(10));
                if checked.elapsed() > Duration::from_millis(250) {
                    checked = Instant::now();
                    if !out.is_current() {
                        out.clear(); // the device is gone: what it holds will never play
                        break;
                    }
                }
            }
            if gen != s.gen.load(Ordering::SeqCst) {
                out.clear(); // cut in: what is still queued is not heard
            } else if let Some(line) = s.cfg.sound_trace.then_some(()).and_then(|_| crate::trace::line(&gaps, &out.take_late(), speed, traced.elapsed().as_secs_f64())) {
                (s.on_event)(Event::Holes(line));
            }
            drop(forward);
            *s.now_playing.lock().unwrap() = None;
            // the pause the piece ends with, at the speed of the voice
            let speed = 1.0 + f64::from(s.rate_percent.load(Ordering::Relaxed)) / 100.0;
            let pause = f64::from(crate::pauses::after_text(&said)) / speed.max(0.1);
            last_end = Some((Instant::now(), gen, pause.round() as u64));
        }
        done(s);
    }
}

fn run_ready_gates(s: &Arc<Inner>, gen: u64, gates: Vec<ReadyGate>, mut filler: Option<crate::filler::Filler>) -> bool {
    for gate in gates {
        if gen != s.gen.load(Ordering::SeqCst) {return false;}
        let result = match filler.as_mut() {
            None => gate(&||gen!=s.gen.load(Ordering::SeqCst)),
            // the gate waits in its own thread; meanwhile its phrases are said, after silences of the configured length
            Some(f) => {
                let s2 = s.clone();
                let waiting = thread::spawn(move || gate(&||gen!=s2.gen.load(Ordering::SeqCst)));
                let mut quiet = Instant::now();
                while !waiting.is_finished() {
                    thread::sleep(f.tick());
                    if let Some(phrase) = f.due(quiet.elapsed(), crate::filler::seed()) {
                        play_now(s, gen, &phrase, f.tick());
                        quiet = Instant::now();
                    }
                }
                waiting.join().unwrap_or_else(|_| Err("the command panicked".into()))
            }
        };
        if let Err(why)=result {
            if gen==s.gen.load(Ordering::SeqCst) {(s.on_event)(Event::Failed(why));}
            return false;
        }
    }
    gen==s.gen.load(Ordering::SeqCst)
}

/// Says `text` at once, outside the queue (whose head is waiting): synthesised, at the voice's speed and loudness,
/// and waited out.
fn play_now(s: &Arc<Inner>, gen: u64, text: &str, poll: Duration) {
    let (tx, rx) = mpsc::channel();
    fill(s, gen, text, Instant::now(), &tx);
    drop(tx);
    let (btx, brx) = mpsc::channel();
    for chunk in rx.iter().map_while(|c| c) {
        let _ = btx.send(chunk);
    }
    drop(btx);
    let out = {
        let mut slot = s.out.lock().unwrap();
        slot.get_or_insert_with(|| (s.output)()).clone()
    };
    let speed = 1.0 + f64::from(s.rate_percent.load(Ordering::Relaxed)) / 100.0;
    let (mut stretch, mut resampler): (Option<crate::stretch::Stretch>, Option<Resampler>) = (None, None);
    let (mut stretched, mut buf) = (Vec::new(), Vec::new());
    let _ = decode_mp3_rated(ChannelReader::new(brx), |x, rate| {
        if gen != s.gen.load(Ordering::SeqCst) {
            return false;
        }
        stretched.clear();
        buf.clear();
        stretch.get_or_insert_with(|| crate::stretch::Stretch::new(rate, speed)).push(x, &mut stretched);
        resampler.get_or_insert_with(|| Resampler::new(rate, out.rate())).push(&stretched, &mut buf);
        louder(&mut buf, s.volume_percent.load(Ordering::Relaxed));
        out.push(&buf);
        true
    });
    while out.queued() > 0.0 && gen == s.gen.load(Ordering::SeqCst) {
        thread::sleep(poll);
    }
}

#[cfg(test)]
mod connection_tests {
    use super::*;
    use futures_util::StreamExt;
    use std::sync::atomic::AtomicBool;
    struct Active(Arc<AtomicUsize>);
    impl Drop for Active {fn drop(&mut self){self.0.fetch_sub(1,Ordering::SeqCst);}}
    fn request()->Request {Request{text:"test".into(),voice:"unused".into(),rate_percent:0}}
    /// The settings the tests were written for: the standard config of 2026-11-21.
    fn edge_cfg(timeout:Duration)->EdgeCfg {
        EdgeCfg{timeout,fresh:Duration::from_secs(20),renew:Duration::from_secs(10),expected:Duration::from_secs(60),
            give_up:2,retry_after:Duration::from_secs(1),recheck:Duration::from_millis(250)}
    }

    #[tokio::test]
    async fn warming_during_synthesis_opens_no_spare_and_cancel_closes_the_socket() {
        let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url=format!("ws://{}",listener.local_addr().unwrap());
        let accepted=Arc::new(AtomicUsize::new(0));let seen=accepted.clone();
        let started=Arc::new(tokio::sync::Notify::new());let began=started.clone();
        let closed=Arc::new(AtomicBool::new(false));let ended=closed.clone();
        tokio::spawn(async move {
            while let Ok((stream,_))=listener.accept().await {
                seen.fetch_add(1,Ordering::SeqCst);
                let(began,ended)=(began.clone(),ended.clone());
                tokio::spawn(async move {
                    let mut ws=tokio_tungstenite::accept_async(stream).await.unwrap();
                    while let Some(Ok(message))=ws.next().await {
                        if message.to_text().is_ok_and(|text|text.contains("Path:ssml")) {began.notify_one();}
                    }
                    ended.store(true,Ordering::SeqCst);
                });
            }
        });
        let mut synth=EdgeSynth::new(tokio::runtime::Handle::current(),edge_cfg(Duration::from_secs(2)));
        synth.dial=Arc::new(move |_|{let url=url.clone();Box::pin(async move {
            tokio_tungstenite::connect_async(url).await.map(|(ws,_)|ws).map_err(TtsError::from)
        })});
        let audio=synth.synth(request());
        tokio::time::timeout(Duration::from_secs(2),started.notified()).await.unwrap();
        synth.warm();tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(accepted.load(Ordering::SeqCst),1,"do not open another socket while a sentence is pending");
        synth.cancel();
        tokio::time::timeout(Duration::from_secs(1),async {
            while !closed.load(Ordering::SeqCst) {tokio::time::sleep(Duration::from_millis(1)).await;}
        }).await.expect("cancel drops the real websocket, not just the audio receiver");
        assert!(matches!(audio.try_recv(),Err(mpsc::TryRecvError::Disconnected)));
    }

    #[tokio::test]
    async fn warming_and_two_requests_share_one_connection_lane() {
        let current=Arc::new(AtomicUsize::new(0));let peak=Arc::new(AtomicUsize::new(0));
        let mut synth=EdgeSynth::new(tokio::runtime::Handle::current(),edge_cfg(Duration::from_secs(1)));
        let(c,p)=(current.clone(),peak.clone());
        synth.dial=Arc::new(move |_|{
            let(c,p)=(c.clone(),p.clone());
            Box::pin(async move {
                let n=c.fetch_add(1,Ordering::SeqCst)+1;p.fetch_max(n,Ordering::SeqCst);let _active=Active(c);
                tokio::time::sleep(Duration::from_millis(20)).await;Err(TtsError::NoAudio)
            })
        });
        synth.warm();let a=synth.synth(request());let b=synth.synth(request());
        tokio::time::sleep(Duration::from_millis(150)).await;
        assert!(a.try_recv().is_ok()&&b.try_recv().is_ok());
        assert_eq!(peak.load(Ordering::SeqCst),1,"no extra connection during warming or synthesis");
        synth.cancel();
    }

    #[tokio::test]
    async fn disabling_warming_stops_an_already_scheduled_worker() {
        let calls=Arc::new(AtomicUsize::new(0));let c=calls.clone();
        let mut synth=EdgeSynth::new(tokio::runtime::Handle::current(),edge_cfg(Duration::from_secs(1)));
        synth.dial=Arc::new(move |_|{c.fetch_add(1,Ordering::SeqCst);Box::pin(async{Err(TtsError::NoAudio)})});
        synth.warm();synth.failures.store(edge_cfg(Duration::ZERO).give_up,Ordering::SeqCst);
        tokio::time::sleep(Duration::from_millis(30)).await;
        assert_eq!(calls.load(Ordering::SeqCst),0);
        assert!(!synth.ready.lock().unwrap().refreshing);
    }

    #[tokio::test]
    async fn interruption_cancels_connections_including_a_pending_dial() {
        let current=Arc::new(AtomicUsize::new(0));let c=current.clone();
        let mut synth=EdgeSynth::new(tokio::runtime::Handle::current(),edge_cfg(Duration::from_secs(10)));
        synth.dial=Arc::new(move |_|{let c=c.clone();Box::pin(async move {
            c.fetch_add(1,Ordering::SeqCst);let _active=Active(c);
            std::future::pending::<Result<edge::Socket,TtsError>>().await
        })});
        let audio=synth.synth(request());tokio::time::sleep(Duration::from_millis(10)).await;
        assert_eq!(current.load(Ordering::SeqCst),1);
        synth.cancel();tokio::time::sleep(Duration::from_millis(30)).await;
        assert_eq!(current.load(Ordering::SeqCst),0,"do not leave an old connection alive after interruption");
        assert!(matches!(audio.try_recv(),Err(mpsc::TryRecvError::Disconnected)));
    }
}

#[cfg(test)]
mod lead_tests {
    use super::*;

    #[test]
    fn the_lead_is_the_longest_or_the_median_synthesis_of_the_window() {
        let lead = Lead { guarded: true, window: 8, default_s: 0.3, spare_s: 0.05 };
        let mut w = VecDeque::new();
        assert_eq!(lead.of(&w), 0.3, "no measurement yet");
        w.extend([0.10, 0.40, 0.20]);
        assert!((lead.of(&w) - 0.45).abs() < 1e-9, "guarded: the longest");
        assert!((Lead { guarded: false, ..lead }.of(&w) - 0.25).abs() < 1e-9, "median");
    }
}
