//! The main window of Daimo (docs/scenario-graph.md, «Главное окно»): the chat, the commands, the memory and the tools,
//! as tabs of one window built from the same rows as the menu and the settings window (trayui::model::Window). A
//! message is drawn by its parts: the person's words as the main bubble with the screen and the shared prefix as small
//! chips above it (compose::parts), a reply as its words with each marker a card (speech::MarkerFilter, the parser of
//! the replies), a tool of Daimo in the accent, a tool of the assistant itself in grey, a move or a setting in the
//! third colour. The commands are cards from the one tool list (api_tools::definitions), the shapes of the grammar
//! (speech::GRAMMAR) and the words of the locale.

use std::path::Path;

use trayui::model::{Card, Chip, CommandCard, Group, Icon, Piece, Tab, Token};

use crate::chats::Said;
use crate::compose::{Parts, Returned};
use crate::journal;
use crate::menu::{Entry, MenuView, Section, Slide};
use crate::ui::Command;

pub type Window = trayui::model::Window<Command, Slide>;

/// Where the visible part of a chat begins after `/cls`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScreenCut {
    pub history: usize,
    pub journal: f64,
}

/// The kinds of the journal the chat is made of: what was heard, what reached the model with its parts, the replies
/// and the results of the tools.
pub const FEED: [&str; 5] = ["heard", "sent", "thinking", "reply", "tool_result"];

/// The assistant's own tools on the tab «Команды». Claude Code and Codex do not write the list of their tools into the
/// chat files Daimo reads, so the list is short and static, by provider. Sources: Claude Code, «Tools available to
/// Claude» (https://code.claude.com/docs/en/settings#tools-available-to-claude); Codex, the tools of codex-rs/core
/// (https://github.com/openai/codex). Not checked against the tools a live session announces.
pub const OWN_TOOLS: &[(&str, &[&str])] = &[
    ("claude", &["Read", "Edit", "Write", "Bash", "Grep", "WebFetch"]),
    ("codex", &["shell", "apply_patch", "update_plan", "view_image"]),
];

/// The whole window: its tabs, the plus of a new chat beside its name and the bar at the bottom of the column.
pub fn window(v: &MenuView, events: &[journal::Entry]) -> Window {
    let s = crate::locale::strings(&v.locale);
    let tab = |id: &str, sections: Vec<Section>, input: Option<String>| Tab { id: id.into(), label: s.t(&format!("main.tab.{id}")), sections, input };
    Window {
        title: "Daimo".into(),
        tabs: vec![
            tab("chat", chats(v, events), Some(s.t("main.type_here"))),
            tab("memory", vec![section("memory", Icon::Memory, s.t("main.tab.memory"), memory_tab(v))], None),
            // the commands are tools of the assistant too: beside the connectors (interface-demo-task, item 8)
            // under them the chat's own settings: who it is, what it is heard and voiced with, the eye (chat_config)
            tab("tools", [section("tools", Icon::Chip, s.t("main.tab.tools"), tools(v)), commands_section(&v.locale, mode_commands(&v.memory, &v.memory_standard, &v.mode).as_deref())]
                .into_iter().chain(crate::menu::chat_sections(v)).collect(), None),
        ],
        add: Some(plus(v)),
        bar: bar(v),
    }
}

/// The bar at the bottom of the column, as the user bar of Discord without the name of the account (author,
/// 2026-11-29): the microphone on and off by the same command as the click on the icon by the clock, the voice of
/// Daimo on and off, each with its chevron to its menu of devices (device_menu), and the gear.
pub fn bar(v: &MenuView) -> Vec<trayui::model::BarButton<Command>> {
    use trayui::model::BarButton;
    vec![
        BarButton { icon: if v.mic_on { Icon::Mic } else { Icon::MicOff }, on: v.mic_on, command: Command::Click, more: Some(Command::DeviceMenu("ear")) },
        BarButton { icon: if v.voice_out { Icon::Headphones } else { Icon::HeadphonesOff }, on: v.voice_out, command: Command::VoiceOut, more: Some(Command::DeviceMenu("mouth")) },
        BarButton { icon: Icon::Gear, on: true, command: Command::Settings(crate::menu::SECTIONS[0]), more: None },
    ]
}

/// The menu of a chevron of the bar (author, 2026-11-29, as Discord): the rows of its section of «Параметры» that
/// say where the sound comes in or goes out and how loud, taken from that section so that both stay one path, a
/// line, and the way to the whole section with its gear. The microphone has no loudness of its own.
pub fn device_menu(v: &MenuView, section: &str) -> Vec<Entry> {
    let s = crate::locale::strings(&v.locale);
    let (keys, words): (&[&str], &str) = match section {
        "ear" => (&["input_device"], "main.mic_settings"),
        _ => (&["output_device", "volume_percent", "rate_percent", "sound_volume"], "main.voice_settings"),
    };
    let section = if section == "ear" { "ear" } else { "mouth" };
    // the devices and the loudness are rows of «Параметры», the rate a row of the chat's own section
    let rows: Vec<Entry> = crate::menu::settings(v).into_iter().chain(crate::menu::chat_sections(v)).filter(|x| x.id == section).flat_map(|x| x.rows).collect();
    let mut menu: Vec<Entry> = keys.iter().filter_map(|key| rows.iter().find(|e| matches!(e, Entry::Setting { key: k, .. } if k == key)).cloned()).collect();
    menu.push(Entry::Separator);
    let open = Command::Settings(section);
    menu.push(Entry::Item { label: s.t(words), checked: None, enabled: true, command: Some(open.clone()), action: Some((String::new(), open)) });
    menu
}

/// The plus beside «Daimo»: with one kind of chat ready its new chat at once, with several the one list of their
/// models (picker), with none the assistants of the settings.
pub fn plus(v: &MenuView) -> Command {
    let ready: Vec<&'static str> = kinds(v).into_iter().filter(|(_, r)| *r).map(|(k, _)| k).collect();
    match ready[..] {
        [one] => Command::NewChat(one),
        [] => Command::Settings(crate::menu::SECTIONS[0]),
        _ => Command::ChatPicker(NEW.into()),
    }
}

fn section(id: &str, icon: Icon, label: String, rows: Vec<Entry>) -> Section {
    Section { id: id.into(), icon, label, rows, chat: None }
}

fn tool_names() -> Vec<String> {
    crate::api_tools::definitions().iter().filter_map(|d| d["function"]["name"].as_str().map(str::to_string)).collect()
}

/// The group of a command by its name: Daimo's moves and settings, Daimo's tools and grammar, else the assistant's own.
fn group_of(name: &str) -> Group {
    match name {
        "goto" | "set" | "mode" | "hint" => Group::Place,
        n if tool_names().iter().any(|t| t == n) || speech::GRAMMAR.iter().any(|g| g.name == n) => Group::Daimo,
        _ => Group::Own,
    }
}

/// The sign of a command by its name.
pub(crate) fn icon_of(name: &str) -> Icon {
    match name.to_ascii_lowercase().as_str() {
        "read" | "notebookread" | "imageview" => Icon::Book,
        "remember" => Icon::Memory,
        "search" | "glob" | "grep" | "web_search" | "websearch" => Icon::Search,
        "web_fetch" | "webfetch" => Icon::Log,
        "edit" | "write" | "multiedit" | "notebookedit" | "filechange" | "draw" => Icon::Pencil,
        "run" | "bash" | "powershell" | "shell" | "commandexecution" => Icon::Terminal,
        "goto" => Icon::Path,
        "set" | "mode" => Icon::Gear,
        "hint" | "complaint" => Icon::Feedback,
        "live" | "look" => Icon::Interface,
        "wait" => Icon::Wait,
        "connect" => Icon::Chip,
        _ => connector_action(name).map_or(Icon::Wrench, |(_, _, icon)| icon),
    }
}

pub(crate) fn connector_action(name: &str) -> Option<(&'static str, &str, Icon)> {
    let (server, tool) = name.strip_prefix("mcp__")?.split_once("__")?;
    // Codex Apps qualifies a tool with its service. Its events can use either separator.
    let (service, action) = if server == "codex_apps" {
        tool.split_once("__").or_else(|| tool.split_once('.'))?
    } else {
        (server, tool)
    };
    if action.is_empty() {
        return None;
    }
    // a connector of claude.ai is named by its server there: claude_ai_Google_Sheets
    let service = service.strip_prefix("claude_ai_").unwrap_or(service).to_ascii_lowercase();
    let (service, icon) = match service.as_str() {
        "gmail" => ("Gmail", Icon::Gmail),
        "google_calendar" | "calendar" => ("Calendar", Icon::Calendar),
        "google_drive" | "drive" => ("Drive", Icon::Drive),
        "google_docs" | "docs" => ("Docs", Icon::Docs),
        "google_sheets" | "sheets" => ("Sheets", Icon::Sheets),
        "adobe_premiere" | "premiere" => ("Premiere", Icon::Premiere),
        _ => return None,
    };
    Some((service, action, icon))
}

/// The first line of a text cut to `chars` characters with an ellipsis.
pub(crate) fn clip_line(text: &str, chars: usize) -> String {
    clip(text, chars)
}

fn clip(text: &str, chars: usize) -> String {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default();
    match line.char_indices().nth(chars) {
        Some((i, _)) => format!("{}…", &line[..i]),
        None => line.to_string(),
    }
}

fn file_name(path: &str) -> String {
    path.rsplit(['/', '\\']).next().unwrap_or(path).to_string()
}

/// A text of Daimo as a person reads it: without its square brackets.
fn unbracket(text: &str) -> String {
    text.lines().map(|l| l.replace(['[', ']'], "").trim().to_string()).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n")
}

/// A chip of a list: its lines, the first `rows` of them with «ещё N» for the rest.
fn listing(mut chip: Chip, lines: Vec<(String, String)>, rows: usize, locale: &str) -> Chip {
    chip.more = crate::locale::strings(locale).f("main.more", &[&lines.len().saturating_sub(rows).to_string()]);
    (chip.lines, chip.first) = (lines, rows);
    chip
}

/// The person's message: the words as the main bubble, and above them a muted chip for each kind of part Daimo put
/// before them (compose::Part: «Напоминание», «Правила Daimo», «Ошибка команды» …), then the screen («Экран ·
/// note.md:12») and the windows («Окна · Obsidian»). Each folds what it holds, never with square brackets: the
/// windows one a line with where they stand (windows::listed), the reminder its rules as a list and its commands as
/// the cards of the tab «Команды» (compose::reminder_parts), the rest their text. A list shows its first `rows` lines
/// and «ещё N» (config.json main_window.chip_rows).
pub fn person(p: &Parts, locale: &str, rows: usize) -> Entry {
    let s = crate::locale::strings(locale);
    let mut chips: Vec<Chip> = Vec::new();
    let mut kinds: Vec<crate::compose::Part> = Vec::new();
    for (kind, _) in &p.notes {
        if !kinds.contains(kind) {
            kinds.push(*kind);
        }
    }
    for kind in kinds {
        let texts: Vec<&str> = p.notes.iter().filter(|(k, _)| *k == kind).map(|(_, t)| t.as_str()).collect();
        let mut chip = Chip::text(Icon::Log, s.t(kind.key()), unbracket(&texts.join("\n\n")));
        if kind == crate::compose::Part::Reminder {
            let (mut rules, mut names) = (Vec::new(), Vec::new());
            for text in &texts {
                let (r, markers) = crate::compose::reminder_parts(text);
                rules.extend(r.into_iter().map(|r| (r, String::new())));
                for m in &markers {
                    let (name, _) = named(m);
                    if !names.contains(&name) {
                        names.push(name);
                    }
                }
            }
            chip = listing(chip, rules, rows, locale);
            chip.cards = names.iter().filter_map(|n| command_card(n, locale)).collect();
        }
        chips.push(chip);
    }
    if let Some(screen) = &p.screen {
        let mut label = vec![s.t("part.screen")];
        label.extend(crate::compose::screen_place(screen).map(|(file, line)| line.map_or(file.clone(), |l| format!("{file}:{l}"))));
        chips.push(Chip::text(Icon::Interface, label.join(" · "), unbracket(screen)));
    }
    if let Some(windows) = &p.windows {
        let mut label = vec![s.t("part.windows")];
        label.extend(crate::windows::focused_app(windows));
        let chip = Chip::text(Icon::Interface, label.join(" · "), unbracket(windows));
        chips.push(listing(chip, crate::windows::listed(windows), rows, locale));
    }
    Entry::Message { person: true, chips, pieces: vec![Piece::Text(p.words.clone())] }
}

/// A reply: its words, and each marker in them a card where it stands.
pub fn reply(text: &str, workspace: Option<&Path>, locale: &str, chars: usize) -> Entry {
    reply_row(text, workspace, locale, chars, true)
}

fn reply_row(text: &str, workspace: Option<&Path>, locale: &str, chars: usize, complete: bool) -> Entry {
    let mut filter = speech::MarkerFilter::new();
    let mut raw = filter.feed_with_markers(text);
    if complete {
        raw.extend(filter.flush().into_iter().map(|piece| (piece, None)));
    }
    let mut pieces: Vec<Piece<Command>> = Vec::new();
    for (piece, marker) in raw {
        match piece {
            speech::Piece::Text(t) => match pieces.last_mut() {
                Some(Piece::Text(last)) => last.push_str(&t),
                _ => pieces.push(Piece::Text(t)),
            },
            speech::Piece::Marker(m) => {
                let mut card = card(&m, workspace, locale, chars);
                if card.command.is_none() {
                    card.detail = marker;
                }
                pieces.push(Piece::Card(card));
            }
        }
    }
    if let Some(name) = filter.pending_name().and_then(pending_command) {
        let strings = crate::locale::strings(locale);
        pieces.push(Piece::Card(Card {
            icon: icon_of(&name),
            label: strings.t(&format!("command.{name}.title")),
            group: group_of(&name),
            pending: true,
            ..Card::default()
        }));
    }
    let pieces = pieces
        .into_iter()
        .filter_map(|p| match p {
            Piece::Text(t) => Some(t.trim().to_string()).filter(|t| !t.is_empty()).map(Piece::Text),
            card => Some(card),
        })
        .collect();
    Entry::Message { person: false, chips: Vec::new(), pieces }
}

fn pending_command(name: &str) -> Option<String> {
    static NAMES: std::sync::LazyLock<Vec<String>> = std::sync::LazyLock::new(|| {
        crate::api_tools::definitions().iter().filter_map(|tool| tool["function"]["name"].as_str().map(str::to_string)).collect()
    });
    let canonical = name.to_ascii_lowercase();
    let name = match canonical.as_str() {
        "open" | "window" => "goto",
        "mode" => "set",
        "disconnect" => "connect",
        "next" => "hint",
        name => name,
    };
    (speech::GRAMMAR.iter().any(|g| g.name == name) || NAMES.iter().any(|n| n == name)).then(|| name.to_string())
}

/// The name of a marker's command as the grammar names it, and its argument.
fn named(m: &speech::Marker) -> (String, String) {
    use speech::{Action, Marker};
    match m {
        Marker::Action(a) => match a {
            Action::Tool { name, arg, .. } => (name.clone(), arg.clone()),
            Action::Goto(x) | Action::Open(x) | Action::Window(x) => ("goto".into(), x.clone()),
            Action::Draw(x) => ("draw".into(), x.clone()),
            Action::Wait(x) => ("wait".into(), if x == "0" { String::new() } else { x.clone() }),
            Action::Next(x) => ("hint".into(), x.clone()),
            Action::Hint(h) => ("hint".into(), h.text.clone()),
            Action::Step(label) => ("step".into(), label.clone()),
            Action::Look => ("look".into(), String::new()),
            Action::Live { prompt, .. } => ("live".into(), prompt.clone()),
            Action::Invalid(why) => ("invalid".into(), why.clone()),
        },
        Marker::Connect { pack, on } => ("connect".into(), if *on { pack.clone() } else { format!("-{pack}") }),
        Marker::Set { key, value, .. } if value.is_empty() => ("set".into(), key.clone()),
        Marker::Set { key, value, .. } => ("set".into(), format!("{key} = {value}")),
        Marker::Complaint(t) => ("complaint".into(), t.clone()),
    }
}

/// A marker as a card: the human name of its command, its argument in short, its group and sign, and the file it
/// names, which a click opens.
fn card(m: &speech::Marker, workspace: Option<&Path>, locale: &str, chars: usize) -> Card<Command> {
    let s = crate::locale::strings(locale);
    let (name, arg) = named(m);
    let (short, command) = short_arg(&name, &arg, workspace, chars);
    let title = if name == "invalid" { s.t("card.invalid") } else { s.t(&format!("command.{name}.title")) };
    let label = if short.is_empty() { title } else { format!("{title} · {short}") };
    let group = if name == "invalid" { Group::Own } else { group_of(&name) };
    Card { icon: icon_of(&name), label, result: None, group, command, detail: None, cards: grammar_of(&name, locale), pending: false }
}

