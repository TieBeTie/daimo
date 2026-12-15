//! What the model has just begun to do, by the tool it called: said aloud at once («ищу по файлам», «ищу в
//! интернете») so that I know I was heard, and weighed for the reminder of the prompt (a big action calls for it at
//! the next message, talk and a few reads do not). Claude names its tools (Read, Grep, Bash, mcp__…), Codex gives the
//! kind of the item (commandExecution with its command, webSearch, mcpToolCall with its server).
use serde_json::Value;

/// The kinds of action, each with its phrases in voice/wait_phrases.json under "start_<kind>" and its weight in
/// config.json reminder_weights.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Read,
    Search,
    Web,
    Run,
    Edit,
    Mail,
    Calendar,
    Docs,
    Agent,
    Tool,
}

impl Kind {
    pub fn key(self) -> &'static str {
        match self {
            Kind::Read => "read",
            Kind::Search => "search",
            Kind::Web => "web",
            Kind::Run => "run",
            Kind::Edit => "edit",
            Kind::Mail => "mail",
            Kind::Calendar => "calendar",
            Kind::Docs => "docs",
            Kind::Agent => "agent",
            Kind::Tool => "tool",
        }
    }

    /// Whether it is said aloud when it begins: an edit is not, it must not cut the explanation I am given while
    /// the file is written.
    pub fn spoken(self) -> bool {
        self != Kind::Edit
    }
}

/// The kind of a tool call; None for the model's own bookkeeping (loading a tool, a task list).
pub fn kind(name: &str, args: &Value) -> Option<Kind> {
    Some(match name {
        "Read" | "NotebookRead" | "imageView" => Kind::Read,
        "Grep" | "Glob" => Kind::Search,
        "WebSearch" | "WebFetch" | "webSearch" => Kind::Web,
        "Edit" | "Write" | "MultiEdit" | "NotebookEdit" | "fileChange" => Kind::Edit,
        "Agent" | "Task" | "collabAgentToolCall" => Kind::Agent,
        "Bash" | "PowerShell" | "commandExecution" => command(args),
        "mcpToolCall" => connector(&format!("{} {}", args["server"].as_str().unwrap_or(""), args["tool"].as_str().unwrap_or(""))),
        "ToolSearch" | "TodoWrite" | "TaskStop" | "SendMessage" => return None,
        n if n.starts_with("mcp__") => connector(n),
        _ => Kind::Tool,
    })
}

/// A connector by its name: mail, calendar, documents and tables, or another tool.
fn connector(name: &str) -> Kind {
    let n = name.to_lowercase();
    if n.contains("gmail") || n.contains("mail") {
        Kind::Mail
    } else if n.contains("calendar") {
        Kind::Calendar
    } else if ["sheets", "drive", "docs", "notion"].iter().any(|d| n.contains(d)) {
        Kind::Docs
    } else if n.contains("search") || n.contains("fetch") || n.contains("browser") {
        Kind::Web
    } else {
        Kind::Tool
    }
}

/// A shell command: a search over files, a read of one, or something run. Codex says what its command does in
/// commandActions; otherwise the command's first word tells.
fn command(args: &Value) -> Kind {
    if let Some(actions) = args["commandActions"].as_array() {
        let types: Vec<&str> = actions.iter().filter_map(|a| a["type"].as_str()).collect();
        if types.iter().any(|t| matches!(*t, "search" | "listFiles")) {
            return Kind::Search;
        }
        if !types.is_empty() && types.iter().all(|t| *t == "read") {
            return Kind::Read;
        }
    }
    let line = args["command"].as_str().map(String::from).unwrap_or_else(|| {
        args["command"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" ")).unwrap_or_default()
    });
    // the program at the head of the line, past a shell wrapper such as «powershell -Command» or «bash -lc»
    let words: Vec<String> = line
        .split(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ';' | '|' | '&' | '('))
        .filter(|w| !w.is_empty())
        .map(|w| w.to_lowercase())
        .collect();
    let wrapper = |w: &str| {
        let w = w.trim_end_matches(".exe");
        matches!(w, "powershell" | "pwsh" | "bash" | "sh" | "cmd" | "-command" | "-c" | "-lc" | "/c" | "-noprofile" | "cd")
            || w.ends_with("powershell")
    };
    let head = words.iter().find(|w| !wrapper(w)).map(String::as_str).unwrap_or("");
    let head = head.rsplit(['\\', '/']).next().unwrap_or(head).trim_end_matches(".exe");
    match head {
        "rg" | "grep" | "findstr" | "select-string" | "find" | "fd" | "ls" | "dir" | "get-childitem" | "gci" | "tree" => {
            Kind::Search
        }
        "cat" | "type" | "get-content" | "gc" | "head" | "tail" | "sed" | "less" | "more" => Kind::Read,
        _ => Kind::Run,
    }
}

