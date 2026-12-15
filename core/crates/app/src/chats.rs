//! The chats of Daimo with Claude, Codex and its own model, for the column of the main window and «Недавние сессии»
//! (one catalog): Claude Code keeps each one as `<id>.jsonl` under `~/.claude/projects/<the folder's name with every
//! odd character a dash>/`, Codex under `~/.codex/sessions`, the own model in Daimo's state folder.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::SystemTime;

use serde_json::Value;

/// Where Claude Code keeps the conversations that were run in `cwd`.
pub fn project_dir(claude_home: &Path, cwd: &Path) -> PathBuf {
    let name: String = cwd.to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    claude_home.join("projects").join(name)
}

/// The models Codex offers and the efforts of each, from its own cache (`~/.codex/models_cache.json`): the ones it
/// lists, in its order. Nothing when there is no cache: the config's menu_choices are used then.
pub fn codex_catalog(cache: &str) -> Vec<(crate::config::Choice, Vec<crate::config::Choice>)> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(cache) else { return Vec::new() };
    let choice = |id: &str, label: &str| crate::config::Choice { id: id.into(), label: label.into() };
    v["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| m["visibility"] == "list")
        .filter_map(|m| {
            let id = m["slug"].as_str()?;
            let efforts = m["supported_reasoning_levels"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|l| l["effort"].as_str().map(|e| choice(e, e)))
                .collect();
            Some((choice(id, m["display_name"].as_str().unwrap_or(id)), efforts))
        })
        .collect()
}

// The column of the main window (docs/scenario-graph.md, «Главное окно»): the chats of Claude, Codex and the own model
// together, newest first, each with its title, its model and its history, read only from the files of each provider.
// What a provider does not keep (a title, the model of the own model) Daimo keeps beside its chat pointers, in
// `<state>/chats.json`.

/// A chat of the column: whose it is ("claude", "codex", "api"), its id, title, model and effort, when its file last
/// changed, and for a branch the title of the chat it came from ("" when that one is not known any more).
#[derive(Debug, Clone, PartialEq)]
pub struct Listed {
    pub provider: &'static str,
    pub id: String,
    pub title: String,
    pub model: String,
    pub modified: SystemTime,
    pub file: PathBuf,
    pub effort: String,
    pub parent: Option<String>,
    pub api_address: Option<String>,
}

impl Listed {
    pub fn key(&self) -> String {
        key(self.provider, &self.id)
    }
}

/// One name for a chat across the providers: the same id of two providers is two chats.
pub fn key(provider: &str, id: &str) -> String {
    format!("{provider}:{id}")
}

/// A new chat not started yet (the page «Новый чат», or a branch picked in another model): its kind, model and
/// effort, and for a branch the key of the chat it comes from. It starts with the first message sent to it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Draft {
    pub provider: &'static str,
    pub model: String,
    pub effort: String,
    pub parent: Option<String>,
    pub api_address: Option<String>,
}

/// Where the chats of Daimo lie: Claude Code's folder of Daimo's own place (`~/.claude/projects/<place>`), Codex's
/// sessions and its index of names (`~/.codex/sessions`, `~/.codex/session_index.jsonl`) with the folder Codex runs
/// in for Daimo, and Daimo's state folder (the history of the own model and `chats.json`).
#[derive(Debug, Clone)]
pub struct Places {
    pub claude: PathBuf,
    pub codex_sessions: PathBuf,
    pub codex_index: PathBuf,
    pub codex_cwd: PathBuf,
    pub state: PathBuf,
}

/// What Daimo keeps of a chat on its side (docs/daimo-chat-branching-research.md): its provider, the model its file
/// names, a title the provider has none of, the model and effort the person picked in the chat (they win over the
/// file's), the chat a branch came from (its key), and whether the person deleted it from Daimo's list (the file of
/// Claude or Codex stays, so the chat is kept as hidden).
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Known {
    pub provider: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chosen: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_address: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    /// the mode the chat was last talked in (the talk that comes back to it goes on in it)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
}

static CATALOG_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn catalog_file(state: &Path) -> PathBuf {
    state.join("chats.json")
}

