//! The system prompt of a mode and the conversation that outlives a restart, in the same files as the Python tutor
//! (voice/prompts, voice/memory, ~/.tutor-mcp/voice-session*.json), so either program goes on with the same talk.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};

pub struct Prompt {
    pub text: String,
    /// recognises a saved conversation as started with the same prompt; a changed prompt starts a new one
    pub hash: String,
}

/// Where this user works: the folder of notes chosen at install (config.json workspace), and the folder of the
/// user's own files, whose prompt-<mode>.md adds lines only this user wants.
#[derive(Default)]
pub struct Place {
    pub workspace: String,
    pub own: Option<PathBuf>,
    /// the words of the user's language the prompts name: `{prompt.started}` is the phrase of the locale key
    /// `prompt.started`, kept here without its prefix ("started", «запустил»)
    pub words: Vec<(String, String)>,
    /// the memory of the user as the app puts it (its lines, its index, a changed grammar), after the rules of the
    /// mode in the constant part of the prompt
    pub memory: String,
    /// the most bytes of the rules of the mode in the prompt, cut at the end of a line (0: all of them)
    pub rules_bytes: usize,
}

/// `text` within `most` bytes, cut at the end of its last whole line (0: as it is).
pub fn within(text: &str, most: usize) -> &str {
    if most == 0 || text.len() <= most {
        return text;
    }
    let mut end = most;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].rfind('\n').map_or(&text[..end], |at| &text[..at])
}

/// What `{workspace}` reads as before any folder is chosen.
const NO_WORKSPACE: &str = "my notes folder (not chosen yet: ask me which)";

/// A prompt or a reminder with `{workspace}` and the words of the user's language (`{prompt.KEY}`) filled in.
pub fn fill(text: &str, workspace: &str, words: &[(String, String)]) -> String {
    let text = text.replace("{workspace}", if workspace.is_empty() { NO_WORKSPACE } else { workspace });
    words.iter().fold(text, |text, (key, phrase)| text.replace(&format!("{{prompt.{key}}}"), phrase))
}

/// `{include:FILE}` of a prompt is the text of that file of the `prompts` folder (one level, no path of its own): the
/// demo is the assistant plus its own lines, so it never holds a copy of the assistant that drifts from it. A file
/// that is not there leaves nothing (the private demo script is not in a release).
pub fn include(text: &str, prompts: &Path) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("{include:") {
        out += &rest[..at];
        let tail = &rest[at + "{include:".len()..];
        let Some(end) = tail.find('}') else {
            out += &rest[at..];
            return out;
        };
        let name = &tail[..end];
        if !name.contains(['/', '\\'])&& !name.contains("..") {
            out += fs::read_to_string(prompts.join(name)).unwrap_or_default().trim_end();
        }
        rest = &tail[end + 1..];
    }
    out + rest
}

/// The prompt of the mode, the rules I approved for it, and what the platform adds (`extra`, not in the hash).
pub fn build(prompts: &Path, memory: &Path, mode: &str, extra: &str) -> io::Result<Prompt> {
    build_with(prompts, memory, mode, extra, &Place::default())
}

/// As [`build`], in the user's folder, with the user's own lines after the prompt of the mode.
pub fn build_with(prompts: &Path, memory: &Path, mode: &str, extra: &str, place: &Place) -> io::Result<Prompt> {
    let own_text = include(fs::read_to_string(prompts.join(format!("{mode}.txt")))?.trim_end(), prompts);
    Ok(build_from(&own_text, memory, mode, extra, place))
}

/// As [`build_with`], with the prompt of the mode already read (a mode of its own folder, its base first).
pub fn build_from(own_text: &str, memory: &Path, mode: &str, extra: &str, place: &Place) -> Prompt {
    let mut base = fill(own_text, &place.workspace, &place.words);
    if let Some(own) = place.own.as_ref().and_then(|d| fs::read_to_string(d.join(format!("prompt-{mode}.md"))).ok()) {
        if !own.trim().is_empty() {
            base += "\n\n";
            base += &fill(own.trim(), &place.workspace, &place.words);
        }
    }
    let rules = fs::read_to_string(memory.join(format!("rules-{mode}.md"))).unwrap_or_default();
    let rules = within(rules.trim(), place.rules_bytes).trim();
    if !rules.is_empty() {
        base += "\n\nRules I have approved:\n";
        base += rules;
    }
    if !place.memory.trim().is_empty() {
        base += "\n\n";
        base += &fill(place.memory.trim(), &place.workspace, &place.words);
    }
    let digest = Sha1::digest(format!("{mode}{base}").as_bytes());
    let hash = digest.iter().map(|b| format!("{b:02x}")).collect::<String>()[..12].to_string();
    Prompt { text: format!("{base}{extra}\n"), hash }
}

/// One saved conversation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Saved {
    pub id: String,
    pub prompt: String,
    /// the folder of a conversation picked from the menu; None: the tutor's own empty folder
    #[serde(default)]
    pub cwd: Option<String>,
    /// the Remote Control session, taken back after a restart
    #[serde(default)]
    pub remote: Option<String>,
}

/// The modes of the program share one conversation (each switch starts a new one); a mode of the user keeps its own,
/// put aside while another talks (the director's while the tutor talks).
pub fn session_file(state: &Path, mode: &str) -> PathBuf {
    if SHARED_CONVERSATION.contains(&mode) {
        state.join("voice-session.json")
    } else {
        state.join(format!("voice-session-{mode}.json"))
    }
}

/// The built-in modes, whose conversation is the one shared file.
pub const SHARED_CONVERSATION: [&str; 4] = ["assistant", "coder", "tutor", "welcome"];

/// The saved conversation. A changed prompt does not end it: the new prompt goes to the model at every start, and the
/// conversation, with all that was said in it, goes on.
pub fn load(path: &Path, _hash: &str) -> Option<Saved> {
    load_codex(path)
}

/// Codex accepts updated instructions when resuming an existing conversation.
pub fn load_codex(path: &Path) -> Option<Saved> {
    serde_json::from_str(&fs::read_to_string(path).ok()?).ok()
}

pub fn save(path: &Path, saved: &Saved) -> io::Result<()> {
    fs::write(path, serde_json::to_string(saved)?)
}

pub fn forget(path: &Path) {
    let _ = fs::remove_file(path);
}