/// The phrase said when it begins: one of its list, never the same twice in a row (`last`), `{file}` named.
pub fn phrase<'a>(list: &'a [String], seed: u64, last: Option<usize>) -> Option<(usize, &'a str)> {
    if list.is_empty() {
        return None;
    }
    let mut i = (seed % list.len() as u64) as usize;
    if Some(i) == last && list.len() > 1 {
        i = (i + 1) % list.len();
    }
    Some((i, list[i].as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn claude_tools_are_known_by_their_names() {
        assert_eq!(kind("Grep", &json!({})), Some(Kind::Search));
        assert_eq!(kind("Glob", &json!({})), Some(Kind::Search));
        assert_eq!(kind("WebSearch", &json!({})), Some(Kind::Web));
        assert_eq!(kind("Read", &json!({"file_path": "a.md"})), Some(Kind::Read));
        assert_eq!(kind("Edit", &json!({})), Some(Kind::Edit));
        assert_eq!(kind("mcp__claude_ai_Gmail__search_threads", &json!({})), Some(Kind::Mail));
        assert_eq!(kind("mcp__claude_ai_Google_Calendar__create_event", &json!({})), Some(Kind::Calendar));
        assert_eq!(kind("mcp__claude_ai_Google_Sheets__update_values", &json!({})), Some(Kind::Docs));
        assert_eq!(kind("ToolSearch", &json!({})), None, "loading a tool is not an action of mine to hear about");
        assert!(!Kind::Edit.spoken());
    }

    #[test]
    fn a_shell_command_is_a_search_a_read_or_a_run_by_its_program() {
        let bash = |c: &str| kind("Bash", &json!({"command": c}));
        assert_eq!(bash("rg -n softmax Skills"), Some(Kind::Search));
        assert_eq!(bash("grep -rn attention ."), Some(Kind::Search));
        assert_eq!(bash("cat block.py"), Some(Kind::Read));
        assert_eq!(bash("cargo test --release"), Some(Kind::Run));
        let ps = |c: &str| kind("PowerShell", &json!({"command": c}));
        assert_eq!(ps("Get-ChildItem -Recurse -Filter *.md"), Some(Kind::Search));
        assert_eq!(ps("Get-Content notes.md"), Some(Kind::Read));
        let codex = |c: &str| kind("commandExecution", &json!({"command": c}));
        assert_eq!(codex("\"C:\\WINDOWS\\System32\\WindowsPowerShell\\v1.0\\powershell.exe\" -Command 'rg -n RoPE'"), Some(Kind::Search));
        assert_eq!(codex("bash -lc 'python train.py'"), Some(Kind::Run));
    }

    #[test]
    fn codex_says_what_its_command_does() {
        let c = |actions: Value| kind("commandExecution", &json!({"command": "x", "commandActions": actions}));
        assert_eq!(c(json!([{"type": "search", "query": "rope"}])), Some(Kind::Search));
        assert_eq!(c(json!([{"type": "listFiles"}])), Some(Kind::Search));
        assert_eq!(c(json!([{"type": "read", "name": "a.md"}])), Some(Kind::Read));
        assert_eq!(c(json!([{"type": "unknown"}])), Some(Kind::Run));
        assert_eq!(kind("webSearch", &json!({"query": "wan"})), Some(Kind::Web));
        assert_eq!(kind("mcpToolCall", &json!({"server": "gmail", "tool": "search"})), Some(Kind::Mail));
    }

    #[test]
    fn a_phrase_is_picked_at_random_and_never_twice_in_a_row() {
        let list: Vec<String> = ["Ищу по файлам.", "Сейчас поищу.", "Смотрю по файлам."].map(String::from).to_vec();
        assert_eq!(phrase(&list, 4, None), Some((1, "Сейчас поищу.")));
        assert_eq!(phrase(&list, 4, Some(1)), Some((2, "Смотрю по файлам.")), "not the one said last time");
        assert_eq!(phrase(&[], 4, None), None, "a kind without phrases is silent");
        let one = vec!["Ищу.".to_string()];
        assert_eq!(phrase(&one, 7, Some(0)), Some((0, "Ищу.")), "one phrase may repeat");
    }
}

#[cfg(test)]
mod phrase_file_tests {
    use super::Kind;

    #[test]
    fn every_spoken_kind_has_its_phrases_in_each_language_of_the_interface() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../voice/wait_phrases.json");
        let w: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let all = [Kind::Read, Kind::Search, Kind::Web, Kind::Run, Kind::Edit, Kind::Mail, Kind::Calendar, Kind::Docs, Kind::Agent, Kind::Tool];
        for locale in trayui::locale::LANGS {
            for k in all.into_iter().filter(|k| k.spoken()) {
                let list = w["phrases"][locale][format!("start_{}", k.key())].as_array();
                assert!(list.is_some_and(|l| l.len() >= 2), "{locale}: start_{} needs at least two phrases to vary", k.key());
            }
        }
    }
}
