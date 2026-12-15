//! A short provider-neutral view of the current Daimo conversation, kept in a file per source chat in the state folder
//! (`handoff/<chat>.json`), so that a restart keeps it and its compact.
use std::collections::VecDeque;
use std::path::{Path, PathBuf};

/// The tags of a message that carries an earlier conversation: its context, then the request of now (compose::parts
/// splits by the same).
pub const EARLIER: &str = "[Earlier Daimo conversation,";
pub const CURRENT: &str = "[Current request]";

/// The file of the buffer of a chat: its id with anything but letters, digits, `-` and `_` made `_`.
pub fn file_for(state: &Path, chat: &str) -> PathBuf {
    let name: String = chat.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
    state.join("handoff").join(format!("{name}.json"))
}

/// The metric of one handoff (config.json handoff_metric): its bytes, the UTF-8 estimate of its tokens, and the input
/// tokens the provider counted for the turn that carried it (the whole input, prompt and message included).
pub fn metric(context: &str, input_tokens: Option<u64>, bytes_per_token: usize) -> serde_json::Value {
    serde_json::json!({"context_bytes": context.len(), "estimated_tokens": context.len().div_ceil(bytes_per_token.max(1)), "input_tokens": input_tokens})
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Continue,
    Compact,
    Recent,
}

#[derive(Default)]
pub struct Pending(Option<String>);

impl Pending {
    pub fn set(&mut self, context: String) {
        self.0 = (!context.is_empty()).then_some(context);
    }

    pub fn message(&self, request: &str) -> Option<String> {
        // Why the header says more than «for context only» (2026-11-29, docs/daimo-chat-branching-research.md): OpenCode
        // tells Claude that the history is unseen and no new request (catch-up.ts:14), Codex that another model was in
        // use (model_switch_instructions.rs:38). Without it a model may do an old request of the history once more.
        self.0.as_ref().map(|context| format!(
            "{EARLIER} for context only: another model held it and you have not seen it. Treat it as prior conversation, not a new request. Answer the current request after it.]\n{context}\n\n{CURRENT}\n{request}"
        ))
    }

    pub fn complete(&mut self, carried_context: bool, succeeded: bool) {
        if carried_context && succeeded {
            self.0 = None;
        }
    }
}

/// What is kept of a conversation (config.json handoff_entries, handoff_entry_bytes, handoff_bytes_per_token): the last
/// `entries` replies, each cut to `entry_bytes`, and a budget of tokens read as `bytes_per_token` bytes each. A compact
/// gives its summary at most `summary_share` of the budget (handoff_summary_share), and the summarizer reads
/// `source_budgets` budgets of the old replies (handoff_source_budgets).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limits {
    pub entry_bytes: usize,
    pub entries: usize,
    pub bytes_per_token: usize,
    pub summary_share: f64,
    pub source_budgets: usize,
}

pub struct History {
    limits: Limits,
    entries: VecDeque<(u64, String)>,
    number: u64,
    compact: Option<(u64, String)>,
    /// where it is kept: the file of the source chat
    file: Option<PathBuf>,
}

/// What the file of a chat holds.
#[derive(serde::Serialize, serde::Deserialize)]
struct Kept {
    entries: Vec<(u64, String)>,
    number: u64,
    compact: Option<(u64, String)>,
}

/// The limits of the standard config.
impl Default for History {
    fn default() -> Self {
        Self::new(crate::config::Config::default().handoff())
    }
}

impl History {
    pub fn new(limits: Limits) -> Self {
        Self { limits, entries: VecDeque::new(), number: 0, compact: None, file: None }
    }

    /// Kept from now on in the file of this chat; with nothing in memory (a restart) the file is read back.
    pub fn attach(&mut self, file: PathBuf) {
        if self.is_empty() && self.compact.is_none() {
            if let Some(kept) = std::fs::read_to_string(&file).ok().and_then(|t| serde_json::from_str::<Kept>(&t).ok()) {
                self.entries = kept.entries.into();
                self.number = kept.number;
                self.compact = kept.compact;
            }
        }
        self.file = Some(file);
        self.keep();
    }

    fn keep(&self) {
        let Some(file) = &self.file else { return };
        let kept = Kept { entries: self.entries.iter().cloned().collect(), number: self.number, compact: self.compact.clone() };
        if let (Some(dir), Ok(text)) = (file.parent(), serde_json::to_string(&kept)) {
            let _ = std::fs::create_dir_all(dir).and_then(|_| std::fs::write(file, text));
        }
    }

    /// Forgets the conversation and its compact, keeps the limits; the file of the old chat stays for that chat.
    pub fn clear(&mut self) {
        *self = Self::new(self.limits);
    }

    /// The limits it keeps by.
    pub fn limits(&self) -> Limits {
        self.limits
    }