/// The argument of a marker in short, and the file it names: a path by its file name (with the line a read starts
/// at), a place of `goto` by its last part, the rest cut to `chars`. The arguments of a tool are read by the schema of
/// that tool (brain::api::marker_args), as the core reads them.
fn short_arg(name: &str, arg: &str, workspace: Option<&Path>, chars: usize) -> (String, Option<Command>) {
    if let Some(tool) = crate::api_tools::definitions().into_iter().find(|d| d["function"]["name"] == name) {
        let args = brain::api::marker_args(&tool, arg).unwrap_or_default();
        if let Some(path) = args["path"].as_str() {
            let line = args["start"].as_u64();
            let file = file_name(path);
            let opens = workspace.map(|w| Command::ToolFile(w.join(path), line));
            return (line.map_or(file.clone(), |l| format!("{file}:{l}")), opens);
        }
        let main = args["command"].as_str().or(args["query"].as_str()).unwrap_or(arg);
        return (clip(main, chars), None);
    }
    if name == "goto" {
        let last = arg.rsplit('|').next().unwrap_or(arg).trim();
        return (clip(&if last.contains("://") { last.to_string() } else { file_name(last) }, chars), None);
    }
    (clip(arg, chars), None)
}

/// A tool call written in a chat's file by the assistant: a tool of Daimo (the own model's read, search, edit, run)
/// in the accent, any other one in grey with its own name.
fn tool_card(name: &str, output: &str, locale: &str) -> Entry {
    tool_card_row(name, output, locale, false)
}

fn tool_card_row(name: &str, output: &str, locale: &str, pending: bool) -> Entry {
    let s = crate::locale::strings(locale);
    let daimo = tool_names().iter().any(|t| t == name);
    let label = match connector_action(name) {
        // what was done, in the words of the card that showed while it ran; the service is told by its sign
        Some((_, action, _)) => crate::ui::connector_words(action, true, locale),
        None if daimo => s.t(&format!("command.{name}.title")),
        None => s.get(&format!("own.{name}.title")).unwrap_or_else(|| name.to_string()),
    };
    let card = Card {
        icon: icon_of(name),
        label,
        result: Some(output.to_string()).filter(|o| !o.is_empty()),
        group: if daimo { Group::Daimo } else { Group::Own },
        command: None,
        // a click unfolds the whole output and the grammar of the tool
        detail: Some(output.to_string()).filter(|o| !o.is_empty()),
        cards: grammar_of(name, locale),
        pending,
    };
    Entry::Message { person: false, chips: Vec::new(), pieces: vec![Piece::Card(card)] }
}

/// The result of a marker Daimo sent back: on the card of that marker in the replies before it, as the hint shows it
/// (ui::tool_line), a click opening the file or the whole output; a card of its own when no card waits for it.
fn attach(rows: &mut Vec<Entry>, r: &Returned, workspace: Option<&Path>, locale: &str, chars: usize) {
    let s = crate::locale::strings(locale);
    let (label, command) = crate::ui::tool_line(&r.name, &r.json, workspace, locale);
    let title = s.t(&format!("command.{}.title", r.name));
    let waiting = rows
        .iter_mut()
        .rev()
        .filter_map(|e| match e {
            Entry::Message { person: false, pieces, .. } => Some(pieces),
            _ => None,
        })
        .flat_map(|pieces| pieces.iter_mut().rev())
        .find_map(|p| match p {
            Piece::Card(c) if c.result.is_none() && c.label.starts_with(&title) => Some(c),
            _ => None,
        });
    match waiting {
        Some(c) => {
            c.result = Some(label);
            if command.is_some() {
                c.command = command;
            }
        }
        None => {
            let (short, _) = short_arg(&r.name, &r.arg, workspace, chars);
            let card = Card { icon: icon_of(&r.name), label: format!("{title} · {short}"), result: Some(label), group: group_of(&r.name), command, detail: None, cards: grammar_of(&r.name, locale), pending: false };
            rows.push(Entry::Message { person: false, chips: Vec::new(), pieces: vec![Piece::Card(card)] });
        }
    }
}

/// A reply with the reasoning that came before it as a folded chip «Размышления» (a thinking model's, never spoken).
fn thought(mut e: Entry, thinking: Option<String>, locale: &str) -> Entry {
    if let (Entry::Message { chips, .. }, Some(text)) = (&mut e, thinking.filter(|t| !t.trim().is_empty())) {
        chips.insert(0, Chip::text(Icon::Brain, crate::locale::strings(locale).t("part.thinking"), text.trim().to_string()));
    }
    e
}

/// The turn of a chat while it runs (interface-demo-task, item 7): a listed chat's page is read from the provider's file,
/// which is written only at the end of the turn, so its reasoning, tools and words come from here meanwhile, as they
/// arrive, and are let go when the turn is done and the file has them.
pub mod live {
    use std::collections::HashMap;
    use std::path::Path;
    use std::sync::Mutex;

    enum Part {
        Tool(String, Option<String>),
        Text(String),
    }

    #[derive(Default)]
    struct Turn {
        thinking: String,
        parts: Vec<Part>,
    }

    /// the running turn of each chat by its key
    static TURNS: Mutex<Option<HashMap<String, Turn>>> = Mutex::new(None);

    fn with(key: &str, f: impl FnOnce(&mut Turn)) {
        if let Some(t) = TURNS.lock().unwrap().as_mut().and_then(|turns| turns.get_mut(key)) {
            f(t);
        }
    }

    /// A message of the chat `key` (chats::key) starts: a turn of it goes on through its tool rounds.
    pub fn begin(key: String) {
        TURNS.lock().unwrap().get_or_insert_with(Default::default).entry(key).or_default();
    }

    pub fn thinking(key: &str, piece: &str) {
        with(key, |t| t.thinking.push_str(piece));
    }

    pub fn text(key: &str, piece: &str) {
        with(key, |t| match t.parts.last_mut() {
            Some(Part::Text(words)) => words.push_str(piece),
            _ => t.parts.push(Part::Text(piece.to_string())),
        });
    }

    pub fn tool(key: &str, name: &str) {
        with(key, |t| t.parts.push(Part::Tool(name.to_string(), None)));
    }

    /// The last card of `name` still waiting gets its result.
    pub fn tool_done(key: &str, name: &str, result: String) {
        with(key, |t| {
            let waiting = t.parts.iter_mut().rev().find_map(|p| match p {
                Part::Tool(n, r @ None) if n == name => Some(r),
                _ => None,
            });
            match waiting {
                Some(r) => *r = Some(result),
                None => t.parts.push(Part::Tool(name.to_string(), Some(result))),
            }
        });
    }

    /// The turn of the chat `key` is done: its file has it now.
    pub fn end(key: &str) {
        if let Some(turns) = TURNS.lock().unwrap().as_mut() {
            turns.remove(key);
        }
    }

    /// The rows of the running turn of the chat `key` that its file has not got yet: `written` is what the file holds
    /// of this turn so far (Claude writes its file as it goes), matched part by part from the start of the turn.
    pub(super) fn rows(key: &str, workspace: Option<&Path>, locale: &str, chars: usize, written: &[crate::chats::Said]) -> Vec<super::Entry> {
        use super::Entry;
        use crate::chats::Said;
        let all = TURNS.lock().unwrap();
        let Some(t) = all.as_ref().and_then(|turns| turns.get(key)) else { return Vec::new() };
        let mut rows = Vec::new();
        if !t.thinking.trim().is_empty() && !written.iter().any(|s| matches!(s, Said::Thinking(_))) {
            rows.push(super::thought(Entry::Message { person: false, chips: Vec::new(), pieces: Vec::new() }, Some(t.thinking.clone()), locale));
        }
        let mut left = written.iter().filter(|s| match s {
            Said::Model(_) => true,
            Said::Tool { name, .. } => super::shown_tool(name),
            _ => false,
        }).peekable();
        for (index, part) in t.parts.iter().enumerate() {
            let had = match (part, left.peek()) {
                (Part::Text(words), Some(Said::Model(m))) => m.trim().starts_with(words.trim()),
                (Part::Tool(name, _), Some(Said::Tool { name: n, .. })) => name == n,
                _ => false,
            };
            if had {
                left.next();
                continue;
            }
            match part {
                Part::Tool(name, _) if !super::shown_tool(name) => {}
                Part::Tool(name, result) => rows.push(super::tool_card_row(name, result.as_deref().unwrap_or_default(), locale, result.is_none())),
                Part::Text(words) => {
                    // A tool boundary can end the text block without closing a marker.
                    let active = index + 1 == t.parts.len();
                    let mut row = super::reply_row(words, workspace, locale, chars, false);
                    if let Entry::Message { pieces, .. } = &mut row {
                        if !active {
                            pieces.retain(|piece| !matches!(piece, super::Piece::Card(c) if c.pending));
                        }
                        if !pieces.is_empty() {
                            rows.push(row);
                        }
                    }
                }
            }
        }
        rows
    }
}

/// The lines of a chat's history as messages by their parts.
pub fn said_rows(said: &[Said], workspace: Option<&Path>, locale: &str, chars: usize, rows_of_chip: usize) -> Vec<Entry> {
    let mut rows = Vec::new();
    let mut thinking: Option<String> = None;
    for x in said {
        match x {
            Said::Person(p) => match &p.result {
                Some(r) => attach(&mut rows, r, workspace, locale, chars),
                None => rows.push(person(p, locale, rows_of_chip)),
            },
            Said::Thinking(t) => thinking = Some(t.clone()),
            Said::Model(t) => rows.push(thought(reply(t, workspace, locale, chars), thinking.take(), locale)),
            Said::Tool { name, output } if shown_tool(name) => rows.push(tool_card(name, output, locale)),
            Said::Tool { .. } => {}
        }
    }
    rows
}

/// Whether a tool of the model gets a card in the chat: Claude looking up a tool it has not loaded yet is no action.
fn shown_tool(name: &str) -> bool {
    name != "ToolSearch"
}

/// The chat of this conversation from the journal: what reached the model by its parts (a phrase heard alone when
/// it never went on), Daimo's replies with their cards, and each tool result as a card with the line of the hint, who
/// asked for it and when, a click opening the file or the whole output.
pub fn feed(events: &[journal::Entry], workspace: Option<&Path>, locale: &str, chars: usize, rows_of_chip: usize) -> Vec<Entry> {
    let mut rows = Vec::new();
    let mut thinking: Option<String> = None;
    for (i, e) in events.iter().enumerate() {
        match e.kind.as_str() {
            "heard" => {
                let went_on = events[i + 1..].iter().take_while(|n| n.kind != "heard").any(|n| n.kind == "sent" && n.fields["text"].as_str() == Some(e.text.as_str()));
                if !went_on {
                    rows.push(person(&Parts::from(e.text.as_str()), locale, rows_of_chip));
                }
            }
            "sent" => {
                let message = e.fields["message"].as_str().unwrap_or(&e.text);
                let parts = crate::compose::parts(message);
                if parts.result.is_none() && !parts.words.is_empty() {
                    rows.push(person(&parts, locale, rows_of_chip));
                }
            }
            "thinking" => thinking = Some(e.fields["text"].as_str().unwrap_or(&e.text).to_string()),
            "reply" => rows.push(thought(reply(&e.text, workspace, locale, chars), thinking.take(), locale)),
            "tool_result" => {
                let name = e.fields["name"].as_str().unwrap_or_default();
                let (label, command) = crate::ui::tool_line(name, &e.fields, workspace, locale);
                let who: Vec<&str> = ["brain", "model", "time"].iter().filter_map(|k| e.fields[*k].as_str()).filter(|x| !x.is_empty()).collect();
                let card = Card { icon: icon_of(name), label, result: Some(who.join(" · ")).filter(|w| !w.is_empty()), group: group_of(name), command, detail: None, cards: grammar_of(name, locale), pending: false };
                rows.push(Entry::Message { person: false, chips: Vec::new(), pieces: vec![Piece::Card(card)] });
            }
            _ => {}
        }
    }
    rows
}

/// The key of the page «Новый чат» in the column (and of the new chat not started yet, chats::Draft).
pub const NEW: &str = "new";

/// The column of the chat (docs/scenario-graph.md, «Главное окно»): the new chat not started yet first, when there is
/// one, then the chats of Claude, Codex and the own model newest first, each by its title with its day, provider and
/// model in grey. A click on a chat only shows it (Command::OpenChat). At the left of each row its microphone: lit on
/// the voice chat, dim on another under the pointer, a click moves the voice there (Command::VoiceChat). At the right
/// end of a row under the pointer its «⋯» (Command::ChatMenu, chat_menu). A branch has the sign of a branch and the
/// title of its parent in grey. The page of the shown chat is its history read from its file, the tail first. A new
/// chat with nothing in its file yet is this conversation from the journal. Under the field of the chat on the page
/// stands the picker of its model (band).
pub fn chats(v: &MenuView, events: &[journal::Entry]) -> Vec<Section> {
    let s = crate::locale::strings(&v.locale);
    let now = crate::chats::key(&v.brain, &v.chat_id);
    let shown = v.chat_shown.clone().unwrap_or_else(|| now.clone());
    let voice = v.voice_chat.clone().unwrap_or_else(|| now.clone());
    let workspace = (!v.workspace.is_empty()).then(|| Path::new(&v.workspace));
    let mut out: Vec<Section> = v.new_chat.as_ref().map(|d| new_chat(v, d, shown == NEW, voice == NEW)).into_iter().collect();
    if !v.chat_list.iter().any(|c| c.key() == now) {
        // a chat started in this run shows what was said since it started, not the chat before it
        let cut = v.chat_cuts.get(&now);
        let since = events.iter().position(|e| e.t >= v.chat_since && cut.is_none_or(|cut| e.t > cut.journal)).unwrap_or(events.len());
        let mut rows = feed(&events[since..], workspace, &v.locale, v.main.tool_line, v.main.chip_rows);
        if rows.is_empty() && cut.is_none() {
            rows.push(Entry::Text { label: s.t("main.empty"), icon: None });
        }
        let model = match v.brain.as_str() { "codex" => v.codex_model.clone(), "api" => v.api_model.clone(), _ => v.model.clone() };
        let effort = match v.brain.as_str() { "codex" => v.codex_effort.clone(), "api" => String::new(), _ => v.effort.clone() };
        let mut about = crate::menu::model_name(v);
        if voice == now {
            about = format!("{} · {about}", s.t("main.voice_chat"));
        }
        let chat = column_chat(v, &v.brain, &v.chat_id, about, None, shown == now, &model, &effort, voice == now);
        out.push(Section { id: now.clone(), icon: Icon::Chat, label: s.t("main.this_chat"), rows, chat: Some(chat) });
    }
    for c in &v.chat_list {
        let key = c.key();
        let (is_shown, voiced) = (key == shown, key == voice);
        let (rows, older) = if is_shown { page(v, c) } else { (Vec::new(), None) };
        let day = chrono::DateTime::<chrono::Local>::from(c.modified).format(&s.t("main.chat_date")).to_string();
        // the running chat goes on with the model chosen now (in the tray too), not the one its file last wrote
        let (model, effort) = running(v, &key).unwrap_or_else(|| (c.model.clone(), c.effort.clone()));
        let mut about = vec![day, s.t(&format!("main.provider.{}", c.provider)), model_label(v, c.provider, &model)];
        if let Some(parent) = c.parent.as_ref().filter(|p| !p.is_empty()) {
            about.insert(0, parent.clone());
        }
        if voiced {
            about.insert(0, s.t("main.voice_chat"));
        }
        let title = if c.title.is_empty() { s.t("chat.untitled") } else { c.title.clone() };
        let mut chat = column_chat(v, c.provider, &c.id, about.join(" · "), older, is_shown, &model, &effort, voiced);
        chat.open = (!is_shown).then(|| Command::OpenChat(c.provider, c.id.clone()));
        let icon = if c.parent.is_some() { Icon::Branch } else { Icon::Chat };
        out.push(Section { id: key, icon, label: title, rows, chat: Some(chat) });
    }
    out
}

/// A chat of the column: its grey line, the picker of its model under the field, its «⋯», and its microphone (lit
/// when the voice goes to it, else the command that moves the voice there).
#[allow(clippy::too_many_arguments)]
fn column_chat(v: &MenuView, provider: &str, id: &str, about: String, older: Option<Command>, shown: bool, model: &str, effort: &str, voiced: bool) -> trayui::model::ChatSection<Command> {
    let key = crate::chats::key(provider, id);
    let provider = crate::menu::provider_static(provider);
    trayui::model::ChatSection {
        about,
        open: None,
        older,
        shown,
        band: vec![picker_button(v, provider, model, effort, &key)],
        handoff: app_of(v, provider, id, key == crate::chats::key(&v.brain, &v.chat_id)),
        menu: Some(Command::ChatMenu(key)),
        voiced,
        voice: (!voiced && !id.is_empty()).then(|| Command::VoiceChat(provider, id.to_string())),
    }
}

