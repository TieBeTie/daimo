use std::sync::LazyLock;

use regex::Regex;

static ACT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)^\s*(open|goto|draw|window|wait|next|step|live(?:\s+(?:new|scene))?)\s*:\s*(.*)").unwrap());
static HINT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?is)^hint(?:\s*@\s*(top|bottom|left|right|center|centre|full|-?\d+\s*,\s*-?\d+\s+\d+\s*x\s*\d+))?(?:\s+(\d+(?:\.\d+)?)\s*s)?\s*:\s*(.*)$").unwrap()
});
static LINK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^\s*(connect|disconnect)\s*:\s*([\w-]+)\s*$").unwrap());
static SETTING: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)^\s*(set|mode)(?:\s*:\s*|\s+|$)(.*?)\s*$").unwrap());
/// A marker of the tool grammar: a tool's name and its arguments (docs/command-grammar.md TOOL).
static TOOL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?is)^\s*([a-z][a-z_]*)\s*:\s*(.*)$").unwrap());
/// a setting or a tool with the time of its card, as a hint has it: `set 4s: …`, `remember 2.5 s: …`
static TIMED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?is)^\s*([a-z][a-z_]*)\s+(\d+(?:\.\d+)?)\s*s\s*:(.*)$").unwrap());
static COMPLAINT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^\s*complaint\s*:\s*").unwrap());
static SPACES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").unwrap());

/// The shape of a command of the grammar besides the tools (docs/command-grammar.md): its name, its arguments in the
/// order the parser takes them (true: required), and what stands between them. The tab «Команды» of the main window
/// draws these, and the parser knows the same names as never being a tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shape {
    pub name: &'static str,
    pub args: &'static [(&'static str, bool)],
    pub sep: &'static str,
}

pub const GRAMMAR: &[Shape] = &[
    Shape { name: "goto", args: &[("app", true), ("place", false)], sep: " | " },
    Shape { name: "hint", args: &[("text", true), ("button", false)], sep: " | " },
    Shape { name: "set", args: &[("key", true), ("value", false)], sep: " = " },
    Shape { name: "draw", args: &[("text", true)], sep: " | " },
    Shape { name: "live", args: &[("prompt", true)], sep: " | " },
    Shape { name: "step", args: &[("button", true)], sep: " | " },
    Shape { name: "look", args: &[], sep: " | " },
    Shape { name: "wait", args: &[("seconds", false)], sep: " | " },
    Shape { name: "connect", args: &[("pack", true)], sep: " | " },
    Shape { name: "complaint", args: &[("text", true)], sep: " | " },
];

/// How a prompt reaches the Live video.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cut {
    /// goes on with the same scene
    Same,
    /// a new video from scratch, a hard cut
    New,
    /// LongLive's scene cut
    Scene,
}

/// A visual prompt with model-defined responses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hint {
    pub frame: Option<String>,
    pub duration: Option<std::time::Duration>,
    pub text: String,
    pub buttons: Vec<String>,
    /// its number in the conversation, given by the reply that shows it: a `[[step]]` is kept for a button of this hint
    pub id: u32,
}

/// What the model asks to be done for me.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// An unsupported command or missing argument, reported back to the model by the action runner.
    Invalid(String),
    /// a note or a file opened, `path#Heading`
    Open(String),
    /// a place shown, `path:LINE`
    Goto(String),
    /// a figure drawn from its description
    Draw(String),
    /// a tool of Daimo's one tool list by its name (run, read, search, edit) and its arguments, checked by the core
    /// against the schema of that tool: `[[run: COMMAND [| yes]]]`; `show` how long the card of its result stays, as
    /// the model writes it, `[[remember 4s: …]]`: no time, no card
    Tool { name: String, arg: String, show: Option<std::time::Duration> },
    /// a window of the system moved and resized: `title part | x,y wxh`
    Window(String),
    /// a pause after the speech before it: `1.5` or `1500ms` (seconds by default)
    Wait(String),
    /// the program wakes the model with this hint once the speech has ended: the next step of a running explanation
    Next(String),
    Hint(Hint),
    /// `[[step: LABEL]]`: what follows, up to the next step, is the step of the button LABEL of the nearest hint above
    Step(String),
    Look,
    Live {
        cut: Cut,
        prompt: String,
    },
}

/// The text between double square brackets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Marker {
    Action(Action),
    /// a pack (a set of tools) switched on or off
    Connect {
        pack: String,
        on: bool,
    },
    /// a setting of config.json changed by the model: `[[set: key = value]]`, or the mode: `[[mode: tutor]]`
    /// (key "mode"); `[[set: COMPONENT]]` with an empty value asks what a component of the settings holds
    Set {
        key: String,
        value: String,
        /// how long the card of the change stays, as the model writes it, `[[set 4s: key = value]]`: no time, no card
        show: Option<std::time::Duration>,
    },
    /// a silent note about what went wrong, written to the complaint book
    Complaint(String),
}

