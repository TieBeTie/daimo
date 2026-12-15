//! The complaint book, as voice_loop.ComplaintBook: every few minutes of talking, in a quiet moment, the model writes
//! down for the developer what bothered it; the note goes to voice/complaints/<date>.md, its proposal (line 4) to
//! voice/memory/candidates.md, where it waits for my "yes".

use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use regex::Regex;

use crate::journal::{self, Entry};

const PROMPT: &str = r#"[Complaint book. This is a scheduled check from the developer who tunes this voice system, not something the user said. Do not speak to the user, do not call any tool, and do not answer with a lone ellipsis. Write for the developer, in English, 4 to 7 short plain lines:
1. Which of the messages you received in the last minutes were noise or not meant for you (false alarms)? Quote them.
2. Which arrived cut in the middle, too early, too often, or glued together badly?
3. What did you lack to do the job well: context, a pause, a clearer message, something you suspect the user said that never reached you? Look at the filtered events below too: was any of them a real request?
4. One concrete change you would make.
If everything went fine, say so in one line.

5. Did I say anything about your voice, its speed or volume, or about your answers being too long, too short or too formal? Quote it.

What actually happened in this window, in order (this is the truth, trust it over your memory; SENT lines are what reached you):
@TIMELINE@

Events filtered out before they reached you:
@FILTERED@
]"#;

pub struct Book {
    pub every: Duration,
    pub dir: PathBuf,
    pub memory: PathBuf,
    start: Instant,
    start_t: f64,
    /// «книга жалоб»: now, not in a few minutes
    pub force: bool,
}

fn clock(t: f64) -> String {
    chrono::DateTime::from_timestamp(t as i64, 0)
        .map(|d| d.with_timezone(&chrono::Local).format("%H:%M:%S").to_string())
        .unwrap_or_default()
}

impl Book {
    pub fn new(every: Duration, dir: PathBuf, memory: PathBuf) -> Self {
        Self { every, dir, memory, start: Instant::now(), start_t: journal::now(), force: false }
    }

    /// Only the time with the microphone open counts.
    pub fn restart(&mut self) {
        self.start = Instant::now();
        self.start_t = journal::now();
    }

    /// The prompt to send now, or None: not yet, or nothing was said in the window.
    pub fn due(&mut self) -> Option<(String, Vec<String>)> {
        if self.start.elapsed() < self.every && !self.force {
            return None;
        }
        let window = journal::since(self.start_t);
        if !window.iter().any(|e| e.kind == "heard" || e.kind == "sent") {
            self.restart();
            self.force = false;
            return None;
        }
        let (prompt, lines) = prompt(&window);
        Some((prompt, lines))
    }

    /// The model's note for the window: written down, its proposal kept as a candidate.
    pub fn write(&mut self, lines: &[String], note: &str) -> PathBuf {
        let note = if note.trim().is_empty() { "(no answer)" } else { note.trim() };
        let _ = std::fs::create_dir_all(&self.dir);
        let path = self.dir.join(format!("{}.md", chrono::Local::now().format("%Y-%m-%d")));
        let entry = format!(
            "## {} to {}\n\nWhat happened in this window:\n\n{}\n\nThe assistant's note:\n\n{note}\n\n",
            clock(self.start_t),
            chrono::Local::now().format("%H:%M:%S"),
            lines.join("\n")
        );
        let _ = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .and_then(|mut f| std::io::Write::write_all(&mut f, entry.as_bytes()));
        static FOUR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^\s*4\.\s*(.+)$").unwrap());
        if let Some(c) = FOUR.captures(note) {
            add_candidate(&self.memory, &c[1]);
        }
        self.restart();
        self.force = false;
        path
    }
}

pub fn prompt(window: &[Entry]) -> (String, Vec<String>) {
    let filtered: Vec<String> = window
        .iter()
        .filter(|e| matches!(e.kind.as_str(), "noise" | "echo" | "held" | "quiet"))
        .map(|e| format!("- {}: {}", e.kind, e.text))
        .collect();
    let lines: Vec<String> = window
        .iter()
        .filter(|e| !matches!(e.kind.as_str(), "stt" | "latency"))
        .map(|e| format!("- {} {}: {}", clock(e.t), if e.kind == "sent" { "SENT" } else { &e.kind }, e.text))
        .collect();
    let listing = if filtered.is_empty() { "(none)".to_string() } else { filtered.join("\n") };
    let last = &lines[lines.len().saturating_sub(60)..];
    (PROMPT.replace("@FILTERED@", &listing).replace("@TIMELINE@", &last.join("\n")), lines)
}

/// A change the book suggested, in memory/candidates.md until I move it into a rules file (memory.add_candidate).
pub fn add_candidate(memory: &Path, text: &str) -> bool {
    static SKIP: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)^(none|no change|nothing|no concrete|n/a)").unwrap());
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() < 15 || SKIP.is_match(&text) {
        return false;
    }
    let file = memory.join("candidates.md");
    let old = std::fs::read_to_string(&file).unwrap_or_default();
    if old.lines().any(|l| l.contains(&text)) {
        return false;
    }
    let mut keep: Vec<String> = old.trim().lines().filter(|l| !l.is_empty()).map(String::from).collect();
    keep.push(format!("- {} {text}", chrono::Local::now().format("%Y-%m-%d %H:%M")));
    let keep = &keep[keep.len().saturating_sub(40)..];
    let _ = std::fs::create_dir_all(memory);
    std::fs::write(file, keep.join("\n") + "\n").is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_prompt_holds_the_window_and_what_was_filtered() {
        let w = vec![
            Entry { t: 0.0, kind: "heard".into(), text: "Почему форма не та?".into(), fields: serde_json::Value::Null },
            Entry { t: 1.0, kind: "sent".into(), text: "Почему форма не та?".into(), fields: serde_json::Value::Null },
            Entry { t: 2.0, kind: "quiet".into(), text: "Спасибо.".into(), fields: serde_json::Value::Null },
            Entry { t: 3.0, kind: "stt".into(), text: "x".into(), fields: serde_json::Value::Null },
        ];
        let (p, lines) = prompt(&w);
        assert_eq!(lines.len(), 3, "the recogniser's lines are left out");
        assert!(p.contains("SENT: Почему форма не та?"));
        assert!(p.contains("- quiet: Спасибо."));
        assert!(!p.contains("@TIMELINE@"));
    }

    #[test]
    fn a_proposal_is_kept_once() {
        let d = tempfile::tempdir().unwrap();
        assert!(add_candidate(d.path(), "Wait longer after a comma before sending."));
        assert!(!add_candidate(d.path(), "Wait longer after a comma before sending."), "not twice");
        assert!(!add_candidate(d.path(), "None, all was fine."));
        assert!(!add_candidate(d.path(), "short"));
        let text = std::fs::read_to_string(d.path().join("candidates.md")).unwrap();
        assert_eq!(text.lines().count(), 1);
    }
}