/// The kinds of chat a new one may be, each with whether it can answer now: installed and signed in, or an own model
/// with its address, its key and a model that answered (own_model::ready).
fn kinds(v: &MenuView) -> [(&'static str, bool); 3] {
    [("claude", v.claude_found && v.claude_signed_in), ("codex", v.codex_found && v.codex_signed_in), ("api", crate::own_model::ready(&v.api_servers))]
}

/// The new chat not started yet, made by the plus or a branch: its page says what the first message starts, a branch
/// with the title of the chat it comes from, and the picker of its model stands under the field.
fn new_chat(v: &MenuView, d: &crate::chats::Draft, shown: bool, voiced: bool) -> Section {
    let s = crate::locale::strings(&v.locale);
    let provider = s.t(&format!("main.provider.{}", d.provider));
    let parent = d.parent.as_ref().map(|key| v.chat_list.iter().find(|c| &c.key() == key).map_or_else(|| s.t("chat.untitled"), |c| c.title.clone()));
    let label = match parent {
        Some(title) => s.f("main.new.branch", &[&title, &provider]),
        None => s.f("main.new.ready", &[&provider]),
    };
    let about = model_label(v, d.provider, &d.model);
    let about = if voiced { format!("{} · {about}", s.t("main.voice_chat")) } else { about };
    let chat = trayui::model::ChatSection {
        about,
        open: (!shown).then_some(Command::NewChatPage),
        older: None,
        shown,
        band: vec![picker_button(v, d.provider, &d.model, &d.effort, NEW)],
        handoff: None,
        menu: None,
        voiced,
        voice: None,
    };
    let icon = if d.parent.is_some() { Icon::Branch } else { Icon::Plus };
    Section { id: NEW.into(), icon, label: s.t("main.new_chat"), rows: vec![Entry::Text { label, icon: None }], chat: Some(chat) }
}

/// The button of the picker of a chat: its model and effort, «Opus · high».
fn picker_button(v: &MenuView, provider: &str, model: &str, effort: &str, key: &str) -> (String, Command) {
    let mut words = model_label(v, provider, model);
    if words.is_empty() {
        words = crate::locale::strings(&v.locale).t(&format!("main.provider.{provider}"));
    }
    if !effort.is_empty() {
        words = format!("{words} · {effort}");
    }
    (words, Command::ChatPicker(key.to_string()))
}

/// The «⋯» of a chat of the column (author, 2026-11-29): «Говорить в этот чат» when the voice goes elsewhere, a
/// branch in each other kind that can answer, the chat in the app of its provider when one opens it, a line, and
/// «Скрыть чат» and «Удалить чат» for any saved chat. A click on the chat itself opens it.
/// `asked`: the chat whose «Удалить» was pressed in this menu (ui::opens_here): its row says «Да, удалить» in its place.
pub fn chat_menu(v: &MenuView, key: &str, asked: Option<&str>) -> Vec<Entry> {
    let s = crate::locale::strings(&v.locale);
    let now = crate::chats::key(&v.brain, &v.chat_id);
    let listed = v.chat_list.iter().find(|c| c.key() == key);
    let Some((provider, id)) = listed.map(|c| (c.provider, c.id.clone()))
        .or_else(|| (key == now).then(|| (crate::menu::provider_static(&v.brain), v.chat_id.clone()))) else { return Vec::new() };
    let voiced = v.voice_chat.as_deref().unwrap_or(&now) == key;
    let item = |label: String, command: Command| Entry::Item { label, checked: None, enabled: true, command: Some(command), action: None };
    let mut out = Vec::new();
    if !voiced && !id.is_empty() {
        out.push(item(s.t("main.voice_here"), Command::VoiceChat(provider, id.clone())));
    }
    for (other, ready) in kinds(v) {
        let (models, _) = models_of(v, other);
        if other == provider || !ready {
            continue;
        }
        let name = s.t(&format!("main.provider.{other}"));
        let items: Vec<_> = if other == "api" {
            api_groups(v, key, None, false)
        } else {
            models.iter().map(|m| item(m.label.clone(), Command::ChatModel(key.into(), other, m.id.clone()))).collect()
        };
        if items.is_empty() {
            continue;
        }
        out.push(Entry::Sub { label: s.f("main.menu.branch", &[&name]), items, icon: Some(Icon::Branch) });
    }
    out.extend(app_of(v, provider, &id, key == now).map(|(words, c)| item(words, c)));
    if listed.is_some() && !id.is_empty() {
        if !out.is_empty() {
            out.push(Entry::Separator);
        }
        out.push(item(s.t("main.hide"), Command::HideChat(key.into())));
        out.push(match asked == Some(key) {
            true => item(s.t(if provider == "codex" { "main.delete.yes.codex" } else { "main.delete.yes" }), Command::DeleteChatYes(key.into())),
            false => item(s.t("main.delete"), Command::DeleteChat(key.into())),
        });
    }
    out
}

/// The provider, model and effort of the chat of `key` (NEW: the new chat not started yet).
fn type_of(v: &MenuView, key: &str) -> Option<(&'static str, String, String)> {
    if key == NEW {
        return v.new_chat.as_ref().map(|d| (d.provider, d.model.clone(), d.effort.clone()));
    }
    if let Some((model, effort)) = running(v, key) {
        return Some((crate::menu::provider_static(&v.brain), model, effort));
    }
    v.chat_list.iter().find(|c| c.key() == key).map(|c| (c.provider, c.model.clone(), c.effort.clone()))
}

/// The model and effort the next request of the running chat goes with: those chosen now, by the picker or the tray.
/// None for any other chat.
fn running(v: &MenuView, key: &str) -> Option<(String, String)> {
    (key == crate::chats::key(&v.brain, &v.chat_id)).then(|| match v.brain.as_str() {
        "codex" => (v.codex_model.clone(), v.codex_effort.clone()),
        "api" => (v.api_model.clone(), String::new()),
        _ => (v.model.clone(), v.effort.clone()),
    })
}

/// The models of a kind of chat, and its efforts: the menu's lists of Claude and Codex, the own model's that answered.
fn models_of(v: &MenuView, provider: &str) -> (Vec<crate::config::Choice>, Vec<crate::config::Choice>) {
    let (mut models, efforts) = match provider {
        "claude" => (v.choices.models.clone(), v.choices.efforts.clone()),
        "codex" => (v.choices.codex_models.clone(), v.choices.codex_efforts.clone()),
        _ => (Vec::new(), Vec::new()),
    };
    models.sort_by_cached_key(|m| (m.label.to_lowercase(), m.label.clone(), m.id.clone()));
    (models, efforts)
}

fn api_groups(v: &MenuView, key: &str, current: Option<(&str, &str)>, branch: bool) -> Vec<Entry> {
    let mut servers: Vec<_> = v.api_servers.iter()
        .filter(|(server, ready)| *ready && !server.base_url.is_empty() && !server.models.is_empty())
        .map(|(server, _)| server)
        .collect();
    servers.sort_by(|a, b| a.base_url.cmp(&b.base_url));
    let mut rows = Vec::new();
    for server in servers {
        if !rows.is_empty() {
            rows.push(Entry::Separator);
        }
        rows.push(Entry::Note { label: server.base_url.clone(), icon: Icon::Brain });
        let mut models: Vec<_> = server.models.iter().collect();
        models.sort_by_cached_key(|m| (m.id.to_lowercase(), &m.id));
        for m in models {
            let on = current == Some((&server.base_url, &m.id));
            let command = (!on).then(|| Command::ChatApiModel(key.into(), server.base_url.clone(), m.id.clone()));
            let action = command.clone().filter(|_| branch).map(|c| (String::new(), c));
            rows.push(Entry::Item { label: m.id.clone(), checked: Some(on), enabled: !on, command, action });
        }
    }
    rows
}

fn api_address<'a>(v: &'a MenuView, key: &str, model: &str) -> Option<&'a str> {
    let saved = if key == NEW {
        v.new_chat.as_ref().and_then(|d| d.api_address.as_deref())
    } else {
        v.chat_list.iter().find(|chat| chat.key() == key).and_then(|chat| chat.api_address.as_deref())
    };
    saved.or_else(|| (v.api_model == model && !v.api_base_url.is_empty()).then_some(v.api_base_url.as_str()))
        .or_else(|| v.api_servers.iter().find(|(server, ready)| *ready && server.models.iter().any(|m| m.id == model))
            .map(|(server, _)| server.base_url.as_str()))
}

#[cfg(test)]
#[test]
fn api_groups_are_sorted_by_address_and_models_by_name() {
    let mut v = MenuView::default();
    for address in ["https://z.example", "https://a.example"] {
        let models = ["zulu", "Alpha"].into_iter().map(|id| crate::own_model::Probed {
            id: id.into(), tools: true, why: None,
        }).collect();
        v.api_servers.push((crate::own_model::Server { base_url: address.into(), models }, true));
    }
    let labels: Vec<_> = picker(&v, NEW).into_iter().filter_map(|entry| match entry {
        Entry::Note { label, .. } | Entry::Item { label, command: Some(_), .. } => Some(label),
        _ => None,
    }).collect();
    assert_eq!(labels, ["https://a.example", "Alpha", "zulu", "https://z.example", "Alpha", "zulu"]);
    v.new_chat = Some(crate::chats::Draft {
        provider: "api", model: "Alpha".into(), api_address: Some("https://z.example".into()), ..Default::default()
    });
    let entries = picker(&v, NEW);
    assert!(entries.iter().any(|e| matches!(e,
        Entry::Item { command: Some(Command::ChatApiModel(_, address, model)), .. }
        if address == "https://a.example" && model == "Alpha")));
    assert_eq!(entries.iter().filter(|e| matches!(e, Entry::Item { checked: Some(true), .. })).count(), 1);
}

/// The picker of the model of a chat, opened from its button under the field, and of the plus beside «Daimo» (key
/// NEW): one list grouped by native provider or API address. The model of
/// the chat is checked, the efforts of its kind follow its models. A model of another kind carries the sign of a
/// branch: picking it makes a branch, a new chat of that kind with this one as its parent; on the new chat it only
/// changes its kind. A kind that cannot answer is grey with «Войти», «Установить» or «Добавить», its models hidden.
pub fn picker(v: &MenuView, key: &str) -> Vec<Entry> {
    let s = crate::locale::strings(&v.locale);
    let (provider, model, effort) = type_of(v, key).unwrap_or(("", String::new(), String::new()));
    let ready: std::collections::HashMap<&str, bool> = kinds(v).into_iter().collect();
    let mut out: Vec<Entry> = Vec::new();
    for kind in ["codex", "claude", "api"] {
        let name = if kind == "api" { s.t("menu.own_model_params") } else { s.t(&format!("main.provider.{kind}")) };
        if !out.is_empty() {
            out.push(Entry::Separator);
        }
        if !ready[kind] {
            out.push(Entry::Item { label: name, checked: None, enabled: false, command: None, action: Some(not_ready(v, kind)) });
            continue;
        }
        let branch = !provider.is_empty() && kind != provider && key != NEW;
        if kind == "api" {
            let current = if provider == kind { api_address(v, key, &model).map(|address| (address, model.as_str())) } else { None };
            out.extend(api_groups(v, key, current, branch));
            continue;
        }
        out.push(Entry::Note { label: name, icon: Icon::Brain });
        let (models, efforts) = models_of(v, kind);
        for m in &models {
            let on = kind == provider && m.id == model;
            let command = (!on).then(|| Command::ChatModel(key.into(), kind, m.id.clone()));
            let action = command.clone().filter(|_| branch).map(|c| (String::new(), c));
            out.push(Entry::Item { label: m.label.clone(), checked: Some(on), enabled: !on, command, action });
        }
        if kind == provider && !efforts.is_empty() {
            let now = efforts.iter().find(|e| e.id == effort).map_or(effort.clone(), |e| e.label.clone());
            let check = |e: &crate::config::Choice| {
                let on = e.id == effort;
                Entry::Item { label: e.label.clone(), checked: Some(on), enabled: !on, command: (!on).then(|| Command::ChatEffort(key.into(), e.id.clone())), action: None }
            };
            out.push(Entry::Sub { label: s.f("main.picker.effort", &[&now]), items: efforts.iter().map(check).collect(), icon: None });
        }
    }
    out
}

/// What a kind of chat that cannot answer offers instead of its models: to install it, to sign in, to add an own model.
fn not_ready(v: &MenuView, kind: &str) -> (String, Command) {
    let s = crate::locale::strings(&v.locale);
    let found = match kind { "claude" => v.claude_found, "codex" => v.codex_found, _ => true };
    match kind {
        "api" => (s.t("menu.add"), Command::OwnModel),
        _ if !found => (s.t("menu.install"), Command::Install(crate::menu::provider_static(kind))),
        _ => (s.t("menu.sign_in"), Command::SignIn(crate::menu::provider_static(kind))),
    }
}
/// The button that opens a chat in the app of its provider: «Открыть в Codex» opens the thread by its id, «Открыть в
/// Claude» the conversation of the open chat in the Claude app (only the open one has its address). None for a chat
/// no app opens: the own model, a Claude chat that is not open now.
fn app_of(v: &MenuView, provider: &str, id: &str, current: bool) -> Option<(String, Command)> {
    let s = crate::locale::strings(&v.locale);
    let url = match provider {
        "codex" => crate::menu::codex_thread_url(id).or_else(|| v.codex_thread.as_deref().filter(|_| current).and_then(crate::menu::codex_thread_url)),
        "claude" if current => v.remote.clone(),
        _ => None,
    }?;
    Some((s.f("main.open_in", &[&s.t(&format!("main.app.{provider}"))]), Command::OpenRemote(url)))
}

/// The page of a chat: its history from its file (chats::history), the last `chat_pages` pages of
/// `main_window.history_page` lines, a line above them for the older part, and each line a message by its parts.
fn page(v: &MenuView, c: &crate::chats::Listed) -> (Vec<Entry>, Option<Command>) {
    let s = crate::locale::strings(&v.locale);
    let said = crate::chats::history(c.provider, &c.file, v.main.tool_line);
    let cut = v.chat_cuts.get(&c.key());
    let visible = &said[cut.map_or(0, |cut| cut.history.min(said.len()))..];
    let (hidden, tail) = crate::chats::tail(visible, v.chat_pages, v.main.history_page);
    let mut rows = Vec::new();
    let older = (hidden > 0).then(|| Command::ChatOlder(c.key()));
    if let Some(more) = &older {
        rows.push(Entry::Item { label: s.f("main.older", &[&hidden.to_string()]), checked: None, enabled: true, command: Some(more.clone()), action: None });
    }
    let workspace = (!v.workspace.is_empty()).then(|| Path::new(&v.workspace));
    rows.extend(said_rows(tail, workspace, &v.locale, v.main.tool_line, v.main.chip_rows));
    // what the file holds of the running turn already: all after the person's last message
    let turn_start = said.iter().rposition(|s| matches!(s, Said::Person(_))).map_or(0, |i| i + 1);
    let running = if cut.is_none() || visible.iter().any(|line| matches!(line, Said::Person(_))) {
        live::rows(&c.key(), workspace, &v.locale, v.main.tool_line, &said[turn_start..])
    } else {
        Vec::new()
    };
    let running_shown = !running.is_empty();
    rows.extend(running);
    if said.is_empty() && !running_shown && cut.is_none() {
        rows.push(Entry::Text { label: s.t("main.no_history"), icon: None });
    }
    (rows, older)
}

/// The model of a chat as the menu labels it, else for Claude the family of its id («claude-opus-5-5»: Opus), else
/// its id.
fn model_label(v: &MenuView, provider: &str, model: &str) -> String {
    let choices = match provider { "codex" => &v.choices.codex_models, "claude" => &v.choices.models, _ => return model.to_string() };
    if let Some(c) = choices.iter().find(|c| c.id == model) {
        return c.label.clone();
    }
    match model.strip_prefix("claude-").and_then(|rest| rest.split('-').next()) {
        Some(family) if provider == "claude" => family.chars().take(1).flat_map(char::to_uppercase).chain(family.chars().skip(1)).collect(),
        _ => model.to_string(),
    }
}

/// The arguments of a tool of the list in the order a marker takes them, each with whether it is required.
fn tool_args(tool: &serde_json::Value) -> Vec<(String, bool)> {
    let required = tool["function"]["parameters"]["required"].as_array().cloned().unwrap_or_default();
    tool["order"].as_array().into_iter().flatten().filter_map(|a| a.as_str()).map(|a| (a.to_string(), required.iter().any(|r| r == a))).collect()
}

/// A marker as coloured pieces: the brackets, the name, `: `, each argument with `sep` before it, an optional one in
/// square brackets (`[[read: path [| start] [| count]]]`, `[[set: key [= value]]]`).
pub fn syntax(name: &str, args: &[(String, bool)], sep: &str) -> Vec<(Token, String)> {
    let mut out = vec![(Token::Bracket, "[[".to_string()), (Token::Name, name.to_string())];
    for (i, (arg, required)) in args.iter().enumerate() {
        if i == 0 {
            out.push((Token::Sep, ": ".into()));
        }
        match (i, required) {
            (0, true) => {}
            (0, false) => out.push((Token::Bracket, "[".into())),
            (_, true) => out.push((Token::Sep, sep.into())),
            (_, false) => {
                out.push((Token::Bracket, " [".into()));
                out.push((Token::Sep, sep.trim_start().into()));
            }
        }
        out.push((Token::Arg, arg.clone()));
        if !required {
            out.push((Token::Bracket, "]".into()));
        }
    }
    out.push((Token::Bracket, "]]".into()));
    out
}

/// The commands, read only, as two groups of cards: «Инструменты Daimo» (each tool of the one tool list, then each
/// command of the grammar) and «Свои инструменты ассистента» (those of Claude Code and of Codex). A card has the human
/// name of its command, what it does, its marker in coloured parts, an example, and its arguments in plain words, all
/// from the schema and the locale.
/// A command of Daimo as its card: its human name, what it does, its marker in coloured parts, an example and its
/// arguments in plain words, from the schema and the locale.
fn card_of(name: &str, args: Vec<(String, bool)>, sep: &str, locale: &str) -> CommandCard {
    let s = crate::locale::strings(locale);
    // the components of the settings, which the words of `set` name
    let components = crate::settings::COMPONENTS.iter().map(|(id, ..)| *id).collect::<Vec<_>>().join(", ");
    CommandCard {
        name: s.t(&format!("command.{name}.title")),
        about: s.f(&format!("command.{name}"), &[&components]),
        syntax: syntax(name, &args, sep),
        example: s.f("main.example", &[&s.t(&format!("command.{name}.example"))]),
        args: args.iter().map(|(a, _)| (a.clone(), s.f(&format!("command.{name}.arg.{a}"), &[&components]))).collect(),
        group: group_of(name),
    }
}