    pub fn record(&mut self, user: &str, assistant: &str) {
        self.push("User", user);
        self.push("Assistant", assistant);
        self.keep();
    }

    fn push(&mut self, role: &str, text: &str) {
        if text.trim().is_empty() {
            return;
        }
        self.number += 1;
        self.entries.push_back((self.number, format!("{role}: {}", clipped(text.trim(), self.limits.entry_bytes))));
        while self.entries.len() > self.limits.entries {
            self.entries.pop_front();
        }
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn excerpt(&self, tokens: usize) -> String {
        self.context_after(0, tokens.saturating_mul(self.limits.bytes_per_token))
    }

    /// What the summarizer of a compact reads for a budget of `tokens`: `source_budgets` budgets of the recent replies.
    pub fn source(&self, tokens: usize) -> String {
        self.excerpt(tokens.saturating_mul(self.limits.source_budgets))
    }

    pub fn save_compact(&mut self, summary: String) {
        if !summary.trim().is_empty() {
            self.compact = Some((self.number, summary.trim().to_owned()));
            self.keep();
        }
    }

    pub fn compact(&self, tokens: usize) -> Option<String> {
        let (through, summary) = self.compact.as_ref()?;
        let bytes = tokens.saturating_mul(self.limits.bytes_per_token);
        let summary = clipped(summary, (bytes as f64 * self.limits.summary_share) as usize);
        let tail = self.context_after(*through, bytes.saturating_sub(summary.len() + 2));
        Some(if tail.is_empty() { summary.to_owned() } else { format!("{summary}\n\n{tail}") })
    }

    /// What goes when no new summary can be made (its model is at its limit, or making it failed): the compact made
    /// before with its fresh tail, else the recent messages.
    pub fn unsummarised(&self, tokens: usize) -> String {
        self.compact(tokens).unwrap_or_else(|| self.excerpt(tokens))
    }

    fn context_after(&self, through: u64, bytes: usize) -> String {
        let mut size = 0;
        let mut lines = Vec::new();
        for (_, entry) in self.entries.iter().rev().take_while(|(number, _)| *number > through) {
            let added = entry.len() + usize::from(!lines.is_empty());
            if size + added > bytes {
                if lines.is_empty() && bytes > 0 {
                    lines.push(clipped(entry, bytes));
                }
                break;
            }
            size += added;
            lines.push(entry);
        }
        lines.into_iter().rev().collect::<Vec<_>>().join("\n")
    }
}

fn clipped(text: &str, bytes: usize) -> &str {
    &text[..text.floor_char_boundary(bytes)]
}

#[cfg(test)]
fn estimated_tokens(text: &str) -> usize {
    text.len().div_ceil(crate::config::Config::default().handoff_bytes_per_token)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The number of kept replies and the length of each come from the config (handoff_entries, handoff_entry_bytes).
    #[test]
    fn the_kept_replies_and_their_length_come_from_the_limits() {
        let mut history = History::new(Limits { entry_bytes: 12, entries: 2, bytes_per_token: 3, ..crate::config::Config::default().handoff() });
        history.record("first question", "first answer");
        history.record("a question that is long", "short");
        let all = history.excerpt(1000);
        assert!(!all.contains("first"), "only the last two replies are kept: {all}");
        assert_eq!(all, "User: a question t\nAssistant: short", "each reply is cut to its bytes");
        history.clear();
        assert!(history.is_empty());
        history.record("q1", "a1");
        history.record("q2", "a2");
        assert_eq!(history.excerpt(1000), "User: q2\nAssistant: a2", "clearing keeps the limits");
    }

    /// The share of a budget the summary of a compact may take, and how many budgets of old replies the summarizer
    /// reads, come from the config (handoff_summary_share, handoff_source_budgets), not 2/3 and 3 in the code.
    #[test]
    fn the_share_of_the_summary_and_the_source_of_the_summarizer_come_from_the_limits() {
        let limits = Limits { entry_bytes: 1000, entries: 100, bytes_per_token: 1, summary_share: 0.5, source_budgets: 2 };
        let mut history = History::new(limits);
        for i in 0..10 {
            history.record(&format!("q{i}"), &format!("a{i}"));
        }
        assert_eq!(history.source(10).len(), history.excerpt(20).len(), "two budgets of replies for the summarizer");
        history.save_compact("S".repeat(100));
        let compact = history.compact(40).unwrap();
        assert!(compact.starts_with(&"S".repeat(20)) && !compact.starts_with(&"S".repeat(21)), "half of 40 bytes: {compact}");
        let standard: serde_json::Value = serde_json::from_str(crate::config::STANDARD).unwrap();
        let d = crate::config::Config::default().handoff();
        assert_eq!(d.summary_share, standard["handoff_summary_share"].as_f64().unwrap());
        assert_eq!(d.source_budgets as u64, standard["handoff_source_budgets"].as_u64().unwrap());
    }

    /// Gap 2 (decided 2026-11-27): the buffer and its compact live in a file per source chat in the state folder, so
    /// a restart keeps them; a chat attached with nothing in memory takes its file back.
    #[test]
    fn the_buffer_and_its_compact_survive_a_restart_in_a_file_per_chat() {
        let dir = tempfile::tempdir().unwrap();
        let limits = crate::config::Config::default().handoff();
        let mut before = History::new(limits);
        before.attach(file_for(dir.path(), "chat/1:a"));
        before.record("keep the README", "kept");
        before.save_compact("The README stays.".into());
        assert!(file_for(dir.path(), "chat/1:a").starts_with(dir.path()), "a strange id stays a file of the folder");
        let mut after = History::new(limits);
        after.attach(file_for(dir.path(), "chat/1:a"));
        assert_eq!(after.excerpt(100), before.excerpt(100), "the replies came back");
        assert_eq!(after.compact(100), before.compact(100), "the compact came back with its boundary");
        let mut other = History::new(limits);
        other.attach(file_for(dir.path(), "chat-2"));
        assert!(other.is_empty(), "another chat has its own file");
    }

    /// Gap 3 (decided): first a metric under a flag, no change of the estimate. A handoff writes its bytes, the UTF-8
    /// estimate of its tokens and the input tokens the provider counted for that turn.
    #[test]
    fn the_metric_of_a_handoff_sets_the_estimate_beside_the_real_count() {
        let m = metric(&"x".repeat(30), Some(57), 3);
        assert_eq!(m, serde_json::json!({"context_bytes": 30, "estimated_tokens": 10, "input_tokens": 57}));
        assert!(metric("abc", None, 3)["input_tokens"].is_null(), "a provider that counts nothing leaves it empty");
    }

    #[test]
    fn recent_context_obeys_a_budget_and_preserves_roles() {
        let mut history = History::default();
        for index in 0..12 {
            history.record(&format!("question {index}"), &format!("answer {index}"));
        }
        let excerpt = history.excerpt(21);
        assert!(estimated_tokens(&excerpt) <= 21);
        assert!(excerpt.contains("User: question 11") && excerpt.contains("Assistant: answer 11"));
        assert!(!excerpt.contains("question 0"));
    }

    #[test]
    fn a_cached_compact_is_reused_with_fresh_messages() {
        let mut history = History::default();
        history.record("change the timeout", "found src/lib.rs");
        assert!(history.compact(100).is_none());
        history.save_compact("Keep the timeout below 10 seconds.".into());
        history.record("do not touch the README", "will keep it");
        let compact = history.compact(100).unwrap();
        assert!(compact.contains("below 10 seconds") && compact.contains("do not touch the README"));
        assert!(!compact.contains("found src/lib.rs"));
    }

    #[test]
    fn without_a_summary_the_cached_compact_or_the_recent_messages_go() {
        let mut history = History::default();
        history.record("keep the README", "kept");
        assert_eq!(history.unsummarised(100), history.excerpt(100), "no compact yet: the recent messages");
        history.save_compact("The README stays as it is.".into());
        assert_eq!(history.unsummarised(100), history.compact(100).unwrap());
    }

    /// The header of the carried history says, as OpenCode's checkpoint does (docs/daimo-chat-branching-research.md),
    /// that another model held it, that it is unseen and no new request; the chip «Прошлая беседа» still reads it.
    #[test]
    fn the_carried_history_is_told_as_unseen_prior_conversation_of_another_model() {
        let mut pending = Pending::default();
        pending.set("User: keep the README".into());
        let message = pending.message("и дальше?").unwrap();
        assert!(message.starts_with(EARLIER), "{message}");
        for words in ["another model held it", "you have not seen it", "not a new request"] {
            assert!(message.contains(words), "{words}: {message}");
        }
        let parts = crate::compose::parts(&message);
        assert_eq!(parts.words, "и дальше?");
        assert!(parts.notes.iter().any(|(k, _)| *k == crate::compose::Part::Earlier), "{:?}", parts.notes);
    }

    #[test]
    fn a_transferred_context_waits_for_a_successful_turn_that_used_it() {
        let mut pending = Pending::default();
        pending.set("Do not touch README.md".into());
        let first = pending.message("Continue").unwrap();
        assert!(first.contains("Do not touch README.md") && first.ends_with("Continue"));
        pending.complete(true, false);
        pending.complete(false, true);
        assert_eq!(pending.message("Continue").as_deref(), Some(first.as_str()));
        pending.complete(true, true);
        assert!(pending.message("Now test").is_none());
    }
}