impl Marker {
    /// None for a marker with nothing in it.
    pub fn parse(text: &str) -> Option<Marker> {
        // a bare `wait`: the answer to a phrase not meant for Daimo, said with nothing (it replaced the lone «…»)
        if text.trim().eq_ignore_ascii_case("wait") {
            return Some(Marker::Action(Action::Wait("0".into())));
        }
        if text.trim().eq_ignore_ascii_case("look") {
            return Some(Marker::Action(Action::Look));
        }
        if text.trim_start().get(..4).is_some_and(|s| s.eq_ignore_ascii_case("hint")) {
            let action = parse_hint(text.trim()).map_or_else(
                || Action::Invalid("hint: expected [@ place] [N s]: text [| answer ...]".into()),
                Action::Hint,
            );
            return Some(Marker::Action(action));
        }
        if let Some(c) = ACT.captures(text) {
            let kind = SPACES.replace_all(&c[1].to_lowercase(), " ").into_owned();
            let arg = c[2].trim().to_string();
            if arg.is_empty() {
                return Some(Marker::Action(Action::Invalid(format!("{kind}: missing argument"))));
            }
            return Some(Marker::Action(match kind.as_str() {
                "open" => Action::Open(arg),
                "goto" => Action::Goto(arg),
                "draw" => Action::Draw(arg),
                "window" => Action::Window(arg),
                "wait" => Action::Wait(arg),
                "next" => Action::Next(arg),
                "step" => Action::Step(arg),
                "live new" => Action::Live { cut: Cut::New, prompt: arg },
                "live scene" => Action::Live { cut: Cut::Scene, prompt: arg },
                _ => Action::Live { cut: Cut::Same, prompt: arg },
            }));
        }
        // the time of the card the model asks for (the author, 2026-12-03: no time of a card is Daimo's constant); zero
        // or none shows no card
        if let Some(c) = TIMED.captures(text) {
            let show = c[2].parse::<f64>().ok().and_then(|s| std::time::Duration::try_from_secs_f64(s).ok()).filter(|d| !d.is_zero());
            match Marker::parse(&format!("{}:{}", &c[1], &c[3])) {
                Some(Marker::Set { key, value, .. }) => return Some(Marker::Set { key, value, show }),
                Some(Marker::Action(Action::Tool { name, arg, .. })) => return Some(Marker::Action(Action::Tool { name, arg, show })),
                _ => {}
            }
        }
        if let Some(c) = LINK.captures(text) {
            return Some(Marker::Connect { pack: c[2].to_lowercase(), on: c[1].eq_ignore_ascii_case("connect") });
        }
        if let Some(c) = SETTING.captures(text) {
            let arg = c[2].trim();
            if c[1].eq_ignore_ascii_case("mode") && !arg.is_empty() {
                return Some(Marker::Set { key: "mode".into(), value: arg.to_lowercase(), show: None });
            }
            if arg.eq_ignore_ascii_case("help") {
                return Some(Marker::Set { key: "help".into(), value: String::new(), show: None });
            }
            if let Some((k, v)) = arg.split_once(['=', ':']) {
                let (k, v) = (k.trim(), v.trim().trim_matches('"'));
                if !k.is_empty() && !v.is_empty() {
                    return Some(Marker::Set { key: k.to_string(), value: v.to_string(), show: None });
                }
            } else if !arg.is_empty() && arg.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                // a name alone asks for a component of the settings (or the component of a key): an empty value
                return Some(Marker::Set { key: arg.to_lowercase(), value: String::new(), show: None });
            }
            return Some(Marker::Set { key: "help".into(), value: "invalid".into(), show: None });
        }
        // a command of the grammar itself is never a tool: `look: image` is a wrong look, not a tool named look
        let own = |name: &str| GRAMMAR.iter().any(|g| g.name == name) || matches!(name, "mode" | "disconnect");
        if let Some(c) = TOOL.captures(text).filter(|c| !COMPLAINT.is_match(text) && !own(&c[1].to_lowercase())) {
            let (name, arg) = (c[1].to_lowercase(), c[2].trim().to_string());
            if arg.is_empty() {
                return Some(Marker::Action(Action::Invalid(format!("{name}: missing argument"))));
            }
            return Some(Marker::Action(Action::Tool { name, arg, show: None }));
        }
        if text.contains(':') && !COMPLAINT.is_match(text) {
            return Some(Marker::Action(Action::Invalid(format!("unsupported command: {}", text.trim()))));
        }
        let note = COMPLAINT.replace(text.trim(), "").trim().to_string();
        (!note.is_empty()).then_some(Marker::Complaint(note))
    }
}