/// The grammar a card of an action unfolds: the card of Daimo's command by its name, else the card of the
/// assistant's own tool, else none.
fn grammar_of(name: &str, locale: &str) -> Vec<CommandCard> {
    if let Some(card) = command_card(name, locale) {
        return vec![card];
    }
    let s = crate::locale::strings(locale);
    s.get(&format!("own.{name}.title"))
        .map(|title| CommandCard { name: title, about: s.get(&format!("own.{name}")).unwrap_or_default(), syntax: vec![(Token::Name, name.to_string())], example: String::new(), args: Vec::new(), group: Group::Own })
        .into_iter()
        .collect()
}

/// The card of a command of Daimo by its name (a tool of the list or a command of the grammar), as the tab «Команды»
/// shows it; None for a name Daimo does not have.
pub fn command_card(name: &str, locale: &str) -> Option<CommandCard> {
    if let Some(tool) = crate::api_tools::definitions().iter().find(|d| d["function"]["name"] == name) {
        return Some(card_of(name, tool_args(tool), " | ", locale));
    }
    speech::GRAMMAR.iter().find(|g| g.name == name).map(|g| card_of(g.name, g.args.iter().map(|(a, r)| (a.to_string(), *r)).collect(), g.sep, locale))
}

pub fn commands(locale: &str) -> Vec<Section> {
    let s = crate::locale::strings(locale);
    let card = |name: &str, args: Vec<(String, bool)>, sep: &str| Entry::Command(card_of(name, args, sep, locale));
    let mut daimo: Vec<Entry> = crate::api_tools::definitions()
        .iter()
        .map(|tool| card(tool["function"]["name"].as_str().unwrap_or_default(), tool_args(tool), " | "))
        .collect();
    daimo.extend(speech::GRAMMAR.iter().map(|g| card(g.name, g.args.iter().map(|(a, r)| (a.to_string(), *r)).collect(), g.sep)));
    let own = OWN_TOOLS
        .iter()
        .map(|(provider, tools)| Entry::Sub {
            label: s.t(&format!("main.provider.{provider}")),
            items: tools
                .iter()
                .map(|t| {
                    Entry::Command(CommandCard {
                        name: s.t(&format!("own.{t}.title")),
                        about: s.t(&format!("own.{t}")),
                        syntax: vec![(Token::Name, t.to_string())],
                        example: String::new(),
                        args: Vec::new(),
                        group: Group::Own,
                    })
                })
                .collect(),
            icon: None,
        })
        .collect();
    vec![section("daimo", Icon::Path, s.t("main.commands.daimo"), daimo), section("own", Icon::Wrench, s.t("main.commands.own"), own)]
}

/// The names of the commands of a mode: the markers of its grammar, the person's own (memory/grammar/MODE.md) or
/// the standard one; None when the mode has no grammar.
fn mode_commands(memory: &Path, standard: &Path, mode: &str) -> Option<Vec<String>> {
    let file = format!("{mode}.md");
    let text = std::fs::read_to_string(memory.join(crate::memory::GRAMMAR).join(&file)).or_else(|_| std::fs::read_to_string(standard.join(&file))).ok()?;
    let mut filter = speech::MarkerFilter::new();
    let mut pieces = filter.feed(&text);
    pieces.extend(filter.flush());
    Some(pieces.into_iter().filter_map(|p| match p { speech::Piece::Marker(m) => Some(named(&m).0), _ => None }).collect())
}

/// The commands in the tab of the tools: Daimo's and the assistant's own, each group folded under its name. A
/// command of Daimo the mode does not have (`on`, the names of its grammar) is grey, below those it has.
fn commands_section(locale: &str, on: Option<&[String]>) -> Section {
    let s = crate::locale::strings(locale);
    // each tool folded under its name, its card with the grammar shown when it is opened
    fn folded(rows: Vec<Entry>) -> Vec<Entry> {
        rows.into_iter()
            .map(|e| match e {
                Entry::Command(c) => Entry::Sub { label: c.name.clone(), items: vec![Entry::Command(c)], icon: None },
                Entry::Sub { label, items, icon } => Entry::Sub { label, items: folded(items), icon },
                e => e,
            })
            .collect()
    }
    let mut groups = commands(locale);
    if let (Some(on), Some(daimo)) = (on, groups.first_mut()) {
        let names: Vec<String> = crate::api_tools::definitions().iter().filter_map(|d| d["function"]["name"].as_str().map(str::to_string)).chain(speech::GRAMMAR.iter().map(|g| g.name.to_string())).collect();
        let (mut has, mut off) = (Vec::new(), Vec::new());
        for (row, name) in std::mem::take(&mut daimo.rows).into_iter().zip(names) {
            match row {
                Entry::Command(mut c) if !on.contains(&name) => {
                    c.group = Group::Own;
                    off.push(Entry::Command(c));
                }
                row => has.push(row),
            }
        }
        has.extend(off);
        daimo.rows = has;
    }
    let rows = groups.into_iter().map(|g| Entry::Sub { label: g.label, items: folded(g.rows), icon: Some(g.icon) }).collect();
    section("commands", Icon::Path, s.t("main.tab.commands"), rows)
}

/// The memory files (memory.rs, in the state folder): each by its name with its first line, a click opening it,
/// «Откатить» at its right end when the model wrote it (one step back); the grammar of a mode that differs from the
/// standard with the lines it took away and added.
pub fn memory(dir: &Path, standard: &Path, locale: &str) -> Vec<Entry> {
    use std::io::Read;
    let s = crate::locale::strings(locale);
    let listed = |d: &Path| -> Vec<std::path::PathBuf> {
        std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path())
            .filter(|p| p.is_file() && p.extension().is_some_and(|x| x == "md" || x == "txt")).collect()
    };
    let mut files = listed(dir);
    files.sort();
    let mut grammars = listed(&dir.join(crate::memory::GRAMMAR));
    grammars.sort();
    let rows: Vec<Entry> = files
        .iter()
        .map(|p| {
            // the first line is enough to know a file: only the start of it is read
            let mut head = String::new();
            let _ = std::fs::File::open(p).map(|f| f.take(4096).read_to_string(&mut head));
            let first = head.lines().map(|l| l.trim().trim_start_matches('#').trim()).find(|l| !l.is_empty()).unwrap_or_default();
            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let undo = crate::memory::has_undo(dir, p).then(|| (s.t("main.memory_undo"), Command::MemoryUndo(p.clone())));
            let file_row = |action| Entry::Setting { key: "memory".into(), about: first.chars().take(120).collect(), control: None,
                row: Box::new(Entry::Item { label: name.clone(), checked: None, enabled: true, command: Some(Command::ToolFile(p.clone(), None)), action }), buttons: Vec::new() };
            // each fact a card with «Забыть»; the last write, while it can still be undone, says who asked for it and
            // when with «Откатить» beside, and a line it removed stays as a card with its undo
            let last = undo.clone().and_then(|undo| crate::memory::last_change(dir, &name).map(|c| (c, undo)));
            let mut cards: Vec<Entry> = crate::memory::facts(dir, &name).into_iter().map(|(fact, line)| {
                let written = last.as_ref().filter(|(c, _)| c.added > 0 && c.fact.trim().trim_start_matches("- ").trim() == line);
                let row = Entry::Item { label: line, checked: None, enabled: true, command: None, action: Some((s.t("memory.forget"), Command::MemoryForget(fact))) };
                let about = written.map(|(c, _)| stamp(c, locale)).unwrap_or_default();
                let buttons = written.map(|(_, undo)| vec![undo.clone()]).unwrap_or_default();
                let key = if written.is_some() { "memory.fact.fresh" } else { "memory.fact" };
                Entry::Setting { key: key.into(), about, control: None, row: Box::new(row), buttons }
            }).collect();
            cards.extend(last.filter(|(c, _)| c.added == 0).map(|(c, undo)| change_card(&c, undo, locale)));
            // one undo for one write: on the card of its line, else on the file
            let carried = cards.iter().any(|c| matches!(c, Entry::Setting { buttons, row, .. }
                if buttons.iter().chain(match row.as_ref() { Entry::Item { action, .. } => action.as_ref(), _ => None }).any(|(_, c)| matches!(c, Command::MemoryUndo(_)))));
            let file = file_row(if carried { None } else { undo.clone() });
            std::iter::once(file).chain(cards)
        })
        .flatten()
        .collect();
    let mut rows = rows;
    for p in &grammars {
        let mode = p.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let own = std::fs::read_to_string(p).unwrap_or_default();
        let diff = crate::memory::diff(&std::fs::read_to_string(standard.join(format!("{mode}.md"))).unwrap_or_default(), &own);
        if diff.is_empty() {
            continue;
        }
        let undo = crate::memory::has_undo(dir, p).then(|| (s.t("main.memory_undo"), Command::MemoryUndo(p.clone())));
        let row = Entry::Item { label: format!("{}/{mode}.md", crate::memory::GRAMMAR), checked: None, enabled: true, command: Some(Command::ToolFile(p.clone(), None)), action: undo };
        rows.push(Entry::Setting { key: "memory".into(), about: s.f("main.memory_grammar", &[&mode]), control: None, row: Box::new(row), buttons: Vec::new() });
        rows.push(Entry::Text { label: diff.join("\n"), icon: None });
    }
    if rows.is_empty() {
        return vec![Entry::Text { label: crate::locale::strings(locale).t("main.memory_none"), icon: None }];
    }
    rows
}

/// The tab «Память»: the switch of Daimo's memory first; on, Daimo's memory files; off, the way to the model's own
/// memory, which Daimo neither shows nor undoes.
fn memory_tab(v: &MenuView) -> Vec<Entry> {
    let s = crate::locale::strings(&v.locale);
    let row = Entry::Item { label: s.t("memory.daimo"), checked: Some(v.memory_daimo), enabled: true, command: Some(Command::MemoryDaimo), action: None };
    let switch = Entry::Setting { key: "memory.daimo".into(), about: s.t("about.memory_daimo"), control: Some(trayui::model::Control::Switch), row: Box::new(row), buttons: Vec::new() };
    if v.memory_daimo {
        return std::iter::once(switch).chain(memory(&v.memory, &v.memory_standard, &v.locale)).collect();
    }
    let own = match &v.model_memory {
        Some(p) => Entry::Item { label: s.t("memory.own"), checked: None, enabled: true, command: Some(Command::ToolFile(p.clone(), None)), action: None },
        None => Entry::Text { label: s.t("memory.own_none"), icon: None },
    };
    vec![switch, own]
}

/// Who asked for a write of memory and when, «По вашей просьбе · 30.11 14:05», and «удалено» for a removal.
fn stamp(c: &crate::memory::Change, locale: &str) -> String {
    let s = crate::locale::strings(locale);
    let source = match c.stamp.source {
        crate::memory::Source::Requested => "requested",
        crate::memory::Source::SecondCorrection => "corrected",
        crate::memory::Source::Unknown => "unknown",
    };
    let when = chrono::DateTime::<chrono::Local>::from(c.stamp.time).format("%d.%m %H:%M");
    let removed = if c.added == 0 { format!(" · {}", s.t("memory.source.removed")) } else { String::new() };
    format!("{} · {when}{removed}", s.t(&format!("memory.source.{source}")))
}

/// The card of a line the last write removed: the line, who asked and when, the undo at its end.
fn change_card(c: &crate::memory::Change, undo: (String, Command), locale: &str) -> Entry {
    let row = Entry::Item { label: c.fact.clone(), checked: None, enabled: true, command: None, action: Some(undo) };
    Entry::Setting { key: "memory.change.fresh".into(), about: stamp(c, locale), control: None, row: Box::new(row), buttons: Vec::new() }
}

/// The tools: the switch of «Инструменты Daimo» for Claude and for Codex, then each tool of the one list.
pub fn tools(v: &MenuView) -> Vec<Entry> {
    let s = crate::locale::strings(&v.locale);
    let switch = |brain: &'static str, label: &str, on: bool| {
        let row = Entry::Item { label: format!("{label} · {}", s.t("menu.daimo_tools")), checked: Some(on), enabled: true, command: Some(Command::DaimoTools(brain)), action: None };
        Entry::Setting { key: "daimo_tools".into(), about: s.t("about.daimo_tools"), control: Some(trayui::model::Control::Switch), row: Box::new(row), buttons: Vec::new() }
    };
    let mut rows = vec![switch("claude", "Claude", v.claude_tools), switch("codex", "Codex", v.codex_tools)];
    // each tool of Daimo on its own for the assistant that answers, always there and lit while on; the memory too
    let on_for = match v.brain.as_str() { "claude" => v.claude_tools, "codex" => v.codex_tools, _ => false };
    if matches!(v.brain.as_str(), "claude" | "codex") {
        for tool in tool_names() {
            // click brings a model of its own onto the card (the eye): off, auto or on, as a connector
            if tool == "click" {
                let items = crate::config::PackMode::ALL.iter().map(|m| {
                    let now = *m == v.click_mode;
                    Entry::Item { label: s.t(&format!("pack.mode.{}", m.id())), checked: Some(now), enabled: true,
                        command: (!now).then(|| Command::ClickMode(v.brain.clone(), m.id())), action: None }
                }).collect();
                rows.push(Entry::Setting {
                    key: "daimo_tool.click".into(), about: s.t(&format!("click.about.{}", v.click_mode.id())),
                    control: Some(trayui::model::Control::Segments),
                    row: Box::new(Entry::Sub { label: tool.clone(), items, icon: None }),
                    buttons: Vec::new(),
                });
                continue;
            }
            let lit = if tool == "remember" { v.memory_daimo } else { on_for && !v.tools_off.iter().any(|o| o == &tool) };
            let row = Entry::Item { label: tool.clone(), checked: Some(lit), enabled: true, command: Some(Command::DaimoTool(v.brain.clone(), tool.clone())), action: None };
            rows.push(Entry::Setting { key: format!("daimo_tool.{tool}"), about: s.t("about.daimo_tool"), control: Some(trayui::model::Control::Switch), row: Box::new(row), buttons: Vec::new() });
        }
    }
    // the connectors: on, off, or auto (connected for a request that needs one and let go after it)
    for (key, label, mode) in &v.packs {
        let items = crate::config::PackMode::ALL.iter().map(|m| {
            let now = m == mode;
            Entry::Item { label: s.t(&format!("pack.mode.{}", m.id())), checked: Some(now), enabled: true,
                command: (!now).then(|| Command::PackMode(key.clone(), m.id())), action: None }
        }).collect();
        rows.push(Entry::Setting {
            key: format!("pack.{key}"), about: s.t(&format!("pack.about.{}", mode.id())),
            control: Some(trayui::model::Control::Segments),
            row: Box::new(Entry::Sub { label: label.clone(), items, icon: Some(icon_of(&format!("mcp__{key}__x"))) }),
            buttons: Vec::new(),
        });
    }
    rows.extend(browser_rows(v));
    rows.extend(chat_tool_rows(v));
    // Daimo's tools are not repeated here: they are in «Команды», each unfolding its card
    rows
}

/// Remote Control (Claude only), what the model may do without asking, and the model that draws.
fn chat_tool_rows(v: &MenuView) -> Vec<Entry> {
    let s = crate::locale::strings(&v.locale);
    let mut rows = Vec::new();
    if v.brain == "claude" {
        let row = Entry::Item { label: s.t("tools.remote_control"), checked: Some(v.remote_control), enabled: true,
            command: Some(Command::EditSetting("remote_control", (!v.remote_control).to_string())), action: None };
        rows.push(Entry::Setting { key: "remote_control".into(), about: s.t("tools.about.remote_control"), control: Some(trayui::model::Control::Switch), row: Box::new(row), buttons: Vec::new() });
    }
    let pick = |key: &'static str, now: &str, options: Vec<(String, String)>| {
        let items: Vec<Entry> = options.into_iter().map(|(id, label)| {
            let on = id == now;
            Entry::Item { label, checked: Some(on), enabled: true, command: (!on).then(|| Command::EditSetting(key, id.clone())), action: None }
        }).collect();
        let chosen = items.iter().find_map(|e| match e { Entry::Item { label, checked: Some(true), .. } => Some(label.clone()), _ => None }).unwrap_or_default();
        Entry::Setting { key: key.into(), about: s.t(&format!("tools.about.{key}")), control: Some(trayui::model::Control::Dropdown),
            row: Box::new(Entry::Sub { label: s.f(&format!("tools.{key}"), &[&chosen]), items, icon: None }), buttons: Vec::new() }
    };
    let modes = ["default", "acceptEdits", "bypassPermissions"].iter().map(|m| (m.to_string(), s.t(&format!("tools.permission.{m}")))).collect();
    rows.push(pick("permission_mode", &v.permission_mode, modes));
    let models = match v.brain.as_str() { "codex" => &v.choices.codex_models, _ => &v.choices.models };
    let draw = std::iter::once((String::new(), s.t("tools.draw_as_chat"))).chain(models.iter().map(|c| (c.id.clone(), c.label.clone()))).collect();
    rows.push(pick("draw_model", &v.draw_model, draw));
    rows
}

