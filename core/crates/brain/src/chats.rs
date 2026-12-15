//! The last conversations of Claude Code, for the menu's «Переключить чат», as claude_cli.chats did: in any folder,
//! newest first, each with a label from its title (mine, else Claude Code's, else my last phrase) and the folder it
//! was started in. The tutor's own last conversation is always among them, so there is a way back to it.

use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::SystemTime;

use regex::Regex;
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chat {
    pub id: String,
    /// «Daimo: …» or «<folder>: …», at most 60 characters
    pub label: String,
    /// the folder it runs in; None for the tutor's own folder
    pub cwd: Option<String>,
    pub current: bool,
}

/// Remembers what was read of each file, so that a long conversation is read again only after it changed.
#[derive(Default)]
pub struct Chats {
    info: HashMap<PathBuf, (SystemTime, String, Option<String>)>, // mtime, title, first cwd
}

static SCREEN_LINE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*\[.*\]\s*$").unwrap());
/// My own words inside a project thread's wake (`<message from="human">`) or a coordinator's relay (`<cited author="user">`).
static THREAD_MINE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?s)<message[^>]*from="human"[^>]*>(.*?)</message>|<cited[^>]*author="user"[^>]*>(.*?)</cited>"#).unwrap()
});
/// The coordinator's note, when a thread holds none of my words yet.
static THREAD_NOTE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<note>(.*?)</note>").unwrap());

/// The title in these lines of a conversation: mine, else Claude Code's, else my last phrase without the screen
/// line and the notes in brackets.
pub fn title(lines: &[&str]) -> Option<String> {
    let (title, note) = title_or_note(lines);
    title.or(note)
}

/// The title, and apart from it the coordinator's note to fall back on when there is none.
fn title_or_note(lines: &[&str]) -> (Option<String>, Option<String>) {
    let (mut custom, mut ai, mut said, mut note) = (None, None, None, None);
    for line in lines {
        let Ok(ev) = serde_json::from_str::<Value>(line) else { continue };
        match ev["type"].as_str() {
            Some("custom-title") => custom = ev["customTitle"].as_str().map(String::from),
            Some("ai-title") => ai = ev["aiTitle"].as_str().map(String::from),
            Some("user") => {
                let content = &ev["message"]["content"];
                let text = match content {
                    Value::String(s) => s.clone(),
                    Value::Array(parts) => parts
                        .iter()
                        .filter(|p| p["type"] == "text")
                        .filter_map(|p| p["text"].as_str())
                        .collect::<Vec<_>>()
                        .join("\n"),
                    _ => String::new(),
                };
                let text: String = text.lines().filter(|l| !SCREEN_LINE.is_match(l)).collect::<Vec<_>>().join("\n");
                let t = text.trim_start();
                if t.starts_with('<') {
                    // a project thread: my words come wrapped in a wake or a coordinator's relay
                    let mine = THREAD_MINE
                        .captures_iter(t)
                        .filter_map(|c| c.get(1).or(c.get(2)).map(|m| m.as_str().trim().to_string()))
                        .filter(|m| !m.is_empty())
                        .last();
                    if mine.is_some() {
                        said = mine;
                    } else if let Some(n) = THREAD_NOTE.captures(t) {
                        note = Some(n[1].trim().to_string());
                    }
                } else if !t.is_empty() && !t.starts_with("Reply with the single character") {
                    said = Some(text);
                }
            }
            _ => {}
        }
    }
    (custom.or(ai).or(said), note)
}

fn first_cwd(path: &Path) -> Option<String> {
    static CWD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#""cwd":"((?:[^"\\]|\\.)*)""#).unwrap());
    let mut f = std::fs::File::open(path).ok()?;
    let mut buf = vec![0u8; 1 << 20];
    let mut tail = String::new();
    loop {
        let n = f.read(&mut buf).ok()?;
        if n == 0 {
            return None;
        }
        let chunk = tail + &String::from_utf8_lossy(&buf[..n]);
        if let Some(c) = CWD.captures(&chunk) {
            return serde_json::from_str::<String>(&format!("\"{}\"", &c[1])).ok();
        }
        tail = chunk.chars().rev().take(4096).collect::<Vec<_>>().into_iter().rev().collect();
    }
}

