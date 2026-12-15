use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::LazyLock;

use regex::Regex;

use crate::{Action, Chunker, Marker, MarkerFilter, Piece};

/// A waiting `[[goto]]` inside the speech: its number between two private-use characters.
static CUE: LazyLock<Regex> = LazyLock::new(|| Regex::new("\u{e000}(\\d+)\u{e001}").unwrap());

/// The number of the next hint shown in this run: steps are kept for the buttons of a hint by it.
static NEXT_HINT: AtomicU32 = AtomicU32::new(1);

/// What one answer of the model gives, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Out {
    /// done now
    Act(Action),
    /// a piece to speak, and what to show the moment it begins to sound
    Say {
        text: String,
        cues: Vec<Action>,
    },
    Connect {
        pack: String,
        on: bool,
    },
    Complaint(String),
    /// a setting of config.json (the mode is key "mode") changed by the model
    Set {
        key: String,
        value: String,
        /// how long its card stays, as the model wrote it: no time, no card
        show: Option<std::time::Duration>,
    },
    /// a step kept for the button `label` of the hint numbered `hint`: `body` as written, played when that button is
    /// pressed; `hints` are the numbers of the hints in it, in order (Reply::replaying)
    Step {
        hint: u32,
        label: String,
        body: String,
        hints: Vec<u32>,
    },
}

/// A step being written: `[[step: LABEL]]` and what follows it.
#[derive(Debug)]
struct Kept {
    hint: Option<u32>,
    label: String,
    body: String,
    hints: Vec<u32>,
}

/// One answer as it streams in.
#[derive(Debug, Default)]
pub struct Reply {
    filter: MarkerFilter,
    chunker: Chunker,
    cues: HashMap<u32, Action>,
    cue_n: u32,
    sync_visuals: bool,
    pending_cues: Vec<Action>,
    spoken_pieces: usize,
    seen_speech: HashSet<String>,
    /// the hints of this answer in the order written: their number, buttons, and the buttons that have a step
    hints: Vec<(u32, Vec<String>, HashSet<String>)>,
    step: Option<Kept>,
    /// the numbers a replayed step gives its hints, in order
    preset: VecDeque<u32>,
}

impl Reply {
    pub fn new() -> Self {
        Self::default()
    }

    /// The shortest piece to speak, in characters (the shorter the pieces, the more requests to the speech service).
    pub fn min_len(mut self, n: usize) -> Self {
        self.chunker.set_min_len(n);
        self
    }

    /// The first piece goes after this many words (0: at its first comma).
    pub fn first_words(mut self, n: usize) -> Self {
        self.chunker.set_first_words(n);
        self
    }

    /// The first comma cuts the first piece when it stands at least this many characters in.
    pub fn first_comma_min(mut self, n: usize) -> Self {
        self.chunker.set_first_comma_min(n);
        self
    }

    /// After the first piece, hold the rest of the answer and speak it as one piece.
    pub fn rest_whole(mut self, whole: bool) -> Self {
        self.chunker.set_whole(whole);
        self
    }

    /// A kept step played: its hints get back the numbers they were kept under.
    pub fn replaying(hints: Vec<u32>) -> Self {
        Self { preset: hints.into(), ..Self::default() }
    }

    pub fn synchronised() -> Self {
        Self { sync_visuals: true, chunker: Chunker::sentences_only(), ..Self::default() }
    }

    /// speaking: the speaker still has something to say from this answer. A `[[goto]]` then waits for the sentence
    /// written after it; any other action goes at once.
    pub fn feed(&mut self, delta: &str, speaking: bool) -> Vec<Out> {
        let pieces = self.filter.feed_with_markers(delta);
        self.take(pieces, speaking, false)
    }

    /// The speaker is about to run dry: what gathered meanwhile goes out now, up to its last comma or period.
    pub fn drain(&mut self) -> Vec<Out> {
        self.take(Vec::new(), false, false)
    }

    /// The end of the answer: the rest is spoken, and the next answer starts fresh.
    pub fn finish(&mut self) -> Vec<Out> {
        let pieces = self.filter.flush().into_iter().map(|p| (p, None)).collect();
        let mut out = self.take(pieces, true, true);
        if let Some(kept) = self.step.take() {
            push_step(kept, &mut out);
        }
        self.cues.clear();
        self.hints.clear();
        out
    }

