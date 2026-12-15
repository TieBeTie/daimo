use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_TRANSCRIPTION_ID: AtomicU64 = AtomicU64::new(1);

/// When a phrase the end-of-turn net called unfinished goes out all the same, seconds of silence
/// (config.json turn_wait_ms). A phrase the net calls finished goes at once.
#[derive(Debug, Clone, Copy)]
pub struct Pauses {
    pub wait: f64,
}

/// Seconds of audio kept before the first voice: the detector hears a word a little after it begins.
const PREROLL: f64 = 0.6;

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// recognise the audio from..to (seconds on the caller's clock) and answer with [`Endpointer::transcribed`]
    Transcribe { id: u64, from: f64, to: f64 },
    /// ask the end-of-turn net whether the audio from..to ends a finished phrase, answer with [`Endpointer::judged`]
    Judge { id: u64, from: f64, to: f64 },
    /// recognised, but it sounds unfinished: waiting for a longer pause
    Held { text: String },
    /// the phrase is over; voice_end: when my voice was last heard
    Send { text: String, from: f64, to: f64, voice_end: f64 },
    /// there was voice, but nothing was recognised in it
    Dropped,
}

#[derive(Debug)]
enum Spec {
    None,
    Pending(u64),
    Ready(String),
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Judgement {
    None,
    Pending(u64),
    Finished(bool),
}

/// Decides when my phrase is over. At the first silence after my voice the phrase is recognised and the end-of-turn
/// net is asked at once: a phrase it calls finished goes as soon as its text is there, an unfinished one after
/// `wait` seconds of silence. My voice again forgets both.
#[derive(Debug)]
pub struct Endpointer {
    p: Pauses,
    heard: bool,
    from: f64,
    last_voice: f64,
    spec: Spec,
    judgement: Judgement,
    held: Option<String>,
    now: f64,
    forced: Option<(u64, f64)>,
}

impl Endpointer {
    pub fn new(p: Pauses) -> Self {
        Self {
            p,
            heard: false,
            from: 0.0,
            last_voice: 0.0,
            spec: Spec::None,
            judgement: Judgement::None,
            held: None,
            now: 0.0,
            forced: None,
        }
    }

    /// The pause chosen now: it holds for the phrase being said too.
    pub fn set_pauses(&mut self, p: Pauses) {
        self.p = p;
    }

    /// Whether a phrase of mine has been heard and is waiting for its pause (the tray shows it).
    pub fn holding(&self) -> bool {
        self.held.is_some()
    }

    /// Whether I have begun a phrase that is not sent yet: the tutor then gives way at once when it starts to speak.
    pub fn in_phrase(&self) -> bool {
        self.heard
    }

    /// Where the audio of the phrase being heard begins (seconds on the caller's clock): older audio may go.
    pub fn phrase_start(&self) -> f64 {
        self.from
    }

    /// A phrase that began at `from`, before the detector here saw it: I cut in over the tutor, and my first words
    /// were heard by the barge-in check.
    pub fn begin(&mut self, from: f64, now: f64) {
        self.reset(from);
        self.heard = true;
        self.last_voice = now;
        self.now = now;
    }

    /// Forgets the phrase so far: the tutor was speaking and this was its own voice.
    pub fn reset(&mut self, now: f64) {
        self.heard = false;
        self.from = now;
        self.spec = Spec::None;
        self.judgement = Judgement::None;
        self.held = None;
        self.forced = None;
    }

    pub fn tick(&mut self, now: f64, voiced: bool) -> Vec<Event> {
        self.now = now;
        if !self.heard {
            if !voiced {
                self.from = self.from.max(now - PREROLL);
                return Vec::new();
            }
            self.heard = true;
        }
        if self.forced.is_some() {
            if voiced { self.last_voice = now; }
            return Vec::new();
        }
        if voiced {
            self.last_voice = now;
            self.spec = Spec::None;
            self.judgement = Judgement::None;
            self.held = None;
            return Vec::new();
        }
        let mut out = Vec::new();
        if self.held.is_none() && matches!(self.spec, Spec::None) {
            out.push(self.transcribe(now));
            out.extend(self.judge(now));
        }
        out.extend(self.decide());
        out
    }

