use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::LazyLock;

use regex::Regex;

/// The end of a sentence: its marks with the closing quotes after them, then a space or the end; or new lines.
static END: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"[.!?…]+["»)\]]*(?:\s+|$)|\n+"#).unwrap());

/// A sentence end counts only this many characters into the piece (unless the caller sets another minimum):
/// "Да. Это верно." is one piece, not two.
const MIN_LEN: usize = 12;
/// The first piece of a reply goes at its first comma, which stands at least this far in (config.json
/// speech_first_comma_min): the speech service takes about 0.9 s for any piece, so a short first piece sounds sooner
/// while the rest is synthesised.
const FIRST_COMMA: usize = 15;

/// A reply held back as one piece is cut at a sentence end once it is this long, so a long answer does not wait for
/// its end in silence.
const REST_CAP: usize = 400;

static REST_WHOLE: AtomicBool = AtomicBool::new(true);

/// `speech_chunking`: "first_then_rest" (true, the default) speaks the first piece at once and the rest of the reply as
/// one piece; "sentences" (false) speaks it piece by piece. Read when a reply starts, so a change is in force from the
/// next reply.
pub fn set_rest_whole(on: bool) {
    REST_WHOLE.store(on, Ordering::SeqCst);
}

pub fn rest_whole() -> bool {
    REST_WHOLE.load(Ordering::SeqCst)
}

/// Cuts the stream of text deltas into short pieces to speak.
#[derive(Debug)]
pub struct Chunker {
    buf: String,
    first: bool,
    first_comma: bool,
    /// the rest after the first piece is held and spoken whole (when `rest_whole()`)
    whole: bool,
    /// the speaker has nothing left to say: what has gathered meanwhile goes out (drain)
    idle: bool,
    min_len: usize,
    /// the first piece goes after this many words (config.json speech_first_words), 0 = the comma rule only
    first_words: usize,
    /// the first comma cuts only this many characters into the reply
    first_comma_min: usize,
}

impl Default for Chunker {
    fn default() -> Self {
        Self::new()
    }
}

fn chars(s: &str) -> usize {
    s.chars().count()
}

impl Chunker {
    pub fn new() -> Self {
        Self {
            buf: String::new(),
            first: true,
            first_comma: true,
            whole: false,
            idle: false,
            min_len: MIN_LEN,
            first_words: 0,
            first_comma_min: FIRST_COMMA,
        }
    }

    /// The first comma cuts the first piece when it stands at least this many characters in.
    pub fn set_first_comma_min(&mut self, n: usize) {
        self.first_comma_min = n;
    }

    /// The first piece of a reply goes once this many words are complete (0 leaves the comma rule).
    pub fn set_first_words(&mut self, n: usize) {
        self.first_words = n;
    }

    /// Sentences are glued together until a piece is at least `min_len` characters: fewer, longer requests to the
    /// speech service.
    pub fn with_min_len(min_len: usize) -> Self {
        Self { min_len, ..Self::new() }
    }

    /// Speak the rest of the reply whole after the first piece (see `set_rest_whole`).
    pub fn set_whole(&mut self, whole: bool) {
        self.whole = whole;
    }

    /// Whether the speaker is idle now; read by the held-back rest (see `set_whole`).
    pub fn set_idle(&mut self, idle: bool) {
        self.idle = idle;
    }

    pub fn set_min_len(&mut self, min_len: usize) {
        self.min_len = min_len;
    }

    pub fn sentences_only() -> Self {
        Self { first_comma: false, ..Self::new() }
    }

    /// What is held back, not spoken yet.
    pub fn buffered(&self) -> &str {
        &self.buf
    }

    pub fn feed(&mut self, s: &str) -> Vec<String> {
        self.buf.push_str(s);
        let mut out = Vec::new();
        while let Some(cut) = self.next_cut() {
            let rest = self.buf.split_off(cut);
            out.push(std::mem::replace(&mut self.buf, rest));
            self.first = false;
        }
        out
    }

    /// The rest, at the end of the reply; the next reply starts fresh.
    pub fn flush(&mut self) -> Vec<String> {
        self.first = true;
        let piece = std::mem::take(&mut self.buf);
        if piece.trim().is_empty() {
            Vec::new()
        } else {
            vec![piece]
        }
    }

    /// The byte where the next piece ends, if one is complete.
    fn next_cut(&self) -> Option<usize> {
        let buf = &self.buf;
        if self.whole && !self.first {
            // drain: the speaker has run dry, so everything that gathered meanwhile goes out as one piece, cut at the
            // last sentence end or comma that is complete; the tail still arriving stays
            if self.idle {
                return END.find_iter(buf)
                    .map(|m| m.end())
                    .chain([", ", "; ", ": "].iter().flat_map(|sep| buf.match_indices(sep).map(|(i, _)| i + 2)))
                    .filter(|&e| e < buf.len() || buf.ends_with([char::from(10), ' ']))
                    .max();
            }
            // the speaker is busy: the rest waits (a very long one is cut at a sentence end)
            if chars(buf) < REST_CAP {
                return None;
            }
            return END.find_iter(buf)
                .find(|m| chars(&buf[..m.start()]) >= REST_CAP / 2 && (m.end() < buf.len() || buf.ends_with(['\n', ' '])))
                .map(|m| m.end());
        }
        for m in END.find_iter(buf) {
            if m.end() >= buf.len() && !buf.ends_with(['\n', ' ']) {
                break; // the end may still be mid-number: wait for the next delta
            }
            if chars(&buf[..m.start()]) >= self.min_len || m.as_str().contains('\n') {
                return Some(m.end());
            }
        }
        if self.first && self.first_words > 0 {
            // the end of the Nth word: the space after it, which shows the word is complete
            let mut seen = 0;
            let mut in_word = false;
            for (i, ch) in buf.char_indices() {
                if ch.is_whitespace() {
                    if in_word {
                        seen += 1;
                        if seen == self.first_words {
                            return Some(i + ch.len_utf8());
                        }
                    }
                    in_word = false;
                } else {
                    in_word = true;
                }
            }
            return None;
        }
        if self.first && self.first_comma {
            // the first comma that stands at least `first_comma_min` characters in; the space after it shows it is complete
            let from = buf.char_indices().nth(self.first_comma_min).map_or(buf.len(), |(i, _)| i);
            let comma = [", ", "; ", ": "].iter().filter_map(|sep| buf[from..].find(sep)).min();
            return comma.map(|i| from + i + 2);
        }
        None
    }
}
