//! The journal of the talk, as common.jlog: one JSON line per event in voice/sessions/<date>.jsonl (private, not in
//! git), the same kinds as the Python tutor writes, so a self-improvement round reads either. The last events are
//! also kept in memory for the complaint book.

use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{json, Map, Value};

#[derive(Debug, Clone)]
pub struct Entry {
    pub t: f64,
    pub kind: String,
    pub text: String,
    /// the event as it was written, for the chat of the main window (a tool result with its place and author)
    pub fields: Value,
}

/// What the user lets the journal keep (config.json share), chosen by the user at the first start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Share {
    /// everything, the recognised words too
    Text,
    /// only numbers: timings, counts, similarities
    Numbers,
    /// no file at all
    Off,
}

impl Share {
    /// Anything but "text" and "off" is "numbers": a typo never shares more than numbers.
    pub fn parse(s: &str) -> Self {
        match s {
            "text" => Share::Text,
            "off" => Share::Off,
            _ => Share::Numbers,
        }
    }

    /// Whether words (the phrases, the messages, the recordings of the voice) may be kept.
    pub fn keeps_words(self) -> bool {
        self == Share::Text
    }
}

/// What of an event's fields goes to the file: all, only numbers and yes-no answers (in nested objects too), or none.
pub fn kept(share: Share, fields: Value) -> Option<Value> {
    fn numbers(v: Value) -> Option<Value> {
        match v {
            Value::Number(_) | Value::Bool(_) => Some(v),
            Value::Object(o) => {
                let o: Map<String, Value> = o.into_iter().filter_map(|(k, v)| numbers(v).map(|v| (k, v))).collect();
                (!o.is_empty()).then_some(Value::Object(o))
            }
            _ => None,
        }
    }
    match share {
        Share::Text => Some(fields),
        Share::Numbers => Some(numbers(fields).unwrap_or_else(|| Value::Object(Map::new()))),
        Share::Off => None,
    }
}

struct Journal {
    dir: PathBuf,
    /// changed at once when the person answers in «Знакомство» (set_share)
    share: Mutex<Share>,
    recent: Mutex<Vec<Entry>>,
}

static JOURNAL: OnceLock<Journal> = OnceLock::new();

pub fn open(dir: PathBuf, share: Share) {
    let _ = JOURNAL.set(Journal { dir, share: Mutex::new(share), recent: Mutex::new(Vec::new()) });
}

/// The person chose what the journal keeps: from the next event on, without a restart.
pub fn set_share(share: Share) {
    if let Some(j) = JOURNAL.get() {
        *j.share.lock().unwrap() = share;
    }
}

/// The number of the turn that goes on: it grows when a phrase begins (or a typed message is sent), and every line
/// carries it, so the lines of one turn are found together whatever component wrote them.
static TURN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub fn turn_begins() {
    TURN.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
}

pub fn turn() -> u64 {
    TURN.load(std::sync::atomic::Ordering::SeqCst)
}

pub fn now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs_f64()
}

/// Keep the spoken phrase separately from the complete message sent to the model.
pub fn sent(text: &str, message: &str) {
    if let Some(j) = JOURNAL.get().filter(|j| j.share.lock().unwrap().keeps_words()) {
        let save = || -> std::io::Result<()> {
            std::fs::create_dir_all(&j.dir)?;
            let now = chrono::Local::now();
            let path = j.dir.join(format!("{}.messages.md", now.format("%Y-%m-%d")));
            let mut file = std::fs::OpenOptions::new().create(true).append(true).open(path)?;
            writeln!(file, "## {}\n\n{message}\n", now.format("%H:%M:%S"))
        };
        if let Err(error) = save() {
            eprintln!("message journal: {error}");
        }
    }
    jlog("sent", json!({"text": text, "message": message}));
}

pub fn share() -> Share {
    JOURNAL.get().map_or(Share::Off, |j| *j.share.lock().unwrap())
}

/// Who did the actions of the turns now: the brain ("claude", "codex", "api") and its model.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Author {
    pub brain: String,
    pub model: String,
}

static AUTHOR: Mutex<Author> = Mutex::new(Author { brain: String::new(), model: String::new() });

/// The brain started (Talk::start) or a message named its model: the results from now on carry it.
pub fn set_author(brain: Option<&str>, model: Option<&str>) {
    let mut author = AUTHOR.lock().unwrap();
    if let Some(brain) = brain { author.brain = brain.into(); }
    if let Some(model) = model { author.model = model.into(); }
}