/// The browser of the voice assistant with its profile, then each plugin of Daimo with «Установить» and «Удалить».
fn browser_rows(v: &MenuView) -> Vec<Entry> {
    let s = crate::locale::strings(&v.locale);
    let name = |b: &str, p: &str, profiles: &[(String, String)]| {
        let profile = profiles.iter().find(|(dir, _)| dir == p).map(|(_, n)| n.as_str());
        match profile { Some(n) => format!("{} — {n}", crate::browser::label(b)), None => crate::browser::label(b).to_string() }
    };
    let mut items = vec![Entry::Item { label: s.t("tools.browser_default"), checked: Some(v.browser.is_empty()), enabled: true,
        command: (!v.browser.is_empty()).then(|| Command::ChooseBrowser(String::new(), String::new())), action: None }];
    for (b, profiles) in &v.browsers {
        let each: Vec<(String, String)> = if profiles.is_empty() { vec![(String::new(), String::new())] } else { profiles.clone() };
        for (dir, _) in each {
            let now = *b == v.browser && dir == v.browser_profile;
            items.push(Entry::Item { label: name(b, &dir, profiles), checked: Some(now), enabled: true,
                command: (!now).then(|| Command::ChooseBrowser(b.clone(), dir.clone())), action: None });
        }
    }
    let chosen = if v.browser.is_empty() { s.t("tools.browser_default") } else {
        let profiles = v.browsers.iter().find(|(b, _)| *b == v.browser).map(|(_, p)| p.clone()).unwrap_or_default();
        name(&v.browser, &v.browser_profile, &profiles)
    };
    let mut rows = vec![Entry::Setting { key: "browser".into(), about: s.t("tools.about.browser"), control: Some(trayui::model::Control::Dropdown),
        row: Box::new(Entry::Sub { label: s.f("tools.browser", &[&chosen]), items, icon: None }), buttons: Vec::new() }];
    for plugin in ["browser", "cursor", "obsidian"] {
        let row = Entry::Item { label: s.t(&format!("tools.plugin.{plugin}")), checked: None, enabled: true, command: None, action: None };
        rows.push(Entry::Setting { key: format!("plugin.{plugin}"), about: s.t(&format!("tools.about.plugin.{plugin}")), control: None, row: Box::new(row),
            buttons: vec![if v.plugins_installed.iter().any(|p| p == plugin) { (s.t("tools.remove"), Command::EditSetting("plugin_remove", plugin.into())) }
                else { (s.t("tools.install"), Command::EditSetting("plugin", plugin.into())) }] });
    }
    rows
}

#[cfg(test)]
mod tests {
    /// The browser with its profile is a tool like the others, and each plugin installs and removes there (2026-12-01).
    #[test]
    fn the_tools_hold_the_browser_with_its_profiles_and_each_plugin() {
        use super::*;
        let v = MenuView { locale: "ru".into(), browser: "chrome".into(), browser_profile: "Profile 1".into(),
            browsers: vec![("chrome".into(), vec![("Profile 1".into(), "Работа".into()), ("Default".into(), "Личный".into())])],
            ..Default::default() };
        let rows = tools(&v);
        let inner = |e: &Entry| match e { Entry::Setting { row, .. } => (**row).clone(), other => other.clone() };
        let browser = rows.iter().map(inner).find_map(|e| match e { Entry::Sub { label, items, .. } if label.contains("Работа") => Some(items), _ => None })
            .expect("the browser row names the profile chosen");
        assert!(browser.iter().any(|i| matches!(i, Entry::Item { label, checked: Some(false), command: Some(Command::ChooseBrowser(b, p)), .. }
            if label == "Google Chrome — Личный" && b == "chrome" && p == "Default")));
        let buttons = |key: &str| rows.iter().find_map(|e| match e { Entry::Setting { key: k, buttons, .. } if k == key => Some(buttons.clone()), _ => None })
            .unwrap_or_else(|| panic!("{key}"));
        for plugin in ["browser", "cursor", "obsidian"] {
            let b = buttons(&format!("plugin.{plugin}"));
            assert!(b.iter().any(|(_, c)| matches!(c, Command::EditSetting("plugin", p) if p == plugin)), "{plugin} installs: {b:?}");
        }
    }

    /// A plugin not there offers «Установить» alone; one installed offers «Удалить» alone (2026-12-03: the tester
    /// should see which is which, as with every other tool).
    #[test]
    fn a_plugin_offers_install_until_it_is_installed_then_remove() {
        use super::*;
        let v = MenuView { locale: "ru".into(), plugins_installed: vec!["cursor".into()], ..Default::default() };
        let rows = tools(&v);
        let commands = |key: &str| rows.iter().find_map(|e| match e { Entry::Setting { key: k, buttons, .. } if k == key => Some(buttons.iter().map(|(_, c)| c.clone()).collect::<Vec<_>>()), _ => None })
            .unwrap_or_else(|| panic!("{key}"));
        assert!(matches!(commands("plugin.cursor").as_slice(), [Command::EditSetting("plugin_remove", p)] if p == "cursor"));
        for plugin in ["browser", "obsidian"] {
            assert!(matches!(commands(&format!("plugin.{plugin}")).as_slice(), [Command::EditSetting("plugin", p)] if p == plugin), "{plugin}");
        }
    }

    /// Remote Control is a tool of Claude only; what the model may do without asking and the model that draws are tools
    /// of the chat too, the drawing one following the chat's model unless chosen (2026-12-01).
    #[test]
    fn remote_control_is_claudes_and_permissions_and_drawing_are_tools() {
        use super::*;
        let key_of = |rows: &[Entry], key: &str| rows.iter().find_map(|e| match e { Entry::Setting { key: k, row, .. } if k == key => Some((**row).clone()), _ => None });
        let claude = MenuView { locale: "ru".into(), brain: "claude".into(), remote_control: true, permission_mode: "bypassPermissions".into(), ..Default::default() };
        let rows = tools(&claude);
        assert!(matches!(key_of(&rows, "remote_control"), Some(Entry::Item { checked: Some(true), command: Some(Command::EditSetting("remote_control", ref v)), .. }) if v == "false"));
        assert!(key_of(&tools(&MenuView { brain: "codex".into(), ..claude.clone() }), "remote_control").is_none(), "no Remote Control for Codex");
        let Some(Entry::Sub { items, .. }) = key_of(&rows, "permission_mode") else { panic!("permissions") };
        assert_eq!(items.len(), 3);
        assert!(matches!(&items[2], Entry::Item { checked: Some(true), .. }), "everything without asking, as now");
        let Some(Entry::Sub { items, .. }) = key_of(&rows, "draw_model") else { panic!("the drawing model") };
        assert!(matches!(&items[0], Entry::Item { checked: Some(true), .. }), "as the chat answers, by default");
    }

    /// Claude's and Codex's tools have the signs of the same actions of Daimo (docs/action-icons.md).
    #[test]
    fn the_tools_of_claude_and_codex_have_the_signs_of_their_actions() {
        for (name, icon) in [("Read", Icon::Book), ("imageView", Icon::Book), ("WebFetch", Icon::Log), ("NotebookEdit", Icon::Pencil),
                             ("PowerShell", Icon::Terminal), ("commandExecution", Icon::Terminal), ("remember", Icon::Memory),
                             ("mcp__gmail__search_emails", Icon::Gmail)] {
            assert_eq!(super::icon_of(name), icon, "{name}");
        }
    }

    /// Claude names a connector of claude.ai by the server it has there: mcp__claude_ai_Google_Sheets__update_values.
    #[test]
    fn the_connectors_of_claude_ai_are_known_by_their_service() {
        for (name, service, icon) in [("mcp__claude_ai_Gmail__search_threads", "Gmail", Icon::Gmail),
                                      ("mcp__claude_ai_Google_Sheets__update_values", "Sheets", Icon::Sheets),
                                      ("mcp__claude_ai_Google_Drive__create_file", "Drive", Icon::Drive),
                                      ("mcp__claude_ai_Google_Calendar__list_events", "Calendar", Icon::Calendar)] {
            let (s, _, i) = super::connector_action(name).unwrap_or_else(|| panic!("{name}"));
            assert_eq!((s, i), (service, icon), "{name}");
        }
    }

    #[test]
    fn codex_apps_qualifiers_resolve_through_the_same_service_mapping() {
        for (service, action, label, icon) in [
            ("gmail", "search_emails", "Gmail", Icon::Gmail),
            ("drive", "create_file", "Drive", Icon::Drive),
            ("calendar", "list_events", "Calendar", Icon::Calendar),
        ] {
            for separator in [".", "__"] {
                let name = format!("mcp__codex_apps__{service}{separator}{action}");
                assert_eq!(super::connector_action(&name), Some((label, action, icon)), "{name}");
            }
        }
    }

    /// A running turn shows what the provider's file has not got yet: Claude writes its file as it goes, so a reply and
    /// a card already there are not shown twice (the person saw each message twice, then one vanish). A tool search
    /// is no action of the model: no card for it, live or from the file.
    #[test]
    fn a_running_turn_shows_only_what_the_file_has_not_got_yet() {
        let key = "test-live-dedupe";
        super::live::begin(key.into());
        super::live::text(key, "Проверяю,");
        super::live::tool(key, "ToolSearch");
        super::live::tool(key, "mcp__claude_ai_Gmail__search_threads");
        let none: Vec<Said> = Vec::new();
        assert_eq!(super::live::rows(key, None, "ru", 80, &none).len(), 2, "the reply and the Gmail card; no ToolSearch");
        let written = vec![Said::Model("Проверяю,".into()), Said::Tool { name: "ToolSearch".into(), output: String::new() }];
        let rows = super::live::rows(key, None, "ru", 80, &written);
        assert_eq!(rows.len(), 1, "the reply is in the file already: only the Gmail card is live");
        super::live::end(key);
        let said = vec![Said::Model("Проверяю,".into()), Said::Tool { name: "ToolSearch".into(), output: "x".into() }];
        assert_eq!(said_rows(&said, None, "ru", 80, 3).len(), 1, "the file shows no ToolSearch either");
    }

    #[test]
    fn streaming_edit_is_a_card_before_the_model_finishes_writing_it() {
        let key = "streaming-edit";
        live::begin(key.into());
        live::text(key, "Исправляю. [");
        live::text(key, "[edit");
        let rows = live::rows(key, None, "ru", 80, &[]);
        assert!(matches!(cards(&rows[0]).as_slice(), [card] if card.pending), "the card pulses as soon as the command name arrives");
        live::text(key, ": src/a.rs | old | private replacement");
        let rows = live::rows(key, None, "ru", 80, &[]);
        assert_eq!(cards(&rows[0]).len(), 1);
        assert!(!format!("{rows:?}").contains("private replacement"));
        live::end(key);
    }

    #[test]
    fn streaming_commands_finish_as_the_same_cards_as_history() {
        let key = "streaming-finish";
        live::begin(key.into());
        let text = "Проверю. [[run: cargo test]] [[read: src/a.rs]] Готово.";
        let split = text.find("]]").unwrap() + 1;
        live::text(key, &text[..split]);
        live::text(key, &text[split..]);
        assert_eq!(live::rows(key, None, "ru", 80, &[]), vec![reply(text, None, "ru", 80)]);
        assert!(live::rows(key, None, "ru", 80, &[Said::Model(text.into())]).is_empty());
        live::end(key);
    }

    #[test]
    fn streaming_command_payload_stays_hidden_at_a_tool_boundary() {
        let key = "streaming-tool-boundary";
        live::begin(key.into());
        live::text(key, "Before [[edit: private replacement");
        live::tool(key, "ToolSearch");
        live::text(key, "After");
        let rows = live::rows(key, None, "en", 80, &[]);
        assert!(!format!("{rows:?}").contains("private replacement"));
        assert!(format!("{rows:?}").contains("After"));
        live::end(key);
    }

    use super::*;
    use serde_json::json;

    fn event(kind: &str, text: &str, fields: serde_json::Value) -> journal::Entry {
        journal::Entry { t: 0.0, kind: kind.into(), text: text.into(), fields }
    }

    fn view() -> MenuView {
        MenuView { locale: "ru".into(), brain: "claude".into(), model: "claude-sonnet-5-5".into(), workspace: "C:/vault".into(), ..Default::default() }
    }

    /// With «Инструменты Daimo» on for the assistant that answers, each tool of Daimo has its own switch, lit while it
    /// is on; the memory has its own switch in «Память». Off for the assistant: no rows of single tools.
    #[test]
    fn each_tool_of_daimo_has_its_own_switch_for_the_assistant_that_answers() {
        let lit = |rows: &[Entry], name: &str| rows.iter().find_map(|e| match e {
            Entry::Setting { key, row, .. } if key == &format!("daimo_tool.{name}") => match row.as_ref() {
                Entry::Item { checked, command: Some(Command::DaimoTool(brain, tool)), .. } if brain == "claude" && tool == name => *checked,
                _ => None,
            },
            _ => None,
        });
        let on = MenuView { claude_tools: true, tools_off: vec!["run".into()], memory_daimo: true, ..view() };
        let rows = super::tools(&on);
        assert_eq!(lit(&rows, "edit"), Some(true));
        assert_eq!(lit(&rows, "run"), Some(false));
        assert_eq!(lit(&rows, "remember"), Some(true), "the memory is one of Daimo's tools here too");
        // the demo (2026-12-03): with the switch of the assistant off nothing could be turned on; now every tool is
        // there, unlit, and a click turns that one on
        let off = super::tools(&MenuView { claude_tools: false, memory_daimo: false, ..on });
        assert_eq!(lit(&off, "edit"), Some(false));
        assert_eq!(lit(&off, "remember"), Some(false));
    }

    /// The tool `click` is a choice of three, as a connector is: off (the model has no click and the eye never
    /// loads), auto (the eye loads when the model looks at the screen), on (it stays in memory from F9).
    #[test]
    fn the_click_of_daimo_is_a_choice_of_off_auto_and_on() {
        let choice = |v: &MenuView| super::tools(v).into_iter().find_map(|e| match e {
            Entry::Setting { key, control: Some(trayui::model::Control::Segments), row, .. } if key == "daimo_tool.click" => match *row {
                Entry::Sub { items, .. } => Some(items.into_iter().map(|i| match i {
                    Entry::Item { checked, command, .. } => (checked, command),
                    _ => (None, None),
                }).collect::<Vec<_>>()),
                _ => None,
            },
            _ => None,
        }).expect("the row of click is a choice");
        let auto = MenuView { claude_tools: true, click_mode: crate::config::PackMode::Auto, ..view() };
        assert_eq!(choice(&auto), vec![
            (Some(false), Some(Command::ClickMode("claude".into(), "on"))),
            (Some(false), Some(Command::ClickMode("claude".into(), "off"))),
            (Some(true), None),
        ]);
        let off = MenuView { click_mode: crate::config::PackMode::Off, ..auto };
        assert_eq!(choice(&off)[1], (Some(true), None));
    }

    fn cards(e: &Entry) -> Vec<&Card<Command>> {
        match e {
            Entry::Message { pieces, .. } => pieces.iter().filter_map(|p| match p { Piece::Card(c) => Some(c), _ => None }).collect(),
            _ => Vec::new(),
        }
    }

    /// The person's message is its words as the bubble, and every part Daimo put before them a muted chip that folds
    /// its whole text, named so a person understands it: «Напоминание», «Распознавание», «Ошибка команды», «Экран ·
    /// note.md:12», «Окна · Obsidian».
    #[test]
    fn the_persons_words_are_the_bubble_and_every_part_of_daimo_is_a_chip() {
        let message = "[Reminder, not from the user: short. A [Command error ...] means fix it, and never mention the [screen] line.]\n[Recognised on the processor: English terms may come in Cyrillic.]\n[screen: file C:/vault/note.md, cursor line 12]\n[windows: *note - Vault - Obsidian 1.15.0 @ 0,0 9x9]\n[Command error: Goto(\"x\"): unknown project.] Это уже скачал?";
        let Entry::Message { person: true, chips, pieces } = person(&crate::compose::parts(message), "ru", 6) else { panic!() };
        assert_eq!(pieces, [Piece::Text("Это уже скачал?".into())]);
        assert_eq!(chips.iter().map(|c| c.label.as_str()).collect::<Vec<_>>(), ["Напоминание", "Распознавание", "Ошибка команды", "Экран · note.md:12", "Окна · Obsidian"]);
        assert!(chips[0].full.as_deref().is_some_and(|f| f.starts_with("Reminder") && f.ends_with("line.") && !f.contains(['[', ']'])), "the whole text, no brackets");
        assert_eq!(chips[0].lines.iter().map(|(r, _)| r.as_str()).collect::<Vec<_>>(), ["short.", "A Command error ... means fix it, and never mention the screen line."], "the rules as a list");
        assert_eq!(chips[4].lines, [("*note - Vault - Obsidian 1.15.0".trim_start_matches('*').to_string(), "0,0 9x9".to_string())], "one window a line, where it stands in grey");
        let Entry::Message { chips, .. } = person(&crate::compose::parts(message), "en", 6) else { panic!() };
        assert_eq!(chips.iter().map(|c| c.label.as_str()).collect::<Vec<_>>(), ["Reminder", "Recognition", "Command error", "Screen · note.md:12", "Windows · Obsidian"]);
        let earlier = crate::compose::parts("[Earlier Daimo conversation, for context only]\nuser: a\n\n[Current request]\n[Interrupted: between two of your sentences.]\nа теперь?");
        let Entry::Message { chips, .. } = person(&earlier, "ru", 6) else { panic!() };
        assert_eq!(chips.iter().map(|c| c.label.as_str()).collect::<Vec<_>>(), ["Прошлая беседа", "Правила Daimo"]);
        let Entry::Message { chips, .. } = person(&Parts::from("просто"), "en", 6) else { panic!() };
        assert!(chips.is_empty(), "no context, no chips");
    }