fn catalog(state: &Path) -> std::collections::BTreeMap<String, Known> {
    std::fs::read_to_string(catalog_file(state)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

fn write_catalog(state: &Path, all: &std::collections::BTreeMap<String, Known>) {
    let written = std::fs::create_dir_all(state).and_then(|_| std::fs::write(catalog_file(state), serde_json::to_string_pretty(all)?));
    if let Err(e) = written {
        crate::log::say_log("chats", &format!("chats.json: {e}"));
    }
}

/// What Daimo keeps of the chat `id` of `provider`.
pub fn known(state: &Path, provider: &str, id: &str) -> Option<Known> {
    catalog(state).remove(&key(provider, id))
}

/// Notes the provider of a chat, and its model or title when given; what is not given stays as it was.
pub fn remember(state: &Path, provider: &str, id: &str, model: Option<&str>, title: Option<&str>) {
    if id.is_empty() {
        return;
    }
    let _lock = CATALOG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = catalog(state);
    let before = all.get(&key(provider, id)).cloned();
    let entry = all.entry(key(provider, id)).or_insert_with(|| Known { provider: provider.into(), ..Known::default() });
    if let Some(m) = model.filter(|m| !m.is_empty()) {
        entry.model = Some(m.into());
    }
    if let Some(t) = title.filter(|t| !t.is_empty()) {
        entry.title = Some(t.into());
    }
    if before.as_ref() != Some(entry) {
        write_catalog(state, &all);
    }
}

/// Changes what Daimo keeps of a chat under the lock, and writes it when it changed.
fn change(state: &Path, provider: &str, id: &str, f: impl FnOnce(&mut Known)) {
    if id.is_empty() {
        return;
    }
    let _lock = CATALOG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = catalog(state);
    let before = all.get(&key(provider, id)).cloned();
    let entry = all.entry(key(provider, id)).or_insert_with(|| Known { provider: provider.into(), ..Known::default() });
    f(entry);
    if before.as_ref() != Some(entry) {
        write_catalog(state, &all);
    }
}

/// The model or effort the person picked in the chat (the picker beside its text field); what is not given stays.
pub fn pick(state: &Path, provider: &str, id: &str, model: Option<&str>, effort: Option<&str>) {
    pick_at(state, provider, id, model, effort, None);
}

pub fn pick_at(state: &Path, provider: &str, id: &str, model: Option<&str>, effort: Option<&str>, address: Option<&str>) {
    change(state, provider, id, |k| {
        if let Some(m) = model.filter(|m| !m.is_empty()) {
            k.chosen = Some(m.into());
            k.api_address = address.map(str::to_owned);
        }
        if let Some(e) = effort.filter(|e| !e.is_empty()) {
            k.effort = Some(e.into());
        }
    });
}

/// The mode the talk has in this chat now: kept for the chat, as its model is.
pub fn talked_in(state: &Path, provider: &str, id: &str, mode: &str) {
    change(state, provider, id, |k| k.mode = Some(mode.into()));
}

/// A new chat that is a branch of `parent` (its key, chats::key) with its model.
pub fn branch(state: &Path, provider: &str, id: &str, parent: &str, model: Option<&str>) {
    change(state, provider, id, |k| {
        k.parent = Some(parent.into());
        if let Some(m) = model.filter(|m| !m.is_empty()) {
            k.chosen = Some(m.into());
        }
    });
}

/// «Скрыть чат»: the chat leaves Daimo's column and stays out of it. The file of its provider is not touched.
pub fn hide(state: &Path, provider: &str, id: &str) {
    change(state, provider, id, |k| k.hidden = true);
}

/// Removes a local session file found by the provider's listing. A concurrent deletion also succeeds.
pub fn delete_local(chat: &Listed) -> std::io::Result<()> {
    match std::fs::remove_file(&chat.file) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

/// Drops Daimo's copies after the provider has removed the session.
pub fn forget(state: &Path, provider: &str, id: &str) {
    let _ = std::fs::remove_file(crate::handoff::file_for(state, id));
    let _lock = CATALOG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = catalog(state);
    if all.remove(&key(provider, id)).is_some() {
        write_catalog(state, &all);
    }
}

/// The history a branch of a chat gets, by the handoff Daimo already has (handoff.rs): the compact of the chat with
/// its fresh tail when one was made (its buffer in the state folder), else its last replies read from its file, in a
/// budget of `tokens` (History::unsummarised). No new summary is asked: the model of the chat may be at its limit.
pub fn branch_context(state: &Path, provider: &str, id: &str, file: &Path, limits: crate::handoff::Limits, tokens: usize) -> String {
    let mut h = crate::handoff::History::new(limits);
    let buffer = crate::handoff::file_for(state, id);
    if buffer.is_file() {
        h.attach(buffer);
    }
    if h.is_empty() && h.compact(tokens).is_none() {
        let mut asked: Option<String> = None;
        for said in history(provider, file, limits.entry_bytes) {
            match said {
                Said::Person(p) if p.result.is_none() => asked = Some(p.words),
                Said::Model(text) => h.record(&asked.take().unwrap_or_default(), &text),
                _ => {}
            }
        }
        if let Some(last) = asked {
            h.record(&last, "");
        }
    }
    h.unsummarised(tokens)
}

/// The person's own words in a message Daimo composed: the request after a carried context, without Daimo's lines in
/// brackets (the screen, the reminder); none for the warm-up, the instructions of a folder and the system's notes.
pub fn own_words(text: &str) -> Option<String> {
    own_parts(text).filter(|p| p.result.is_none()).map(|p| p.words)
}

/// A message of the person by its parts (compose::parts), or None when nothing in it is the person's: a message of
/// the program itself (its AGENTS.md, a probe). A marker's result Daimo sent back is kept: its card shows it.
pub fn own_parts(text: &str) -> Option<crate::compose::Parts> {
    let p = crate::compose::parts(text);
    let t = &p.words;
    let skip = t.is_empty() || t.starts_with('<') || t.starts_with("# AGENTS.md") || t.starts_with("Reply with the single character")
        || t == crate::talk::WARM_UP;
    (!skip || p.result.is_some()).then_some(p)
}

/// The first line of a text, its spaces made one, cut to `max` characters with an ellipsis.
fn clip(text: &str, max: usize) -> String {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default();
    let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(max) {
        Some((i, _)) => format!("{}…", &line[..i]),
        None => line,
    }
}

/// What a file of a chat says about it: Codex's id and folder, the provider's own title, the person's first words and
/// the model.
#[derive(Debug, Clone, Default)]
struct Meta {
    id: Option<String>,
    cwd: Option<String>,
    title: Option<String>,
    first: Option<String>,
    model: Option<String>,
}

/// The text of a file, whole when it is small, else its start and its end: the first words come early, the titles and
/// the model of the last answer late.
fn head_and_tail(path: &Path) -> Option<String> {
    use std::io::{Read, Seek, SeekFrom};
    const WHOLE: u64 = 4 << 20;
    const PIECE: u64 = 1 << 20;
    let mut f = std::fs::File::open(path).ok()?;
    let size = f.metadata().ok()?.len();
    let mut bytes = Vec::new();
    if size <= WHOLE {
        f.read_to_end(&mut bytes).ok()?;
        return Some(String::from_utf8_lossy(&bytes).into_owned());
    }
    (&mut f).take(PIECE).read_to_end(&mut bytes).ok()?;
    let head = String::from_utf8_lossy(&bytes).into_owned();
    f.seek(SeekFrom::Start(size - PIECE)).ok()?;
    bytes.clear();
    f.read_to_end(&mut bytes).ok()?;
    let tail = String::from_utf8_lossy(&bytes).into_owned();
    // the cut lines at the seams are not JSON and are passed over
    Some(format!("{head}\n{tail}"))
}

fn text_parts(content: &Value, kinds: &[&str]) -> String {
    match content {
        Value::String(s) => s.clone(),
        Value::Array(parts) => parts
            .iter()
            .filter(|p| p["type"].as_str().is_some_and(|t| kinds.contains(&t)))
            .filter_map(|p| p["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

fn read_meta(provider: &str, path: &Path) -> Meta {
    let mut m = Meta::default();
    if provider == "api" {
        let all: Vec<Value> = std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        m.first = all.iter().filter(|x| x["role"] == "user").find_map(|x| own_words(&text_parts(&x["content"], &["text"])));
        return m;
    }
    let Some(text) = head_and_tail(path) else { return m };
    let (mut custom, mut ai) = (None, None);
    for line in text.lines() {
        let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
        if provider == "claude" {
            match v["type"].as_str() {
                Some("custom-title") => custom = v["customTitle"].as_str().map(String::from),
                Some("ai-title") => ai = v["aiTitle"].as_str().map(String::from),
                Some("user") if m.first.is_none() && v["isSidechain"] != true => m.first = own_words(&text_parts(&v["message"]["content"], &["text"])),
                Some("assistant") => {
                    if let Some(model) = v["message"]["model"].as_str().filter(|x| !x.is_empty() && !x.starts_with('<')) {
                        m.model = Some(model.into());
                    }
                }
                _ => {}
            }
            if m.cwd.is_none() {
                m.cwd = v["cwd"].as_str().map(String::from);
            }
        } else {
            let p = &v["payload"];
            match v["type"].as_str() {
                Some("session_meta") => {
                    m.id = p["id"].as_str().map(String::from);
                    m.cwd = p["cwd"].as_str().map(String::from);
                }
                Some("turn_context") => m.model = p["model"].as_str().map(String::from).or(m.model.take()),
                Some("response_item") if m.first.is_none() && p["type"] == "message" && p["role"] == "user" => {
                    m.first = own_words(&text_parts(&p["content"], &["input_text", "text"]));
                }
                _ => {}
            }
        }
    }
    m.title = custom.or(ai);
    m
}

type MetaCache = std::collections::HashMap<PathBuf, (SystemTime, u64, Meta)>;
static META: LazyLock<std::sync::Mutex<MetaCache>> = LazyLock::new(Default::default);

/// The meta of a file, read again only after it changed.
fn meta(provider: &str, path: &Path, modified: SystemTime, len: u64) -> Meta {
    let mut cache = META.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((t, l, m)) = cache.get(path) {
        if *t == modified && *l == len {
            return m.clone();
        }
    }
    let m = read_meta(provider, path);
    cache.insert(path.to_path_buf(), (modified, len, m.clone()));
    m
}

/// The files of `dir` (and of its folders when `deep`), each with when it changed and its size, newest first.
fn files_under(dir: &Path, ext: &str, deep: bool) -> Vec<(PathBuf, SystemTime, u64)> {
    let mut out = Vec::new();
    let mut dirs = vec![dir.to_path_buf()];
    while let Some(d) = dirs.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let path = e.path();
            let Ok(info) = e.metadata() else { continue };
            if info.is_dir() {
                if deep {
                    dirs.push(path);
                }
            } else if path.extension().is_some_and(|x| x == ext) {
                if let Ok(t) = info.modified() {
                    out.push((path, t, info.len()));
                }
            }
        }
    }
    out.sort_by(|a, b| b.1.cmp(&a.1));
    out
}

/// Codex's names of its chats (`session_index.jsonl`): the last name of each id.
fn codex_names(index: &Path) -> std::collections::HashMap<String, String> {
    std::fs::read_to_string(index)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter_map(|v| Some((v["id"].as_str()?.to_string(), v["thread_name"].as_str()?.to_string())))
        .filter(|(_, name)| !name.trim().is_empty())
        .collect()
}

/// The newest `n` chats of Claude, Codex and the own model together, newest first, their titles cut to `max_title`.
/// The title is the provider's own (Claude Code's custom or ai title, Codex's name), else the one Daimo keeps, else the
/// person's first words, which Daimo then keeps. The model is the one the file names, else the one Daimo keeps.
pub fn list(p: &Places, n: usize, max_title: usize) -> Vec<Listed> {
    let mut found: Vec<(&'static str, String, PathBuf, SystemTime, Meta)> = Vec::new();
    for (path, t, len) in files_under(&p.claude, "jsonl", false).into_iter().take(n) {
        let id = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        found.push(("claude", id, path.clone(), t, meta("claude", &path, t, len)));
    }
    let want = p.codex_cwd.to_string_lossy().replace('\\', "/").to_lowercase();
    let mut codex = 0;
    for (path, t, len) in files_under(&p.codex_sessions, "jsonl", true) {
        if codex == n {
            break;
        }
        let m = meta("codex", &path, t, len);
        let here = m.cwd.as_deref().is_some_and(|c| c.replace('\\', "/").to_lowercase() == want);
        if let (true, Some(id)) = (here, m.id.clone()) {
            codex += 1;
            found.push(("codex", id, path, t, m));
        }
    }
    let api: Vec<_> = std::fs::read_dir(&p.state).into_iter().flatten().flatten().filter_map(|e| {
        let path = e.path();
        let id = path.file_name()?.to_str()?.strip_prefix("voice-api-")?.strip_suffix(".json")?.to_string();
        let info = e.metadata().ok()?;
        Some((id, path, info.modified().ok()?, info.len()))
    }).collect();
    for (id, path, t, len) in api {
        let m = meta("api", &path, t, len);
        found.push(("api", id, path, t, m));
    }
    let names = codex_names(&p.codex_index);
    let _lock = CATALOG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut kept = catalog(&p.state);
    // a chat hidden from Daimo's list (hide) stays out of it, though its provider keeps its file
    found.retain(|(provider, id, ..)| !kept.get(&key(provider, id)).is_some_and(|k| k.hidden));
    found.sort_by(|a, b| b.3.cmp(&a.3));
    found.truncate(n);
    let before = kept.clone();
    let mut out: Vec<Listed> = found
        .into_iter()
        .filter_map(|(provider, id, file, modified, m)| {
            let entry = kept.entry(key(provider, &id)).or_insert_with(|| Known { provider: provider.into(), ..Known::default() });
            let own = m.title.clone().or_else(|| (provider == "codex").then(|| names.get(&id).cloned()).flatten());
            let title = match own {
                Some(t) => t,
                None => match (&entry.title, &m.first) {
                    (Some(t), _) => t.clone(),
                    (None, Some(first)) => {
                        let t = clip(first, crate::config::MainWindow::default().title.max(max_title));
                        entry.title = Some(t.clone());
                        t
                    }
                    (None, None) => return None, // nothing said in it yet: not a chat to go back to
                },
            };
            if let Some(model) = &m.model {
                entry.model = Some(model.clone());
            }
            let model = entry.chosen.clone().or(entry.model.clone()).unwrap_or_default();
            let (effort, parent) = (entry.effort.clone().unwrap_or_default(), entry.parent.clone());
            Some(Listed { provider, id, title: clip(&title, max_title), model, modified, file, effort, parent, api_address: entry.api_address.clone() })
        })
        .collect();
    // a branch shows the title of its parent: the one of the column, else the one Daimo keeps
    let titles: std::collections::HashMap<String, String> = out.iter().map(|c| (c.key(), c.title.clone())).collect();
    for c in &mut out {
        if let Some(parent) = c.parent.take() {
            c.parent = Some(titles.get(&parent).cloned().or_else(|| kept.get(&parent).and_then(|k| k.title.clone())).unwrap_or_default());
        }
    }
    if kept != before {
        write_catalog(&p.state, &kept);
    }
    out
}

/// A line of the history of a chat: the person's message by its parts, the model's text, or a tool result as its
/// tool and one short line of what it gave back.
#[derive(Debug, Clone, PartialEq)]
pub enum Said {
    Person(crate::compose::Parts),
    /// the reasoning of a thinking model before its reply (the own model's file keeps it beside the reply)
    Thinking(String),
    Model(String),
    Tool { name: String, output: String },
}

/// What was read of a file of a chat: up to where, the names of the tools by their call, and the lines.
#[derive(Default, Clone)]
struct Reading {
    len: u64,
    modified: Option<SystemTime>,
    offset: u64,
    names: std::collections::HashMap<String, String>,
    said: Vec<Said>,
}

static HISTORY: LazyLock<std::sync::Mutex<std::collections::HashMap<(PathBuf, usize), Reading>>> = LazyLock::new(Default::default);

fn push_model(said: &mut Vec<Said>, text: &str) {
    let text = text.trim();
    if text.is_empty() {
        return;
    }
    // Claude Code writes each piece of one answer as a line of its own: one answer is one line of the history
    if let Some(Said::Model(last)) = said.last_mut() {
        last.push_str("\n\n");
        last.push_str(text);
    } else {
        said.push(Said::Model(text.into()));
    }
}

/// A tool result: its tool, and the first line of its output cut so that both make at most `chars` characters.
fn tool_line(name: &str, output: &str, chars: usize) -> Said {
    let first = output.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default();
    Said::Tool { name: name.into(), output: clip(first, chars.saturating_sub(name.chars().count() + 3)) }
}

fn output_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(parts) => parts.iter().filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join("\n"),
        _ => String::new(),
    }
}

/// One line of a jsonl file of a chat into the history.
fn read_line(provider: &str, line: &str, r: &mut Reading, chars: usize) {
    let Ok(v) = serde_json::from_str::<Value>(line) else { return };
    if provider == "claude" {
        if v["isSidechain"] == true || v["isMeta"] == true {
            return;
        }
        let content = &v["message"]["content"];
        match v["type"].as_str() {
            Some("user") => {
                if let Some(words) = own_parts(&text_parts(content, &["text"])) {
                    r.said.push(Said::Person(words));
                }
                for part in content.as_array().into_iter().flatten().filter(|p| p["type"] == "tool_result") {
                    let name = part["tool_use_id"].as_str().and_then(|id| r.names.get(id)).cloned().unwrap_or_else(|| "tool".into());
                    r.said.push(tool_line(&name, &output_text(&part["content"]), chars));
                }
            }
            Some("assistant") => {
                push_model(&mut r.said, &text_parts(content, &["text"]));
                for part in content.as_array().into_iter().flatten().filter(|p| p["type"] == "tool_use") {
                    if let (Some(id), Some(name)) = (part["id"].as_str(), part["name"].as_str()) {
                        r.names.insert(id.into(), name.into());
                    }
                }
            }
            _ => {}
        }
        return;
    }
    let p = &v["payload"];
    if v["type"] != "response_item" {
        return;
    }
    match p["type"].as_str() {
        Some("message") if p["role"] == "user" => {
            if let Some(words) = own_parts(&text_parts(&p["content"], &["input_text", "text"])) {
                r.said.push(Said::Person(words));
            }
        }
        Some("message") if p["role"] == "assistant" => push_model(&mut r.said, &text_parts(&p["content"], &["output_text", "text"])),
        Some("function_call" | "custom_tool_call" | "local_shell_call") => {
            if let Some(id) = p["call_id"].as_str() {
                r.names.insert(id.into(), p["name"].as_str().unwrap_or("shell").into());
            }
        }
        Some("function_call_output" | "custom_tool_call_output") => {
            let name = p["call_id"].as_str().and_then(|id| r.names.get(id)).cloned().unwrap_or_else(|| "tool".into());
            r.said.push(tool_line(&name, &output_text(&p["output"]), chars));
        }
        _ => {}
    }
}

/// The history of the own model from its file in the state folder (an array of messages in the format of OpenAI).
fn read_api(path: &Path, chars: usize) -> Vec<Said> {
    let all: Vec<Value> = std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    let mut r = Reading::default();
    for m in &all {
        match m["role"].as_str() {
            Some("user") => {
                if let Some(words) = own_parts(&text_parts(&m["content"], &["text"])) {
                    r.said.push(Said::Person(words));
                }
            }
            Some("assistant") => {
                if let Some(thinking) = m["reasoning"].as_str().filter(|t| !t.trim().is_empty()) {
                    r.said.push(Said::Thinking(thinking.to_string()));
                }
                push_model(&mut r.said, &text_parts(&m["content"], &["text"]));
                for call in m["tool_calls"].as_array().into_iter().flatten() {
                    if let (Some(id), Some(name)) = (call["id"].as_str(), call["function"]["name"].as_str()) {
                        r.names.insert(id.into(), name.into());
                    }
                }
            }
            Some("tool") => {
                let name = m["tool_call_id"].as_str().and_then(|id| r.names.get(id)).cloned().unwrap_or_else(|| "tool".into());
                r.said.push(tool_line(&name, &output_text(&m["content"]), chars));
            }
            _ => {}
        }
    }
    r.said
}

/// The history of a chat as its file holds it, read only. A file read before is read on from where it was when it
/// grew, and not read at all when it did not change; each tool result is one line of at most `tool_chars` characters.
pub fn history(provider: &str, file: &Path, tool_chars: usize) -> Vec<Said> {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(info) = std::fs::metadata(file) else { return Vec::new() };
    let (len, modified) = (info.len(), info.modified().ok());
    let mut cache = HISTORY.lock().unwrap_or_else(|e| e.into_inner());
    let r = cache.entry((file.to_path_buf(), tool_chars)).or_default();
    if r.len == len && r.modified == modified && r.modified.is_some() {
        return r.said.clone();
    }
    if provider == "api" {
        *r = Reading { len, modified, said: read_api(file, tool_chars), ..Reading::default() };
        return r.said.clone();
    }
    if len < r.offset {
        *r = Reading::default(); // the file was written anew: read from its start
    }
    let mut bytes = Vec::new();
    if let Ok(mut f) = std::fs::File::open(file) {
        if f.seek(SeekFrom::Start(r.offset)).is_ok() {
            let _ = f.read_to_end(&mut bytes);
        }
    }
    // only whole lines: a line being written is read at the next look
    let whole = bytes.iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
    for line in String::from_utf8_lossy(&bytes[..whole]).lines() {
        read_line(provider, line, r, tool_chars);
    }
    r.offset += whole as u64;
    (r.len, r.modified) = (len, modified);
    r.said.clone()
}

/// The tail of a history: the last `pages` pages of `size` lines, and how many older lines are not shown.
pub fn tail(said: &[Said], pages: usize, size: usize) -> (usize, &[Said]) {
    let hidden = said.len().saturating_sub(pages.max(1).saturating_mul(size.max(1)));
    (hidden, &said[hidden..])
}

#[cfg(test)]
mod warm_up_tests {
    /// The warm-up of the prompt cache is no word of the person: it names no chat and shows no message.
    #[test]
    fn the_warm_up_names_no_chat() {
        assert_eq!(super::own_words(crate::talk::WARM_UP), None);
        assert_eq!(super::own_words("Проверь почту.").as_deref(), Some("Проверь почту."));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folder_name_is_the_path_with_odd_characters_as_dashes() {
        let d = project_dir(Path::new(r"C:\Users\ramaf\.claude"), Path::new(r"C:\Users\ramaf\.tutor-voice-cwd"));
        assert_eq!(d, Path::new(r"C:\Users\ramaf\.claude").join("projects").join("C--Users-ramaf--tutor-voice-cwd"));
    }
}

#[cfg(test)]
mod catalog_tests {
    use super::*;

    #[test]
    fn the_codex_models_are_the_listed_ones_of_its_cache_each_with_its_efforts() {
        let cache = serde_json::json!({"models": [
            {"slug": "gpt-6.2-sol", "display_name": "GPT-6.2-Sol", "visibility": "list",
             "supported_reasoning_levels": [{"effort": "low"}, {"effort": "high"}]},
            {"slug": "gpt-reserve", "display_name": "GPT-Reserve", "visibility": "hide", "supported_reasoning_levels": []},
            {"slug": "gpt-6-luna", "display_name": "GPT-6-Luna", "visibility": "list",
             "supported_reasoning_levels": [{"effort": "medium"}]}
        ]})
        .to_string();
        let got = codex_catalog(&cache);
        let shown: Vec<(&str, &str, Vec<&str>)> =
            got.iter().map(|(m, e)| (m.id.as_str(), m.label.as_str(), e.iter().map(|c| c.id.as_str()).collect())).collect();
        assert_eq!(shown, [("gpt-6.2-sol", "GPT-6.2-Sol", vec!["low", "high"]), ("gpt-6-luna", "GPT-6-Luna", vec!["medium"])]);
        assert!(codex_catalog("not json").is_empty());
    }
}

#[cfg(test)]
mod column_tests {
    use super::*;
    use serde_json::json;
    use std::io::Write;
    use std::time::Duration;

    fn lines(v: &[serde_json::Value]) -> String {
        v.iter().map(|x| format!("{x}\n")).collect()
    }

    fn touch(path: &Path, secs_ago: u64) {
        std::fs::File::options().write(true).open(path).unwrap().set_modified(SystemTime::now() - Duration::from_secs(secs_ago)).unwrap();
    }

    fn claude_chat(title: Option<&str>) -> String {
        let mut v = vec![
            json!({"type": "user", "cwd": "C:/own", "message": {"role": "user", "content": "Reply with the single character … and nothing else."}}),
            json!({"type": "user", "message": {"role": "user", "content": "[screen: a.md]\nПочему RMSNorm?"}}),
            json!({"type": "assistant", "message": {"model": "claude-opus-5-5", "content": [
                {"type": "thinking", "thinking": "hm"}, {"type": "text", "text": "Потому что дешевле."},
                {"type": "tool_use", "id": "t1", "name": "Read", "input": {"file_path": "a.md"}}]}}),
            json!({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": "t1", "content": [{"type": "text", "text": "\nline one\nline two"}]}]}}),
            json!({"type": "assistant", "message": {"model": "claude-opus-5-5", "content": [{"type": "text", "text": "Готово."}]}}),
        ];
        if let Some(t) = title {
            v.push(json!({"type": "ai-title", "aiTitle": t}));
        }
        lines(&v)
    }

    fn codex_chat(id: &str, cwd: &str) -> String {
        lines(&[
            json!({"type": "session_meta", "payload": {"id": id, "cwd": cwd}}),
            json!({"type": "turn_context", "payload": {"model": "gpt-6.1", "cwd": cwd}}),
            json!({"type": "response_item", "payload": {"type": "message", "role": "developer", "content": [{"type": "input_text", "text": "You are Daimo"}]}}),
            json!({"type": "response_item", "payload": {"type": "message", "role": "user", "content": [{"type": "input_text", "text": "# AGENTS.md instructions"}]}}),
            json!({"type": "response_item", "payload": {"type": "message", "role": "user", "content": [{"type": "input_text", "text": "[Reminder, not from the user: be short.]\nОткрой заметку про RoPE"}]}}),
            json!({"type": "response_item", "payload": {"type": "function_call", "name": "shell", "arguments": "{}", "call_id": "k1"}}),
            json!({"type": "response_item", "payload": {"type": "function_call_output", "call_id": "k1", "output": "done\nmore"}}),
            json!({"type": "response_item", "payload": {"type": "message", "role": "assistant", "content": [{"type": "output_text", "text": "Открыл."}]}}),
        ])
    }

    /// Small copies of the three kinds of chat in a temporary home: Claude Code's folder of Daimo, Codex's sessions
    /// with its index of names, and the history of the own model in Daimo's state folder.
    fn places() -> (tempfile::TempDir, Places) {
        let d = tempfile::tempdir().unwrap();
        let p = Places {
            claude: d.path().join("claude/projects/own"),
            codex_sessions: d.path().join("codex/sessions"),
            codex_index: d.path().join("codex/session_index.jsonl"),
            codex_cwd: PathBuf::from("C:/tutor"),
            state: d.path().join("state"),
        };
        std::fs::create_dir_all(p.claude.join("named/subagents")).unwrap();
        std::fs::write(p.claude.join("named/subagents/agent-1.jsonl"), claude_chat(Some("A subagent"))).unwrap();
        std::fs::create_dir_all(p.codex_sessions.join("2026/11/28")).unwrap();
        std::fs::create_dir_all(&p.state).unwrap();
        let api = json!([
            {"role": "user", "content": "Привет, найди таймаут"},
            {"role": "assistant", "content": null, "tool_calls": [{"id": "x", "type": "function", "function": {"name": "search", "arguments": "{}"}}]},
            {"role": "tool", "tool_call_id": "x", "content": "{\"ok\":true,\"path\":\"config.rs\"}"},
            {"role": "assistant", "content": "Нашёл в config.rs."}]);
        let day = p.codex_sessions.join("2026/11/28");
        let files = [
            (p.claude.join("named.jsonl"), claude_chat(Some("Нормы в трансформере")), 50),
            (p.claude.join("plain.jsonl"), claude_chat(None), 40),
            (day.join("rollout-2026-11-28T10-00-00-c1.jsonl"), codex_chat("c1", "C:/tutor"), 30),
            (day.join("rollout-2026-11-28T10-00-01-c2.jsonl"), codex_chat("c2", "C:/tutor"), 20),
            (day.join("rollout-2026-11-28T10-00-02-c3.jsonl"), codex_chat("c3", "C:/elsewhere"), 5),
            (p.state.join("voice-api-a1.json"), api.to_string(), 10),
        ];
        for (path, text, ago) in &files {
            std::fs::write(path, text).unwrap();
            touch(path, *ago);
        }
        let index = lines(&[
            json!({"id": "c1", "thread_name": "Старое имя", "updated_at": "2026-11-28T10:00:00Z"}),
            json!({"id": "c1", "thread_name": "Заметка про RoPE", "updated_at": "2026-11-28T10:05:00Z"}),
        ]);
        std::fs::write(&p.codex_index, index).unwrap();
        (d, p)
    }

    /// The column: the chats of Claude, Codex and the own model together, newest first, each with its title where its
    /// provider keeps one (Claude Code's ai-title, Codex's index of names), else the first words of the person, which
    /// Daimo then keeps on its side; with its model. Another folder's Codex chat is not Daimo's.
    #[test]
    fn the_chats_of_the_three_providers_newest_first_with_titles_and_models() {
        let (_d, p) = places();
        remember(&p.state, "api", "a1", Some("qwen3.5-4b"), None);
        let got = list(&p, 10, 60);
        let shown: Vec<(&str, &str, &str, &str)> = got.iter().map(|c| (c.provider, c.id.as_str(), c.title.as_str(), c.model.as_str())).collect();
        assert_eq!(shown, [
            ("api", "a1", "Привет, найди таймаут", "qwen3.5-4b"),
            ("codex", "c2", "Открой заметку про RoPE", "gpt-6.1"),
            ("codex", "c1", "Заметка про RoPE", "gpt-6.1"),
            ("claude", "plain", "Почему RMSNorm?", "claude-opus-5-5"),
            ("claude", "named", "Нормы в трансформере", "claude-opus-5-5"),
        ]);
        assert_eq!(list(&p, 2, 60).len(), 2, "as many as the config says");
        let kept = known(&p.state, "claude", "plain").expect("a derived title is kept on Daimo's side");
        assert_eq!((kept.provider.as_str(), kept.title.as_deref(), kept.model.as_deref()), ("claude", Some("Почему RMSNorm?"), Some("claude-opus-5-5")));
        assert!(known(&p.state, "claude", "named").and_then(|k| k.title).is_none(), "a provider's own title is read, not copied");
        assert_eq!(list(&p, 10, 8)[0].title, "Привет, …", "cut to the length of the config");
    }

    /// A chat remembers its provider, model and title on Daimo's side; a later note keeps what it does not name.
    #[test]
    fn a_chat_remembers_its_provider_model_and_title() {
        let d = tempfile::tempdir().unwrap();
        remember(d.path(), "codex", "t1", Some("gpt-6.1"), None);
        remember(d.path(), "codex", "t1", None, Some("Почта"));
        let k = known(d.path(), "codex", "t1").unwrap();
        assert_eq!((k.provider.as_str(), k.model.as_deref(), k.title.as_deref()), ("codex", Some("gpt-6.1"), Some("Почта")));
        assert!(known(d.path(), "claude", "t1").is_none(), "the same id of another provider is another chat");
    }

    /// A chat has a type: its provider, and the model and effort the person picked in it, which the next look at its
    /// file does not undo. A branch names its parent, and the column shows the parent's title with it.
    #[test]
    fn a_chat_keeps_its_picked_model_and_effort_and_a_branch_its_parent() {
        let (_d, p) = places();
        pick(&p.state, "claude", "plain", Some("claude-sonnet-5-5"), Some("high"));
        branch(&p.state, "codex", "c2", &key("claude", "named"), Some("gpt-6.1"));
        let got = list(&p, 10, 60);
        let plain = got.iter().find(|c| c.id == "plain").unwrap();
        assert_eq!((plain.model.as_str(), plain.effort.as_str()), ("claude-sonnet-5-5", "high"), "the pick wins over the file's model");
        let c2 = got.iter().find(|c| c.id == "c2").unwrap();
        assert_eq!(c2.parent.as_deref(), Some("Нормы в трансформере"), "the parent by its title");
        assert!(got.iter().find(|c| c.id == "c1").unwrap().parent.is_none());
        assert_eq!(list(&p, 10, 60), got, "a second look keeps it");
    }

    /// 2026-12-14: a chat has its mode as it has its model: the one it was last talked in. A change of mode starts
    /// another conversation, so the mode of a chat never changes under it, and the talk that comes back to it goes on
    /// as Socrates or as the assistant, whichever it was (session::mode_back).
    #[test]
    fn a_chat_keeps_the_mode_it_was_talked_in() {
        let (_d, p) = places();
        assert_eq!(known(&p.state, "claude", "plain").and_then(|k| k.mode), None, "never talked in by this Daimo: no mode of its own");
        talked_in(&p.state, "claude", "plain", "tutor");
        pick(&p.state, "claude", "plain", Some("claude-sonnet-5-5"), None);
        assert_eq!(known(&p.state, "claude", "plain").and_then(|k| k.mode).as_deref(), Some("tutor"), "a pick of the model leaves it");
        talked_in(&p.state, "claude", "", "tutor");
        assert!(known(&p.state, "claude", "").is_none(), "no id yet, nothing kept");
    }

    /// «Скрыть чат» (author, 2026-12-06: hiding went away with deletion): the chat leaves Daimo's column and stays
    /// out of it, its file stays with its provider.
    #[test]
    fn hiding_a_chat_keeps_its_file_and_leaves_the_column() {
        let (_d, p) = places();
        let before = list(&p, 10, 60);
        let plain = before.iter().find(|c| c.id == "plain").unwrap().clone();
        hide(&p.state, plain.provider, &plain.id);
        assert!(plain.file.is_file(), "the provider's file stays");
        let after = list(&p, 10, 60);
        assert!(after.iter().all(|c| c.key() != plain.key()), "{after:?}");
        assert_eq!(after.len(), before.len() - 1);
        assert!(list(&p, 10, 60).iter().all(|c| c.key() != plain.key()), "a second look keeps it out");
    }

    #[test]
    fn deleting_local_sessions_removes_history_and_refreshes_the_column() {
        let (_d, p) = places();
        let before = list(&p, 10, 60);
        let plain = before.iter().find(|c| c.id == "plain").unwrap().clone();
        let api = before.iter().find(|c| c.provider == "api").unwrap().clone();
        for chat in [&plain, &api] {
            delete_local(chat).unwrap();
            delete_local(chat).unwrap();
            forget(&p.state, chat.provider, &chat.id);
            assert!(!chat.file.exists());
            assert!(known(&p.state, chat.provider, &chat.id).is_none());
        }
        let after = list(&p, 10, 60);
        assert!(after.iter().all(|c| c.id != "plain" && c.id != "a1"), "{after:?}");
        assert_eq!(after.len(), before.len() - 2);
        let codex = after.iter().find(|c| c.provider == "codex").unwrap();
        std::fs::remove_file(&codex.file).unwrap();
        assert!(list(&p, 10, 60).iter().all(|c| c.key() != codex.key()));
    }

    /// The history a branch gets: the compact of the chat when one was made (its buffer in the state folder), else its
    /// last replies read from its file, in the budget of the handoff (History::unsummarised).
    #[test]
    fn a_branch_gets_the_compact_or_the_last_replies_of_its_parent() {
        let (_d, p) = places();
        let limits = crate::config::Config::default().handoff();
        let file = p.claude.join("plain.jsonl");
        let context = branch_context(&p.state, "claude", "plain", &file, limits, 400);
        assert!(context.contains("User: Почему RMSNorm?") && context.contains("Assistant: Готово."), "{context}");
        assert!(!context.contains("line one"), "a tool's output is no reply: {context}");
        let mut kept = crate::handoff::History::new(limits);
        kept.attach(crate::handoff::file_for(&p.state, "plain"));
        kept.record("q", "a");
        kept.save_compact("Сжатая беседа.".into());
        let context = branch_context(&p.state, "claude", "plain", &file, limits, 400);
        assert!(context.starts_with("Сжатая беседа."), "{context}");
    }

    /// A line of the history in short: the person's words, the model's text, a tool and the first line it gave back.
    fn line(x: &Said) -> String {
        match x {
            Said::Person(p) => p.words.clone(),
            Said::Model(t) | Said::Thinking(t) => t.clone(),
            Said::Tool { name, output } => format!("{name} · {output}"),
        }
    }

    /// The history of a chat as its file holds it: the person's message by its parts (the words, and Daimo's own
    /// bracketed lines kept apart as the screen and the prefix), the model's text, and each tool result as its tool and
    /// one short line of what it gave back.
    #[test]
    fn the_history_is_what_the_file_holds_with_one_short_line_per_tool_result() {
        let (_d, p) = places();
        let claude = history("claude", &p.claude.join("plain.jsonl"), 40);
        assert_eq!(claude.iter().map(line).collect::<Vec<_>>(), ["Почему RMSNorm?", "Потому что дешевле.", "Read · line one", "Готово."]);
        assert!(matches!(&claude[0], Said::Person(parts) if parts.screen.as_deref() == Some("[screen: a.md]")), "{:?}", claude[0]);
        let codex = history("codex", &p.codex_sessions.join("2026/11/28/rollout-2026-11-28T10-00-00-c1.jsonl"), 40);
        assert_eq!(codex.iter().map(line).collect::<Vec<_>>(), ["Открой заметку про RoPE", "shell · done", "Открыл."]);
        let api = history("api", &p.state.join("voice-api-a1.json"), 16);
        assert_eq!(api.iter().map(line).collect::<Vec<_>>(), ["Привет, найди таймаут", "search · {\"ok\":t…", "Нашёл в config.rs."]);
    }

    /// A file that grows is read on from where it was: the new lines join the history.
    #[test]
    fn a_growing_chat_is_read_on_from_where_it_was() {
        let (_d, p) = places();
        let path = p.claude.join("plain.jsonl");
        assert_eq!(history("claude", &path, 40).len(), 4);
        let more = json!({"type": "user", "message": {"role": "user", "content": "А LayerNorm?"}});
        std::fs::OpenOptions::new().append(true).open(&path).unwrap().write_all(format!("{more}\n").as_bytes()).unwrap();
        touch(&path, 0);
        let again = history("claude", &path, 40);
        assert_eq!(again.len(), 5);
        assert_eq!(again.last().map(line).as_deref(), Some("А LayerNorm?"));
    }

    /// A long history shows its tail first; each page more shows older lines, and how many are still hidden.
    #[test]
    fn a_long_history_shows_its_tail_first_and_older_pages_on_request() {
        let said: Vec<Said> = (0..25).map(|i| Said::Person(i.to_string().as_str().into())).collect();
        let (hidden, shown) = tail(&said, 1, 10);
        assert_eq!((hidden, shown.first()), (15, Some(&Said::Person("15".into()))));
        assert_eq!(tail(&said, 2, 10).0, 5);
        assert_eq!(tail(&said, 3, 10), (0, &said[..]));
    }
}
