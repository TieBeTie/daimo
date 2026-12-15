//! A look at the main window of Daimo without starting it: the bar of tabs (Чат, Команды, Память, Инструменты), the
//! column of chats with the model and the gear at its bottom, the chat of sample messages by their parts (the person's
//! bubble under the chips of the screen and the prefix, replies with cards of all three groups and their results), the
//! text field with the button of the chat's app, the commands as cards of Daimo's tools and of the assistant's own,
//! drawn in the words of the locale and the dark palette of the standard config.
//! `cargo run -p trayui --example main_window [-- en]`; the window stays until its cross or Escape.

use trayui::model::{Act, Card, Chip, CommandCard, Control, Entry, Group, Icon, Piece, Section, Slide, Tab, Token, Window};
use windows_sys::Win32::UI::WindowsAndMessaging::{DispatchMessageW, GetMessageW, TranslateMessage, MSG};

#[derive(Debug, Clone, PartialEq)]
struct Cmd(Icon);
impl Act for Cmd {
    fn closes_menu(&self) -> bool {
        false
    }
    fn icon(&self) -> Icon {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct None_;
impl Slide for None_ {
    type Act = Cmd;
    fn text(&self, value: i32) -> String {
        value.to_string()
    }
    fn command(&self, _: i32) -> Cmd {
        Cmd(Icon::Plus)
    }
}

type Row = Entry<Cmd, None_>;

/// A row with a grey line under it, as the app builds them.
fn line(key: &str, about: &str, label: &str, command: Option<Cmd>, action: Option<(String, Cmd)>) -> Row {
    let row = Entry::Item { label: label.into(), checked: None, enabled: true, command, action };
    Entry::Setting { key: key.into(), about: about.into(), control: None, row: Box::new(row), buttons: Vec::new() }
}

/// A marker as coloured pieces, the way the app's main_window::syntax lays it out.
fn syntax(name: &str, args: &[(&str, bool)], sep: &str) -> Vec<(Token, String)> {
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
        out.push((Token::Arg, arg.to_string()));
        if !required {
            out.push((Token::Bracket, "]".into()));
        }
    }
    out.push((Token::Bracket, "]]".into()));
    out
}

fn window(lang: &str) -> Window<Cmd, None_> {
    let s = trayui::locale::strings(lang);
    let t = |key: &str| s.t(key);
    // the person's words as the main bubble, the screen and the shared prefix as chips that fold their whole text
    let said = |words: &str, screen: Option<&str>| {
        let mut chips = Vec::new();
        if let Some(place) = screen {
            let full = format!("[screen: file C:/vault/{place}]\n[windows: *note - Vault - Obsidian 1.15.0 @ 0,0 1280x1400]");
            chips.push(Chip::text(Icon::Interface, format!("{} · Obsidian · {place}", t("part.screen")), full));
        }
        let prefix = "[Reminder, not from the user: you are the voice assistant. Short, plain, spoken.]";
        chips.push(Chip::text(Icon::Log, t("part.reminder"), prefix.into()));
        Entry::Message { person: true, chips, pieces: vec![Piece::Text(words.into())] }
    };
    let card = |icon: Icon, label: String, result: Option<String>, group: Group| Piece::Card(Card { icon, label, result, group, command: Some(Cmd(icon)), ..Card::default() });
    let reply = |pieces: Vec<Piece<Cmd>>| Entry::Message { person: false, chips: Vec::new(), pieces };
    let chat = vec![
        said("Поправь порядок осей в rope.py, там шаг по высоте перепутан с шагом по ширине.", Some("rope.py:42")),
        reply(vec![
            Piece::Text("Посмотрел rope.py. Частоты высоты и ширины стоят наоборот.".into()),
            card(Icon::Path, format!("{} · rope.py:42", t("command.goto.title")), None, Group::Place),
            card(Icon::Wrench, t("own.Read.title"), Some("rope.py · 120".into()), Group::Own),
            card(Icon::Pencil, format!("{} · rope.py", t("command.edit.title")), Some(format!("{} · rope.py:42", t("tool.edit"))), Group::Daimo),
            Piece::Text("Меняю местами две строки и запускаю тест.".into()),
            card(Icon::Terminal, format!("{} · cargo test", t("command.run.title")), Some(format!("{} · {}", t("tool.done"), s.f("tool.exit", &["0"]))), Group::Daimo),
        ]),
        said("И сделай голос потише.", None),
        reply(vec![
            card(Icon::Gear, format!("{} · volume_percent = 80", t("command.set.title")), Some(t("tool.setting")), Group::Place),
            Piece::Text("Тест прошёл. Голос тише.".into()),
        ]),
    ];
    // the column of chats as the app builds it: the title, and under it the day, the provider and the model; the
    // button beside the field opens the chat on the page in the app of its provider, none for the own model
    // the model under the field, the «⋯» of a row and its microphone, lit on the voice chat
    let model = |words: &str| Some((words.to_string(), Cmd(Icon::Brain)));
    let chat_of = |id: &str, title: &str, about: String, shown: bool, rows: Vec<Row>, picker: Option<(String, Cmd)>, voiced: bool| Section {
        id: id.into(),
        icon: Icon::Chat,
        label: title.into(),
        rows,
        chat: Some(trayui::model::ChatSection {
            about, open: (!shown).then(|| Cmd(Icon::Chat)), older: None, shown, band: picker.into_iter().collect(),
            handoff: id.starts_with("codex").then(|| ("Открыть в Codex".to_string(), Cmd(Icon::External))),
            menu: Some(Cmd(Icon::Wait)), voiced, voice: (!voiced).then(|| Cmd(Icon::Mic)),
        }),
    };
    let chats = vec![
        chat_of("codex:a", "Порядок осей в rope.py", "28.11 00:41 · Codex · gpt-6.1".into(), true, chat, model("GPT 6.1 · high"), true),
        chat_of("claude:b", "RoPE 3D", "28.11 00:12 · Claude · Opus".into(), false, Vec::new(), model("Opus 5.5"), false),
        chat_of("api:c", "Почта", format!("27.11 21:40 · {} · qwen3.5-4b", t("main.provider.api")), false, Vec::new(), model("qwen3.5-4b"), false),
    ];
    // the commands: cards of Daimo's tools and grammar, and the assistant's own tools by provider
    let components = "assistant, ear, mouth, interface, feedback";
    let command = |name: &str, args: &[(&str, bool)], sep: &str, group: Group| {
        Entry::Command(CommandCard {
            name: t(&format!("command.{name}.title")),
            about: s.f(&format!("command.{name}"), &[components]),
            syntax: syntax(name, args, sep),
            example: s.f("main.example", &[&t(&format!("command.{name}.example"))]),
            args: args.iter().map(|(a, _)| (a.to_string(), s.f(&format!("command.{name}.arg.{a}"), &[components]))).collect(),
            group,
        })
    };
    let daimo = vec![
        command("read", &[("path", true), ("start", false), ("count", false)], " | ", Group::Daimo),
        command("search", &[("query", true), ("path", false), ("context", false)], " | ", Group::Daimo),
        command("edit", &[("path", true), ("old", true), ("new", true)], " | ", Group::Daimo),
        command("run", &[("command", true), ("yes", false)], " | ", Group::Daimo),
        command("goto", &[("app", true), ("place", false)], " | ", Group::Place),
        command("set", &[("key", true), ("value", false)], " = ", Group::Place),
        command("hint", &[("text", true), ("button", false)], " | ", Group::Place),
        command("look", &[], " | ", Group::Daimo),
    ];
    let own_card = |tool: &str| {
        Entry::Command(CommandCard { name: t(&format!("own.{tool}.title")), about: t(&format!("own.{tool}")), syntax: vec![(Token::Name, tool.to_string())], example: String::new(), args: Vec::new(), group: Group::Own })
    };
    let own = vec![
        Entry::Sub { label: "Claude".into(), items: ["Read", "Edit", "Bash"].into_iter().map(own_card).collect(), icon: None },
        Entry::Sub { label: "Codex".into(), items: ["shell", "apply_patch"].into_iter().map(own_card).collect(), icon: None },
    ];
    let memory = vec![
        line("memory", "Кандидаты в долгую память", "candidates.md", Some(Cmd(Icon::Log)), None),
        line("memory", "Сводка прошлого треда", "thread-brief.md", Some(Cmd(Icon::Log)), None),
        line("memory", "2026-11-27", "last_day.txt", Some(Cmd(Icon::Log)), None),
    ];
    let switch = |label: &str, on: bool| {
        let row = Entry::Item { label: format!("{label} · {}", t("menu.daimo_tools")), checked: Some(on), enabled: true, command: Some(Cmd(Icon::Chip)), action: None };
        Entry::Setting { key: "daimo_tools".into(), about: t("about.daimo_tools"), control: Some(Control::Switch), row: Box::new(row), buttons: Vec::new() }
    };
    let mut tool_rows = vec![switch("Claude", true), switch("Codex", false)];
    tool_rows.extend(["read", "search", "edit", "run"].iter().map(|x| line(x, &t(&format!("command.{x}")), &t(&format!("command.{x}.title")), None, None)));
    let tab = |id: &str, sections, input: Option<String>| Tab { id: id.into(), label: t(&format!("main.tab.{id}")), sections, input };
    Window {
        title: "Daimo".into(),
        tabs: vec![
            tab("chat", chats, Some(t("main.type_here"))),
            tab(
                "commands",
                vec![
                    Section { id: "daimo".into(), icon: Icon::Path, label: t("main.commands.daimo"), rows: daimo, chat: None },
                    Section { id: "own".into(), icon: Icon::Wrench, label: t("main.commands.own"), rows: own, chat: None },
                ],
                None,
            ),
            tab("memory", vec![Section { id: "memory".into(), icon: Icon::Log, label: t("main.tab.memory"), rows: memory, chat: None }], None),
            tab("tools", vec![Section { id: "tools".into(), icon: Icon::Chip, label: t("main.tab.tools"), rows: tool_rows, chat: None }], None),
        ],
        add: Some(Cmd(Icon::Plus)),
        bar: vec![
            trayui::model::BarButton { icon: Icon::Mic, on: true, command: Cmd(Icon::Mic), more: Some(Cmd(Icon::Gear)) },
            trayui::model::BarButton { icon: Icon::Headphones, on: true, command: Cmd(Icon::Headphones), more: Some(Cmd(Icon::Gear)) },
            trayui::model::BarButton { icon: Icon::Gear, on: true, command: Cmd(Icon::Gear), more: None },
        ],
    }
}

fn main() {
    let lang = std::env::args().nth(1).unwrap_or_else(|| "ru".into());
    let standard: serde_json::Value = serde_json::from_str(include_str!("../../../../voice/config.json")).expect("the standard config");
    let colors: trayui::theme::Colors = serde_json::from_value(standard["themes"]["dark"].clone()).expect("the dark palette");
    let collapse_after = standard["settings_window"]["collapse_after"].as_u64().expect("settings_window.collapse_after") as usize;
    let palette = trayui::theme::Palette::from_colors(&colors);
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let again = lang.clone();
    let refresh = Box::new(move || window(&again));
    trayui::popup::show_main(window(&lang), "chat", palette, tx, refresh, std::time::Duration::from_secs(1), collapse_after, lang.clone(), Box::new(|_line| Cmd(Icon::Chat)));
    let mut msg: MSG = unsafe { std::mem::zeroed() };
    while trayui::popup::main_open() && unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) } > 0 {
        unsafe {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        // what a click or Enter sent: the author sees it in the console the example runs in
        while let Ok(c) = rx.try_recv() {
            println!("{c:?}");
        }
    }
}