    /// The reasoning of a thinking model is a folded chip «Размышления» on the reply it came before, in the chat of
    /// the journal and in the history of the own model's file; its words are never the reply's.
    #[test]
    fn the_reasoning_of_a_thinking_model_is_a_folded_chip_on_its_reply() {
        let chip = |e: &Entry| match e {
            Entry::Message { person: false, chips, pieces } => (chips.iter().map(|c| (c.label.clone(), c.full.clone())).collect::<Vec<_>>(), pieces.clone()),
            other => panic!("{other:?}"),
        };
        let events = [event("thinking", "weigh it", json!({"text": "weigh it"})), event("reply", "Готово.", json!({"text": "Готово."})), event("reply", "Ещё.", json!({"text": "Ещё."}))];
        let rows = feed(&events, None, "ru", 60, 6);
        assert_eq!(chip(&rows[0]), (vec![("Размышления".to_string(), Some("weigh it".to_string()))], vec![Piece::Text("Готово.".into())]));
        assert!(chip(&rows[1]).0.is_empty(), "once, on the reply it came before");
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("voice-api-a1.json");
        std::fs::write(&file, json!([{"role":"user","content":"привет"},{"role":"assistant","content":"Привет!","reasoning":"the user greets"}]).to_string()).unwrap();
        let rows = said_rows(&crate::chats::history("api", &file, 60), None, "en", 60, 6);
        assert_eq!(chip(&rows[1]), (vec![("Thinking".to_string(), Some("the user greets".to_string()))], vec![Piece::Text("Привет!".into())]));
    }

    /// The reminder of a mode as a person reads it: its rules a list, the first of them and «ещё N», its commands the
    /// cards of the tab «Команды»; the windows one a line. The same parsers that compose them read them back.
    #[test]
    fn the_reminder_and_the_windows_are_clean_lists_with_the_cards_of_the_commands() {
        let reminder = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../voice/prompts/assistant-reminder.txt")).unwrap();
        let windows = "[windows: *note - Vault - Obsidian 1.15.0 @ 0,0 768x830; Daimo @ 10,20 1040x700; Telegram @ 0,0 400x800]";
        let message = format!("{}\n{windows}\nа это?", reminder.trim());
        let Entry::Message { chips, .. } = person(&crate::compose::parts(&message), "ru", 2) else { panic!() };
        let r = &chips[0];
        assert_eq!(r.label, "Напоминание");
        assert!(r.lines.len() > 4 && r.first == 2, "{:?}", r.lines);
        assert_eq!(r.more, format!("ещё {}", r.lines.len() - 2));
        assert!(r.lines.iter().all(|(l, _)| !l.contains(['[', ']'])), "no square brackets");
        let cards: Vec<&str> = r.cards.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(cards, ["Пауза", "Жалоба", "Открыть"], "the commands it shows, as the tab «Команды» names them");
        assert_eq!(r.cards[2], command_card("goto", "ru").unwrap(), "the same card as the tab");
        let w = &chips[1];
        assert_eq!(w.lines, [("note - Vault - Obsidian 1.15.0".to_string(), "0,0 768x830".to_string()), ("Daimo".into(), "10,20 1040x700".into()), ("Telegram".into(), "0,0 400x800".into())]);
        assert_eq!((w.first, w.more.as_str()), (2, "ещё 1"));
        assert!(command_card("nothing", "ru").is_none());
    }

    /// A reply is its words with each marker a card of its group: a move or a setting in the third colour, a tool of
    /// Daimo in the accent; the result Daimo sent back lands on the card of its marker and is no message of the person.
    #[test]
    fn a_reply_turns_each_marker_into_a_card_with_its_result() {
        let said = vec![
            Said::Model("Открываю. [[goto: obsidian | Vault | note.md:12]] Голос [[set: voice = baya]] и тест [[run: cargo test]]".into()),
            Said::Person(crate::compose::parts("[run: cargo test]\n{\"ok\":true,\"exit_code\":0}")),
            Said::Tool { name: "Read".into(), output: "line one".into() },
        ];
        let rows = said_rows(&said, Some(Path::new("C:/vault")), "ru", 60, 6);
        assert_eq!(rows.len(), 2, "the result is on its card: {rows:?}");
        let Entry::Message { person: false, pieces, .. } = &rows[0] else { panic!() };
        assert_eq!(pieces[0], Piece::Text("Открываю.".into()));
        let c = cards(&rows[0]);
        assert_eq!(c.iter().map(|c| (c.label.as_str(), c.group)).collect::<Vec<_>>(), [
            ("Открыть · note.md:12", Group::Place),
            ("Настройка · voice = baya", Group::Place),
            ("Запустить · cargo test", Group::Daimo),
        ]);
        assert_eq!(c[2].result.as_deref(), Some("Команда выполнена · код 0"));
        let own = cards(&rows[1]);
        assert_eq!((own[0].label.as_str(), own[0].group, own[0].result.as_deref()), ("Чтение файла", Group::Own, Some("line one")), "a tool of the assistant is grey");
        let read = reply("[[read: src/a.rs | 40]]", Some(Path::new("C:/vault")), "ru", 60);
        assert_eq!(cards(&read)[0].icon, Icon::Book);
        assert_eq!(cards(&read)[0].icon, Icon::Book);
        assert!(matches!(cards(&read)[0], Card { label, command: Some(Command::ToolFile(p, Some(40))), .. } if label == "Прочитать · a.rs:40" && p == &Path::new("C:/vault").join("src/a.rs")));
    }

    #[test]
    fn navigation_details_show_the_actual_marker_including_its_frame() {
        let marker = "[[goto: browser @ full | https://example.com/mail#inbox]]";
        let row = reply(marker, None, "en", 20);
        assert_eq!(cards(&row)[0].detail.as_deref(), Some(marker));
    }

