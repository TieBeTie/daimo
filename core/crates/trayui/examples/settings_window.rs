//! A look at the window «Параметры» without starting Daimo: its column of sections and the page of each, every setting
//! expanded in place with its grey line and its control, drawn from sample data in the words of the locale and the
//! dark palette of the standard config.
//! `cargo run -p trayui --example settings_window [-- en]`; the window stays until its cross or Escape.

use trayui::model::{Act, Control, Entry, Icon, Section, Slide};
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
struct Percent;
impl Slide for Percent {
    type Act = Cmd;
    fn text(&self, value: i32) -> String {
        format!("{value}%")
    }
    fn command(&self, _: i32) -> Cmd {
        Cmd(Icon::Mouth)
    }
}

type Row = Entry<Cmd, Percent>;

fn pick(label: String, on: bool) -> Row {
    Entry::Item { label, checked: Some(on), enabled: !on, command: (!on).then_some(Cmd(Icon::Plus)), action: None }
}

fn group(label: String, items: Vec<Row>) -> Row {
    Entry::Sub { label, items, icon: None }
}

fn button(label: String, words: String, icon: Icon) -> Row {
    Entry::Item { label, checked: None, enabled: true, command: Some(Cmd(icon)), action: Some((words, Cmd(icon))) }
}

fn sections(lang: &str) -> Vec<Section<Cmd, Percent>> {
    let s = trayui::locale::strings(lang);
    // a setting as the app builds it: its row, the grey line of its key, the control of its kind of value
    let set = |key: &str, control: Option<Control>, row: Row| Entry::Setting { key: key.into(), about: s.t(&format!("about.{key}")), control, row: Box::new(row), buttons: Vec::new() };
    let account = |key: &str, about: String, row: Row| Entry::Setting { key: key.into(), about, control: None, row: Box::new(row), buttons: Vec::new() };
    let models = ["Sonnet 5.5", "Opus 5.5", "Haiku 5", "Fable 1"];
    let assistant = vec![
        account("claude", format!("{} · {}", s.t("account.answers"), s.t("account.signed_in")), Entry::Item {
            label: "Claude".into(), checked: Some(true), enabled: false, command: None, action: Some((s.t("menu.sign_out"), Cmd(Icon::SignOut))),
        }),
        account("codex", s.t("account.signed_out"), button("Codex".into(), s.t("menu.sign_in"), Icon::SignIn)),
        set("own_model", None, button(s.t("menu.own_model_add"), s.t("menu.add"), Icon::Plus)),
        group(s.t("menu.claude_params"), vec![
            set("model", Some(Control::Dropdown), group(s.t("menu.model"), models.iter().enumerate().map(|(i, m)| pick(m.to_string(), i == 0)).collect())),
            set("effort", Some(Control::Dropdown), group(s.t("menu.effort"), ["low", "medium", "high", "xhigh", "max"].iter().map(|e| pick(e.to_string(), *e == "medium")).collect())),
            set("autocompact", Some(Control::Dropdown), group(s.t("menu.autocompact"), ["auto", "200000", "300000"].iter().map(|a| pick(a.to_string(), *a == "300000")).collect())),

            set("daimo_tools", Some(Control::Switch), pick(s.t("menu.daimo_tools"), true)),
        ]),
        group(s.t("menu.own_model_params"), vec![
            set("base_url", Some(Control::Field), Entry::Field { label: s.t("api.base_url"), value: "http://localhost:1234/v1".into(), command: Cmd(Icon::Pencil) }),
            pick("qwen3.5-4b".into(), true),
            pick(s.f("api.text_only", &["gemma-3-1b"]), false),
            pick("llama-4-8b".into(), false),
            pick("mistral-small-4".into(), false),
            pick("phi-5".into(), false),
            pick("deepseek-v4-lite".into(), false),
            set("api_check", None, button(s.t("api.check"), s.t("api.check_button"), Icon::Plus)),
        ]),
    ];
    let ear = vec![
        group(s.f("menu.stt", &["Whisper (GPU)"]), vec![Entry::Item {
            label: s.f("model.row", &["Whisper large-v3-turbo", &s.f("size.gb", &["1,5"]), &s.f("size.mb", &["12,0"])]),
            checked: Some(true),
            enabled: true,
            command: None,
            action: Some((s.t("model.delete"), Cmd(Icon::Trash))),
        }]),
        set("input_device", Some(Control::Dropdown), group(s.t("menu.input_device"), vec![
            pick(s.t("menu.device_default"), true), pick("Microphone (Realtek)".into(), false), pick("Headset (USB)".into(), false),
        ])),
        group(s.t("menu.mic_processing"), vec![
            set("echo_cancel", Some(Control::Switch), pick(s.t("menu.echo"), true)),
            set("speaker_check", Some(Control::Switch), pick(s.t("menu.speaker"), false)),
        ]),
    ];
    let mouth = vec![
        set("tts", Some(Control::Dropdown), group(s.t("menu.voices"), vec![
            group(s.t("menu.voices_online"), vec![pick(s.t("voice.microsoft"), false)]),
            group(s.t("menu.voices_gpu"), vec![Entry::Item { label: s.t("menu.voices_gpu_none"), checked: None, enabled: false, command: None, action: None }]),
            group(s.t("menu.voices_local"), ["kseniya", "baya", "xenia", "aidar", "eugene"].iter().map(|v| pick(s.t(&format!("voice.{v}")), *v == "baya")).collect()),
        ])),
        set("output_device", Some(Control::Dropdown), group(s.t("menu.output_device"), vec![pick(s.t("menu.device_default"), true), pick("Speakers (Realtek)".into(), false)])),
        set("volume_percent", Some(Control::Slider), Entry::Slider { label: s.t("menu.volume"), value: 100, min: 0, max: 200, step: 1, slide: Percent }),
        set("rate_percent", Some(Control::Slider), Entry::Slider { label: s.t("menu.rate"), value: 10, min: -50, max: 100, step: 1, slide: Percent }),
        set("sound_volume", Some(Control::Slider), Entry::Slider { label: s.t("menu.sound_volume"), value: 40, min: 0, max: 100, step: 1, slide: Percent }),
        set("speech_chunking", Some(Control::Segments), group(s.t("menu.chunking"), vec![pick(s.t("chunking.drain"), true), pick(s.t("chunking.sentences"), false)])),
    ];
    let interface = vec![
        set("theme", Some(Control::Segments), group(s.t("menu.theme"), vec![pick(s.t("theme.auto"), false), pick(s.t("theme.light"), false), pick(s.t("theme.dark"), true)])),
        set("locale", Some(Control::Segments), group(s.t("menu.language"), vec![pick(s.t("language.ru"), lang != "en"), pick(s.t("language.en"), lang == "en")])),
        set("reset", None, button(s.t("reset.row"), s.t("reset.button"), Icon::Plus)),
    ];
    let feedback = vec![
        set("feedback", None, button(s.t("menu.feedback"), s.t("menu.feedback_button"), Icon::Feedback)),
        set("restart", None, Entry::Item { label: s.t("menu.restart_debug_on"), checked: None, enabled: true, command: Some(Cmd(Icon::Power)), action: Some((String::new(), Cmd(Icon::Log))) }),
    ];
    [("assistant", Icon::Brain, assistant), ("ear", Icon::Ear, ear), ("mouth", Icon::Mouth, mouth), ("interface", Icon::Interface, interface), ("feedback", Icon::Feedback, feedback)]
        .into_iter()
        .map(|(id, icon, rows)| Section { id: id.into(), icon, label: s.t(&format!("settings.{id}")), rows, chat: None })
        .collect()
}

fn main() {
    let lang = std::env::args().nth(1).unwrap_or_else(|| "ru".into());
    let standard: serde_json::Value = serde_json::from_str(include_str!("../../../../voice/config.json")).expect("the standard config");
    let colors: trayui::theme::Colors = serde_json::from_value(standard["themes"]["dark"].clone()).expect("the dark palette");
    let collapse_after = standard["settings_window"]["collapse_after"].as_u64().expect("settings_window.collapse_after") as usize;
    let palette = trayui::theme::Palette::from_colors(&colors);
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let again = lang.clone();
    let title = trayui::locale::strings(&lang).t("settings.title");
    let again_title = title.clone();
    let refresh = Box::new(move || (sections(&again), again_title.clone()));
    trayui::popup::show_settings(sections(&lang), "assistant", title, palette, tx, refresh, std::time::Duration::from_secs(1), collapse_after);
    let mut msg: MSG = unsafe { std::mem::zeroed() };
    while trayui::popup::settings_open() && unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) } > 0 {
        unsafe {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