/// The fields of a tool result in the journal: its outcome and link, with the agent and model that asked for it. The
/// output text itself stays in its own file (exec.rs), the time is added by [`jlog`].
pub fn result_fields(name: &str, result: &Value, author: &Author) -> Value {
    let mut fields = Map::new();
    fields.insert("name".into(), json!(name));
    fields.insert("ok".into(), json!(result["ok"].as_bool().unwrap_or(false)));
    for key in ["path", "line", "exit_code", "error", "truncated", "full_output", "detail"] {
        if !result[key].is_null() {
            fields.insert(key.into(), result[key].clone());
        }
    }
    for (key, value) in [("brain", &author.brain), ("model", &author.model)] {
        if !value.is_empty() {
            fields.insert(key.into(), json!(value));
        }
    }
    Value::Object(fields)
}

/// One result of a tool, written once for the feed and the hint alike (ui::tool_activity).
pub fn result(name: &str, result: &Value) {
    let author = AUTHOR.lock().unwrap().clone();
    jlog("tool_result", result_fields(name, result, &author));
}

pub fn screen_error(text: &str, approved_once: bool) {
    record("screen_error", json!({"text": text}), approved_once);
}

pub fn request_error(reason: &str, during_reply: bool) {
    let error = serde_json::from_str::<Value>(reason).ok();
    let code = error.as_ref().and_then(|value| value["code"].as_i64());
    jlog("request_error", json!({
        "text": reason,
        "code": code,
        "during_reply": during_reply,
    }));
}

/// A command of the answer that failed (a goto to a note not there yet, a file not found): its own event at the
/// moment it failed, so that a complaint finds it by its time (interface-demo-task, item 11). Under share = numbers
/// only that a command failed is kept.
pub fn command_error(command: &str, reason: &str) {
    jlog("command_error", command_error_fields(command, reason));
}

fn command_error_fields(command: &str, reason: &str) -> Value {
    json!({"command": command, "text": reason, "failed": true})
}

/// A tool the model called, with what it asked the tool to do: the command of a `run`, the link of a goto, the query
/// of a search. Under share = numbers only its numbers and yes/no stay.
pub fn call(name: &str, args: &Value) {
    jlog("tool_call", call_fields(name, args));
}

/// A tool begins; its name is also the key of a yes, so that it stays under share = numbers.
pub fn tool(name: &str) {
    jlog("tool", tool_fields(name));
}

fn tool_fields(name: &str) -> Value {
    let mut f = json!({"name": name});
    f[name] = json!(true);
    f
}

fn call_fields(name: &str, args: &Value) -> Value {
    json!({"name": name, "args": args})
}

/// A step of the setup of the browser extension (extension.rs): started, registered, page_opened, copied, proven. The
/// step is also the name of its yes/no, so that it stays under share = numbers.
pub fn extension(step: &str, browser: &str, ok: bool, reason: &str) {
    jlog("extension", extension_fields(step, browser, ok, reason));
}

fn extension_fields(step: &str, browser: &str, ok: bool, reason: &str) -> Value {
    let mut f = json!({"step": step, "browser": browser, "text": reason});
    f[step] = json!(ok);
    f
}

/// An error of a turn that came after its answer: logged, not shown (talk.rs error_to_show).
pub fn error_after_answer(reason: &str) {
    jlog("error_after_answer", json!({"text": reason.chars().take(300).collect::<String>(), "after_answer": true}));
}

/// One event: its kind ("heard", "sent", "reply", "tool", "tool_call", "held", "quiet", "echo", "barge", "live", ...) and fields.
pub fn jlog(kind: &str, fields: Value) {
    record(kind, fields, false);
}

fn record(kind: &str, fields: Value, approved_once: bool) {
    let Some(j) = JOURNAL.get() else { return };
    let t = now();
    let text =
        fields.get("text").or_else(|| fields.get("name")).and_then(Value::as_str).unwrap_or_default().to_string();
    {
        let mut r = j.recent.lock().unwrap();
        r.push(Entry { t, kind: kind.to_string(), text, fields: fields.clone() });
        let extra = r.len().saturating_sub(3000);
        r.drain(..extra);
    }
    // the memory above serves the complaint book on this machine; the file keeps only what the user shares
    let share = *j.share.lock().unwrap();
    let scope = if approved_once && share == Share::Numbers { Share::Text } else { share };
    let Some(fields) = kept(scope, fields) else { return };
    let _ = std::fs::create_dir_all(&j.dir);
    append(&j.dir.join(format!("{}.jsonl", chrono::Local::now().format("%Y-%m-%d"))), whole(t, kind, fields, turn()));
}

/// A line of the file: when, its kind, the number of its turn, then its fields.
fn whole(t: f64, kind: &str, fields: Value, turn: u64) -> Map<String, Value> {
    let mut line = Map::new();
    line.insert("t".into(), json!(t));
    line.insert("kind".into(), json!(kind));
    line.insert("turn".into(), json!(turn));
    if let Value::Object(f) = fields {
        line.extend(f);
    }
    line.insert("time".into(), json!(chrono::Local::now().format("%H:%M:%S").to_string()));
    line.insert("engine_core".into(), json!("rust"));
    line
}