    #[test]
    fn connector_card_identifies_the_service_and_its_action() {
        let unfolds = tool_card("Grep", "a.md
b.md", "en");
        assert!(matches!(&unfolds, Entry::Message { pieces, .. } if matches!(&pieces[0], Piece::Card(c) if c.detail.as_deref() == Some("a.md
b.md") && c.cards.len() == 1)), "a click unfolds the output and the grammar");
        let entry = tool_card("mcp__codex_apps__gmail__search_mail", "project update", "en");
        let card = cards(&entry)[0];
        assert_eq!(card.icon, Icon::Gmail);
        // the chat's line of a connector as its card above: the sign of the service and what was done, in words
        assert_eq!(card.label, "Searched mail");
        let ru = tool_card("mcp__claude_ai_Google_Sheets__update_values", "", "ru");
        assert_eq!(cards(&ru)[0].label, "Заполнил таблицу");
        assert_eq!(cards(&ru)[0].icon, Icon::Sheets);
        assert_eq!(card.result.as_deref(), Some("project update"));
    }

    /// The chat of a new conversation is the journal: what reached the model by its parts (the heard phrase that went
    /// on is not shown twice), Daimo's reply, and a tool result as a card with the line of the hint and who asked.
    #[test]
    fn the_chat_is_the_journal_with_the_line_of_the_hint_for_each_tool_result() {
        let events = vec![
            event("heard", "поправь a.rs", json!({"text": "поправь a.rs"})),
            event("sent", "поправь a.rs", json!({"text": "поправь a.rs", "message": "[screen: file C:/vault/a.rs, cursor line 2]\nпоправь a.rs"})),
            event("reply", "Готово.", json!({"text": "Готово."})),
            event("tool_result", "edit", json!({"name": "edit", "ok": true, "path": "a.rs", "line": 2, "brain": "codex", "model": "gpt-6.1", "time": "00:41:07"})),
            event("barge", "", json!({})),
        ];
        let rows = feed(&events, Some(Path::new("C:/vault")), "ru", 60, 6);
        assert_eq!(rows.len(), 3, "{rows:?}");
        assert!(matches!(&rows[0], Entry::Message { person: true, chips, .. } if chips[0].label == "Экран · a.rs:2"));
        let c = cards(&rows[2]);
        assert_eq!((c[0].label.as_str(), c[0].result.as_deref()), ("Изменено · a.rs:2", Some("codex · gpt-6.1 · 00:41:07")));
        assert!(matches!(&c[0].command, Some(Command::ToolFile(path, Some(2))) if path == &Path::new("C:/vault").join("a.rs")));
        assert_eq!(crate::ui::tool_line("edit", &events[3].fields, Some(Path::new("C:/vault")), "ru").0, "Изменено · a.rs:2", "the very line of the hint");
    }

    fn listed(provider: &'static str, id: &str, title: &str, model: &str, file: &Path) -> crate::chats::Listed {
        let modified = chrono::NaiveDate::from_ymd_opt(2026, 11, 28).unwrap().and_hms_opt(10, 5, 0).unwrap()
            .and_local_timezone(chrono::Local).unwrap().into();
        crate::chats::Listed { provider, id: id.into(), title: title.into(), model: model.into(), modified, file: file.to_path_buf(), effort: String::new(), api_address: None, parent: None }
    }

    fn about(section: &Section) -> &str {
        section.chat.as_ref().map(|c| c.about.as_str()).unwrap_or_default()
    }

    /// The «Открыть в …» of the «⋯» of a chat, if any.
    fn app(v: &MenuView, key: &str) -> Option<(String, Command)> {
        chat_menu(v, key, None).into_iter().find_map(|e| match e {
            Entry::Item { label, command: Some(c @ Command::OpenRemote(_)), .. } => Some((label, c)),
            _ => None,
        })
    }

    fn labels(entries: &[Entry]) -> Vec<String> {
        entries.iter().filter_map(|e| match e {
            Entry::Item { label, .. } | Entry::Sub { label, .. } | Entry::Note { label, .. } => Some(label.clone()),
            Entry::Separator => Some("—".into()),
            _ => None,
        }).collect()
    }

    /// The column: the chats of every provider in the order of the list, each by its title with its day, provider and
    /// model in grey; no section «Новый чат» (its own row above the column makes one); a click on another one only shows it.
    #[test]
    fn the_column_lists_the_chats_by_title_with_day_provider_and_model() {
        let d = tempfile::tempdir().unwrap();
        let mut v = view();
        v.chat_id = "c1".into();
        v.model = "claude-opus-5-5".into(); // the running chat shows the model chosen now
        v.choices.models = vec![crate::config::Choice { id: "claude-opus-5-5".into(), label: "Opus".into() }];
        v.chat_list = vec![
            listed("codex", "x1", "Почта", "gpt-6.1", &d.path().join("x1.jsonl")),
            listed("claude", "c1", "Нормы", "claude-opus-5-5", &d.path().join("c1.jsonl")),
            listed("api", "a1", "Таймаут", "qwen3.5-4b", &d.path().join("a1.json")),
        ];
        let sections = chats(&v, &[]);
        let ids: Vec<&str> = sections.iter().map(|x| x.id.as_str()).collect();
        assert_eq!(ids, ["codex:x1", "claude:c1", "api:a1"], "no row «Новый чат»");
        assert_eq!(sections.iter().map(|x| x.label.as_str()).collect::<Vec<_>>(), ["Почта", "Нормы", "Таймаут"], "the titles");
        assert_eq!(about(&sections[0]), "28.11 10:05 · Codex · gpt-6.1");
        assert_eq!(about(&sections[1]), "Голос · 28.11 10:05 · Claude · Opus", "the open chat takes the voice until another is chosen");
        assert_eq!(about(&sections[2]), "28.11 10:05 · Своя модель · qwen3.5-4b");
        let chat = |i: usize| sections[i].chat.clone().unwrap();
        assert!(matches!(chat(0).open, Some(Command::OpenChat("codex", ref id)) if id == "x1"));
        assert!(chat(1).open.is_none() && chat(1).shown, "the open one is shown and has nothing to open");
        let mut en = MenuView { locale: "en".into(), ..v.clone() };
        en.choices.models.clear();
        assert_eq!(about(&chats(&en, &[])[1]), "Voice · 11/28 10:05 · Claude · Opus", "the family of the model when the menu has no label");
    }

    /// The «⋯» of a chat opens it in the app of its provider: a thread of Codex by its id, the open Claude chat by the
    /// address of its conversation; the own model has none, and the band under the field holds only the model.
    #[test]
    fn the_menu_of_a_chat_opens_it_in_the_app_of_its_provider() {
        let d = tempfile::tempdir().unwrap();
        let thread = "019a0000-0000-7000-8000-000000000001";
        let mut v = view();
        v.chat_id = "c1".into();
        v.remote = Some("https://claude.ai/code/x".into());
        v.chat_list = vec![
            listed("codex", thread, "Почта", "gpt-6.1", &d.path().join("x1.jsonl")),
            listed("claude", "c1", "Нормы", "m", &d.path().join("c1.jsonl")),
            listed("claude", "c2", "Старый", "m", &d.path().join("c2.jsonl")),
            listed("api", "a1", "Таймаут", "q", &d.path().join("a1.json")),
        ];
        assert_eq!(app(&v, &format!("codex:{thread}")), Some(("Открыть в Codex".into(), Command::OpenRemote(format!("codex://threads/{thread}")))));
        assert_eq!(app(&v, "claude:c1"), Some(("Открыть в Claude Code".into(), Command::OpenRemote("https://claude.ai/code/x".into()))));
        assert_eq!(app(&v, "claude:c2"), None, "a Claude chat that is not open has no address");
        assert_eq!(app(&v, "api:a1"), None, "the own model has no app");
        for x in chats(&v, &[]) {
            assert!(x.chat.unwrap().band.iter().all(|(_, c)| matches!(c, Command::ChatPicker(_))), "only the model under the field");
        }
        let en = MenuView { locale: "en".into(), ..v };
        assert_eq!(app(&en, &format!("codex:{thread}")).map(|a| a.0), Some("Open in Codex".to_string()));
    }

    /// The model chosen in the tray is the one the next request of the running chat goes with (interface-demo-task,
    /// «Синхронизация модели»): its band and grey line show it at once, before its history file says so; another
    /// chat keeps the model of its file.
    #[test]
    fn the_running_chats_picker_uses_the_tray_model_before_its_history_refreshes() {
        let mut v = view();
        v.brain = "codex".into();
        v.chat_id = "active".into();
        v.codex_model = "new-model".into();
        v.codex_effort = "high".into();
        v.chat_list = vec![
            listed("codex", "active", "Active", "old-model", Path::new("active.jsonl")),
            listed("codex", "past", "Past", "past-model", Path::new("past.jsonl")),
        ];
        let sections = chats(&v, &[]);
        let active = sections[0].chat.as_ref().unwrap();
        assert!(active.shown);
        assert_eq!(active.band[0].0, "new-model · high");
        assert!(active.about.contains("new-model"));
        assert_eq!(type_of(&v, "codex:active"), Some(("codex", "new-model".into(), "high".into())));
        assert_eq!(type_of(&v, "codex:past"), Some(("codex", "past-model".into(), String::new())));
    }

    /// Left of the field of a chat, the button of its app (interface-demo-task, item 5): «Открыть в Claude Code» for
    /// Claude, «Открыть в Codex» for Codex, none for the own model, the same command as in its «⋯».
    #[test]
    fn the_field_of_a_chat_has_the_button_of_its_app_at_its_left() {
        let d = tempfile::tempdir().unwrap();
        let thread = "019a0000-0000-7000-8000-000000000001";
        let mut v = view();
        v.chat_id = "c1".into();
        v.remote = Some("https://claude.ai/code/x".into());
        v.chat_list = vec![
            listed("codex", thread, "Почта", "gpt-6.1", &d.path().join("x1.jsonl")),
            listed("claude", "c1", "Нормы", "m", &d.path().join("c1.jsonl")),
            listed("api", "a1", "Таймаут", "q", &d.path().join("a1.json")),
        ];
        let handoff = |key: &str| chats(&v, &[]).into_iter().find(|x| x.id == key).and_then(|x| x.chat).and_then(|c| c.handoff);
        assert_eq!(handoff("claude:c1"), Some(("Открыть в Claude Code".into(), Command::OpenRemote("https://claude.ai/code/x".into()))));
        assert_eq!(handoff(&format!("codex:{thread}")), Some(("Открыть в Codex".into(), Command::OpenRemote(format!("codex://threads/{thread}")))));
        assert_eq!(handoff("api:a1"), None, "the own model has no app");
    }

    /// The page of the shown chat is its history from its file: the tail first, a line above it for the older part,
    /// which also comes when the page is scrolled up; each line a message.
    #[test]
    fn the_shown_chat_shows_the_tail_of_its_file_and_older_lines_on_request() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("c1.jsonl");
        let mut text = String::new();
        for i in 0..5 {
            text += &format!("{}\n", serde_json::json!({"type": "user", "message": {"role": "user", "content": format!("вопрос {i}")}}));
            text += &format!("{}\n", serde_json::json!({"type": "assistant", "message": {"model": "m", "content": [{"type": "text", "text": format!("ответ {i}")}]}}));
        }
        std::fs::write(&file, text).unwrap();
        let mut v = view();
        v.chat_id = "now".into();
        v.main.history_page = 4;
        v.chat_pages = 1;
        v.chat_list = vec![listed("claude", "c1", "Нормы", "m", &file)];
        v.chat_shown = Some("claude:c1".into());
        let sections = chats(&v, &[]);
        let page = sections.iter().find(|x| x.id == "claude:c1").unwrap();
        assert!(page.chat.as_ref().unwrap().shown);
        assert!(matches!(&page.rows[0], Entry::Item { label, command: Some(Command::ChatOlder(key)), .. } if label == "Раньше: ещё 6" && key == "claude:c1"), "{:?}", page.rows[0]);
        assert!(matches!(&page.rows[1], Entry::Message { person: true, pieces, .. } if pieces == &[Piece::Text("вопрос 3".into())]));
        assert!(matches!(page.rows.last(), Some(Entry::Message { person: false, pieces, .. }) if pieces == &[Piece::Text("ответ 4".into())]));
        v.chat_pages = 3;
        let all = chats(&v, &[]);
        let page = all.iter().find(|x| x.id == "claude:c1").unwrap();
        assert_eq!(page.rows.len(), 10, "all of it: no line for older ones");
        assert!(page.chat.as_ref().unwrap().older.is_none());

        v.chat_cuts.insert("claude:c1".into(), ScreenCut { history: 10, journal: 0.0 });
        assert!(chats(&v, &[]).iter().find(|x| x.id == "claude:c1").unwrap().rows.is_empty());
        let mut saved = std::fs::read_to_string(&file).unwrap();
        assert_eq!(saved.lines().count(), 10, "clearing the page preserves the history file");
        saved += &format!("{}\n", serde_json::json!({"type":"user","message":{"role":"user","content":"после /cls"}}));
        std::fs::write(&file, saved).unwrap();
        let sections = chats(&v, &[]);
        let rows = &sections.iter().find(|x| x.id == "claude:c1").unwrap().rows;
        assert!(matches!(&rows[..], [Entry::Message { person: true, pieces, .. }] if pieces == &[Piece::Text("после /cls".into())]));
    }

    /// A chat with nothing in its file yet is this conversation from the journal, first in the column, with its app in
    /// its «⋯».
    #[test]
    fn a_new_chat_is_this_conversation_from_the_journal() {
        let mut v = view();
        v.remote = Some("https://claude.ai/code/x".into());
        let sections = chats(&v, &[event("heard", "привет", json!({"text": "привет"}))]);
        assert_eq!(sections[0].label, "Этот разговор");
        let chat = sections[0].chat.as_ref().unwrap();
        assert!(chat.shown && matches!(app(&v, &sections[0].id), Some((_, Command::OpenRemote(u))) if u == "https://claude.ai/code/x"));
        assert!(matches!(&sections[0].rows[0], Entry::Message { person: true, pieces, .. } if pieces == &[Piece::Text("привет".into())]));
    }

    /// The voice chat has its microphone lit at the left of its row and «Голос» in grey; every other chat has a dim
    /// microphone that moves the voice to it, and a «⋯» with «Говорить в этот чат», a branch in each other kind that can
    /// answer, its app, a line and «Удалить» (author, 2026-11-29). The voice chat and the open chat cannot be deleted,
    /// and the page of a chat has no voice or delete buttons: under its field only its model. A branch has the sign of a
    /// branch and the title of its parent in grey.
    #[test]
    fn the_voice_chat_has_its_microphone_lit_and_every_chat_its_menu() {
        let d = tempfile::tempdir().unwrap();
        let mut v = MenuView { claude_found: true, claude_signed_in: true, codex_found: true, codex_signed_in: true, ..view() };
        v.chat_id = "c1".into();
        v.choices.models = vec![crate::config::Choice { id: "claude-opus-5-5".into(), label: "Opus".into() }];
        v.choices.codex_models = vec![crate::config::Choice { id: "gpt-6.1".into(), label: "GPT-6.1".into() }];
        let mut branch = listed("codex", "x1", "Почта в Codex", "gpt-6.1", &d.path().join("x1.jsonl"));
        (branch.parent, branch.effort) = (Some("Нормы".into()), "high".into());
        v.chat_list = vec![branch, listed("claude", "c1", "Нормы", "claude-opus-5-5", &d.path().join("c1.jsonl")), listed("api", "a1", "Таймаут", "q", &d.path().join("a1.json"))];
        v.voice_chat = Some("api:a1".into());
        v.chat_shown = Some("codex:x1".into());
        let all = chats(&v, &[]);
        let by = |key: &str| all.iter().find(|x| x.id == key).unwrap();
        let chat = |key: &str| by(key).chat.clone().unwrap();
        assert!(chat("api:a1").voiced && chat("api:a1").voice.is_none(), "the voice chat: its microphone lit");
        assert!(about(by("api:a1")).starts_with("Голос · "), "{}", about(by("api:a1")));
        assert!(!chat("claude:c1").voiced && chat("claude:c1").voice == Some(Command::VoiceChat("claude", "c1".into())), "a dim one moves the voice");
        assert_eq!(by("codex:x1").icon, Icon::Branch);
        assert_eq!(about(by("codex:x1")), "Нормы · 28.11 10:05 · Codex · GPT-6.1", "the parent's title in grey");
        assert_eq!(chat("codex:x1").band, vec![("GPT-6.1 · high".to_string(), Command::ChatPicker("codex:x1".into()))], "under the field only the model");
        assert_eq!(chat("codex:x1").menu, Some(Command::ChatMenu("codex:x1".into())));
        let menu = chat_menu(&v, "codex:x1", None);
        assert_eq!(labels(&menu), ["Говорить в этот чат", "Ветка в Claude", "—", "Скрыть чат", "Удалить чат"]);
        assert!(matches!(&menu[3], Entry::Item { command: Some(Command::HideChat(k)), .. } if k == "codex:x1"), "hiding keeps the file");
        assert!(Command::HideChat("codex:x1".into()).closes_menu(), "one click hides and closes the menu");
        assert!(matches!(&menu[1], Entry::Sub { icon: Some(Icon::Branch), items, .. }
            if matches!(&items[0], Entry::Item { command: Some(Command::ChatModel(k, "claude", m)), .. } if k == "codex:x1" && m == "claude-opus-5-5")));
        assert!(matches!(menu.last(), Some(Entry::Item { command: Some(Command::DeleteChat(k)), .. }) if k == "codex:x1"));
        let voice_menu = labels(&chat_menu(&v, "api:a1", None));
        assert!(!voice_menu.iter().any(|l| l == "Говорить в этот чат"));
        assert_eq!(voice_menu.last().map(String::as_str), Some("Удалить чат"));
        assert!(matches!(chat_menu(&v, "claude:c1", None).last(), Some(Entry::Item { command: Some(Command::DeleteChat(k)), .. }) if k == "claude:c1"));
        assert!(matches!(chat("claude:c1").open, Some(Command::OpenChat("claude", ref id)) if id == "c1"), "a click shows it");
        assert_eq!(trayui::model::Act::icon(&Command::ChatMenu("x".into())), Icon::Wait, "«⋯»");
        assert_eq!(trayui::model::Act::icon(&Command::ChatModel("x".into(), "codex", "m".into())), Icon::Branch);
    }

    /// «Удалить» asks on its own button (author, 2026-12-05: the question stood above the page of the chat): the first
    /// click turns the same row of the «⋯» into «Да, удалить», the second deletes. Nothing is added to the menu and
    /// nothing above the page; a chat whose button was not pressed keeps its «Удалить».
    #[test]
    fn deleting_a_chat_asks_on_its_own_button() {
        let d = tempfile::tempdir().unwrap();
        let mut v = view();
        v.chat_id = "now".into();
        v.chat_list = vec![listed("codex", "x1", "Почта", "gpt-6.1", &d.path().join("x1.jsonl")), listed("api", "a1", "Таймаут", "q", &d.path().join("a1.json"))];
        for key in ["codex:x1", "api:a1"] {
            let before = chat_menu(&v, key, None);
            let asked = chat_menu(&v, key, Some(key));
            assert_eq!(before.len(), asked.len(), "the same rows: {:?}", labels(&asked));
            assert!(matches!(before.last(), Some(Entry::Item { label, command: Some(Command::DeleteChat(k)), .. }) if label == "Удалить чат" && k == key));
            let confirmation = if key.starts_with("codex:") { "Да, удалить чат Codex и его подзадачи" } else { "Да, удалить навсегда" };
            assert!(matches!(asked.last(), Some(Entry::Item { label, command: Some(Command::DeleteChatYes(k)), .. }) if label == confirmation && k == key), "{:?}", asked.last());
            v.chat_shown = Some(key.into());
            let page = &chats(&v, &[]).into_iter().find(|x| x.id == key).unwrap().rows;
            assert!(!page.iter().any(|r| matches!(r, Entry::Item { command: Some(Command::DeleteChatYes(_)), .. })), "no question above the page");
        }
        assert!(matches!(chat_menu(&v, "api:a1", Some("codex:x1")).last(), Some(Entry::Item { command: Some(Command::DeleteChat(k)), .. }) if k == "api:a1"), "another chat's button");
        assert!(!Command::DeleteChat("codex:x1".into()).closes_menu(), "the first click keeps the menu open to ask");
        assert!(Command::DeleteChatYes("codex:x1".into()).closes_menu(), "the second deletes and closes it");
        for lang in ["ru", "en"] {
            let s = crate::locale::strings(lang);
            for key in ["main.new_chat", "main.new.ready", "main.menu.branch", "main.new.branch", "main.voice_chat", "main.voice_here", "main.hide", "main.delete", "main.delete.yes", "main.picker.effort", "main.picker.branch", "main.picker.title"] {
                assert!(s.get(key).is_some(), "{key} has no {lang} words");
            }
        }
    }

    /// A new chat started shows only what was said since it started (author, 2026-12-05: a new chat showed the lines of
    /// the chat before, from the journal of the whole run). Nothing said yet: the empty page.
    #[test]
    fn a_new_chat_started_shows_only_what_was_said_since() {
        let mut v = view();
        let at = |t: f64, text: &str| journal::Entry { t, ..event("heard", text, json!({"text": text})) };
        let events = [at(50.0, "старое"), at(150.0, "новое")];
        v.chat_since = 100.0;
        let page = chats(&v, &events).remove(0);
        assert_eq!(page.label, "Этот разговор");
        assert_eq!(page.rows.len(), 1, "{:?}", page.rows);
        assert!(matches!(&page.rows[0], Entry::Message { pieces, .. } if pieces == &[Piece::Text("новое".into())]));
        v.chat_since = 200.0;
        assert!(matches!(&chats(&v, &events).remove(0).rows[..], [Entry::Text { label, .. }] if label.starts_with("Пока ничего")));
        v.chat_since = 0.0;
        assert_eq!(chats(&v, &events).remove(0).rows.len(), 2, "the first chat of the run: the whole journal");
    }

    /// The plus beside «Daimo»: with one kind ready its new chat at once, with several the one list of their models,
    /// with none the assistants of the settings. The new chat not started yet stands first in the column with the
    /// picker of its model under the field, and a branch says which chat its history comes from.
    #[test]
    fn the_plus_makes_a_new_chat_and_a_branch_names_its_parent() {
        let d = tempfile::tempdir().unwrap();
        let mut v = MenuView { claude_found: true, claude_signed_in: true, codex_found: true, codex_signed_in: false, ..view() };
        assert_eq!(plus(&v), Command::NewChat("claude"), "one ready: at once");
        v.codex_signed_in = true;
        assert_eq!(plus(&v), Command::ChatPicker(NEW.into()), "several: the list");
        assert_eq!(plus(&MenuView { claude_found: false, codex_found: false, ..v.clone() }), Command::Settings("assistant"), "none: the assistants");
        assert_eq!(window(&v, &[]).add, Some(Command::ChatPicker(NEW.into())));
        v.chat_list = vec![listed("codex", "x1", "Почта", "gpt-6.1", &d.path().join("x1.jsonl"))];
        v.chat_shown = Some(NEW.into());
        v.new_chat = Some(crate::chats::Draft { provider: "claude", model: "claude-opus-5-5".into(), effort: String::new(), api_address: None, parent: Some("codex:x1".into()) });
        let page = chats(&v, &[]).remove(0);
        assert_eq!((page.id.as_str(), page.icon), (NEW, Icon::Branch));
        assert!(page.rows.iter().any(|r| matches!(r, Entry::Text { label, .. } if label.contains("«Почта»") && label.contains("Claude"))), "{:?}", page.rows);
        assert!(matches!(page.chat.as_ref().unwrap().band.first(), Some((_, Command::ChatPicker(k))) if k == NEW));
    }

    /// The picker: one list of every model under the headers «Codex», «Claude», «Свои модели»; the model of the chat
    /// checked and its efforts after the models of its kind; a model of another kind with the sign of a branch; a kind
    /// that cannot answer grey with «Войти» or «Добавить» and its models hidden. On the new chat another kind only
    /// changes its kind.
    #[test]
    fn the_picker_is_one_list_of_every_model_under_its_kinds() {
        let d = tempfile::tempdir().unwrap();
        let mut v = MenuView { claude_found: true, claude_signed_in: true, codex_found: true, codex_signed_in: true, ..view() };
        v.choices.models = vec![crate::config::Choice { id: "opus".into(), label: "Opus".into() }, crate::config::Choice { id: "sonnet".into(), label: "Sonnet".into() }];
        v.choices.efforts = vec![crate::config::Choice { id: "high".into(), label: "high".into() }, crate::config::Choice { id: "low".into(), label: "low".into() }];
        v.choices.codex_models = vec![crate::config::Choice { id: "gpt-6.1".into(), label: "GPT-6.1".into() }];
        let mut c = listed("claude", "c1", "Нормы", "opus", &d.path().join("c1.jsonl"));
        c.effort = "high".into();
        v.chat_list = vec![c];
        let p = picker(&v, "claude:c1");
        assert_eq!(labels(&p), ["Codex", "GPT-6.1", "—", "Claude", "Opus", "Sonnet", "Усилие · high", "—", "Свои модели"]);
        assert!(matches!(&p[1], Entry::Item { command: Some(Command::ChatModel(k, "codex", m)), action: Some((_, Command::ChatModel(..))), .. } if k == "claude:c1" && m == "gpt-6.1"), "another kind: a branch, with its sign");
        assert!(matches!(&p[4], Entry::Item { checked: Some(true), command: None, action: None, .. }), "the model of the chat");
        assert!(matches!(&p[5], Entry::Item { command: Some(Command::ChatModel(_, "claude", m)), action: None, .. } if m == "sonnet"), "its own kind: no branch sign");
        assert!(matches!(&p[6], Entry::Sub { items, .. } if matches!(&items[1], Entry::Item { command: Some(Command::ChatEffort(k, e)), .. } if k == "claude:c1" && e == "low")));
        assert!(matches!(&p[8], Entry::Item { enabled: false, action: Some((w, Command::OwnModel)), .. } if w == "Добавить"), "an own model not ready: «Добавить», no models");
        v.codex_signed_in = false;
        let p = picker(&v, "claude:c1");
        assert!(matches!(&p[0], Entry::Item { label, enabled: false, action: Some((w, Command::SignIn("codex"))), .. } if label == "Codex" && w == "Войти"), "{:?}", p[0]);
        assert_eq!(labels(&p)[1], "—", "its models hidden");
        // the own model: a server with its key and a model that answered
        v.api_servers = vec![(crate::own_model::Server { base_url: "http://x".into(), models: vec![crate::own_model::Probed { id: "qwen".into(), tools: true, why: None }] }, true)];
        v.api_models = vec![crate::own_model::Probed { id: "qwen".into(), tools: true, why: None }];
        assert!(labels(&picker(&v, "claude:c1")).ends_with(&["http://x".to_string(), "qwen".to_string()]));
        v.new_chat = Some(crate::chats::Draft { provider: "claude", model: "opus".into(), effort: String::new(), api_address: None, parent: None });
        let p = picker(&v, NEW);
        assert!(p.iter().all(|e| !matches!(e, Entry::Item { action: Some((_, Command::ChatModel(..))), .. })), "the new chat changes its kind: no branch");
        assert!(p.iter().any(|e| matches!(e, Entry::Item { command: Some(Command::ChatApiModel(k, address, m)), .. } if k == NEW && address == "http://x" && m == "qwen")));
        assert!(Command::ChatModel("k".into(), "codex", "m".into()).closes_menu(), "a pick closes the picker");
    }

    /// The window: four tabs in the words of the locale, the text field on the chat only, and at the bottom of the
    /// column the bar: the microphone (the click on the icon by the clock), the voice of Daimo, each with its chevron to
    /// its section of the settings, and the gear; no model name there. A typed line goes as a spoken one.
    #[test]
    fn the_window_has_tools_with_commands_a_field_on_the_chat_and_the_bar_of_the_column() {
        for (locale, names, commands) in [("ru", ["Чат", "Память", "Инструменты"], "Команды"), ("en", ["Chat", "Memory", "Tools"], "Commands")] {
            let w = window(&MenuView { locale: locale.into(), ..view() }, &[]);
            assert_eq!(w.tabs.iter().map(|t| t.label.as_str()).collect::<Vec<_>>(), names);
            assert!(w.tabs[0].input.is_some() && w.tabs[1..].iter().all(|t| t.input.is_none()));
            let section = w.tabs[2].sections.iter().find(|s| s.label == commands).expect("Commands inside Tools");
            assert!(matches!(&section.rows[..], [Entry::Sub { items: daimo, .. }, Entry::Sub { items: own, .. }]
                if matches!(daimo.first(), Some(Entry::Sub { items, .. }) if matches!(items.as_slice(), [Entry::Command(_)])) && matches!(own.first(), Some(Entry::Sub { .. }))),
                "each tool folded under its name");
        }
        // 2026-12-14: under the tools and the commands, the chat's own settings (menu::chat_sections)
        let ids: Vec<String> = window(&view(), &[]).tabs[2].sections.iter().map(|s| s.id.clone()).collect();
        assert_eq!(ids[..2], ["tools", "commands"]);
        assert_eq!(ids[2..], crate::menu::chat_sections(&view()).iter().map(|s| s.id.clone()).collect::<Vec<_>>()[..]);
        assert!(ids[2..].iter().any(|id| id == "ear") && ids[2..].iter().any(|id| id == "mouth") && ids.last().is_some_and(|id| id == "eye"), "{ids:?}");
        let w = window(&MenuView { mic_on: true, voice_out: false, ..view() }, &[]);
        let bar: Vec<(Icon, bool, Command, Option<Command>)> = w.bar.iter().map(|b| (b.icon, b.on, b.command.clone(), b.more.clone())).collect();
        assert_eq!(bar, [
            (Icon::Mic, true, Command::Click, Some(Command::DeviceMenu("ear"))),
            (Icon::HeadphonesOff, false, Command::VoiceOut, Some(Command::DeviceMenu("mouth"))),
            (Icon::Gear, true, Command::Settings("assistant"), None),
        ]);
        assert_eq!(window(&view(), &[]).bar[0].icon, Icon::MicOff, "the microphone closed");
        assert!(!Command::Typed("x".into()).closes_menu() && Command::OpenMain.closes_menu());
    }

    /// The chevrons open menus as Discord's (author, 2026-11-29): the microphone's has its input device, a line and
    /// «Настройки микрофона»; the voice's its output device, the three sliders, a line and «Настройки голоса». Each row
    /// is the very row of its section of «Параметры», with its command; the last one opens that section.
    #[test]
    fn a_chevron_opens_the_devices_and_sliders_of_its_section() {
        let v = MenuView { inputs: vec!["Realtek".into()], outputs: vec!["Speakers".into()], volume: 100, rate: 0, sounds: 50, ..view() };
        let keys = |rows: &[Entry]| rows.iter().map(|e| match e {
            Entry::Setting { key, .. } => key.clone(),
            Entry::Separator => "—".into(),
            Entry::Item { label, command: Some(Command::Settings(section)), action: Some((_, Command::Settings(again))), .. } if section == again => format!("{label} → {section}"),
            other => format!("{other:?}"),
        }).collect::<Vec<_>>();
        assert_eq!(keys(&device_menu(&v, "ear")), ["input_device", "—", "Настройки микрофона → ear"]);
        assert_eq!(keys(&device_menu(&v, "mouth")), ["output_device", "volume_percent", "rate_percent", "sound_volume", "—", "Настройки голоса → mouth"]);
        assert_eq!(keys(&device_menu(&MenuView { locale: "en".into(), ..v.clone() }, "ear"))[2], "Microphone settings → ear");
        // the rate is the chat's own (2026-12-14): its row is the row of the chat's «Озвучка»
        let section = |id: &str| crate::menu::settings(&v).into_iter().chain(crate::menu::chat_sections(&v)).filter(|x| x.id == id).flat_map(|x| x.rows).collect::<Vec<_>>();
        assert_eq!(device_menu(&v, "mouth")[2].clone(), crate::menu::chat_sections(&v).into_iter().find(|x| x.id == "mouth").unwrap().rows.into_iter().find(|e| matches!(e, Entry::Setting { key, .. } if key == "rate_percent")).unwrap());
        let same = |id: &str, key: &str| section(id).into_iter().find(|e| matches!(e, Entry::Setting { key: k, .. } if k == key));
        assert_eq!(device_menu(&v, "ear").first().cloned(), same("ear", "input_device"), "the row of «Параметры» itself");
        assert_eq!(device_menu(&v, "mouth")[1].clone(), same("mouth", "volume_percent").unwrap());
        assert_eq!(trayui::model::Act::icon(&Command::Settings("ear")), Icon::Gear, "the way to the section is a gear, as in Discord");
    }

    /// The commands are two groups of cards from the one schema: Daimo's tools and grammar, each with its human name,
    /// its marker in coloured parts and its arguments in plain words; then the assistant's own tools by provider.
    #[test]
    fn the_commands_a_mode_lacks_are_grey_below() {
        let dir = std::env::temp_dir().join(format!("daimo-mode-commands-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("tutor.md"), "call: hear.cmd.mode_tutor
[[look]]
[[wait]]
").unwrap();
        let on = mode_commands(&dir.join("none"), &dir, "tutor").unwrap();
        assert_eq!(on, ["look", "wait"]);
        let section = commands_section("en", Some(&on));
        let Entry::Sub { items, .. } = &section.rows[0] else { panic!() };
        let groups: Vec<Group> = items.iter().filter_map(|e| match e { Entry::Sub { items, .. } => match items.as_slice() { [Entry::Command(c)] => Some(c.group), _ => None }, _ => None }).collect();
        assert_eq!(groups.iter().filter(|g| **g == Group::Daimo).count(), 2, "only the mode's commands are in colour");
        assert!(groups.windows(2).all(|w| !(w[0] == Group::Own && w[1] == Group::Daimo)), "the grey ones below");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_commands_are_two_groups_of_cards_from_the_one_schema() {
        let sections = commands("ru");
        assert_eq!(sections.iter().map(|x| x.label.as_str()).collect::<Vec<_>>(), ["Инструменты Daimo", "Свои инструменты ассистента"]);
        let daimo: Vec<&CommandCard> = sections[0].rows.iter().filter_map(|r| match r { Entry::Command(c) => Some(c), _ => None }).collect();
        assert_eq!(daimo.len(), crate::api_tools::definitions().len() + speech::GRAMMAR.len());
        let read = daimo.iter().find(|c| c.name == "Прочитать").expect("read by its human name");
        assert_eq!(read.args, [("path".to_string(), "файл".to_string()), ("start".into(), "с какой строки".into()), ("count".into(), "сколько строк".into())]);
        assert_eq!(read.syntax.iter().map(|(_, t)| t.as_str()).collect::<String>(), "[[read: path [| start] [| count]]]");
        assert_eq!(read.syntax.iter().filter(|(k, _)| *k == Token::Arg).count(), 3);
        assert_eq!(read.group, Group::Daimo);
        let set = daimo.iter().find(|c| c.syntax.get(1).is_some_and(|t| t.1 == "set")).unwrap();
        assert_eq!(set.syntax.iter().map(|(_, t)| t.as_str()).collect::<String>(), "[[set: key [= value]]]");
        assert_eq!(set.group, Group::Place);
        assert!(set.args[0].1.contains("assistant, ear"), "the components of the settings in its words: {:?}", set.args);
        let own: Vec<&str> = sections[1].rows.iter().filter_map(|r| match r { Entry::Sub { label, .. } => Some(label.as_str()), _ => None }).collect();
        assert_eq!(own, ["Claude", "Codex"]);
        assert!(sections[1].rows.iter().all(|r| matches!(r, Entry::Sub { items, .. } if items.iter().all(|i| matches!(i, Entry::Command(c) if c.group == Group::Own)))));
    }

    /// Every word of the commands is in both languages: the name, what it does, the example and each argument of each
    /// tool and command of the grammar, and each tool of an assistant.
    #[test]
    fn every_word_of_the_commands_is_in_both_languages() {
        for lang in ["ru", "en"] {
            let s = crate::locale::strings(lang);
            let mut keys = vec!["part.screen".to_string(), "part.windows".into(), "part.earlier".into(), "part.reminder".into(), "part.rules".into(), "part.recognition".into(), "part.command_error".into(), "card.invalid".into(), "main.open_in".into(), "main.example".into(), "main.commands.daimo".into(), "main.commands.own".into()];
            for tool in crate::api_tools::definitions() {
                let name = tool["function"]["name"].as_str().unwrap().to_string();
                keys.extend(tool_args(&tool).into_iter().map(|(a, _)| format!("command.{name}.arg.{a}")));
                keys.extend([format!("command.{name}.title"), format!("command.{name}"), format!("command.{name}.example")]);
            }
            for g in speech::GRAMMAR {
                keys.extend(g.args.iter().map(|(a, _)| format!("command.{}.arg.{a}", g.name)));
                keys.extend([format!("command.{}.title", g.name), format!("command.{}", g.name), format!("command.{}.example", g.name)]);
            }
            for (_, tools) in OWN_TOOLS {
                keys.extend(tools.iter().flat_map(|t| [format!("own.{t}.title"), format!("own.{t}")]));
            }
            for key in keys {
                assert!(s.get(&key).is_some(), "{key} has no {lang} words");
            }
        }
    }

    /// The memory is its files by name with their first line, a click opening the file; the tools have the two
    /// switches of Daimo's tools.
    #[test]
    fn the_memory_tab_starts_with_the_switch_of_daimos_memory_and_off_points_to_the_models_own() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("habits.md"), "- Письма сразу на весь экран.
").unwrap();
        let switch = |rows: &[Entry]| match &rows[0] { Entry::Setting { row, .. } => match row.as_ref() {
            Entry::Item { checked, command: Some(Command::MemoryDaimo), .. } => *checked, _ => None }, _ => None };
        let on = MenuView { memory: d.path().into(), memory_standard: d.path().join("standard"), memory_daimo: true, ..view() };
        let rows = memory_tab(&on);
        assert_eq!(switch(&rows), Some(true), "{rows:?}");
        assert!(rows.iter().any(|r| matches!(r, Entry::Setting { row, .. } if matches!(row.as_ref(), Entry::Item { label, .. } if label == "habits.md"))), "on: Daimo's memory");
        let own = d.path().join("claude-memory");
        let off = MenuView { memory_daimo: false, model_memory: Some(own.clone()), ..on };
        let rows = memory_tab(&off);
        assert_eq!(switch(&rows), Some(false));
        assert_eq!(rows.len(), 2, "off: the switch and the way to the model's own memory: {rows:?}");
        assert!(matches!(&rows[1], Entry::Item { command: Some(Command::ToolFile(p, None)), .. } if p == &own), "{rows:?}");
    }

    #[test]
    fn the_memory_lists_its_files_to_open_and_the_tools_have_the_two_switches() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("candidates.md"), "\n# Кандидаты в память\nтекст").unwrap();
        std::fs::write(d.path().join("image.png"), "x").unwrap();
        let rows = memory(d.path(), &d.path().join("standard"), "ru");
        assert!(matches!(&rows[..], [Entry::Setting { about, row, .. }] if about == "Кандидаты в память"
            && matches!(row.as_ref(), Entry::Item { label, command: Some(Command::ToolFile(p, None)), .. } if label == "candidates.md" && p == &d.path().join("candidates.md"))), "{rows:?}");
        assert!(matches!(&memory(&d.path().join("none"), &d.path().join("none"), "ru")[..], [Entry::Text { .. }]));
        let v = MenuView { claude_tools: true, ..view() };
        let t = tools(&v);
        assert!(matches!(&t[0], Entry::Setting { row, .. } if matches!(row.as_ref(), Entry::Item { checked: Some(true), command: Some(Command::DaimoTools("claude")), .. })));
        assert!(matches!(&t[1], Entry::Setting { row, .. } if matches!(row.as_ref(), Entry::Item { checked: Some(false), command: Some(Command::DaimoTools("codex")), .. })));
    }

    /// Each fact of a memory file is a card under it (interface-demo-task, item 10): its line and «Забыть» at its end;
    /// the line of the last write also says who asked for it and when, with «Откатить» beside. A line just removed stays
    /// as a card with its undo.
    #[test]
    fn each_memory_fact_is_a_card_with_forget_and_the_last_write_with_its_source_and_undo() {
        let d = tempfile::tempdir().unwrap();
        let (dir, standard) = (d.path().join("memory"), d.path().join("standard"));
        std::fs::create_dir_all(&standard).unwrap();
        let m = crate::memory::Memory::new(&dir, &standard, crate::config::Config::default().memory);
        m.remember_as("MEMORY.md", "", "- Tea at nine", crate::memory::Source::Requested).unwrap();
        std::fs::write(dir.join("habits.md"), "# Habits
- Walk at ten
").unwrap();
        let rows = memory(&dir, &standard, "en");
        let cards: Vec<_> = rows.iter().filter_map(|e| match e {
            Entry::Setting { key, about, row, buttons, .. } if key.starts_with("memory.fact") => Some((about.clone(), row.as_ref().clone(), buttons.clone())),
            _ => None,
        }).collect();
        assert_eq!(cards.len(), 2, "one card a fact, the heading of a file is none: {cards:?}");
        let (about, row, buttons) = &cards[0];
        assert!(about.starts_with("You asked · "), "{about}");
        assert!(rows.iter().any(|e| matches!(e, Entry::Setting { key, .. } if key == "memory.fact.fresh")), "the fact just written is tinted");
        assert!(matches!(row, Entry::Item { label, action: Some((forget, Command::MemoryForget(f))), .. }
            if label == "Tea at nine" && forget == "Forget" && f.file == "MEMORY.md" && f.line == 1), "{row:?}");
        assert!(matches!(&buttons[..], [(undo, Command::MemoryUndo(_))] if undo == "Undo"), "{buttons:?}");
        let (about, row, buttons) = &cards[1];
        assert!(about.is_empty() && buttons.is_empty(), "no write of the model: no source and no undo");
        assert!(matches!(row, Entry::Item { label, action: Some((_, Command::MemoryForget(f))), .. } if label == "Walk at ten" && f.file == "habits.md" && f.line == 2));
        m.remember_as("MEMORY.md", "- Tea at nine", "", crate::memory::Source::Requested).unwrap();
        let rows = memory(&dir, &standard, "en");
        assert!(rows.iter().any(|e| matches!(e, Entry::Setting { key, row, .. } if key == "memory.change.fresh"
            && matches!(row.as_ref(), Entry::Item { label, action: Some((_, Command::MemoryUndo(_))), .. } if label.contains("Tea at nine")))),
            "the line removed keeps its undo");
    }

    /// The tab «Инструменты» has a row for each connector the answering provider can use, with its three modes: on,
    /// off and auto (interface-demo-task, item 3); the mode now is checked and the others set it.
    #[test]
    fn the_tools_offer_each_connector_on_off_and_auto() {
        use crate::config::PackMode;
        let v = MenuView { packs: vec![("gmail".into(), "Gmail".into(), PackMode::Auto), ("drive".into(), "Drive".into(), PackMode::Off)], ..view() };
        let t = tools(&v);
        let row = t.iter().find_map(|e| match e {
            Entry::Setting { key, control, row, .. } if key == "pack.gmail" => Some((control.clone(), row.as_ref().clone())),
            _ => None,
        }).expect("a row for gmail");
        assert_eq!(row.0, Some(trayui::model::Control::Segments));
        let Entry::Sub { label, items, .. } = row.1 else { panic!("{row:?}") };
        assert_eq!(label, "Gmail");
        let modes: Vec<_> = items.iter().map(|i| match i {
            Entry::Item { checked, command, .. } => (*checked, command.clone()),
            _ => panic!(),
        }).collect();
        assert_eq!(modes, [
            (Some(false), Some(Command::PackMode("gmail".into(), "on"))),
            (Some(false), Some(Command::PackMode("gmail".into(), "off"))),
            (Some(true), None),
        ]);
        assert!(t.iter().any(|e| matches!(e, Entry::Setting { key, .. } if key == "pack.drive")));
    }

    /// The tab «Память»: a grammar of a mode that differs from the standard shows the lines it took away and the
    /// lines it added, and a file the model wrote has «Откатить» at its right end, one step back.
    #[test]
    fn the_memory_shows_a_changed_grammar_against_the_standard_and_undoes_a_write() {
        let d = tempfile::tempdir().unwrap();
        let (dir, standard) = (d.path().join("memory"), d.path().join("standard"));
        std::fs::create_dir_all(&standard).unwrap();
        std::fs::write(standard.join("tutor.md"), "call: hear.cmd.mode_tutor\n[[look]]\n").unwrap();
        let m = crate::memory::Memory::new(&dir, &standard, crate::config::Config::default().memory);
        m.remember("MEMORY.md", "", "- habits.md: how I work").unwrap();
        std::fs::create_dir_all(dir.join("grammar")).unwrap();
        std::fs::write(dir.join("grammar/tutor.md"), "call: hear.cmd.mode_tutor\n[[wait]]\n").unwrap();
        let rows = memory(&dir, &standard, "ru");
        // one undo for one write (the person saw two, 2026-12-02): on the card of the line it wrote, not on the file
        let index = rows.iter().find_map(|r| match r { Entry::Setting { row, .. } => match row.as_ref() {
            Entry::Item { label, action, .. } if label == "MEMORY.md" => Some(action.clone()), _ => None }, _ => None }).unwrap();
        assert!(index.is_none(), "the file row has no undo of its own: {rows:?}");
        let undos = rows.iter().filter(|r| matches!(r, Entry::Setting { buttons, row, .. }
            if buttons.iter().chain(match row.as_ref() { Entry::Item { action, .. } => action.as_ref(), _ => None }).any(|(_, c)| matches!(c, Command::MemoryUndo(_))))).count();
        assert_eq!(undos, 1, "{rows:?}");
        let at = rows.iter().position(|r| matches!(r, Entry::Setting { row, .. } if matches!(row.as_ref(), Entry::Item { label, .. } if label == "grammar/tutor.md"))).expect("the grammar row");
        assert!(matches!(&rows[at], Entry::Setting { about, .. } if about.contains("tutor")));
        assert!(matches!(&rows[at + 1], Entry::Text { label, .. } if label == "- [[look]]\n+ [[wait]]"), "{:?}", rows[at + 1]);
        crate::memory::undo(&dir, &dir.join("MEMORY.md")).unwrap();
        assert!(!dir.join("MEMORY.md").exists(), "a file the write made goes again");
    }
}
