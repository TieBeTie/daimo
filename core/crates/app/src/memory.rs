//! The memory of Daimo (docs/daimo-memory-research.md): a folder of Markdown files in the state folder, its index
//! MEMORY.md and the rules of the mode always in the prompt, the rest read on demand by `read` and `search` (the
//! folder is their second root, `memory/…`), and one checked write, the tool `remember: FILE | OLD | NEW`.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::config::MemoryCfg;

/// The index of the memory: one line per file, saying when to open it.
pub const INDEX: &str = "MEMORY.md";

/// The folder of the standard grammars a mode's own copy is checked against and falls back to (`memory/standard/…`).
pub const STANDARD: &str = "standard";
/// The folder of the grammars of the modes inside the memory (`memory/grammar/MODE.md`).
pub const GRAMMAR: &str = "grammar";
/// The mode whose standard grammar every grammar is held against.
pub const REFERENCE: &str = "assistant";
/// Where each write keeps the file as it was, for the undo of the tab «Память».
const UNDO: &str = ".undo";
static WRITES: Mutex<()> = Mutex::new(());
static REVISION: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Requested,
    SecondCorrection,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Revision {
    pub file: String,
    pub id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FactRef {
    pub file: String,
    pub line: usize,
    snapshot: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Stamp {
    pub source: Source,
    pub time: chrono::DateTime<chrono::Utc>,
}

/// One write of a memory file: its revision, the line it changed, the whole line as it reads now (or the line it
/// removed), and who asked for it and when. Kept beside the file as it was, for the undo (`.undo/FILE.json`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Change {
    pub id: String,
    pub line: usize,
    /// lines the write added: 0 for a removal
    pub added: usize,
    pub fact: String,
    pub stamp: Stamp,
}

/// The file of a write is kept as it was before, with the change that made it: one step back.
fn write_change(dir: &Path, rel: &str, before: Option<String>, after: &str, display_before: Option<&str>, source: Source) -> Result<Change, String> {
    let was = display_before.or(before.as_deref()).unwrap_or_default();
    let (old, new): (Vec<&str>, Vec<&str>) = (was.lines().collect(), after.lines().collect());
    let first = old.iter().zip(&new).position(|(a, b)| a != b).unwrap_or(old.len().min(new.len()));
    // fewer lines: a removal, its fact the line taken away; else the lines put in (one for a replacement)
    let (added, fact) = if new.len() < old.len() {
        (0, old.get(first))
    } else {
        ((new.len() - old.len()).max(1), new.get(first))
    };
    let fact = fact.map(|l| l.to_string()).unwrap_or_default();
    let id = format!("{}-{}", chrono::Utc::now().timestamp_micros(), REVISION.fetch_add(1, Ordering::SeqCst));
    let change = Change { id, line: first + 1, added, fact, stamp: Stamp { source, time: chrono::Utc::now() } };
    let kept = dir.join(UNDO).join(format!("{rel}.json"));
    crate::welcome::save(&kept, json!({"before": before, "change": change}).to_string().as_bytes()).map_err(|e| e.to_string())?;
    crate::welcome::save(&dir.join(rel), after.as_bytes()).map_err(|e| e.to_string())?;
    Ok(change)
}

/// A file of the memory folder the user may change by hand: not a standard grammar, and there.
fn writable_file(dir: &Path, rel: &str) -> Result<PathBuf, String> {
    let rel = clean(rel)?;
    if rel.starts_with(&format!("{STANDARD}/")) {
        return Err(format!("memory/{rel} is a standard grammar and is read only"));
    }
    let path = dir.join(&rel);
    path.is_file().then_some(path).ok_or_else(|| format!("memory/{rel} does not exist"))
}

/// The last write of a memory file, when its undo is still kept: for the card of the tab «Память».
/// The facts of a memory file, its lines «- …», each with the reference «Забыть» removes it by (Memory::forget): the
/// line as it is now in the file as it is now.
pub fn facts(dir: &Path, rel: &str) -> Vec<(FactRef, String)> {
    let Ok(text) = std::fs::read_to_string(dir.join(rel)) else { return Vec::new() };
    let snapshot = digest(&text);
    text.lines()
        .enumerate()
        .filter_map(|(i, line)| line.trim().strip_prefix("- ").map(|fact| (FactRef { file: rel.to_string(), line: i + 1, snapshot }, fact.trim().to_string())))
        .collect()
}

pub fn last_change(dir: &Path, rel: &str) -> Option<Change> {
    let kept = std::fs::read_to_string(dir.join(UNDO).join(format!("{rel}.json"))).ok()?;
    serde_json::from_value(serde_json::from_str::<Value>(&kept).ok()?["change"].clone()).ok()
}

/// The memory folder of this user, the standard grammars beside it, the limits of config `memory`, and what was read
/// in this chat (a file changes only after a read, and only while it is as it was read).
pub struct Memory {
    dir: PathBuf,
    standard: PathBuf,
    cfg: MemoryCfg,
    secrets: Vec<regex::Regex>,
    reads: Mutex<HashMap<String, u64>>,
    metric: Mutex<Metric>,
}

/// The metric of a turn (config memory.metric): the bytes of memory in the prompt and read in the turn, the reads,
/// and the reads still waiting for the reply that may use them (their words and the reply so far).
#[derive(Default)]
struct Metric {
    prompt_bytes: usize,
    read_bytes: usize,
    reads: usize,
    pending: Vec<(std::collections::HashSet<String>, String)>,
}

/// The words of a text a hit is counted by: `chars` letters and more, in small letters.
fn words(text: &str, chars: usize) -> std::collections::HashSet<String> {
    text.split(|c: char| !c.is_alphanumeric()).filter(|w| w.chars().count() >= chars).map(str::to_lowercase).collect()
}

fn digest(text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

fn slash(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// A path of the model inside the memory, without `memory/`: refused when it leaves the folder.
pub fn clean(path: &str) -> Result<String, String> {
    let path = path.trim().replace('\\', "/");
    let rel = path.strip_prefix("memory/").unwrap_or(&path).trim_start_matches("./");
    let outside = rel.is_empty() || rel.starts_with('/') || rel.contains(':')
        || rel.split('/').any(|part| part.is_empty() || part == "." || part == ".." || part.starts_with('.'));
    if outside {
        return Err(format!("{path}: name a file inside the memory folder, as memory/NAME.md"));
    }
    Ok(rel.to_string())
}

/// A line as the check of copies sees it: without the list mark, spaces and case.
fn norm(line: &str) -> String {
    line.trim().trim_start_matches(['-', '*', '#', ' ']).split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

impl Memory {
    pub fn new(dir: &Path, standard: &Path, cfg: MemoryCfg) -> Self {
        let _ = std::fs::create_dir_all(dir);
        let dir = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
        let standard = standard.canonicalize().unwrap_or_else(|_| standard.to_path_buf());
        let secrets = cfg.secret_patterns.iter().filter_map(|p| regex::Regex::new(p).ok()).collect();
        Self { dir, standard, cfg, secrets, reads: Mutex::default(), metric: Mutex::default() }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn standard(&self) -> &Path {
        &self.standard
    }

    /// The memory block of the prompt (voice/prompts/memory.txt): when to recall and when to remember, the folder,
    /// the index within memory.index_bytes, and the grammar of `mode` when this user's copy differs from the standard.
    /// Empty without the lines of the prompt.
    pub fn prompt(&self, prompts: &Path, mode: &str) -> String {
        let lines = std::fs::read_to_string(prompts.join("memory.txt")).unwrap_or_default();
        if lines.trim().is_empty() {
            return String::new();
        }
        let index = std::fs::read_to_string(self.dir.join(INDEX)).unwrap_or_default();
        let kept = brain::prompt::within(index.trim(), self.cfg.index_bytes).trim();
        let mut shown = if kept.is_empty() { "(empty)".to_string() } else { kept.to_string() };
        if kept.len() < index.trim().len() {
            shown += &format!("\n[cut at memory.index_bytes: read memory/{INDEX} for the rest]");
        }
        let folder = slash(&self.dir).trim_start_matches("//?/").to_string();
        let mut block = lines.trim().replace("{memory_dir}", &folder).replace("{memory_index}", &shown);
        if let Ok(own) = std::fs::read_to_string(self.dir.join(GRAMMAR).join(format!("{mode}.md"))) {
            let standard = std::fs::read_to_string(self.standard.join(format!("{mode}.md"))).unwrap_or_default();
            if own.trim() != standard.trim() {
                block += &format!("\n\nMy grammar of this mode, changed from the standard (memory/{GRAMMAR}/{mode}.md):\n{}", own.trim());
            }
        }
        let rules = std::fs::read_to_string(self.dir.join(format!("rules-{mode}.md"))).unwrap_or_default();
        self.metric.lock().unwrap().prompt_bytes = block.len() + brain::prompt::within(rules.trim(), self.cfg.file_bytes).len();
        block
    }

    /// The budget of the rules of a mode in the prompt (memory.file_bytes).
    pub fn rules_bytes(&self) -> usize {
        self.cfg.file_bytes
    }

    /// A new chat: nothing of the memory is read in it yet.
    pub fn new_chat(&self) {
        self.reads.lock().unwrap().clear();
    }

    /// The file a memory path names: `standard/…` the standard grammars, `grammar/MODE.md` this user's copy or, while
    /// there is none, the standard one, anything else the memory folder.
    pub fn locate(&self, path: &str) -> Result<PathBuf, String> {
        Ok(self.file_of(&clean(path)?))
    }

    fn file_of(&self, rel: &str) -> PathBuf {
        if let Some(rest) = rel.strip_prefix(&format!("{STANDARD}/")) {
            return self.standard.join(rest);
        }
        let own = self.dir.join(rel);
        match rel.strip_prefix(&format!("{GRAMMAR}/")) {
            Some(mode) if !own.exists() && self.standard.join(mode).is_file() => self.standard.join(mode),
            _ => own,
        }
    }

    /// The name the model knows a file of the memory by (`memory/…`), None for a path outside it.
    pub fn shown(&self, path: &Path) -> Option<String> {
        if let Ok(rest) = path.strip_prefix(&self.dir) {
            return Some(format!("memory/{}", slash(rest)).trim_end_matches('/').to_string());
        }
        path.strip_prefix(&self.standard).ok().map(|rest| format!("memory/{STANDARD}/{}", slash(rest)).trim_end_matches('/').to_string())
    }

    /// A read of a memory file in this chat: the file may change from now on while it stays as it was read.
    pub fn note_read(&self, path: &str, contents: &str, shown: &str) {
        if let Ok(rel) = clean(path) {
            self.reads.lock().unwrap().insert(rel, digest(contents));
        }
        if self.cfg.metric {
            let mut m = self.metric.lock().unwrap();
            m.read_bytes += shown.len();
            m.reads += 1;
            m.pending.push((words(shown, self.cfg.hit_word_chars), String::new()));
        }
    }

    /// A piece of the reply: the reads waiting for their reply gather it (memory.metric only).
    pub fn reply_text(&self, delta: &str) {
        if self.cfg.metric {
            for (_, after) in &mut self.metric.lock().unwrap().pending {
                after.push_str(delta);
            }
        }
    }

    /// The end of a turn: its numbers for the journal (memory_metric) when memory.metric is on. A read whose reply
    /// came is judged: a hit when the reply has memory.hit_words of its words; one without a reply yet (a marker whose
    /// result goes to the next turn) waits.
    pub fn turn_done(&self, bytes_per_token: usize) -> Option<Value> {
        if !self.cfg.metric {
            return None;
        }
        let mut m = self.metric.lock().unwrap();
        let (mut judged, mut hits) = (0, 0);
        m.pending.retain(|(read, after)| {
            if after.is_empty() {
                return true;
            }
            judged += 1;
            hits += usize::from(words(after, self.cfg.hit_word_chars).intersection(read).count() >= self.cfg.hit_words);
            false
        });
        let fields = json!({"prompt_bytes": m.prompt_bytes, "read_bytes": m.read_bytes,
            "memory_tokens": (m.prompt_bytes + m.read_bytes) / bytes_per_token.max(1), "reads": m.reads, "judged": judged, "hits": hits});
        (m.read_bytes, m.reads) = (0, 0);
        Some(fields)
    }

    fn current(&self, rel: &str) -> Option<String> {
        std::fs::read_to_string(self.file_of(rel)).ok()
    }

    fn check_read(&self, rel: &str, now: &str) -> Result<(), String> {
        match self.reads.lock().unwrap().get(rel) {
            None => Err(format!("read memory/{rel} first, then call remember again")),
            Some(seen) if *seen != digest(now) => Err(format!("memory/{rel} changed since you read it: read it again")),
            Some(_) => Ok(()),
        }
    }

    /// The memory files and their text, the grammars and the kept versions aside: what a copy is looked for in.
    fn files(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        let mut pending = vec![self.dir.clone()];
        while let Some(dir) = pending.pop() {
            for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                let path = entry.path();
                let name = entry.file_name().to_string_lossy().to_string();
                if path.is_dir() {
                    if !name.starts_with('.') && !(dir == self.dir && name == GRAMMAR) {
                        pending.push(path);
                    }
                } else if name.ends_with(".md") {
                    if let (Ok(rest), Ok(text)) = (path.strip_prefix(&self.dir), std::fs::read_to_string(&path)) {
                        out.push((slash(rest), text));
                    }
                }
            }
        }
        out
    }

    /// `remember: FILE | OLD | NEW`, checked before it is done (docs/daimo-memory-research.md, «Проверка ядра»): inside
    /// the folder and no secret, read in this chat and unchanged since, OLD exactly once (empty only for a new file,
    /// which the index must name), no copy of a line elsewhere, within the budget. An empty NEW removes OLD.
    #[cfg(test)]
    pub fn remember(&self, file: &str, old: &str, new: &str) -> Result<Value, String> {
        self.remember_as(file, old, new, Source::Unknown)
    }

    pub fn remember_as(&self, file: &str, old: &str, new: &str, source: Source) -> Result<Value, String> {
        let _write = WRITES.lock().unwrap();
        let rel = clean(file)?;
        let habit = rel == "habits.md" && old.is_empty() && source == Source::Requested && !new.is_empty();
        if habit {
            let fact = new.trim().trim_start_matches("- ").trim();
            if fact.is_empty() || fact.lines().count() != 1 || self.secrets.iter().any(|pattern| pattern.is_match(fact)) {
                return Err("a habit must be one non-secret line".into());
            }
            let index = self.current(INDEX).unwrap_or_default();
            if !index.contains("habits.md") {
                self.change_locked(INDEX, "", "- habits.md: preferences", source, true)?;
            }
            return self.change_locked(&rel, "", &format!("- {fact}"), source, true);
        }
        self.change_locked(&rel, old, new, source, false)
    }

    fn change_locked(&self, file: &str, old: &str, new: &str, source: Source, append: bool) -> Result<Value, String> {
        let rel = file.to_owned();
        if rel.starts_with(&format!("{STANDARD}/")) {
            return Err(format!("memory/{rel} is a standard grammar and is read only: change memory/{GRAMMAR}/MODE.md"));
        }
        if !rel.ends_with(".md") {
            return Err(format!("memory/{rel}: a memory file is Markdown, name it NAME.md"));
        }
        if self.secrets.iter().any(|secret| secret.is_match(new)) {
            return Err("the new text looks like a secret (a key, a token or a password): memory keeps no secrets".into());
        }
        let grammar = rel.starts_with(&format!("{GRAMMAR}/"));
        // an empty file is a new one: its first line goes in with an empty old
        let current = self.current(&rel).filter(|now| !now.trim().is_empty());
        let (after, line) = match &current {
            None => {
                if !old.is_empty() {
                    return Err(format!("memory/{rel} does not exist yet: to make it, call remember with an empty old"));
                }
                let named = std::fs::read_to_string(self.dir.join(INDEX)).unwrap_or_default().contains(&rel);
                if rel != INDEX && !grammar && !named {
                    return Err(format!("add a line for {rel} to memory/{INDEX} first: a file the index does not name is never found"));
                }
                (format!("{}\n", new.trim_end_matches('\n')), 1)
            }
            Some(now) if append => {
                let wanted = norm(new);
                if let Some(line) = now.lines().position(|line| norm(line) == wanted) {
                    (now.clone(), line + 1)
                } else {
                    let separator = if now.ends_with('\n') { "" } else { "\n" };
                    (format!("{now}{separator}{new}\n"), now.lines().count() + 1)
                }
            }
            Some(now) => {
                self.check_read(&rel, now)?;
                if old.is_empty() {
                    return Err(format!("memory/{rel} exists: give as old the line to replace (an empty old only makes a new file)"));
                }
                let found = now.matches(old).count();
                if found != 1 {
                    return Err(format!("old must occur exactly once in memory/{rel}, it occurs {found} times"));
                }
                let at = now.find(old).unwrap_or_default();
                let line = now[..at].matches('\n').count() + 1;
                let whole_line = at == 0 || now[..at].ends_with('\n');
                let mut cut = at + old.len();
                if new.is_empty() && whole_line && now[cut..].starts_with('\n') && !old.ends_with('\n') {
                    cut += 1;
                }
                (format!("{}{new}{}", &now[..at], &now[cut..]), line)
            }
        };
        if grammar {
            self.check_grammar(&rel, current.as_deref(), &after)?;
        } else {
            let files = self.files();
            let target = (rel.clone(), after.clone());
            for line in new.lines().map(norm).filter(|line| !line.is_empty()) {
                let mut seen = files.iter().filter(|(name, _)| *name != rel).chain(std::iter::once(&target))
                    .flat_map(|(name, text)| text.lines().filter(|l| norm(l) == line).map(move |_| name.clone()));
                if let (Some(first), Some(second)) = (seen.next(), seen.next()) {
                    let at = if first == rel { second } else { first };
                    return Err(format!("the line «{line}» is already in memory/{at}: change that line instead of adding a copy"));
                }
            }
        }
        let (budget, key) = if rel == INDEX { (self.cfg.index_bytes, "index_bytes") } else { (self.cfg.file_bytes, "file_bytes") };
        if after.len() > budget {
            return Err(format!("memory/{rel} would be {} bytes, over its budget of {budget} (config memory.{key}): shorten or merge lines first", after.len()));
        }
        // A standard grammar can be the input, but undo must restore the user's copy (including its absence).
        let before = if grammar && !self.dir.join(&rel).exists() { None } else { current };
        if before.as_deref() == Some(after.as_str()) || (!self.dir.join(&rel).exists() && self.current(&rel).as_deref() == Some(after.as_str())) {
            // the whole line memory already holds, as a write names it: the card says «already remembered»
            let fact = after.lines().nth(line - 1).unwrap_or_default();
            return Ok(json!({"ok": true, "path": format!("memory/{rel}"), "line": line, "bytes": after.len(), "budget": budget, "changed": false, "fact": fact}));
        }
        // Compare grammar changes against the standard for the displayed fact, even when this write makes the copy.
        let display_before = if before.is_none() && grammar { self.current(&rel) } else { None };
        let change = write_change(&self.dir, &rel, before, &after, display_before.as_deref(), source)?;
        self.reads.lock().unwrap().insert(rel.clone(), digest(&after));
        crate::journal::jlog("memory_write", json!({"path": format!("memory/{rel}"), "line": line, "bytes": after.len()}));
        Ok(json!({"ok": true, "path": format!("memory/{rel}"), "line": line, "bytes": after.len(), "budget": budget,
            "changed": true, "revision": change.id, "fact": change.fact, "source": source, "removed": change.added == 0}))
    }

    /// The user's own click authorizes removing this exact line, independent of what the model has read.
    pub fn forget(&self, target: &FactRef) -> Result<(), String> {
        let _write = WRITES.lock().unwrap();
        let path = writable_file(&self.dir, &target.file)?;
        let before = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
        if digest(&before) != target.snapshot {
            return Err("the memory file has changed".into());
        }
        let mut lines: Vec<_> = before.split_inclusive('\n').collect();
        let Some(index) = target.line.checked_sub(1).filter(|&i| i < lines.len()) else {
            return Err("the memory line has changed".into());
        };
        lines.remove(index);
        let after = lines.concat();
        if let Some(mode) = target.file.strip_prefix("grammar/").and_then(|file| file.strip_suffix(".md")) {
            self.check_shape(mode, &after)?;
        }
        write_change(&self.dir, &target.file, Some(before), &after, None, Source::Requested)?;
        self.reads.lock().unwrap().remove(&target.file);
        crate::journal::jlog("memory_forget", json!({"path": format!("memory/{}", target.file), "line": target.line}));
        Ok(())
    }

    /// A grammar edit as memory (docs/daimo-memory-research.md, 4b): the reference read in this chat (the mode itself
    /// was checked as any file), the same parser and schema, words by locale keys, one mode for a call phrase, the
    /// growth of a standard mode within memory.grammar_growth_bytes and no mode longer than the reference.
    fn check_grammar(&self, rel: &str, before: Option<&str>, after: &str) -> Result<(), String> {
        let mode = rel.strip_prefix(&format!("{GRAMMAR}/")).and_then(|m| m.strip_suffix(".md"))
            .filter(|m| !m.is_empty() && m.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-'))
            .ok_or_else(|| format!("memory/{rel}: a grammar is memory/{GRAMMAR}/MODE.md, MODE in small Latin letters"))?;
        let reference_rel = format!("{STANDARD}/{REFERENCE}.md");
        let reference = std::fs::read_to_string(self.standard.join(format!("{REFERENCE}.md")))
            .map_err(|_| format!("memory/{reference_rel} is missing: no grammar can be checked"))?;
        if !self.reads.lock().unwrap().contains_key(&reference_rel) {
            return Err(format!("read memory/{reference_rel} first: a mode keeps the shape of the standard grammar"));
        }
        self.check_shape(mode, after)?;
        if self.standard.join(format!("{mode}.md")).is_file() {
            let was = before.map_or(0, str::len);
            let growth = self.cfg.grammar_growth_bytes;
            if after.len() > was + growth {
                return Err(format!("memory/{rel} would grow by {} bytes, over memory.grammar_growth_bytes {growth}: remove what the new line replaces", after.len() - was));
            }
        }
        if after.len() > reference.len() {
            return Err(format!("memory/{rel} would be {} bytes, longer than the standard memory/{reference_rel} ({} bytes)", after.len(), reference.len()));
        }
        Ok(())
    }

    /// The modes with a grammar, the standard ones and this user's own, each with its text now.
    fn grammars(&self) -> Vec<(String, String)> {
        let mut names: Vec<String> = [self.standard.clone(), self.dir.join(GRAMMAR)].iter()
            .flat_map(|dir| std::fs::read_dir(dir).into_iter().flatten().flatten())
            .filter_map(|e| e.file_name().to_str()?.strip_suffix(".md").map(str::to_string))
            .collect();
        names.sort();
        names.dedup();
        names.into_iter().filter_map(|m| self.current(&format!("{GRAMMAR}/{m}.md")).map(|t| (m, t))).collect()
    }

    /// The lines of a mode's grammar by the one schema: `call: hear.KEY` (a phrase of the locales that calls this
    /// mode, of no other mode) or one marker the parser of the replies knows, its tool or setting in the schema, its
    /// words for the person only as `{KEY}` of every locale.
    pub fn check_shape(&self, mode: &str, text: &str) -> Result<(), String> {
        let tools = brain::api::ApiTools::new(crate::api_tools::definitions(), |_, _, _| Value::Null);
        let keys = regex::Regex::new(r"\{([a-z][a-z0-9_.]*)\}").unwrap();
        let in_all = |key: &str| crate::locale::LANGS.iter().all(|l| crate::locale::strings(l).get(key).is_some());
        let mut calls = Vec::new();
        for (i, line) in text.lines().enumerate() {
            let (n, t) = (i + 1, line.trim());
            if t.is_empty() {
                continue;
            }
            if t.chars().any(|c| c.is_alphabetic() && !c.is_ascii()) {
                return Err(format!("line {n}: words for the person go by a locale key, as {{prompt.KEY}}, not in one language"));
            }
            if let Some(key) = keys.captures_iter(t).map(|c| c[1].to_string()).find(|k| !in_all(k)) {
                return Err(format!("line {n}: {{{key}}} is in no locale: use a key every locale has"));
            }
            if let Some(key) = t.strip_prefix("call:").map(str::trim) {
                // a phrase of voice/phrases in every language (commands::book), named hear.KEY
                let heard = key.strip_prefix("hear.").is_some_and(|k| crate::locale::LANGS.iter().all(|l| crate::commands::book(l).contains_key(k)));
                if !heard {
                    return Err(format!("line {n}: call: names hear.KEY of voice/phrases in every language"));
                }
                calls.push((n, key.to_string()));
                continue;
            }
            let Some(inner) = t.strip_prefix("[[").and_then(|m| m.strip_suffix("]]")) else {
                return Err(format!("line {n}: expected call: KEY or one [[marker]]"));
            };
            use speech::{Action, Marker};
            match Marker::parse(inner) {
                None => return Err(format!("line {n}: an empty marker")),
                Some(Marker::Action(Action::Invalid(why))) => return Err(format!("line {n}: {why}")),
                Some(Marker::Action(Action::Tool { name, arg, .. })) => {
                    let Some(tool) = tools.definitions().iter().find(|d| d["function"]["name"] == name.as_str()).cloned() else {
                        return Err(format!("line {n}: unsupported command: {name}"));
                    };
                    let args = brain::api::marker_args(&tool, &arg).map_err(|why| format!("line {n}: {why}"))?;
                    if let Some(why) = tools.run_checked(&name, &args) {
                        return Err(format!("line {n}: {why}"));
                    }
                }
                Some(Marker::Set { key, .. }) => {
                    let known = matches!(key.as_str(), "mode" | "help") || crate::settings::COMPONENTS.iter().any(|(id, _, names)| *id == key || names.contains(&key.as_str()));
                    if !known {
                        return Err(format!("line {n}: no setting {key} in the schema of the settings"));
                    }
                }
                Some(Marker::Complaint(_)) if !inner.trim_start().to_lowercase().starts_with("complaint") => {
                    return Err(format!("line {n}: unsupported command: {inner}"));
                }
                Some(_) => {}
            }
        }
        // a phrase calls one mode: the alternatives of each key, in each language, against those of the other modes
        let phrases = |lang: &str, key: &str| -> Vec<String> {
            let book = crate::commands::book(lang);
            let list = key.strip_prefix("hear.").and_then(|k| book.get(k)).cloned().unwrap_or_default();
            list.iter().map(|p| p.trim().to_lowercase()).filter(|p| !p.is_empty()).collect()
        };
        for (other, other_text) in self.grammars().into_iter().filter(|(m, _)| m != mode) {
            let theirs: Vec<&str> = other_text.lines().filter_map(|l| l.trim().strip_prefix("call:").map(str::trim)).collect();
            for (n, key) in &calls {
                for lang in crate::locale::LANGS {
                    let mine = phrases(lang, key);
                    if let Some(p) = theirs.iter().flat_map(|k| phrases(lang, k)).find(|p| mine.contains(p)) {
                        return Err(format!("line {n}: the call phrase «{p}» belongs to mode {other}: a phrase calls one mode"));
                    }
                }
            }
        }
        Ok(())
    }
}

/// Whether the last write of a memory file can be undone (its kept version is there).
pub fn has_undo(dir: &Path, file: &Path) -> bool {
    let dir = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
    let file = file.canonicalize().unwrap_or_else(|_| file.to_path_buf());
    file.strip_prefix(&dir).is_ok_and(|rel| dir.join(UNDO).join(format!("{}.json", slash(rel))).is_file())
}

/// What a grammar changed against the standard one: the lines it took away («- …») and the lines it added («+ …»),
/// in their order. Empty when they are the same.
pub fn diff(standard: &str, own: &str) -> Vec<String> {
    let (old, new): (Vec<&str>, Vec<&str>) = (standard.lines().map(str::trim_end).collect(), own.lines().map(str::trim_end).collect());
    let gone = old.iter().filter(|l| !l.is_empty() && !new.contains(l)).map(|l| format!("- {l}"));
    let came = new.iter().filter(|l| !l.is_empty() && !old.contains(l)).map(|l| format!("+ {l}"));
    gone.chain(came).collect()
}

/// The undo of the tab «Память»: the file goes back to what it was before its last write (a file the write made goes
/// again). One step back is kept.
pub fn undo(dir: &Path, file: &Path) -> Result<(), String> {
    let dir = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
    let file = file.canonicalize().unwrap_or_else(|_| file.to_path_buf());
    let rel = file.strip_prefix(&dir).map_err(|_| "not a memory file".to_string())?;
    let kept = dir.join(UNDO).join(format!("{}.json", slash(rel)));
    let record: Value = serde_json::from_str(&std::fs::read_to_string(&kept).map_err(|_| "nothing to undo".to_string())?)
        .map_err(|e| e.to_string())?;
    match record["before"].as_str() {
        Some(before) => crate::welcome::save(&file, before.as_bytes()).map_err(|e| e.to_string())?,
        None => std::fs::remove_file(&file).map_err(|e| e.to_string())?,
    }
    let _ = std::fs::remove_file(&kept);
    crate::journal::jlog("memory_undo", json!({"path": format!("memory/{}", slash(rel))}));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> MemoryCfg {
        crate::config::Config::default().memory
    }

    fn memory(dir: &Path) -> Memory {
        let standard = dir.join("standard");
        std::fs::create_dir_all(&standard).unwrap();
        Memory::new(&dir.join("memory"), &standard, cfg())
    }

    fn put(m: &Memory, rel: &str, text: &str) {
        let path = m.dir.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn read(m: &Memory, rel: &str) {
        let text = std::fs::read_to_string(m.dir.join(rel)).unwrap();
        m.note_read(rel, &text, &text);
    }

    fn text(m: &Memory, rel: &str) -> String {
        std::fs::read_to_string(m.dir.join(rel)).unwrap_or_default()
    }

    /// A new file is made with an empty old, and only once the index names it: a file the index does not name is never
    /// found again. The index itself may be made first.
    #[test]
    fn a_new_file_needs_an_empty_old_and_a_line_in_the_index() {
        let d = tempfile::tempdir().unwrap();
        let m = memory(d.path());
        let refused = m.remember("memory/people.md", "", "- Vlad: my brother").unwrap_err();
        assert!(refused.contains("MEMORY.md"), "{refused}");
        let made = m.remember("memory/MEMORY.md", "", "- people.md: names of people I talk about").unwrap();
        assert_eq!((made["ok"].as_bool(), made["path"].as_str()), (Some(true), Some("memory/MEMORY.md")));
        assert_eq!(made["budget"].as_u64(), Some(cfg().index_bytes as u64));
        let refused = m.remember("people.md", "Vlad", "- Vlad: my brother").unwrap_err();
        assert!(refused.contains("empty old"), "{refused}");
        m.remember("people.md", "", "- Vlad: my brother").unwrap();
        assert_eq!(text(&m, "people.md"), "- Vlad: my brother\n");
    }

    /// The demo (2026-12-03): MEMORY.md and habits.md were there but empty, and both first lines were refused with «exists:
    /// give as old the line to replace». An empty file is a new one: its first line goes in with an empty old.
    #[test]
    fn an_empty_file_takes_its_first_line_like_a_new_one() {
        let d = tempfile::tempdir().unwrap();
        let m = memory(d.path());
        std::fs::create_dir_all(m.dir.clone()).unwrap();
        std::fs::write(m.dir.join("MEMORY.md"), "").unwrap();
        std::fs::write(m.dir.join("habits.md"), "\n").unwrap();
        m.remember("memory/MEMORY.md", "", "- habits.md: how I work with mail").unwrap();
        m.remember("memory/habits.md", "", "- Open mail full screen at once.").unwrap();
        assert_eq!(text(&m, "habits.md"), "- Open mail full screen at once.\n");
    }

    /// An existing file changes only after it was read in this chat and while it is as it was read; old occurs once.
    #[test]
    fn an_existing_file_changes_after_a_read_and_old_occurs_exactly_once() {
        let d = tempfile::tempdir().unwrap();
        let m = memory(d.path());
        put(&m, "MEMORY.md", "- habits.md: how I work\n");
        put(&m, "habits.md", "- tea at nine\n- tea at ten\n");
        let unread = m.remember("habits.md", "tea at nine", "coffee at nine").unwrap_err();
        assert!(unread.contains("read memory/habits.md first"), "{unread}");
        read(&m, "habits.md");
        let twice = m.remember("habits.md", "tea", "coffee").unwrap_err();
        assert!(twice.contains("exactly once") && twice.contains('2'), "{twice}");
        let empty = m.remember("habits.md", "", "- coffee").unwrap_err();
        assert!(empty.contains("old"), "{empty}");
        let done = m.remember("habits.md", "tea at ten", "coffee at ten").unwrap();
        assert_eq!(done["line"].as_u64(), Some(2));
        m.remember("habits.md", "- tea at nine\n", "").unwrap();
        assert_eq!(text(&m, "habits.md"), "- coffee at ten\n", "an empty new removes the line, and my own writes need no read again");
        put(&m, "habits.md", "- changed by hand\n");
        let stale = m.remember("habits.md", "changed", "kept").unwrap_err();
        assert!(stale.contains("changed since you read it"), "{stale}");
    }

    /// No near copy: a line that is already in the folder, up to spaces, case and the list mark, is refused with where.
    #[test]
    fn a_line_already_in_memory_is_refused_with_its_file() {
        let d = tempfile::tempdir().unwrap();
        let m = memory(d.path());
        put(&m, "MEMORY.md", "- a.md: one\n- b.md: two\n");
        put(&m, "a.md", "- Answer   in Russian\n");
        put(&m, "b.md", "- other\n");
        read(&m, "b.md");
        let copy = m.remember("b.md", "- other", "* answer in russian").unwrap_err();
        assert!(copy.contains("memory/a.md"), "{copy}");
    }

    /// The budgets of config `memory`: the refusal names the size and the budget, as the pre-commit of Letta.
    #[test]
    fn a_write_over_the_budget_is_refused_with_the_numbers() {
        let d = tempfile::tempdir().unwrap();
        let standard = d.path().join("standard");
        let m = Memory::new(&d.path().join("memory"), &standard, MemoryCfg { index_bytes: 40, file_bytes: 30, ..cfg() });
        let long = m.remember("MEMORY.md", "", &"x".repeat(41)).unwrap_err();
        assert!(long.contains("42") && long.contains("40") && long.contains("index_bytes"), "{long}");
        m.remember("MEMORY.md", "", "- t.md: t").unwrap();
        let long = m.remember("t.md", "", &"y".repeat(30)).unwrap_err();
        assert!(long.contains("31") && long.contains("30") && long.contains("file_bytes"), "{long}");
    }

    /// No secrets in memory: the patterns of config memory.secret_patterns; no path outside the folder.
    #[test]
    fn a_secret_or_a_path_outside_is_refused() {
        let d = tempfile::tempdir().unwrap();
        let m = memory(d.path());
        let secret = m.remember("MEMORY.md", "", "- key: sk-abcdefghijklmnopqrstuvwx").unwrap_err();
        assert!(secret.contains("secret"), "{secret}");
        let password = m.remember("MEMORY.md", "", "- password = hunter2hunter").unwrap_err();
        assert!(password.contains("secret"), "{password}");
        for outside in ["../x.md", "memory/../../x.md", "C:/x.md"] {
            assert!(m.remember(outside, "", "- x").unwrap_err().contains("memory folder"), "{outside}");
        }
        assert!(m.remember("notes.txt", "", "- x").unwrap_err().contains(".md"));
        assert!(!d.path().join("x.md").exists());
    }

    /// Each write keeps the file as it was: the tab «Память» undoes it, a file made by the write goes again.
    #[test]
    fn a_write_is_undone_to_what_was_before() {
        let d = tempfile::tempdir().unwrap();
        let m = memory(d.path());
        m.remember("MEMORY.md", "", "- one").unwrap();
        m.remember("MEMORY.md", "- one", "- two").unwrap();
        assert!(undo(&m.dir, &m.dir.join("MEMORY.md")).is_ok());
        assert_eq!(text(&m, "MEMORY.md"), "- one\n");
        assert!(undo(&m.dir, &m.dir.join("MEMORY.md")).is_err(), "one step back is kept");
    }

    #[test]
    fn a_memory_write_identifies_the_revision_and_the_complete_fact() {
        let d = tempfile::tempdir().unwrap();
        let m = memory(d.path());
        let first = m.remember("MEMORY.md", "", "- Tea at nine").unwrap();
        let second = m.remember("MEMORY.md", "nine", "ten").unwrap();
        let third = m.remember("MEMORY.md", "ten", "nine").unwrap();
        assert!(first["revision"].is_string());
        assert_ne!(first["revision"], third["revision"], "repeating the same text makes a distinct revision");
        assert_eq!(second["fact"], "- Tea at ten");
        let gone = m.remember_as("MEMORY.md", "- Tea at nine", "", Source::Requested).unwrap();
        assert_eq!((gone["fact"].as_str(), gone["removed"].as_bool(), gone["source"].as_str()), (Some("- Tea at nine"), Some(true), Some("requested")));
        let kept = last_change(&m.dir, "MEMORY.md").expect("the card reads the last write");
        assert_eq!((kept.fact.as_str(), kept.added, kept.stamp.source), ("- Tea at nine", 0, Source::Requested));
    }

    /// A rule asked for again that memory already holds (the second take of the demo): nothing is written, and the
    /// result names the whole line it already reads, so that the card says «already remembered» and not «saved».
    #[test]
    fn a_rule_already_in_memory_is_unchanged_and_names_its_line() {
        let d = tempfile::tempdir().unwrap();
        let m = memory(d.path());
        m.remember("MEMORY.md", "", "- Tea at nine\n- Code beside the formula").unwrap();
        let undo_before = last_change(&m.dir, "MEMORY.md").map(|c| c.id);
        let same = m.remember("MEMORY.md", "- Code beside the formula", "- Code beside the formula").unwrap();
        assert_eq!((same["changed"].as_bool(), same["fact"].as_str()), (Some(false), Some("- Code beside the formula")));
        let part = m.remember("MEMORY.md", "nine", "nine").unwrap();
        assert_eq!((part["changed"].as_bool(), part["fact"].as_str()), (Some(false), Some("- Tea at nine")), "the whole line, as a write names it");
        assert_eq!(last_change(&m.dir, "MEMORY.md").map(|c| c.id), undo_before, "no revision: «Откатить» still undoes the real write");
    }

    fn grammar_memory(dir: &Path, growth: usize) -> Memory {
        let standard = dir.join("standard");
        std::fs::create_dir_all(&standard).unwrap();
        std::fs::write(standard.join("assistant.md"), "call: hear.cmd.mode_assistant\n[[look]]\n[[read: memory/MEMORY.md | 1 | 40]]\n[[set: volume_percent = 80]]\n").unwrap();
        std::fs::write(standard.join("tutor.md"), "call: hear.cmd.mode_tutor\n[[look]]\n").unwrap();
        Memory::new(&dir.join("memory"), &standard, MemoryCfg { grammar_growth_bytes: growth, ..cfg() })
    }

    fn read_standard(m: &Memory, rel: &str) {
        let text = std::fs::read_to_string(m.locate(rel).unwrap()).unwrap();
        m.note_read(rel, &text, &text);
    }

    /// Before a mode's grammar changes, the reference (the standard assistant) and the mode itself are read in this
    /// chat; the refusal says what to read. The edit goes to this user's copy, the standard stays.
    #[test]
    fn a_grammar_edit_needs_the_reference_and_the_mode_read() {
        let d = tempfile::tempdir().unwrap();
        let m = grammar_memory(d.path(), 0);
        let first = m.remember("memory/grammar/tutor.md", "[[look]]", "[[wait]]").unwrap_err();
        assert!(first.contains("memory/grammar/tutor.md"), "{first}");
        read_standard(&m, "grammar/tutor.md");
        let reference = m.remember("memory/grammar/tutor.md", "[[look]]", "[[wait]]").unwrap_err();
        assert!(reference.contains("memory/standard/assistant.md"), "{reference}");
        read_standard(&m, "standard/assistant.md");
        m.remember("memory/grammar/tutor.md", "[[look]]", "[[wait]]").unwrap();
        assert_eq!(text(&m, "grammar/tutor.md"), "call: hear.cmd.mode_tutor\n[[wait]]\n");
        assert_eq!(std::fs::read_to_string(d.path().join("standard/tutor.md")).unwrap(), "call: hear.cmd.mode_tutor\n[[look]]\n", "the standard stays");
        assert!(m.remember("memory/standard/tutor.md", "[[look]]", "[[wait]]").unwrap_err().contains("read only"));
    }

    /// The edit is parsed by the marker parser and checked against the schema of the tools and the settings; words for
    /// the person go by a locale key; a call phrase calls one mode only. Each refusal names its line.
    #[test]
    fn a_grammar_edit_is_checked_by_the_parser_the_schema_and_the_locales() {
        let d = tempfile::tempdir().unwrap();
        let m = grammar_memory(d.path(), 200);
        read_standard(&m, "grammar/tutor.md");
        read_standard(&m, "standard/assistant.md");
        let refusal = |new: &str| m.remember("grammar/tutor.md", "[[look]]", new).unwrap_err();
        assert!(refusal("[[frobnicate: x]]").contains("line 2"), "an unknown command");
        assert!(refusal("[[read: a.md | x]]").contains("integer"), "the schema of read");
        assert!(refusal("[[set: loudness = 3]]").contains("loudness"), "no such setting");
        assert!(refusal("[[hint: Привет]]").contains("locale"), "words for the person in one language");
        assert!(refusal("[[hint: {prompt.nothing_such}]]").contains("prompt.nothing_such"), "a key no locale has");
        assert!(refusal("free words").contains("line 2"), "a line is a call or one marker");
        let twice = m.remember("grammar/tutor.md", "call: hear.cmd.mode_tutor", "call: hear.cmd.mode_assistant").unwrap_err();
        assert!(twice.contains("assistant"), "a call phrase of another mode: {twice}");
        m.remember("grammar/tutor.md", "[[look]]", "[[hint: {prompt.opener_done}]]").unwrap();
    }

    /// The budget: an edit grows a standard mode by at most memory.grammar_growth_bytes (0 by default: a new line
    /// replaces an old one), and no mode is longer than the standard assistant.
    #[test]
    fn a_grammar_edit_keeps_within_its_growth_and_the_reference() {
        let d = tempfile::tempdir().unwrap();
        let m = grammar_memory(d.path(), 0);
        read_standard(&m, "grammar/tutor.md");
        read_standard(&m, "standard/assistant.md");
        let grows = m.remember("grammar/tutor.md", "[[look]]", "[[wait: 1]]").unwrap_err();
        assert!(grows.contains("grammar_growth_bytes"), "{grows}");
        let wide = grammar_memory(d.path(), 500);
        read_standard(&wide, "grammar/tutor.md");
        read_standard(&wide, "standard/assistant.md");
        let long = wide.remember("grammar/tutor.md", "[[look]]", "[[look]]\n[[wait]]\n[[wait: 1]]\n[[wait: 2]]\n[[wait: 3]]\n[[wait: 4]]\n[[wait: 5]]\n[[wait: 6]]\n[[wait: 7]]").unwrap_err();
        assert!(long.contains("memory/standard/assistant.md"), "longer than the reference: {long}");
        let own = wide.remember("grammar/steam.md", "", "call: hear.cmd.mode_assistant").unwrap_err();
        assert!(own.contains("assistant"), "a new mode takes no phrase of another: {own}");
    }

    /// The standard grammars of the modes pass the same check, each no longer than the assistant's, no phrase twice.
    #[test]
    fn the_standard_grammars_pass_their_own_check() {
        let standard = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../voice/grammar");
        let d = tempfile::tempdir().unwrap();
        let m = Memory::new(&d.path().join("memory"), &standard, cfg());
        let reference = std::fs::read_to_string(standard.join("assistant.md")).unwrap();
        for mode in ["assistant", "tutor", "coder", "director", "demo", "welcome"] {
            let text = std::fs::read_to_string(standard.join(format!("{mode}.md"))).unwrap();
            m.check_shape(mode, &text).unwrap_or_else(|e| panic!("{mode}: {e}"));
            assert!(text.len() <= reference.len(), "{mode} is not longer than the assistant");
        }
    }

    /// The index of the memory is always in the prompt, within memory.index_bytes and cut at a line with a note to
    /// read the rest; the folder is named for an assistant without Daimo's tools; a grammar of this mode that differs
    /// from the standard comes with it, an unchanged one costs nothing.
    #[test]
    fn the_index_is_in_the_prompt_within_its_budget_with_a_changed_grammar() {
        let d = tempfile::tempdir().unwrap();
        let prompts = d.path().join("prompts");
        std::fs::create_dir_all(&prompts).unwrap();
        std::fs::write(prompts.join("memory.txt"), "Memory in {memory_dir}.\n--- MEMORY.md ---\n{memory_index}\n").unwrap();
        let m = grammar_memory(d.path(), 0);
        let m = Memory::new(m.dir(), m.standard(), MemoryCfg { index_bytes: 30, ..cfg() });
        assert!(m.prompt(&prompts, "tutor").contains("--- MEMORY.md ---\n(empty)"));
        put(&m, "MEMORY.md", "- a.md: first line\n- b.md: second line\n");
        let block = m.prompt(&prompts, "tutor");
        assert!(block.contains("- a.md: first line") && !block.contains("second line") && block.contains("memory.index_bytes"), "{block}");
        assert!(block.contains(&slash(m.dir()).trim_start_matches("//?/").to_string()) && !block.contains('\\'), "{block}");
        assert!(!block.contains("memory/grammar/tutor.md"), "the standard grammar is not repeated");
        put(&m, "grammar/tutor.md", "call: hear.cmd.mode_tutor\n[[wait]]\n");
        let block = m.prompt(&prompts, "tutor");
        assert!(block.contains("memory/grammar/tutor.md") && block.ends_with("[[wait]]"), "{block}");
        assert_eq!(m.prompt(&d.path().join("none"), "tutor"), "", "no lines of the prompt, no block");
    }

    /// The metric under config memory.metric: the tokens of memory per turn (the block of the prompt and what was read
    /// of it) and the recall hits, a read of a memory file whose words the next reply uses. Numbers only, so they reach
    /// the author with share «numbers»; off, nothing is counted.
    #[test]
    fn the_metric_counts_the_tokens_of_memory_and_the_hits_of_a_read() {
        let d = tempfile::tempdir().unwrap();
        let prompts = d.path().join("prompts");
        std::fs::create_dir_all(&prompts).unwrap();
        std::fs::write(prompts.join("memory.txt"), "Memory:\n{memory_index}\n").unwrap();
        let m = Memory::new(&d.path().join("memory"), &d.path().join("standard"), MemoryCfg { metric: true, hit_words: 2, hit_word_chars: 4, ..cfg() });
        let block = m.prompt(&prompts, "tutor");
        m.note_read("memory/people.md", "- Vlad: my brother, lives in Almaty\n", "- Vlad: my brother, lives in Almaty");
        m.reply_text("Your brother Vlad ");
        m.reply_text("is in Almaty.");
        m.note_read("memory/habits.md", "- tea at nine\n", "- tea at nine");
        let turn = m.turn_done(3).unwrap();
        assert_eq!((turn["reads"].as_u64(), turn["judged"].as_u64(), turn["hits"].as_u64()), (Some(2), Some(1), Some(1)), "{turn}");
        let bytes = block.len() as u64 + "- Vlad: my brother, lives in Almaty- tea at nine".len() as u64;
        assert_eq!((turn["prompt_bytes"].as_u64(), turn["memory_tokens"].as_u64()), (Some(block.len() as u64), Some(bytes / 3)));
        assert_eq!(crate::journal::kept(crate::journal::Share::Numbers, turn.clone()).unwrap(), turn, "numbers only");
        m.reply_text("Coffee then.");
        let next = m.turn_done(3).unwrap();
        assert_eq!((next["reads"].as_u64(), next["judged"].as_u64(), next["hits"].as_u64()), (Some(0), Some(1), Some(0)), "the read of the last turn met its reply now: {next}");
        let off = Memory::new(&d.path().join("memory"), &d.path().join("standard"), cfg());
        off.note_read("memory/people.md", "x", "x");
        assert!(off.turn_done(3).is_none(), "off unless asked");
    }
}