    fn number(&mut self) -> u32 {
        self.preset.pop_front().unwrap_or_else(|| NEXT_HINT.fetch_add(1, Ordering::Relaxed))
    }

    fn take(&mut self, pieces: Vec<(Piece, Option<String>)>, speaking: bool, last: bool) -> Vec<Out> {
        let mut out = Vec::new();
        let mut text = String::new(); // this delta's speech, markers taken out, waiting gotos left as their numbers
        for (piece, raw) in pieces {
            let piece = match piece {
                Piece::Marker(Marker::Action(Action::Hint(mut hint))) => {
                    hint.id = self.number();
                    self.hints.push((hint.id, hint.buttons.clone(), HashSet::new()));
                    if let Some(kept) = &mut self.step {
                        kept.hints.push(hint.id);
                    }
                    Piece::Marker(Marker::Action(Action::Hint(hint)))
                }
                piece => piece,
            };
            if let Piece::Marker(Marker::Action(Action::Step(label))) = &piece {
                if let Some(kept) = self.step.take() {
                    push_step(kept, &mut out);
                }
                // the nearest hint above with this button that has no step for it yet
                let hint = self.hints.iter_mut().rev().find(|(_, buttons, kept)| buttons.contains(label) && !kept.contains(label));
                let hint = hint.map(|(id, _, kept)| {
                    kept.insert(label.clone());
                    *id
                });
                if hint.is_none() {
                    out.push(Out::Act(Action::Invalid(format!("step: no hint above has the button {label}"))));
                }
                self.step = Some(Kept { hint, label: label.clone(), body: String::new(), hints: Vec::new() });
                continue;
            }
            if let Some(kept) = &mut self.step {
                match &piece {
                    Piece::Text(t) => kept.body.push_str(t),
                    Piece::Marker(_) => kept.body.push_str(raw.as_deref().unwrap_or_default()),
                }
                continue;
            }
            match piece {
                Piece::Text(t) => text.push_str(&t),
                Piece::Marker(Marker::Action(a))
                    // a hint takes its place among the speech too: after the goto before it is ready
                    if matches!(&a, Action::Goto(_) | Action::Open(_) | Action::Hint(_))
                        || matches!(&a, Action::Wait(duration) if duration != "0") =>
                {
                    self.cue_n += 1;
                    self.cues.insert(self.cue_n, a);
                    text.push_str(&format!("\u{e000}{}\u{e001}", self.cue_n));
                }
                Piece::Marker(Marker::Action(a)) => out.push(Out::Act(a)),
                Piece::Marker(Marker::Connect { pack, on }) => out.push(Out::Connect { pack, on }),
                Piece::Marker(Marker::Set { key, value, show }) => out.push(Out::Set { key, value, show }),
                Piece::Marker(Marker::Complaint(note)) => out.push(Out::Complaint(note)),
            }
        }
        self.chunker.set_idle(!speaking);
        let mut spoken = self.chunker.feed(&text);
        if last {
            spoken.extend(self.chunker.flush());
        }
        for piece in spoken {
            let mut cues: Vec<_> =
                CUE.captures_iter(&piece).filter_map(|c| self.cues.remove(&c[1].parse().unwrap())).collect();
            let text = CUE.replace_all(&piece, "").into_owned();
            self.pending_cues.append(&mut cues);
            if text.trim().is_empty() { continue; }
            cues = std::mem::take(&mut self.pending_cues);
            if self.sync_visuals {
                if !self.seen_speech.insert(text.split_whitespace().collect::<Vec<_>>().join(" ")) {
                    self.pending_cues.clear();
                    continue;
                }
                if self.spoken_pieces >= 3 {
                    self.pending_cues.clear();
                    continue;
                }
                self.spoken_pieces += 1;
            }
            out.push(Out::Say { text, cues });
        }
        if last && !self.pending_cues.is_empty() {
            out.push(Out::Say { text: String::new(), cues: std::mem::take(&mut self.pending_cues) });
        }
        out
    }
}

/// A finished step goes out for its button; one no hint named is dropped (it was refused when it began).
fn push_step(kept: Kept, out: &mut Vec<Out>) {
    if let Some(hint) = kept.hint {
        out.push(Out::Step { hint, label: kept.label, body: kept.body.trim().to_string(), hints: kept.hints });
    }
}