fn parse_hint(raw: &str) -> Option<Hint> {
    let parts = HINT.captures(raw)?;
    let duration = match parts.get(2) {
        Some(value) => {
            let duration = std::time::Duration::try_from_secs_f64(value.as_str().parse().ok()?).ok()?;
            if duration.is_zero() || std::time::Instant::now().checked_add(duration).is_none() {
                return None;
            }
            Some(duration)
        }
        None => None,
    };
    let mut words = parts[3].split('|').map(str::trim);
    let text = words.next()?.to_string();
    let buttons: Vec<_> = words.map(str::to_string).collect();
    if text.is_empty() || buttons.iter().any(String::is_empty) {
        return None;
    }
    Some(Hint { frame: parts.get(1).map(|m| m.as_str().to_lowercase()), duration, text, buttons, id: 0 })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Piece {
    Text(String),
    Marker(Marker),
}

/// Takes the markers out of the stream. Deltas can cut the brackets in half, so a possible half is kept back until
/// the next delta.
#[derive(Debug, Default)]
pub struct MarkerFilter {
    hold: String,
    in_marker: bool,
}

impl MarkerFilter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn feed(&mut self, s: &str) -> Vec<Piece> {
        let mut out = Vec::new();
        self.feed_to(s, |piece, _| out.push(piece));
        out
    }

    /// The same stream parser, with the original command attached for display in the chat.
    pub fn feed_with_markers(&mut self, s: &str) -> Vec<(Piece, Option<String>)> {
        let mut out = Vec::new();
        self.feed_to(s, |piece, marker| out.push((piece, marker.map(|inner| format!("[[{inner}")))));
        out
    }

    /// The name being written inside an open marker, without its payload.
    pub fn pending_name(&self) -> Option<&str> {
        self.in_marker.then(|| self.hold.trim_start().split([':', '@', ']', ' ', '\t', '\r', '\n']).next()).flatten()
    }

    fn feed_to(&mut self, s: &str, mut emit: impl FnMut(Piece, Option<&str>)) {
        self.hold.push_str(s);
        loop {
            if self.in_marker {
                let Some(end) = self.hold.find("]]") else {
                    break;
                };
                let inner: String = self.hold.drain(..end + 2).collect();
                if let Some(marker) = Marker::parse(&inner[..end]) {
                    emit(Piece::Marker(marker), Some(&inner));
                }
                self.in_marker = false;
            } else if let Some(start) = self.hold.find("[[") {
                let text: String = self.hold.drain(..start + 2).collect();
                if start != 0 {
                    emit(Piece::Text(text[..start].to_string()), None);
                }
                self.in_marker = true;
            } else {
                let keep = usize::from(self.hold.ends_with('['));
                let text: String = self.hold.drain(..self.hold.len() - keep).collect();
                if !text.is_empty() {
                    emit(Piece::Text(text), None);
                }
                break;
            }
        }
    }

    /// The end of the reply. An unclosed command is an error, never an executable partial action or speech.
    pub fn flush(&mut self) -> Vec<Piece> {
        let rest = std::mem::take(&mut self.hold);
        if std::mem::take(&mut self.in_marker) {
            return vec![Piece::Marker(Marker::Action(Action::Invalid(format!("unclosed marker: {rest}"))))];
        }
        let mut out = Vec::new();
        push_text(&mut out, &rest);
        out
    }
}

fn push_text(out: &mut Vec<Piece>, text: &str) {
    if !text.is_empty() {
        out.push(Piece::Text(text.to_string()));
    }
}

#[cfg(test)]
mod grammar_tests {
    use super::*;

    /// The commands of the grammar besides the tools, by their name and arguments, are the ones the parser knows: a
    /// marker of each parses as that command and never as a tool, and the shape of `set` joins its two by «=».
    #[test]
    fn the_shapes_of_the_grammar_are_the_commands_the_parser_knows() {
        let names: Vec<&str> = GRAMMAR.iter().map(|g| g.name).collect();
        assert_eq!(names, ["goto", "hint", "set", "draw", "live", "step", "look", "wait", "connect", "complaint"]);
        for g in GRAMMAR {
            let arg = if g.args.is_empty() { String::new() } else { format!(": {}", g.args.iter().map(|_| "x").collect::<Vec<_>>().join(g.sep)) };
            let parsed = Marker::parse(&format!("{}{arg}", g.name));
            assert!(!matches!(parsed, Some(Marker::Action(Action::Tool { .. }) | Marker::Action(Action::Invalid(_))) | None), "{}: {parsed:?}", g.name);
        }
        assert_eq!(GRAMMAR.iter().find(|g| g.name == "set").map(|g| g.sep), Some(" = "));
        assert!(GRAMMAR.iter().all(|g| g.args.first().is_none_or(|a| a.1) || g.name == "wait"), "the first argument is required, but for wait");
    }
}