/// One line at the end of the file, whole: it is built first and written in one call, one writer at a time.
/// `writeln!` of a value writes it piece by piece, and two threads' pieces mixed in the file.
fn append(path: &std::path::Path, line: Map<String, Value>) {
    static WRITER: Mutex<()> = Mutex::new(());
    let mut text = Value::Object(line).to_string();
    text.push('\n');
    let _one = WRITER.lock().unwrap_or_else(|e| e.into_inner());
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = f.write_all(text.as_bytes());
    }
}

/// The events of these kinds, oldest first: the chat of the main window.
pub fn of_kinds(kinds: &[&str]) -> Vec<Entry> {
    JOURNAL.get().map(|j| j.recent.lock().unwrap().iter().filter(|e| kinds.contains(&e.kind.as_str())).cloned().collect()).unwrap_or_default()
}

/// The events from the moment t on.
pub fn since(t: f64) -> Vec<Entry> {
    JOURNAL.get().map(|j| j.recent.lock().unwrap().iter().filter(|e| e.t >= t).cloned().collect()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-12-13: «как компоненты взаимодействуют между собой». The lines of one turn, whatever component wrote
    /// them, carry its number: it grows when a phrase begins, and it is a number, so it stays when only numbers
    /// are shared.
    #[test]
    fn every_line_carries_the_number_of_its_turn() {
        let before = turn();
        turn_begins();
        assert!(turn() > before);
        let line = whole(5.0, "preload", json!({"step": "loaded"}), 7);
        assert_eq!((line["turn"].as_u64(), line["kind"].as_str(), line["step"].as_str()), (Some(7), Some("preload"), Some("loaded")));
        assert_eq!(kept(Share::Numbers, json!({"turn": 7})).unwrap()["turn"], 7);
    }

    /// The journal of 2026-12-13: with the scheduler's lines written from a thread of their own, 24 lines of the day
    /// were two lines mixed letter by letter. Each line reaches the file whole, whatever thread writes it.
    #[test]
    fn lines_written_from_several_threads_stay_whole() {
        let dir = std::env::temp_dir().join(format!("tutor-journal-whole-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("day.jsonl");
        let threads: Vec<_> = (0..8)
            .map(|t| {
                let path = path.clone();
                std::thread::spawn(move || {
                    for i in 0..300 {
                        let mut line = Map::new();
                        line.insert("thread".into(), json!(t));
                        line.insert("i".into(), json!(i));
                        line.insert("text".into(), json!("a line long enough to be written in pieces, ".repeat(6)));
                        append(&path, line);
                    }
                })
            })
            .collect();
        threads.into_iter().for_each(|t| t.join().unwrap());
        let text = std::fs::read_to_string(&path).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(text.lines().count(), 2400);
        let broken = text.lines().filter(|l| serde_json::from_str::<Value>(l).is_err()).count();
        assert_eq!(broken, 0, "lines mixed with one another");
    }

    /// A failed command is its own event: what and why with share = text, that it failed with share = numbers.
    #[test]
    fn a_failed_command_is_kept_as_the_share_allows() {
        let fields = command_error_fields("Goto(\"obsidian | a.md\")", "no such note in the vault");
        assert_eq!(kept(Share::Text, fields.clone()), Some(json!({"command": "Goto(\"obsidian | a.md\")", "text": "no such note in the vault", "failed": true})));
        assert_eq!(kept(Share::Numbers, fields.clone()), Some(json!({"failed": true})));
        assert_eq!(kept(Share::Off, fields), None);
    }

    /// Each step of the setup of the browser extension is its own event (2026-12-01: a tester's extension never spoke
    /// for five days and the journal had no trace of the setup): the step keeps its yes or no under share = numbers,
    /// the browser and the reason only with share = text.
    #[test]
    fn a_step_of_the_extension_setup_keeps_its_yes_or_no_under_numbers() {
        let fields = extension_fields("registered", "chrome", false, "the key of Chrome could not be written");
        assert_eq!(kept(Share::Text, fields.clone()), Some(json!({"step": "registered", "browser": "chrome", "registered": false, "text": "the key of Chrome could not be written"})));
        assert_eq!(kept(Share::Numbers, fields.clone()), Some(json!({"registered": false})));
        assert_eq!(kept(Share::Off, fields), None);
        assert_eq!(kept(Share::Numbers, extension_fields("proven", "chrome", true, "")), Some(json!({"proven": true})));
    }

    /// 160 tools of a tester had no name under share = numbers (2026-12, t-c241b31a): the name is also the key of a
    /// yes, as a step of the extension setup is.
    #[test]
    fn a_tool_keeps_its_name_under_numbers() {
        assert_eq!(kept(Share::Numbers, tool_fields("Read")), Some(json!({"Read": true})));
        assert_eq!(kept(Share::Text, tool_fields("Read")), Some(json!({"name": "Read", "Read": true})));
    }

    /// A call of a tool keeps what it was asked to do (2026-12-01: a tester's model ran about 90 commands that opened
    /// links, and the journal had only their names): its arguments with share = text, its yes with share = numbers.
    #[test]
    fn a_tool_call_keeps_its_arguments_as_the_share_allows() {
        let args = json!({"command": "Start-Process 'https://www.youtube.com/results?search_query=brain'", "yes": false});
        let fields = call_fields("run", &args);
        assert_eq!(kept(Share::Text, fields.clone()), Some(json!({"name": "run", "args": args})));
        assert_eq!(kept(Share::Numbers, fields.clone()), Some(json!({"args": {"yes": false}})));
        assert_eq!(kept(Share::Off, fields), None);
    }

    #[test]
    fn the_share_key_reads_text_numbers_or_off_and_anything_else_as_numbers() {
        assert_eq!(Share::parse("text"), Share::Text);
        assert_eq!(Share::parse("numbers"), Share::Numbers);
        assert_eq!(Share::parse("off"), Share::Off);
        assert_eq!(Share::parse("всё"), Share::Numbers, "a typo never shares more than numbers");
    }

    #[test]
    fn with_numbers_only_an_event_keeps_no_words() {
        let fields = json!({"text": "открой заметку", "total": 1.25, "like": 0.8, "early": true,
                            "stages": {"input": 0.6, "said": "привет"}, "name": "Edit"});
        assert_eq!(kept(Share::Text, fields.clone()), Some(fields.clone()), "text: the event as it is");
        assert_eq!(
            kept(Share::Numbers, fields.clone()),
            Some(json!({"total": 1.25, "like": 0.8, "early": true, "stages": {"input": 0.6}})),
            "numbers: no text, no name, in nested objects too"
        );
        assert_eq!(kept(Share::Off, fields), None, "off: nothing goes to the file");
    }

    #[test]
    fn a_tool_result_keeps_its_author_and_the_link_to_its_whole_output() {
        let author = Author { brain: "api".into(), model: "qwen3.5-4b".into() };
        let result = json!({"ok":false,"exit_code":7,"output":"long text","truncated":true,"full_output":"C:/out/1.txt","path":null});
        let fields = result_fields("run", &result, &author);
        assert_eq!(fields, json!({"name":"run","ok":false,"exit_code":7,"truncated":true,
            "full_output":"C:/out/1.txt","brain":"api","model":"qwen3.5-4b"}), "no output text and no empty fields");
        assert_eq!(kept(Share::Numbers, fields), Some(json!({"ok":false,"exit_code":7,"truncated":true})));
    }

    #[test]
    fn the_message_file_is_written_only_when_text_is_shared() {
        assert!(Share::Text.keeps_words());
        assert!(!Share::Numbers.keeps_words());
        assert!(!Share::Off.keeps_words());
    }

    #[test]
    fn sent_message_preserves_context_and_existing_journal() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(format!("{}.jsonl", chrono::Local::now().format("%Y-%m-%d")));
        let previous = json!({"kind": "heard", "text": "before restart"});
        std::fs::write(&path, format!("{previous}\n")).unwrap();
        let messages_path = dir.path().join(format!("{}.messages.md", chrono::Local::now().format("%Y-%m-%d")));
        std::fs::write(&messages_path, "## Before restart\n\nAn earlier message.\n\n").unwrap();
        open(dir.path().to_path_buf(), Share::Text);
        let text = "Пометь это на потом";
        let message = format!("[screen: file CV.pdf, lassos in order CV.pdf: «15 FPS», image: crop.png]\n[windows: Brave]\n{text}");

        // No model connection or debug feature is needed to save a message.
        sent(text, &message);

        let saved = std::fs::read_to_string(&path).unwrap();
        let events: Vec<Value> = saved.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
        assert_eq!(events[0], previous);
        let event = events.iter().find(|event| event["kind"] == "sent" && event["text"] == text).unwrap();
        assert_eq!(event["message"], message);
        let messages = std::fs::read_to_string(messages_path).unwrap();
        assert!(messages.starts_with("## Before restart\n\nAn earlier message.\n\n"));
        assert!(messages.contains(&message));
        assert_eq!(messages.matches(text).count(), 1, "the phrase belongs only inside its complete message");
        assert!(!messages.contains("\"kind\""), "technical events belong in the JSONL journal");
    }
}