    /// The microphone is closed: the phrase is over whatever pause followed it. A text already there goes out at once,
    /// otherwise the whole phrase is recognised and goes out with its answer ([`Self::transcribed`]).
    pub fn finish(&mut self, now: f64) -> Vec<Event> {
        self.now = now;
        if !self.heard {
            return Vec::new();
        }
        let ready = match (&self.held, &self.spec) {
            (Some(t), _) if self.forced.is_none() => Some(t.clone()),
            (None, Spec::Ready(t)) if self.forced.is_none() && self.last_voice <= now => Some(t.clone()),
            _ => None,
        };
        if let Some(text) = ready {
            let ev = if text.trim().is_empty() {
                Event::Dropped
            } else {
                Event::Send { text, from: self.from, to: now, voice_end: self.last_voice }
            };
            self.reset(now);
            return vec![ev];
        }
        let event = self.transcribe(now);
        if let Event::Transcribe { id, to, .. } = event {
            self.forced = Some((id, to));
        }
        vec![event]
    }

    /// The text of a transcription this endpointer asked for. An answer about audio I have since gone on from is
    /// dropped.
    pub fn transcribed(&mut self, now: f64, id: u64, text: String) -> Vec<Event> {
        if let Some((forced_id, end)) = self.forced {
            if forced_id != id { return Vec::new(); }
            let from = self.from;
            let last_voice = self.last_voice;
            self.reset(end);
            if last_voice > end {
                self.heard = true;
                self.last_voice = last_voice;
            }
            self.now = now;
            return if text.trim().is_empty() { vec![Event::Dropped] } else {
                vec![Event::Send { text, from, to: end, voice_end: last_voice.min(end) }]
            };
        }
        if !matches!(self.spec, Spec::Pending(p) if p == id) {
            return Vec::new();
        }
        self.now = self.now.max(now);
        self.spec = Spec::Ready(text);
        self.decide()
    }

    fn silence(&self) -> f64 {
        self.now - self.last_voice
    }

    /// The answer of the end-of-turn net to [`Event::Judge`] `id`: whether it heard a finished phrase. An answer
    /// about audio I have since gone on from is dropped.
    pub fn judged(&mut self, now: f64, id: u64, finished: bool) -> Vec<Event> {
        if self.judgement != Judgement::Pending(id) {
            return Vec::new();
        }
        self.now = self.now.max(now);
        self.judgement = Judgement::Finished(finished);
        self.decide()
    }

    /// The net hears the phrase from its start to the silence now (it keeps the last 8 s itself).
    fn judge(&mut self, to: f64) -> Vec<Event> {
        let id = NEXT_TRANSCRIPTION_ID.fetch_add(1, Ordering::Relaxed);
        self.judgement = Judgement::Pending(id);
        vec![Event::Judge { id, from: self.from, to }]
    }

    fn transcribe(&mut self, to: f64) -> Event {
        let id = NEXT_TRANSCRIPTION_ID.fetch_add(1, Ordering::Relaxed);
        self.spec = Spec::Pending(id);
        Event::Transcribe { id, from: self.from, to }
    }

    /// Sends the phrase once its text is there and the net called it finished, or the silence reached `wait`.
    fn decide(&mut self) -> Vec<Event> {
        let text = match (&self.held, &self.spec) {
            (Some(t), _) | (None, Spec::Ready(t)) => t.clone(),
            _ => return Vec::new(),
        };
        if text.trim().is_empty() {
            self.reset(self.now);
            return vec![Event::Dropped];
        }
        let finished = self.judgement == Judgement::Finished(true);
        if !finished && self.silence() < self.p.wait {
            if self.held.is_none() {
                self.held = Some(text.clone());
                return vec![Event::Held { text }];
            }
            return Vec::new();
        }
        let ev = Event::Send { text, from: self.from, to: self.now, voice_end: self.last_voice };
        self.reset(self.now);
        vec![ev]
    }
}