/// The title from the end of the file, read in growing pieces until one turns up: a single line can weigh megabytes.
fn title_of(path: &Path) -> Option<String> {
    let mut f = std::fs::File::open(path).ok()?;
    let size = f.seek(SeekFrom::End(0)).ok()?;
    let mut note = None;
    for piece in [1u64 << 18, 1 << 21, 1 << 24] {
        let start = size.saturating_sub(piece);
        f.seek(SeekFrom::Start(start)).ok()?;
        let mut bytes = Vec::new();
        f.read_to_end(&mut bytes).ok()?;
        let text = String::from_utf8_lossy(&bytes);
        let lines: Vec<&str> = text.lines().skip(usize::from(start > 0)).collect();
        let (title, n) = title_or_note(&lines);
        if title.is_some() {
            return title;
        }
        note = note.or(n);
        if start == 0 {
            break;
        }
    }
    note
}

impl Chats {
    /// The last n conversations under `projects` (~/.claude/projects), newest first. own: the tutor's own folder;
    /// current: the id of the conversation the tutor goes on with.
    pub fn recent(&mut self, projects: &Path, own: &Path, current: Option<&str>, n: usize) -> Vec<Chat> {
        let mut files: Vec<(SystemTime, PathBuf)> = std::fs::read_dir(projects)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|d| d.path().is_dir())
            .flat_map(|d| std::fs::read_dir(d.path()).into_iter().flatten().flatten())
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "jsonl"))
            .filter_map(|p| Some((std::fs::metadata(&p).ok()?.modified().ok()?, p)))
            .collect();
        files.sort_by(|a, b| b.0.cmp(&a.0));
        let same =
            |a: &str, b: &Path| Path::new(a).to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase();
        let (mut out, mut own_chat) = (Vec::new(), None);
        for (mtime, path) in files {
            let entry = match self.info.get(&path) {
                Some(e) if e.0 == mtime => e.clone(),
                _ => {
                    let e = (mtime, title_of(&path).unwrap_or_default(), first_cwd(&path));
                    self.info.insert(path.clone(), e.clone());
                    e
                }
            };
            let (_, title, cwd) = entry;
            if title.is_empty() {
                continue;
            }
            let is_own = cwd.as_deref().is_some_and(|c| same(c, own));
            let place = if is_own {
                "Daimo".to_string()
            } else {
                cwd.as_deref()
                    .and_then(|c| Path::new(c).file_name())
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default()
            };
            let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
            let mut label = format!("{place}: {title}");
            if label.chars().count() > 60 {
                label = label.chars().take(59).collect::<String>() + "…";
            }
            let id = path.file_stem().unwrap_or_default().to_string_lossy().to_string();
            let chat = Chat { current: current == Some(id.as_str()), id, label, cwd: if is_own { None } else { cwd } };
            if is_own && own_chat.is_none() {
                own_chat = Some(chat.clone());
            }
            if out.len() < n {
                out.push(chat);
            }
            if out.len() == n && own_chat.is_some() {
                break;
            }
        }
        if let Some(o) = own_chat {
            if !out.iter().any(|c| c.id == o.id) {
                out.push(o);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_title_mine_first_then_claude_codes_then_my_last_phrase() {
        let said = r#"{"type":"user","message":{"content":"[screen: file x]\nПочему RMSNorm?"}}"#;
        let warm = r#"{"type":"user","message":{"content":"Reply with the single character … and nothing else."}}"#;
        assert_eq!(title(&[said, warm]).as_deref(), Some("Почему RMSNorm?"), "the screen line and the warm-up go");
        let ai = r#"{"type":"ai-title","aiTitle":"RMSNorm shapes"}"#;
        assert_eq!(title(&[said, ai]).as_deref(), Some("RMSNorm shapes"));
        let mine = r#"{"type":"custom-title","customTitle":"Нормы"}"#;
        assert_eq!(title(&[mine, said, ai]).as_deref(), Some("Нормы"));
        let tool = r#"{"type":"user","message":{"content":[{"type":"tool_result","content":"x"}]}}"#;
        assert_eq!(title(&[tool]), None);
    }

    #[test]
    fn a_project_thread_is_titled_by_my_words_inside_its_wakes() {
        let spawn = r#"{"type":"user","message":{"content":"<relay from=\"coordinator\" reason=\"spawn\">\n  <note>\n      Пользователь спрашивает про Whisper.\n  </note>\n</relay>"}}"#;
        assert_eq!(title(&[spawn]).as_deref(), Some("Пользователь спрашивает про Whisper."), "only the note: the note");
        let cited = r#"{"type":"user","message":{"content":"<relay from=\"coordinator\">\n  <cited id=\"c1\" author=\"user\" name=\"R\">\n      Почини Whisper на GPU\n  </cited>\n  <note>x</note>\n</relay>"}}"#;
        assert_eq!(title(&[spawn, cited]).as_deref(), Some("Почини Whisper на GPU"), "my words beat the note");
        let wake = r#"{"type":"user","message":{"content":"<wake reason=\"mention\">\n  <project id=\"p\">\n    <message trigger=\"true\" from=\"human\" trust=\"principal\" id=\"m\">Можно подключиться?</message>\n  </project>\n</wake>"}}"#;
        assert_eq!(title(&[cited, wake, spawn]).as_deref(), Some("Можно подключиться?"), "my last words");
        let picture = r#"{"type":"user","message":{"content":"<relay from=\"coordinator\">\n  <cited id=\"c2\" author=\"user\" attachments=\"1\">\n      \n  </cited>\n  <note>скриншот</note>\n</relay>"}}"#;
        assert_eq!(title(&[wake, picture]).as_deref(), Some("Можно подключиться?"), "a picture without words");
    }

    #[test]
    fn a_note_near_the_end_does_not_hide_my_words_further_up() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("t.jsonl");
        let wake = r#"{"type":"user","message":{"content":"<wake><message from=\"human\" id=\"m\">Можно подключиться?</message></wake>"}}"#;
        let filler = format!(r#"{{"type":"assistant","message":{{"content":"{}"}}}}"#, "x".repeat(1 << 19));
        let relay = r#"{"type":"user","message":{"content":"<relay><cited author=\"user\">\n  </cited><note>скриншот</note></relay>"}}"#;
        std::fs::write(&p, format!("{wake}\n{filler}\n{relay}\n")).unwrap();
        assert_eq!(title_of(&p).as_deref(), Some("Можно подключиться?"));
    }

    #[test]
    fn newest_first_and_the_tutors_own_always_there() {
        let d = tempfile::tempdir().unwrap();
        let own = d.path().join("own");
        std::fs::create_dir_all(&own).unwrap();
        let p = d.path().join("projects");
        let write = |dir: &str, id: &str, cwd: &Path, t: &str| {
            std::fs::create_dir_all(p.join(dir)).unwrap();
            let cwd = serde_json::to_string(&cwd.to_string_lossy()).unwrap();
            let lines = format!(
                "{{\"type\":\"user\",\"cwd\":{cwd},\"message\":{{\"content\":\"{t}\"}}}}\n{{\"type\":\"ai-title\",\"aiTitle\":\"{t}\"}}\n"
            );
            std::fs::write(p.join(dir).join(format!("{id}.jsonl")), lines).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(30));
        };
        write("own", "a1", &own, "Наш разговор");
        write("ml", "b1", &d.path().join("ML"), "Live на Rust");
        write("ml", "b2", &d.path().join("ML"), "Ещё один");
        let mut c = Chats::default();
        let list = c.recent(&p, &own, Some("a1"), 1);
        assert_eq!(list[0].id, "b2", "newest first");
        assert_eq!(list[0].label, "ML: Ещё один");
        assert_eq!(list[1].id, "a1", "the tutor's own is added at the end");
        assert_eq!(list[1].label, "Daimo: Наш разговор");
        assert!(list[1].current && list[1].cwd.is_none());
    }
}
