//! The icon's menu: the microphone, the conversation provider, the mode, who
//! recognises speech, the networks on the microphone, the conversation in the Claude app, switching off. Built as plain data from what the session
//! shows, so it is tested without a screen; ui.rs turns it into the tray menu and rebuilds it when it changes.

use crate::config::Choices;
use crate::ui::Command;

/// Every mode the program has; the config names those a build shows (config.json modes).
/// The debugging build opens its log at its start, where the sources are (the author restarted into it).
pub fn log_at_start(debug: bool, sources: bool) -> bool {
    debug && sources
}

/// Where a missing assistant is installed from: the pages of its makers (both answered 200 on 2026-11-24).
pub const CLAUDE_INSTALL: &str = "https://docs.claude.com/en/docs/claude-code/setup";
pub const CODEX_INSTALL: &str = "https://developers.openai.com/codex/cli";

/// What the menu shows; built again when this changes.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MenuView {
    pub mic_on: bool,
    /// Daimo's voice output is on (config.json voice_out): the headphones of the main window
    pub voice_out: bool,
    /// the models are in memory (F9 loads and unloads them all; the microphone alone is the click)
    pub models_on: bool,
    /// "tutor", "assistant" or "director"
    pub mode: String,
    /// the modes that may be picked, each with its name in the menu (modes.rs): the built-in ones, then the user's
    pub modes: Vec<(String, String)>,
    pub brain: String,
    /// Claude's model, effort and auto-compact window ("auto" or tokens) now, and what to offer instead
    pub model: String,
    pub effort: String,
    pub autocompact: String,
    /// how often the open menu reads its entries again, ms (config.json menu_refresh_ms)
    pub refresh_ms: u64,
    /// the share of the screen's height the open menu may take; taller, it scrolls (config.json menu_max_height)
    pub max_height: f32,
    /// the window «Параметры»: when a group folds, how many fixed choices stand side by side (config.json settings_window)
    pub window: crate::config::SettingsWindow,
    /// «Инструменты Daimo» of Claude and of Codex (config.json daimo_tools), for the tab of the tools
    pub claude_tools: bool,
    /// the connectors the answering provider can use: key, label and mode (config.json packs, pack_modes)
    pub packs: Vec<(String, String, crate::config::PackMode)>,
    pub codex_tools: bool,
    /// the tools of Daimo switched off one by one for the assistant that answers (config.json daimo_tool_off)
    pub tools_off: Vec<String>,
    /// the tool click and its eye for the assistant that answers: off, auto or on (Config::eye_use)
    pub click_mode: crate::config::PackMode,
    /// Daimo's plugins found installed here: browser, cursor, obsidian (plugins.rs, extension.rs)
    pub plugins_installed: Vec<String>,
    /// the notes folder (config.json workspace), where the files of the tool results are, and the memory folder
    pub workspace: String,
    pub memory: std::path::PathBuf,
    /// the standard grammars of the modes (voice/grammar): the tab «Память» shows a changed grammar against them
    pub memory_standard: std::path::PathBuf,
    /// «Память Daimo» (config.json memory.daimo), and the folder of the model's own memory shown when it is off
    pub memory_daimo: bool,
    pub model_memory: Option<std::path::PathBuf>,
    /// Codex's model and effort now (config.json codex.model, codex.effort)
    pub codex_model: String,
    pub codex_effort: String,
    /// the own model's name (config.json openai.model), its server, the models its check found, and whether a check
    /// runs now
    pub api_model: String,
    pub api_base_url: String,
    pub api_models: Vec<crate::own_model::Probed>,
    pub api_checking: bool,
    /// the servers of the own models, each with whether its key is there, and the check under way
    pub api_servers: Vec<(crate::own_model::Server, bool)>,
    pub api_progress: Option<crate::own_model::Checking>,
    /// «Инструменты Daimo» on for the assistant that answers now (config.json daimo_tools)
    pub daimo_tools: bool,
    pub choices: Choices,
    /// the language of the words ("ru", "en"): locale/*.json
    pub locale: String,
    /// "auto", "light" or "dark", and the palettes the popup is drawn with
    pub theme: String,
    pub themes: std::collections::BTreeMap<String, crate::theme::Colors>,
    /// the conversation in the Claude app (Remote Control), when it is connected
    pub remote: Option<String>,
    pub codex_thread: Option<String>,
    /// the speakers taken out of the microphone (DTLN-aec)
    pub echo_on: bool,
    /// only my voice sent (CAM++)
    pub speaker_on: bool,
    /// a print of my voice exists (voice_print::exists): «Только мой голос» may be switched on
    pub voice_print: bool,
    /// the programs of the assistants are on this computer (claude on PATH, codex where the tutor looks for it)
    pub claude_found: bool,
    pub codex_found: bool,
    /// whether the person is signed in to them (their credentials file is there)
    pub claude_signed_in: bool,
    pub codex_signed_in: bool,
    /// an assistant being installed now ("claude", "codex"): its row says so and waits
    pub installing: Option<&'static str>,
    /// a newer release fetched and ready ("v0.1.4"): a row at the top updates and restarts
    pub update: Option<String>,
    /// the recognition engine: "whisper" (on the video card), "whisper-cpu" (on the processor) or "parakeet"
    pub stt: String,
    /// the language of recognition (config.json language)
    pub language: String,
    /// the local models of recognition, measured when the menu is built (local_models.rs), and the one whose delete waits
    /// for «да»
    pub ear_models: Vec<crate::local_models::ModelRow>,
    /// the models of the voice with files of their own (Silero), as rows of a model
    pub mouth_models: Vec<crate::local_models::ModelRow>,
    /// the model that finds where to click now (eye.rs), and the models of «Глаз», as rows of a model
    pub eye: String,
    pub eye_models: Vec<crate::local_models::ModelRow>,
    /// the table of models of config.json `models`: the choices of recognition and of the voice
    pub models: crate::local_models::Models,
    pub confirm_delete: Option<String>,
    /// «Сбросить настройки» was pressed: its question waits for «да» or «нет»
    pub confirm_reset: bool,
    /// a ready update is applied without a question (config.json silent_update), and the installed versions, newest
    /// first (update::history)
    pub silent_update: bool,
    /// the book of complaints writes its notes for the author (config.json complaint_book), every complaint_every_s
    pub complaint_book: bool,
    /// Daimo may be cut in by voice (config.json barge_in); off, only a tap of the left Ctrl cuts it in
    pub barge_in: bool,
    /// the end of a phrase (config.json smart_turn, turn_wait_ms and the range of its slider)
    pub smart_turn: bool,
    pub turn_wait_ms: i32,
    pub turn_wait_range_ms: (i32, i32),
    /// the browser chosen (config.json browser, empty: the default) and its profile, and the browsers here with theirs
    pub browser: String,
    pub browser_profile: String,
    pub browsers: Vec<(String, Vec<(String, String)>)>,
    /// Claude's Remote Control (config.json remote_control), what the model may do without asking (permission_mode)
    /// and the model that draws (draw_model, empty: the chat's model)
    pub remote_control: bool,
    pub permission_mode: String,
    pub draw_model: String,
    pub complaint_every_s: i32,
    /// what goes to the author now: "text", "numbers" or "off" (journal::share)
    pub share: String,
    pub versions: Vec<crate::update::Installed>,
    /// where the check of the releases stands, in words (update::Status::words); empty before the first one
    pub update_status: String,
    /// the version running (Cargo version), the releases of GitHub newest first (update::RELEASES), and where the
    /// update stands now (update::status)
    pub version: String,
    pub releases: Vec<crate::update::Listed>,
    pub update_now: crate::update::Status,
    /// the column of the main window: the chats of every provider (chats::list), the id of the open one, the chat the
    /// page shows when it is not the open one (chats::key, while it opens), how many pages of its history are shown,
    /// and the sizes of the column and the pages (config.json main_window)
    pub chat_list: Vec<crate::chats::Listed>,
    pub chat_id: String,
    pub chat_shown: Option<String>,
    /// the chat voice and recognition go to (chats::key, main_window::NEW for the new chat not started yet), None: the
    /// open one; the new chat not started yet; and when the open chat was started in this run (journal::now, 0: the
    /// first chat of the run), so that a new chat without a file shows the journal from then on
    pub voice_chat: Option<String>,
    pub new_chat: Option<crate::chats::Draft>,
    pub chat_since: f64,
    pub chat_pages: usize,
    pub chat_cuts: std::collections::HashMap<String, crate::main_window::ScreenCut>,
    pub main: crate::config::MainWindow,
    /// the voice that reads aloud: "microsoft" (online) when empty or named so; local models are not wired in yet
    pub tts: String,
    /// the loudness of the voice, percent of the recording (config.json volume_percent)
    pub volume: u32,
    /// the speed of the voice, percent over the recording (config.json rate_percent)
    pub rate: i32,
    /// the head of each Zoey sentence up to its first sound above this is cut, dB below full scale (phonon_head_db)
    pub phonon_head_db: i32,
    /// the microphones and the speakers of the computer, and the ones chosen (None: the default of Windows)
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
    pub mic_device: Option<String>,
    pub speaker_device: Option<String>,
    /// the least and most of the two sliders, percent (config.json volume_range, speed_range)
    pub volume_range: (i32, i32),
    pub rate_range: (i32, i32),
    /// the loudness of the interface sounds, percent of the recording (config.json sound_volume), and its slider's range
    pub sounds: i32,
    pub sounds_range: (i32, i32),
    /// how the answer is voiced: "first_then_rest" (the pieces that came meanwhile are voiced whole) or "sentences"
    pub chunking: String,
    /// the English model Phonon is installed, and English sentences go to it while a local voice is chosen
    pub phonon_available: bool,
    pub phonon_on: bool,
    /// this build runs Zoey on the card and its CUDA libraries are here
    pub phonon_card_possible: bool,
    /// Zoey is chosen on the card (config.json phonon_card): Daimo puts her there while the card is free
    pub phonon_card: bool,
    /// this build has the debugging tools (cargo feature debug)
    pub debug: bool,
    /// the other build is there to restart into
    pub other_built: bool,
    /// the sources are beside the program (the author's machine): only there can the other build be built
    pub sources: bool,
    /// the other build is being built right now (the restart item waits for it)
    pub building: bool,
}

/// The rows of the tutor's menu, drawn by the shared popup (trayui), which the installer uses too.
pub type Entry = trayui::model::Entry<Command, Slide>;

impl trayui::model::Slide for Slide {
    type Act = Command;
    fn text(&self, value: i32) -> String {
        Slide::text(*self, value)
    }
    fn command(&self, value: i32) -> Command {
        Slide::command(*self, value)
    }
}

fn item(label: &str, command: Command) -> Entry {
    Entry::Item { label: label.into(), checked: None, enabled: true, command: Some(command), action: None }
}

fn check(label: &str, on: bool, command: Option<Command>) -> Entry {
    Entry::Item { label: label.into(), checked: Some(on), enabled: command.is_some() || on, command, action: None }
}

/// A row of the window «Параметры» (docs/code.md): `row` with its grey line, `about.KEY` of the locale, and the control
/// of the kind of its value. A key of `[[set]]` takes what it accepts from the schema (settings.rs), so the window and
/// the model never drift apart; a row outside the schema says here what it accepts (None: its action is a button).
fn setting(v: &MenuView, key: &str, outside: Option<crate::settings::Allowed>, row: Entry) -> Entry {
    let s = crate::locale::strings(&v.locale);
    let allowed = crate::settings::find(key, v).map(|k| k.allowed).or(outside);
    Entry::Setting {
        key: key.into(),
        about: s.t(&format!("about.{key}")),
        control: allowed.map(|a| crate::settings::control(&a, v.window.segments_max)),
        row: Box::new(row),
        buttons: Vec::new(),
    }
}

/// What a choice of rows accepts: the values its rows set, a list that grows with the computer or the config.
fn listed(values: impl IntoIterator<Item = String>) -> Option<crate::settings::Allowed> {
    Some(crate::settings::Allowed::List(values.into_iter().collect()))
}

/// A size in the units of the language: bytes, then kilo-, mega- and gigabytes by powers of 1024, one decimal.
pub fn size_text(bytes: u64, locale: &str) -> String {
    let s = crate::locale::strings(locale);
    let units = ["size.kb", "size.mb", "size.gb"];
    let (mut value, mut unit) = (bytes as f64, None);
    for key in units {
        if value < 1024.0 {
            break;
        }
        value /= 1024.0;
        unit = Some(key);
    }
    match unit {
        None => s.f("size.b", &[&bytes.to_string()]),
        Some(key) => s.f(key, &[&format!("{value:.1}").replace('.', &s.t("size.point"))]),
    }
}

/// The rows of a group of local models (local_models.rs), for «Ухо» now and «Рот» later, in the short menu or the
/// settings window alike: one row each with its two sizes, a click that starts it, a delete at its right end, and
/// under the row whose delete was asked the question with the sizes (a loaded model is unloaded first).
pub fn model_rows(rows: &[crate::local_models::ModelRow], confirm: Option<&str>, locale: &str) -> Vec<Entry> {
    let s = crate::locale::strings(locale);
    let mut out = Vec::new();
    for row in rows {
        if let Some(address) = &row.address {
            // a server: nothing of it on this disk to delete or install, a click chooses it
            let command = (!row.loaded).then(|| Command::ModelStart(row.id.clone()));
            out.push(Entry::Item { label: format!("{} ({address})", row.label), checked: Some(row.active), enabled: command.is_some() || row.active, command, action: None });
            continue;
        }
        let (files, cache) = (size_text(row.files_bytes, locale), size_text(row.cache_bytes, locale));
        let label = if row.installed || row.files_bytes + row.cache_bytes > 0 {
            s.f("model.row", &[&row.label, &files, &cache])
        } else {
            row.label.clone()
        };
        let action = if row.installing {
            (s.t("model.installing"), Command::Nothing)
        } else if row.installed {
            (s.t("model.delete"), Command::ModelDelete(row.id.clone()))
        } else {
            (s.t("model.not_installed"), Command::ModelInstall(row.id.clone()))
        };
        let command = if row.installing {
            None
        } else if !row.installed {
            Some(Command::ModelInstall(row.id.clone()))
        } else {
            (!row.loaded).then(|| Command::ModelStart(row.id.clone()))
        };
        // a missing model is never shown checked, even when it is the one chosen
        let checked = row.active && row.installed && !row.installing;
        out.push(Entry::Item { label, checked: Some(checked), enabled: command.is_some() || checked, command, action: Some(action) });
        if confirm == Some(row.id.as_str()) && row.installed {
            if row.loaded {
                out.push(Entry::Text { label: s.f("model.delete_loaded", &[&row.label]), icon: None });
                out.push(item(&s.t("model.unload"), Command::Toggle));
            } else {
                out.push(Entry::Text { label: s.f("model.delete_ask", &[&row.label, &files, &cache]), icon: None });
                out.push(item(&s.t("model.delete_yes"), Command::ModelDeleteYes(row.id.clone())));
            }
            out.push(item(&s.t("model.keep"), Command::ModelDeleteNo));
        }
    }
    out
}

/// The rows of the own models: each server by its address with the models its check found (each a choice, a model
/// without tool calling marked so); a server under check shows every model it names at once, each waiting until it
/// answers, and one that fails leaves the list; a server without its key says so. Then «check again», which waits
/// while a check runs. A server is added by the plus of the assistants.
pub fn own_model_rows(v: &MenuView) -> Vec<Entry> {
    use crate::own_model::Check;
    let s = crate::locale::strings(&v.locale);
    let mut rows = Vec::new();
    if v.api_servers.is_empty() {
        return vec![Entry::Text { label: s.t("api.none_yet"), icon: None }];
    }
    let mut servers: Vec<_> = v.api_servers.iter().collect();
    servers.sort_by(|(a, _), (b, _)| a.base_url.cmp(&b.base_url));
    for (server, key) in servers {
        let mut items = Vec::new();
        match v.api_progress.as_ref().filter(|c| c.base_url == server.base_url) {
            Some(c) => {
                let mut models: Vec<_> = c.models.iter().collect();
                models.sort_by_cached_key(|(id, _)| (id.to_lowercase(), id.as_str()));
                for (id, state) in models {
                    items.push(match state {
                        Check::Waiting => Entry::Item { label: id.clone(), checked: None, enabled: false, command: None, action: Some((s.t("api.checking"), Command::Nothing)) },
                        Check::Text => check(&s.f("api.text_only", &[id]), false, None),
                        Check::Tools => check(id, false, None),
                    });
                }
            }
            None => {
                let mut models: Vec<_> = server.models.iter().collect();
                models.sort_by_cached_key(|m| (m.id.to_lowercase(), &m.id));
                for m in models {
                    let label = if m.tools { m.id.clone() } else { s.f("api.text_only", &[&m.id]) };
                    let on = v.api_model == m.id && v.api_base_url == server.base_url;
                    items.push(check(&label, on, (!on).then(|| Command::ApiModel(server.base_url.clone(), m.id.clone()))));
                }
                if server.models.is_empty() {
                    items.push(Entry::Text { label: s.t("api.none"), icon: None });
                }
            }
        }
        if !key {
            items.push(Entry::Text { label: s.t("api.no_key"), icon: None });
        }
        rows.push(Entry::Sub { icon: None, label: server.base_url.clone(), items });
    }
    let again = if v.api_checking {
        Entry::Item { label: s.t("api.check"), checked: None, enabled: false, command: None, action: Some((s.t("api.checking"), Command::Nothing)) }
    } else {
        Entry::Item { label: s.t("api.check"), checked: None, enabled: true, command: Some(Command::OwnModelCheck), action: Some((s.t("api.check_button"), Command::OwnModelCheck)) }
    };
    rows.push(setting(v, "api_check", None, again));
    rows
}

/// The name of the model that answers now, as the menu labels it: the bottom of the column of the main window.
pub fn model_name(v: &MenuView) -> String {
    match v.brain.as_str() {
        "codex" => v.choices.codex_models.iter().find(|c| c.id == v.codex_model).map_or(v.codex_model.clone(), |c| c.label.clone()),
        "api" => v.api_model.clone(),
        _ => v.choices.models.iter().find(|c| c.id == v.model).map_or(v.model.clone(), |c| c.label.clone()),
    }
}

/// The name of the mode that is on, as its mode.json names it.
fn mode_title(v: &MenuView) -> String {
    v.modes.iter().find(|(id, _)| *id == v.mode).map_or_else(|| v.mode.clone(), |(_, title)| title.clone())
}

/// The second line of the header: who answers and how, e.g. "Sonnet 5.5 · medium · Сократ".
pub fn subtitle(v: &MenuView) -> String {
    let mode = mode_title(v);
    if v.brain == "codex" {
        let model = v
            .choices
            .codex_models
            .iter()
            .find(|c| c.id == v.codex_model)
            .map_or(v.codex_model.as_str(), |c| c.label.as_str());
        return ["Codex", model, v.codex_effort.as_str(), mode.as_str()]
            .into_iter()
            .filter(|p| !p.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
    }
    if v.brain == "api" {
        return ["API", v.api_model.as_str(), mode.as_str()]
            .into_iter()
            .filter(|p| !p.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
    }
    let model = v.choices.models.iter().find(|c| c.id == v.model).map_or(v.model.as_str(), |c| c.label.as_str());
    [model, v.effort.as_str(), mode.as_str()].into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" · ")
}

/// The sliders move by one percent, the unit their value is shown in: to the eye they glide.
const SLIDER_STEP: i32 = 1;

/// A group of devices: "label: the one on", the default of Windows first, then each device by its name; the one on
/// is checked and not offered again.
fn devices(
    label: &str,
    default: &str,
    names: &[String],
    chosen: &Option<String>,
    pick: fn(Option<String>) -> Command,
) -> Entry {
    let on = chosen.as_ref().filter(|c| names.contains(c));
    let mut items = vec![check(default, on.is_none(), on.is_some().then(|| pick(None)))];
    for n in names {
        let is_on = on == Some(n);
        items.push(check(n, is_on, (!is_on).then(|| pick(Some(n.clone())))));
    }
    Entry::Sub { icon: None, label: label.into(), items }
}

/// The names the devices of a list are set by: the default of Windows, then each by its name.
fn device_values(names: &[String]) -> Option<crate::settings::Allowed> {
    listed(std::iter::once("default".to_string()).chain(names.iter().cloned()))
}

/// What a slider of the menu sets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slide {
    /// the loudness of the voice, percent of the recording
    Volume,
    /// the speed of the voice, percent faster (+) or slower (−) than the recording
    Rate,
    /// the loudness of the interface sounds, percent of their recording
    Sounds,
    /// a key of the settings with a range, changed in the hint of its change (ui::setting_hint)
    Setting(&'static str),
}

impl Slide {
    /// The command sent when the slider is let go at `value`.
    pub fn command(self, value: i32) -> Command {
        match self {
            Slide::Volume => Command::Volume(value.max(0) as u32),
            Slide::Rate => Command::Rate(value),
            Slide::Sounds => Command::SoundVolume(value.max(0) as u32),
            Slide::Setting(key) => Command::EditSetting(key, value.to_string()),
        }
    }

    /// The value as the slider shows it beside its track.
    pub fn text(self, value: i32) -> String {
        match self {
            Slide::Volume | Slide::Sounds => format!("{value}%"),
            Slide::Setting("rate_percent") => Slide::Rate.text(value),
            Slide::Setting("turn_wait_ms") => format!("{:.1} s", f64::from(value) / 1000.0),
            Slide::Setting("complaint_every_s") => format!("{value} s"),
            Slide::Setting(_) => format!("{value}%"),
            Slide::Rate if value > 0 => format!("+{value}%"),
            Slide::Rate if value < 0 => format!("−{}%", -value),
            Slide::Rate => "0%".into(),
        }
    }
}

/// A kind of chat by its name as the program keeps it: "claude", "codex" or "api" (anything else is Claude).
pub fn provider_static(name: &str) -> &'static str {
    match name {
        "codex" => "codex",
        "api" => "api",
        _ => "claude",
    }
}

pub fn codex_thread_url(id: &str) -> Option<String> {
    let mut parts = id.split('-');
    let valid = [8, 4, 4, 4, 12].into_iter().all(|len| {
        parts.next().is_some_and(|part| part.len() == len && part.bytes().all(|b| b.is_ascii_hexdigit()))
    }) && parts.next().is_none();
    valid.then(|| format!("codex://threads/{id}"))
}

/// The short menu by the clock: only what is needed at any second (the author's layout of 2026-11-27). The rest is
/// in the window «Параметры» ([`settings`]), built from the same rows.
pub fn entries(v: &MenuView) -> Vec<Entry> {
    let s = crate::locale::strings(&v.locale);
    // no row for the microphone: the click on the icon closes only it, the models stay loaded (author, 2026-11-30)
    let mut out = Vec::new();
    if let Some(tag) = &v.update {
        // fetched already: one click applies it and Daimo comes back in a few seconds, the settings kept
        out.push(Entry::Item {
            label: s.f("menu.update", &[tag]),
            checked: None,
            enabled: true,
            command: Some(Command::Update),
            action: Some((String::new(), Command::Update)),
        });
        out.push(Entry::Separator);
    }
    // the mode that is on is not switched again: that would start a new conversation; only the modes of the config
    let modes: Vec<Entry> = v
        .modes
        .iter()
        .map(|(mode, title)| check(title, v.mode == *mode, (v.mode != *mode).then(|| Command::Mode(mode.clone()))))
        .collect();
    let now = mode_title(v);
    if v.modes.len() > 1 {
        out.push(Entry::Sub { icon: Some(trayui::model::Icon::Person), label: s.f("menu.mode", &[&now]), items: modes });
    }
    // the main window of Daimo; the chat of the model in its app opens from there
    out.push(item(&s.t("menu.open_chat"), Command::OpenMain));
    out.push(Entry::Separator);
    // F9, said plainly: the models leave the card and the memory, or come back
    out.push(item(&s.t(if v.models_on { "menu.models_off" } else { "menu.models_on" }), Command::Toggle));
    out.push(item(&s.t("menu.params"), Command::Settings(SECTIONS[0])));
    out.push(item(&s.t("menu.quit"), Command::Quit));
    out
}

/// The sections of the window «Параметры», in their order, with their icons: the next level of anchors under the
/// menu (docs/code.md). They hold what belongs to the computer and the room: the accounts, the microphone and the
/// speakers with their loudness, the interface, the feedback.
pub const SECTIONS: [&str; 5] = ["assistant", "ear", "mouth", "interface", "feedback"];

/// The sections of a chat's own settings, under its tools in the main window (chat_config, 2026-12-14): who it is, what
/// it is heard with, what it is voiced with, and the eye. A new chat goes on with those of the chat before.
pub const CHAT_SECTIONS: [&str; 4] = ["assistant", "ear", "mouth", "eye"];

/// A section of the window: its rows are the same `Entry` as the menu's, so a row moves between them unchanged.
pub type Section = trayui::model::Section<Command, Slide>;

fn section_of(v: &MenuView, id: &str, rows: Vec<Entry>) -> Section {
    use trayui::model::Icon;
    let icon = match id {
        "assistant" => Icon::Brain,
        "ear" => Icon::Mic,
        "mouth" => Icon::Headphones,
        "eye" => Icon::Eye,
        "interface" => Icon::Interface,
        _ => Icon::Feedback,
    };
    Section { id: id.to_string(), icon, label: crate::locale::strings(&v.locale).t(&format!("settings.{id}")), rows, chat: None }
}

/// The window «Параметры»: a narrow column of sections, the rows of the chosen one at the right.
pub fn settings(v: &MenuView) -> Vec<Section> {
    SECTIONS
        .iter()
        .map(|&id| {
            let rows = match id {
                "assistant" => assistant_rows(v),
                "ear" => ear_rows(v),
                "mouth" => mouth_rows(v),
                "interface" => interface_rows(v),
                _ => feedback_rows(v),
            };
            section_of(v, id, rows)
        })
        .collect()
}

/// A chat's own settings, as sections of the page of its tools: the same rows and commands as «Параметры» has, so a
/// row moves between the two unchanged. A section with nothing to choose is left out.
pub fn chat_sections(v: &MenuView) -> Vec<Section> {
    CHAT_SECTIONS
        .iter()
        .map(|&id| {
            let rows = match id {
                "assistant" => assistant_chat_rows(v),
                "ear" => ear_chat_rows(v),
                "mouth" => mouth_chat_rows(v),
                _ => eye_rows(v),
            };
            section_of(v, id, rows)
        })
        .filter(|x| !x.rows.is_empty())
        .collect()
}

/// «Ассистент»: who answers (Claude, Codex, the own model, the plus that adds one), the settings of the one that
/// answers, and the own model.
/// Who the chat is: its mode, a list, since the modes grow with the folder of the person's modes, which its sign
/// opens. The model and the effort of a chat are picked beside its field (main_window::picker).
fn assistant_chat_rows(v: &MenuView) -> Vec<Entry> {
    let s = crate::locale::strings(&v.locale);
    let mut rows = Vec::new();
    if v.modes.len() > 1 {
        let modes = v.modes.iter().map(|(mode, title)| check(title, v.mode == *mode, (v.mode != *mode).then(|| Command::Mode(mode.clone())))).collect();
        let mut mode = setting(v, "mode", None, Entry::Sub { label: s.t("settings.mode"), items: modes, icon: None });
        if let Entry::Setting { buttons, .. } = &mut mode {
            buttons.push((String::new(), Command::OpenModes));
        }
        rows.push(mode);
    }
    rows
}

fn assistant_rows(v: &MenuView) -> Vec<Entry> {
    let s = crate::locale::strings(&v.locale);
    let mut rows = Vec::new();
    // an own model shows in the list once it is set up (its model named); the plus below sets one up
    let own = format!("API · {}", v.api_model);
    let mut list = vec![("claude", "Claude"), ("codex", "Codex")];
    if !v.api_model.is_empty() {
        list.push(("api", own.as_str()));
    }
    let mut assistants: Vec<Entry> = list
        .into_iter()
        .map(|(brain, label)| {
            let active = v.brain == brain;
            // one row each, its action at the right end: install a missing program, sign in or out of a present one,
            // in a window of its own (the tutor never signs in itself)
            let (found, signed) = match brain {
                "claude" => (v.claude_found, v.claude_signed_in),
                "codex" => (v.codex_found, v.codex_signed_in),
                _ => (true, true),
            };
            let (action, state) = match brain {
                "claude" | "codex" => {
                    // the page stays for the docs, the row installs in the background
                    let _page = if brain == "claude" { CLAUDE_INSTALL } else { CODEX_INSTALL };
                    let (action, state) = if v.installing == Some(brain) {
                        ((s.t("menu.installing"), Command::Nothing), "account.installing")
                    } else if !found {
                        ((s.t("menu.install"), Command::Install(brain)), "account.missing")
                    } else if signed {
                        ((s.t("menu.sign_out"), Command::SignOut(brain)), "account.signed_in")
                    } else {
                        ((s.t("menu.sign_in"), Command::SignIn(brain)), "account.signed_out")
                    };
                    (Some(action), s.t(state))
                }
                _ => (None, s.t("about.api")),
            };
            // the grey line says the state, and who answers now
            let about = if active && found { format!("{} · {state}", s.t("account.answers")) } else { state };
            // a missing program: a click on the row installs it (the menu stays and shows «устанавливается»)
            let command = match &action {
                Some((_, Command::Install(b))) => Some(Command::Install(b)),
                Some((_, Command::Nothing)) => None,
                _ => (!active).then_some(Command::Brain(brain)),
            };
            // a missing program is never shown checked, even when it is the one chosen
            let checked = Some(active && !matches!(&action, Some((_, Command::Install(_) | Command::Nothing))));
            let row = Entry::Item {
                label: label.into(),
                checked,
                enabled: command.is_some() && (!active || matches!(command, Some(Command::Install(_)))),
                command,
                action,
            };
            Entry::Setting { key: brain.into(), about, control: None, row: Box::new(row), buttons: Vec::new() }
        })
        .collect();
    // the own model is added on a button, as the other actions of the list
    let add = Entry::Item {
        label: s.t("menu.own_model_add"),
        checked: None,
        enabled: true,
        command: Some(Command::OwnModel),
        action: Some((s.t("menu.add"), Command::OwnModel)),
    };
    assistants.push(setting(v, "own_model", None, add));
    rows.extend(assistants);
    let c = &v.choices;
    if v.brain == "claude" {
        let picks = |label: &str, key: &'static str, now: &str, options: &[crate::config::Choice]| Entry::Sub {
            icon: None,
            label: label.into(),
            items: options
                .iter()
                .map(|o| {
                    let on = o.id == now;
                    check(&o.label, on, (!on).then(|| Command::Claude(key, o.id.clone())))
                })
                .collect(),
        };
        let ids = |options: &[crate::config::Choice]| listed(options.iter().map(|o| o.id.clone()));
        // the model and the effort belong to the chat: picked beside its field (main_window::picker, 2026-11-29)
        let mut items = Vec::new();
        if !c.autocompact.is_empty() {
            items.push(setting(v, "autocompact", ids(&c.autocompact), picks(&s.t("menu.autocompact"), "autocompact", &v.autocompact, &c.autocompact)));
        }
        items.push(setting(v, "daimo_tools", Some(crate::settings::Allowed::Switch), check(&s.t("menu.daimo_tools"), v.daimo_tools, Some(Command::DaimoTools("claude")))));
        if !items.is_empty() {
            rows.push(Entry::Sub { icon: None, label: s.t("menu.claude_params"), items });
        }
    } else if v.brain == "codex" {
        // the model and the effort belong to the chat, picked beside its field (main_window::picker); the sign in or
        // out is on Codex's row: its group keeps only «Инструменты Daimo» (author, 2026-11-29)
        let items = vec![setting(v, "daimo_tools", Some(crate::settings::Allowed::Switch), check(&s.t("menu.daimo_tools"), v.daimo_tools, Some(Command::DaimoTools("codex"))))];
        rows.push(Entry::Sub { icon: None, label: s.t("menu.codex_params"), items });
    }
    rows.push(Entry::Sub { icon: None, label: s.t("menu.own_model_params"), items: own_model_rows(v) });
    rows
}

/// «Микрофон»: recognition with its model rows, the microphone, the processing of its sound.
/// The microphone and the room: the device, the echo of the speakers and the check of my voice.
fn ear_rows(v: &MenuView) -> Vec<Entry> {
    let s = crate::locale::strings(&v.locale);
    vec![
            setting(v, "input_device", device_values(&v.inputs), devices(
                &s.t("menu.input_device"),
                &s.t("menu.device_default"),
                &v.inputs,
                &v.mic_device,
                Command::MicDevice,
            )),
            Entry::Sub {
                icon: None,
                label: s.t("menu.mic_processing"),
                items: vec![
                    setting(v, "echo_cancel", None, check(&s.t("menu.echo"), v.echo_on, Some(Command::Net("echo_cancel")))),
                    only_my_voice(v),
                ],
            },
    ]
}

/// What a chat is heard with: the engine of recognition, its language, the cut-in by voice and the end of a phrase.
fn ear_chat_rows(v: &MenuView) -> Vec<Entry> {
    let s = crate::locale::strings(&v.locale);
    // the heading names the chosen engine (config.json `ear_models`: Parakeet on the processor, Whisper on the card).
    // Whisper on the processor is not offered: 21-24 s a phrase against the 10 s limit (bench/results/whisper-cpu.md)
    let engine = v.ear_models.iter().find(|r| r.active).or(v.ear_models.first()).map_or("", |r| r.label.as_str());
    let mut rows = vec![
            Entry::Sub {
                icon: None,
                label: s.f("menu.stt", &[engine]),
                items: model_rows(&v.ear_models, v.confirm_delete.as_deref(), &v.locale),
            },
            // the cut-in by voice; off, only a tap of the left Ctrl cuts Daimo in
            setting(v, "barge_in", None, check(&s.t("menu.barge_in"), v.barge_in, Some(Command::EditSetting("barge_in", (!v.barge_in).to_string())))),
            // the end of a phrase: the net sends a finished one at once, the pause ends every other
            setting(v, "smart_turn", None, check(&s.t("menu.smart_turn"), v.smart_turn, Some(Command::EditSetting("smart_turn", (!v.smart_turn).to_string())))),
            setting(v, "turn_wait_ms", None, Entry::Slider {
                label: s.t("menu.turn_wait_ms"),
                value: v.turn_wait_ms,
                min: v.turn_wait_range_ms.0,
                max: v.turn_wait_range_ms.1,
                step: 100,
                slide: Slide::Setting("turn_wait_ms"),
            }),
    ];
    // only Whisper is told a language: the other engines hear by themselves
    if v.models.ear_model(&v.stt).is_some_and(|m| m.engine == crate::local_models::Engine::Whisper) {
        rows.insert(1, setting(v, "language", None, speech_languages(v)));
    }
    rows
}

/// The language of recognition: automatic first, then the languages of the interface, then the others by name.
fn speech_languages(v: &MenuView) -> Entry {
    let s = crate::locale::strings(&v.locale);
    let mut all: Vec<(usize, String, &String)> = v.choices.languages.iter().map(|id| {
        let first = ["auto", "ru", "en"];
        (first.iter().position(|f| f == id).unwrap_or(first.len()), s.get(&format!("setting.language.{id}")).unwrap_or_else(|| id.clone()), id)
    }).collect();
    all.sort_by_key(|(place, name, _)| (*place, name.to_lowercase()));
    let items = all.into_iter().map(|(_, name, id)| {
        let on = *id == v.language;
        check(&name, on, (!on).then(|| Command::EditSetting("language", id.clone())))
    }).collect();
    Entry::Sub { icon: None, label: s.t("setting.name.language"), items }
}

/// «Глаз»: the models that find where to click on the screen, one of them chosen (eye.rs).
fn eye_rows(v: &MenuView) -> Vec<Entry> {
    let s = crate::locale::strings(&v.locale);
    let chosen = v.eye_models.iter().find(|r| r.active).map_or("", |r| r.label.as_str());
    vec![Entry::Sub { icon: None, label: s.f("menu.eye", &[chosen]), items: model_rows(&v.eye_models, v.confirm_delete.as_deref(), &v.locale) }]
}

/// «Только мой голос»: switched by its key once a print of my voice exists; before, grey, with the line that says to
/// record the voice first. Right beside the switch stand «Записать мой голос» (again, once there is a print) and
/// «Удалить отпечаток голоса» (voice_print.rs).
fn only_my_voice(v: &MenuView) -> Entry {
    let s = crate::locale::strings(&v.locale);
    let record = (s.t(if v.voice_print { "menu.voice_rerecord" } else { "menu.voice_record" }), Command::VoicePrint(true));
    let mut e = if v.voice_print {
        setting(v, "speaker_check", None, check(&s.t("menu.speaker"), v.speaker_on, Some(Command::Net("speaker_check"))))
    } else {
        let row = Entry::Item { label: s.t("menu.speaker"), checked: Some(false), enabled: false, command: None, action: None };
        Entry::Setting { key: "speaker_check".into(), about: s.t("about.speaker_check_no_print"), control: Some(trayui::model::Control::Switch), row: Box::new(row), buttons: Vec::new() }
    };
    if let Entry::Setting { buttons, .. } = &mut e {
        buttons.push(record);
        if v.voice_print {
            buttons.push((s.t("menu.voice_forget"), Command::VoicePrint(false)));
        }
    }
    e
}

/// «Озвучка»: the voice, chosen from a list grouped by where they run, the speakers, the loudness and speed, the way an
/// answer is voiced.
/// The speakers and the room: the device and the loudness of the voice and of the sounds.
fn mouth_rows(v: &MenuView) -> Vec<Entry> {
    let s = crate::locale::strings(&v.locale);
    vec![
            setting(v, "output_device", device_values(&v.outputs), devices(
                &s.t("menu.output_device"),
                &s.t("menu.device_default"),
                &v.outputs,
                &v.speaker_device,
                Command::SpeakerDevice,
            )),
            setting(v, "volume_percent", None, Entry::Slider {
                label: s.t("menu.volume"),
                value: v.volume as i32,
                min: v.volume_range.0,
                max: v.volume_range.1,
                step: SLIDER_STEP,
                slide: Slide::Volume,
            }),
            setting(v, "sound_volume", Some(crate::settings::Allowed::Range(v.sounds_range.0, v.sounds_range.1)), Entry::Slider {
                label: s.t("menu.sound_volume"),
                value: v.sounds,
                min: v.sounds_range.0,
                max: v.sounds_range.1,
                step: SLIDER_STEP,
                slide: Slide::Sounds,
            }),
    ]
}

/// What a chat is voiced with: the voice, its rate and the way an answer is voiced.
fn mouth_chat_rows(v: &MenuView) -> Vec<Entry> {
    let s = crate::locale::strings(&v.locale);
    let chosen = if v.tts.is_empty() || v.tts == "microsoft" { "microsoft" } else { voice::local::speaker_of(&v.tts) };
    let label_of = |id: &str| s.t(&format!("voice.{id}"));
    // either Zoey or Silero: when Phonon is on it holds the one check of the list and reads every sentence
    let phonon = v.phonon_available && v.phonon_on && chosen != "microsoft";
    // the voices of config.json `models`, online and local apart
    let voice = |x: &crate::local_models::Voice| {
        let on = x.id == chosen && !(phonon && x.id != "microsoft");
        let label = x.address.as_ref().map_or_else(|| label_of(&x.id), |address| format!("{} ({address})", x.id));
        check(&label, on, (!on).then(|| Command::Tts(x.id.clone())))
    };
    let voices = v.models.voices();
    let online: Vec<Entry> = voices.iter().filter(|x| x.online).map(voice).collect();
    let mut local: Vec<Entry> = voices.iter().filter(|x| !x.online).map(voice).collect();
    // Zoey runs on the processor or, in a build that can and while the card is free, on the card: one row in each
    // list, the check on the place chosen
    let on_card = phonon && v.phonon_card_possible && v.phonon_card;
    if v.phonon_available {
        let here = phonon && !on_card;
        local.push(check(&s.t("voice.phonon"), here, (!here).then_some(Command::Phonon)));
    }
    let card: Vec<Entry> = if v.phonon_available && v.phonon_card_possible {
        vec![check(&s.t("voice.phonon"), on_card, (!on_card).then_some(Command::PhononCard))]
    } else {
        // no voice runs on the card in this build: one greyed line says so
        vec![Entry::Item { label: s.t("menu.voices_gpu_none"), checked: None, enabled: false, command: None, action: None }]
    };
    // the voices by where they run, the rate and the way an answer is voiced
    let drain = v.chunking != "sentences";
    let mut rows = vec![
            setting(v, "tts", None, Entry::Sub {
                icon: None,
                label: s.t("menu.voices"),
                items: vec![
                    Entry::Sub { icon: None, label: s.t("menu.voices_online"), items: online },
                    Entry::Sub { icon: None, label: s.t("menu.voices_gpu"), items: card },
                    Entry::Sub { icon: None, label: s.t("menu.voices_local"), items: local },
                ].into_iter().chain((!v.mouth_models.is_empty()).then(|| Entry::Sub {
                    icon: None,
                    label: s.t("menu.voice_models"),
                    items: model_rows(&v.mouth_models, v.confirm_delete.as_deref(), &v.locale),
                })).collect(),
            }),
            setting(v, "rate_percent", None, Entry::Slider {
                label: s.t("menu.rate"),
                value: v.rate,
                min: v.rate_range.0,
                max: v.rate_range.1,
                step: SLIDER_STEP,
                slide: Slide::Rate,
            }),
    ];
    // the mode of voicing is the user's choice whatever voice is on
    {
        rows.push(setting(v, "speech_chunking", None, Entry::Sub {
            icon: None,
            label: s.t("menu.chunking"),
            items: vec![
                check(&s.t("chunking.drain"), drain, (!drain).then_some(Command::Chunking("first_then_rest"))),
                check(&s.t("chunking.sentences"), !drain, drain.then_some(Command::Chunking("sentences"))),
            ],
        }));
    }
    rows
}

/// «Интерфейс»: the theme, the language of the words, and the reset of the settings with its question.
fn interface_rows(v: &MenuView) -> Vec<Entry> {
    let s = crate::locale::strings(&v.locale);
    let mut rows = Vec::new();
    const THEMES: [&str; 3] = ["auto", "light", "dark"];
    let themes = Some(crate::settings::Allowed::OneOf(THEMES.iter().map(|t| t.to_string()).collect()));
    rows.push(setting(v, "theme", themes, Entry::Sub {
        icon: None,
        label: s.t("menu.theme"),
        items: THEMES
            .into_iter()
            .map(|name| {
                let on = v.theme == name;
                check(&s.t(&format!("theme.{name}")), on, (!on).then_some(Command::Theme(name)))
            })
            .collect(),
    }));
    // the popup is rebuilt in the new language when a selection is saved
    let english = v.locale == "en";
    rows.push(setting(v, "locale", None, Entry::Sub {
        icon: None,
        label: s.t("menu.language"),
        items: vec![
            check(&s.t("language.ru"), !english, english.then_some(Command::Language("ru"))),
            check(&s.t("language.en"), english, (!english).then_some(Command::Language("en"))),
        ],
    }));
    rows.push(item(&s.t("extension.install"), Command::InstallBrowserExtension));
    // «Обновления»: the switch of the silent update, then the installed versions with their day and what changed
    let mut updates = vec![setting(v, "silent_update", None, check(&s.t("menu.silent_update"), v.silent_update, Some(Command::SilentUpdate)))];
    // «Установлена: v0.1.12» on top, the refresh beside it asks GitHub at once (the list and the check alike)
    let installed = Entry::Item { label: s.f("update.installed", &[&v.version]), checked: None, enabled: true, command: None, action: Some((s.t("update.refresh"), Command::CheckUpdate)) };
    let about = match &v.update_now {
        crate::update::Status::Checking | crate::update::Status::Latest | crate::update::Status::Failed(_) => v.update_status.clone(),
        _ => s.t("about.installed"),
    };
    updates.push(Entry::Setting { key: "installed".into(), about, control: None, row: Box::new(installed), buttons: Vec::new() });
    if v.releases.is_empty() {
        // the list of GitHub not here yet (or no network): the versions this computer has run
        for i in &v.versions {
            let label = match &i.day { Some(day) => format!("v{} · {day}", i.version), None => format!("v{}", i.version) };
            let row = Entry::Item { label, checked: None, enabled: true, command: None, action: None };
            updates.push(Entry::Setting { key: "version".into(), about: i.line.clone(), control: None, row: Box::new(row), buttons: Vec::new() });
        }
    }
    for (n, r) in v.releases.iter().enumerate() {
        updates.push(release_row(v, r, n == 0));
    }
    rows.push(Entry::Sub { icon: None, label: s.t("menu.updates"), items: updates });
    let reset = Entry::Item { label: s.t("reset.row"), checked: None, enabled: true, command: Some(Command::ResetSettings), action: Some((s.t("reset.button"), Command::ResetSettings)) };
    rows.push(setting(v, "reset", None, reset));
    if v.confirm_reset {
        rows.push(Entry::Text { label: s.t("reset.ask"), icon: None });
        rows.push(item(&s.t("reset.yes"), Command::ResetSettingsYes(false)));
        rows.push(item(&s.t("reset.yes_folder"), Command::ResetSettingsYes(true)));
        rows.push(item(&s.t("reset.no"), Command::ResetSettingsNo));
    }
    rows
}

/// A release of the list: the newest white, with «Обновить» when it is newer than the one running, its download in its
/// grey line as it goes, «Запустить» once it is ready; an older one grey, without a button (it is not downloaded).
fn release_row(v: &MenuView, r: &crate::update::Listed, newest: bool) -> Entry {
    let s = crate::locale::strings(&v.locale);
    let version = r.tag.trim_start_matches('v');
    let day = chrono::NaiveDate::parse_from_str(&r.day, "%Y-%m-%d").map(|d| d.format(&s.t("update.date")).to_string()).unwrap_or_else(|_| r.day.clone());
    let label = if day.is_empty() { r.tag.clone() } else { format!("{} · {day}", r.tag) };
    let line = s.get(&format!("whatsnew.{version}")).unwrap_or_default();
    let newer = newest && crate::update::newer(&v.version, &r.tag);
    let (action, about) = match &v.update_now {
        crate::update::Status::Ready(tag) if newer && *tag == r.tag => (Some((s.t("update.launch"), Command::Update)), line),
        crate::update::Status::Downloading { tag, .. } if newer && *tag == r.tag => (None, v.update_now.words(v.silent_update, &v.locale)),
        _ if newer => (Some((s.t("update.button"), Command::UpdateTo(r.tag.clone()))), line),
        _ => (None, line),
    };
    let row = Entry::Item { label, checked: None, enabled: newest, command: None, action };
    Entry::Setting { key: "release".into(), about, control: None, row: Box::new(row), buttons: Vec::new() }
}

/// «Отзыв и отладка»: the spoken feedback, and the restart into the other build where the sources are.
/// The interval of the book of complaints the window offers, s.
pub const COMPLAINT_EVERY: (i32, i32) = (10, 600);

fn feedback_rows(v: &MenuView) -> Vec<Entry> {
    let s = crate::locale::strings(&v.locale);
    let feedback = Entry::Item { label: s.t("menu.feedback"), checked: None, enabled: true, command: Some(Command::Feedback), action: Some((s.t("menu.feedback_button"), Command::Feedback)) };
    // what goes to the author first: three segments, the grey line says what each sends
    let share = ["text", "numbers", "off"].into_iter()
        .map(|value| check(&s.t(&format!("share.{value}")), v.share == value, (v.share != value).then_some(Command::Share(value))))
        .collect();
    let mut rows = vec![
        setting(v, "share", None, Entry::Sub { icon: None, label: s.t("menu.share"), items: share }),
        setting(v, "feedback", None, feedback),
        // the book of complaints: on for everyone (2026-12-01), how often it writes
        setting(v, "complaint_book", None, check(&s.t("menu.complaint_book"), v.complaint_book, Some(Command::EditSetting("complaint_book", (!v.complaint_book).to_string())))),
        setting(v, "complaint_every_s", None, Entry::Slider {
            label: s.t("menu.complaint_every_s"),
            value: v.complaint_every_s,
            min: COMPLAINT_EVERY.0,
            max: COMPLAINT_EVERY.1,
            step: 10,
            slide: Slide::Setting("complaint_every_s"),
        }),
    ];
    if v.sources {
        rows.push(setting(v, "restart", None, Entry::Item {
            label: {
                let name = s.t(if v.debug { "menu.restart_debug_off" } else { "menu.restart_debug_on" });
                // the build indicator sits to the right of the item's own name
                if v.building {
                    name + &s.t("menu.building")
                } else {
                    name
                }
            },
            checked: None,
            // never grey for want of the other build: a click builds it first
            enabled: !v.building,
            command: (!v.building).then_some(Command::Restart),
            action: Some((String::new(), Command::ShowLog)),
        }));
    }
    rows
}

#[cfg(test)]
mod tests {
    fn group(v: &MenuView, starts: &str) -> Vec<Entry> {
        match flat(v).into_iter().find(|e| matches!(e, Entry::Sub { label, .. } if label.starts_with(starts))) {
            Some(Entry::Sub { items, .. }) => items,
            _ => panic!("no group {starts}"),
        }
    }

    #[test]
    fn the_microphone_and_the_speakers_are_picked_from_the_devices_of_the_computer() {
        let v = MenuView {
            inputs: vec!["Microphone (Realtek)".into(), "Headset (USB)".into()],
            outputs: vec!["Speakers (Realtek)".into(), "Headphones (USB)".into()],
            mic_device: Some("Headset (USB)".into()),
            ..view()
        };
        let mics = group(&v, "Устройство ввода");
        assert!(
            matches!(&mics[0], Entry::Item { checked: Some(false), command: Some(Command::MicDevice(None)), .. }),
            "the default of Windows first"
        );
        assert!(mics.iter().any(
            |e| matches!(e, Entry::Item { checked: Some(true), command: None, label, .. } if label == "Headset (USB)")
        ));
        assert!(mics.iter().any(|e| matches!(e, Entry::Item { command: Some(Command::MicDevice(Some(n))), .. } if n == "Microphone (Realtek)")));
        let outs = group(&v, "Устройство вывода");
        assert!(
            matches!(&outs[0], Entry::Item { checked: Some(true), command: None, .. }),
            "nothing chosen: the default is on"
        );
        assert!(outs.iter().any(|e| matches!(e, Entry::Item { command: Some(Command::SpeakerDevice(Some(n))), .. } if n == "Headphones (USB)")));
    }

    #[test]
    fn a_release_with_one_mode_shows_no_choice_of_mode() {
        let v = MenuView { modes: test_modes(&["assistant"]), mode: "assistant".into(), ..view() };
        assert!(
            !flat(&v).iter().any(|e| matches!(e, Entry::Item { command: Some(Command::Mode(_)), .. })),
            "no other mode to pick"
        );
        assert!(
            !flat(&v).iter().any(|e| matches!(e, Entry::Sub { label, .. } if label.starts_with("Режим: "))),
            "no group of one (the voicing mode is another group)"
        );
        let v = MenuView { modes: test_modes(&["tutor", "assistant"]), ..view() };
        let picks: Vec<_> = flat(&v)
            .into_iter()
            .filter_map(|e| match e {
                Entry::Item { command: Some(Command::Mode(m)), .. } => Some(m),
                _ => None,
            })
            .collect();
        assert_eq!(picks, ["assistant", "assistant"], "only the modes of the config, the one on is not offered again: in the menu and in «Параметры»");
    }

    #[test]
    fn demo_is_available_and_checked_when_active() {
        let mut v = view();
        assert!(flat(&v)
            .iter()
            .any(|e| matches!(e, Entry::Item {label, command: Some(Command::Mode(m)), .. } if m == "demo" && label == "Демо")));
        v.mode = "demo".into();
        assert!(flat(&v)
            .iter()
            .any(|e| matches!(e, Entry::Item {label, checked:Some(true), command:None, ..} if label=="Демо")));
    }
    use super::*;
    use trayui::model::Control;

    /// The modes of these ids with their names as the repository's mode.json give them in Russian.
    fn test_modes(ids: &[&str]) -> Vec<(String, String)> {
        test_modes_in("ru", ids)
    }

    /// The modes `ids` of the repository with their titles in `locale`, as the menu of that locale gets them.
    fn test_modes_in(locale: &str, ids: &[&str]) -> Vec<(String, String)> {
        let voice = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../voice");
        let modes = crate::modes::Modes::load(&voice.join("prompts"), &[voice.join("modes")]).unwrap();
        ids.iter().map(|id| (id.to_string(), modes.get(id).unwrap().title(locale).to_string())).collect()
    }

    /// A row as a menu draws it: a setting of the window is its row alone, at any depth.
    fn bare(e: Entry) -> Entry {
        match e {
            Entry::Setting { row, .. } => bare(*row),
            Entry::Sub { label, items, icon } => Entry::Sub { label, items: items.into_iter().map(bare).collect(), icon },
            other => other,
        }
    }

    /// Every entry of the menu at any depth, a submenu before what is inside it.
    fn flat(v: &MenuView) -> Vec<Entry> {
        fn walk(e: Vec<Entry>, out: &mut Vec<Entry>) {
            for x in e {
                let x = bare(x);
                let inside = if let Entry::Sub { items, .. } = &x { items.clone() } else { Vec::new() };
                out.push(x);
                walk(inside, out);
            }
        }
        let mut out = Vec::new();
        walk(entries(v), &mut out);
        // the components as groups of their own, after the short menu: of each the chat's own rows (the main
        // window), then the room's («Параметры»)
        let mut sections: Vec<Section> = Vec::new();
        for x in chat_sections(v).into_iter().chain(settings(v)) {
            match sections.iter_mut().find(|s| s.id == x.id) {
                Some(s) => s.rows.extend(x.rows),
                None => sections.push(x),
            }
        }
        walk(sections.into_iter().map(|x| Entry::Sub { label: x.label, items: x.rows, icon: Some(x.icon) }).collect(), &mut out);
        out
    }

    /// The rows of a section of the window «Параметры», as a menu draws them.
    fn section(v: &MenuView, id: &str) -> Vec<Entry> {
        section_raw(v, id).into_iter().map(bare).collect()
    }

    /// The rows of a component: the chat's own first (the main window, chat_sections), then the room's («Параметры»).
    fn section_raw(v: &MenuView, id: &str) -> Vec<Entry> {
        let rows: Vec<Entry> = chat_sections(v).into_iter().chain(settings(v)).filter(|x| x.id == id).flat_map(|x| x.rows).collect();
        assert!(!rows.is_empty(), "no section {id}");
        rows
    }

    /// Every setting of the window at any depth: its key, its grey line, its control and its row.
    fn window_settings(v: &MenuView) -> Vec<(String, String, Option<Control>, Entry)> {
        fn walk(e: &[Entry], out: &mut Vec<(String, String, Option<Control>, Entry)>) {
            for x in e {
                match x {
                    Entry::Setting { key, about, control, row, .. } => {
                        out.push((key.clone(), about.clone(), *control, (**row).clone()));
                        walk(std::slice::from_ref(row.as_ref()), out);
                    }
                    Entry::Sub { items, .. } => walk(items, out),
                    _ => {}
                }
            }
        }
        let mut out = Vec::new();
        for x in settings(v).into_iter().chain(chat_sections(v)) {
            walk(&x.rows, &mut out);
        }
        out
    }

    /// What a row of a choice sets, as the schema of `[[set]]` names it.
    fn values(e: &Entry) -> Vec<String> {
        match e {
            Entry::Item { command: Some(c), .. } => match c {
                Command::Claude("model", id) | Command::Codex("model", id) | Command::Tts(id) => vec![id.clone()],
                Command::Chunking(id) | Command::Language(id) | Command::Share(id) => vec![id.to_string()],
                Command::Mode(id) => vec![id.clone()],
                Command::EditSetting("language", id) => vec![id.clone()],
                _ => Vec::new(),
            },
            Entry::Sub { items, .. } => items.iter().flat_map(values).collect(),
            _ => Vec::new(),
        }
    }

    /// Every setting of the window says in a grey line under its name what it does, in each language.
    #[test]
    fn every_setting_of_the_window_says_in_a_grey_line_what_it_does() {
        let cyrillic = |c: char| ('\u{0400}'..='\u{04FF}').contains(&c);
        for locale in ["ru", "en"] {
            let v = MenuView { locale: locale.into(), api_base_url: "http://localhost:1234/v1".into(), ..claude_view() };
            let rows = window_settings(&v);
            assert!(rows.len() >= 20, "{rows:?}");
            for (key, about, _, _) in &rows {
                assert!(!about.is_empty() && !about.starts_with("about.") && !about.starts_with("account."), "{locale}: {key} has its line: {about}");
                assert!(!about.contains('—') && !about.contains(';'), "{about}");
                assert!(locale == "ru" || !about.chars().any(cyrillic), "{key}: {about}");
            }
        }
    }

    /// The control follows the kind of the value: a switch, segments for a few fixed choices, a list for the models,
    /// voices and devices, a slider, a field; an assistant and the feedback have their button.
    #[test]
    fn each_setting_has_the_control_of_its_kind_of_value() {
        let v = MenuView { inputs: vec!["Headset".into()], ..claude_view() };
        let all = window_settings(&v);
        let control = |key: &str| all.iter().find(|(k, ..)| k == key).unwrap_or_else(|| panic!("no {key}")).2;
        use Control::*;
        for (key, want) in [
            ("theme", Some(Segments)), ("locale", Some(Segments)), ("speech_chunking", Some(Segments)),
            ("echo_cancel", Some(Switch)), ("speaker_check", Some(Switch)), ("daimo_tools", Some(Switch)),
            ("volume_percent", Some(Slider)), ("rate_percent", Some(Slider)), ("sound_volume", Some(Slider)),
            ("input_device", Some(Dropdown)), ("output_device", Some(Dropdown)),
            ("autocompact", Some(Dropdown)), ("tts", Some(Dropdown)),
            ("claude", None), ("codex", None), ("own_model", None), ("reset", None), ("feedback", None), ("restart", None),
            ("share", Some(Segments)),
        ] {
            assert_eq!(control(key), want, "{key}");
        }
        assert!(!all.iter().any(|(k, ..)| k == "chat"), "«Недавние сессии» left the window (author, 2026-11-29)");
    }

    /// A setting that is a key of `[[set]]` takes its control and its values from the schema: the window offers
    /// nothing the model may not set.
    #[test]
    fn a_key_of_the_schema_has_the_control_and_the_values_of_the_schema() {
        let mut v = MenuView { volume_range: (0, 200), rate_range: (-50, 100), phonon_available: true, ..claude_view() };
        v.choices.codex_models = vec!["gpt-6.1-sol".into(), "gpt-6.1-mini".into()];
        v.codex_model = "gpt-6.1-sol".into();
        for brain in ["claude", "codex"] {
            v.brain = brain.into();
            let mut keys = Vec::new();
            for (key, _, control, row) in window_settings(&v) {
                let Some(k) = crate::settings::find(&key, &v) else { continue };
                keys.push(key.clone());
                assert_eq!(control, Some(crate::settings::control(&k.allowed, v.window.segments_max)), "{key}");
                match &k.allowed {
                    crate::settings::Allowed::OneOf(list) | crate::settings::Allowed::List(list) => {
                        let shown = values(&row);
                        assert!(!shown.is_empty(), "{key} offers its values");
                        assert!(shown.iter().all(|x| list.contains(x)), "{key}: {shown:?} against {list:?}");
                    }
                    crate::settings::Allowed::Range(least, most) => assert!(matches!(&row, Entry::Slider { min, max, .. } if (min, max) == (least, most)), "{key}"),
                    crate::settings::Allowed::Switch => assert!(matches!(&row, Entry::Item { checked: Some(_), .. }), "{key}"),
                    crate::settings::Allowed::Text(_) => {}
                }
            }
            for key in ["echo_cancel", "speaker_check", "tts", "volume_percent", "rate_percent", "speech_chunking", "locale"] {
                assert!(keys.iter().any(|k| k == key), "{brain}: {key} is in the window");
            }
            // the model and the effort belong to the chat: they are picked beside its field (main_window::picker)
            for key in ["model", "effort"] {
                assert!(!keys.iter().any(|k| k == key), "{brain}: {key} is not in the window");
            }
        }
    }

    /// The end of a phrase (2026-12-12): Smart Turn is a switch of «Ухо», and the pause after which a phrase goes
    /// anyway is a slider under it, there whether the net is on or off.
    #[test]
    fn smart_turn_is_a_switch_and_the_pause_a_slider() {
        let c = crate::config::Config::default();
        assert!(c.smart_turn && c.turn_wait_ms == 500);
        for on in [true, false] {
            let v = MenuView { smart_turn: on, turn_wait_ms: 700, turn_wait_range_ms: c.turn_wait_range_ms, ..claude_view() };
            let rows = window_settings(&v);
            let row = |key: &str| rows.iter().find(|(k, ..)| k == key).unwrap_or_else(|| panic!("no {key}"));
            let (_, _, control, net) = row("smart_turn");
            assert_eq!(*control, Some(Control::Switch));
            assert!(matches!(net, Entry::Item { checked: Some(now), command: Some(Command::EditSetting("smart_turn", to)), .. } if *now == on && *to == (!on).to_string()), "{net:?}");
            let (_, _, control, wait) = row("turn_wait_ms");
            assert_eq!(*control, Some(Control::Slider));
            assert!(matches!(wait, Entry::Slider { value: 700, min, max, .. } if (*min, *max) == c.turn_wait_range_ms), "{wait:?}");
        }
        assert_eq!(Slide::Setting("turn_wait_ms").text(700), "0.7 s");
        assert_eq!(Slide::Setting("turn_wait_ms").command(700), Command::EditSetting("turn_wait_ms", "700".into()));
        assert!(c.turn_wait_range_ms.0 <= c.turn_wait_ms && c.turn_wait_ms <= c.turn_wait_range_ms.1);
    }

    /// The language of recognition (2026-12-12: it stood at Russian in the config and no one saw it, so English speech
    /// came back in Cyrillic): a list that drops down in «Ухо», automatic first, then the languages of the interface,
    /// then the others by name. Only Whisper is told a language, so only with it the row is there.
    #[test]
    fn the_language_of_recognition_is_a_list_with_automatic_first() {
        let standard = crate::config::Config::default();
        assert_eq!(standard.language, "auto", "the standard config hears by itself what is spoken");
        for locale in ["ru", "en"] {
            let v = MenuView {
                locale: locale.into(), stt: "whisper".into(), models: crate::local_models::standard(), language: "en".into(),
                choices: standard.menu_choices.clone(), ..claude_view()
            };
            let (_, _, control, row) = window_settings(&v).into_iter().find(|(k, ..)| k == "language").expect("the row");
            assert_eq!(control, Some(Control::Dropdown));
            let Entry::Sub { items, .. } = &row else { panic!("{row:?}") };
            let labels: Vec<&str> = items.iter().map(|i| match i { Entry::Item { label, .. } => label.as_str(), _ => panic!("{i:?}") }).collect();
            assert_eq!(labels.len(), standard.menu_choices.languages.len());
            assert!(labels.len() > 90, "every language of Whisper: {}", labels.len());
            assert_eq!(values(&row)[..2], ["auto", "ru"], "automatic first, then Russian and English");
            assert!(matches!(&items[2], Entry::Item { checked: Some(true), command: None, .. }), "the chosen one: {:?}", items[2]);
            assert!(labels[3..].windows(2).all(|w| w[0].to_lowercase() <= w[1].to_lowercase()), "by name: {labels:?}");
            assert!(labels.iter().all(|l| !l.contains("setting.")), "each has a name: {labels:?}");
            let deaf = MenuView { stt: "parakeet".into(), ..v };
            assert!(!window_settings(&deaf).iter().any(|(k, ..)| k == "language"), "Parakeet hears by itself");
        }
    }

    /// An assistant's row says its state in its grey line and its action on its button: install, sign in or out, add.
    #[test]
    fn an_account_row_says_its_state_in_its_grey_line_and_its_action_on_its_button() {
        let v = MenuView { brain: "codex".into(), claude_found: false, codex_found: true, codex_signed_in: true, ..view() };
        let rows = section_raw(&v, "assistant");
        let account = |key: &str| {
            rows.iter()
                .find_map(|x| match x {
                    Entry::Setting { key: k, about, row, .. } if k == key => Some((about.clone(), (**row).clone())),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("no {key}"))
        };
        let (about, row) = account("claude");
        assert_eq!(about, "Не установлен на этом компьютере");
        assert!(matches!(&row, Entry::Item { action: Some((a, Command::Install("claude"))), .. } if a == "Установить"), "{row:?}");
        let (about, row) = account("codex");
        assert_eq!(about, "Отвечает сейчас · Вход выполнен");
        assert!(matches!(&row, Entry::Item { action: Some((a, Command::SignOut("codex"))), .. } if a == "Выйти"));
        let (about, row) = account("own_model");
        assert!(!about.is_empty());
        assert!(matches!(&row, Entry::Item { action: Some((a, Command::OwnModel)), .. } if a == "Добавить"));
        let v = MenuView { claude_signed_in: false, ..view() };
        let rows = section_raw(&v, "assistant");
        assert!(rows.iter().any(|x| matches!(x, Entry::Setting { key, about, .. } if key == "claude" && about == "Отвечает сейчас · Вход не выполнен")));
    }

    /// Who may answer: the rows of «Ассистент» up to its first group.
    fn assistants(v: &MenuView) -> Vec<Entry> {
        // after the list of modes, its first row
        section(v, "assistant").into_iter().skip_while(|x| matches!(x, Entry::Sub { .. })).take_while(|x| matches!(x, Entry::Item { .. })).collect()
    }

    fn claude_view() -> MenuView {
        MenuView {
            modes: test_modes(&["tutor", "assistant", "coder", "welcome", "director", "demo"]),
            model: "claude-sonnet-5-5".into(),
            effort: "medium".into(),
            autocompact: "300000".into(),
            choices: crate::config::Choices {
                models: vec![("claude-sonnet-5-5", "Sonnet 5.5"), ("claude-opus-5-5", "Opus 5.5")]
                    .into_iter()
                    .map(|(id, label)| crate::config::Choice { id: id.into(), label: label.into() })
                    .collect(),
                efforts: vec!["medium".into(), "high".into()],
                autocompact: vec!["auto".into(), "300000".into()],
                ..Default::default()
            },
            ..view()
        }
    }

    #[test]
    fn codex_keeps_only_daimos_tools_in_its_group() {
        let mut v = claude_view();
        v.brain = "codex".into();
        v.codex_model = "gpt-6.1-sol".into();
        v.codex_effort = "high".into();
        v.choices.codex_models = vec![("gpt-6.1-sol", "GPT 6.1"), ("gpt-6.1-mini", "GPT 6.1 mini")]
            .into_iter()
            .map(|(id, label)| crate::config::Choice { id: id.into(), label: label.into() })
            .collect();
        v.choices.codex_efforts = vec!["medium".into(), "high".into()];
        let items = flat(&v)
            .into_iter()
            .find_map(|x| match x {
                Entry::Sub { label, items, .. } if label == "Параметры Codex" => Some(items),
                _ => None,
            })
            .expect("Codex has its settings");
        assert_eq!(labels(&items), ["Инструменты Daimo"], "the model and the effort are the chat's, the sign in is on its row (author, 2026-11-29)");
        assert!(claude_sub_opt(&v).is_none(), "and Claude's are not shown");
        assert_eq!(subtitle(&v), "Codex · GPT 6.1 · high · Сократ");
    }

    fn claude_sub_opt(v: &MenuView) -> Option<Vec<Entry>> {
        flat(v).into_iter().find_map(|x| match x {
            Entry::Sub { label, items, .. } if label == "Параметры Claude" => Some(items),
            _ => None,
        })
    }

    fn claude_sub(v: &MenuView) -> Vec<Entry> {
        claude_sub_opt(v).expect("no Claude submenu")
    }

    #[test]
    fn the_subtitle_says_who_answers_and_how() {
        assert_eq!(subtitle(&claude_view()), "Sonnet 5.5 · medium · Сократ");
        let mut v = claude_view();
        v.model = "claude-unknown".into();
        v.effort.clear();
        assert_eq!(subtitle(&v), "claude-unknown · Сократ", "an unknown model shows its id, an empty part is left out");
        v.brain = "codex".into();
        v.mode = "assistant".into();
        assert_eq!(subtitle(&v), "Codex · Ассистент");
    }


    fn slider(v: &MenuView, slide: Slide) -> Entry {
        let Some(Entry::Sub { items: params, .. }) = flat(v)
            .into_iter()
            .find(|e| matches!(e, Entry::Sub { label, .. } if label.starts_with("Озвучка")))
        else {
            panic!("no speaker submenu")
        };
        params.into_iter().find(|e| matches!(e, Entry::Slider { slide: s, .. } if *s == slide)).expect("no slider")
    }

    #[test]
    fn the_loudness_of_the_voice_is_a_slider_in_the_menu() {
        let c = crate::config::Config::default();
        let v = MenuView { volume: 100, volume_range: c.volume_range, ..claude_view() };
        assert_eq!(
            slider(&v, Slide::Volume),
            Entry::Slider {
                label: "Громкость голоса".into(),
                value: 100,
                min: 0,
                max: 200,
                step: 1,
                slide: Slide::Volume
            }
        );
        assert!(
            !flat(&v).iter().any(|e| matches!(e, Entry::Sub { label, .. } if label.starts_with("Громкость"))),
            "no submenu of fixed loudness any more"
        );
        assert_eq!(Slide::Volume.command(150), Command::Volume(150));
        assert_eq!(Slide::Volume.text(150), "150%");
    }

    #[test]
    fn the_loudness_of_the_interface_sounds_is_a_slider_in_percent() {
        let c = crate::config::Config::default();
        let v = MenuView { sounds: 2, sounds_range: c.sound_percent_range(), ..claude_view() };
        assert_eq!(
            slider(&v, Slide::Sounds),
            Entry::Slider {
                label: "Громкость звуков".into(),
                value: 2,
                min: 0,
                max: 100,
                step: 1,
                slide: Slide::Sounds
            }
        );
        assert_eq!(Slide::Sounds.command(40), Command::SoundVolume(40));
        assert_eq!(Slide::Sounds.text(40), "40%");
    }

    #[test]
    fn the_speed_of_the_voice_is_a_slider_in_the_menu() {
        let c = crate::config::Config { speed_range: (0.5, 3.0), ..crate::config::Config::default() };
        let v = MenuView { rate: 55, rate_range: c.rate_range(), ..claude_view() };
        assert_eq!(
            slider(&v, Slide::Rate),
            Entry::Slider {
                label: "Скорость речи".into(), value: 55, min: -50, max: 200, step: 1, slide: Slide::Rate
            }
        );
        assert_eq!(Slide::Rate.command(-20), Command::Rate(-20));
        assert_eq!(
            (Slide::Rate.text(30), Slide::Rate.text(-20), Slide::Rate.text(0)),
            ("+30%".into(), "−20%".into(), "0%".into())
        );
    }

    #[test]
    fn the_theme_is_picked_from_the_menu() {
        let mut v = view();
        v.theme = "dark".into();
        let e = flat(&v);
        let Some(Entry::Sub { items, .. }) =
            e.iter().find(|x| matches!(x, Entry::Sub { label, .. } if label == "Тема оформления"))
        else {
            panic!("no theme submenu")
        };
        let names: Vec<_> = items
            .iter()
            .map(|i| match i {
                Entry::Item { label, .. } => label.as_str(),
                _ => "",
            })
            .collect();
        assert_eq!(names, ["Как в Windows", "Светлая", "Тёмная"]);
        assert!(matches!(&items[0], Entry::Item { checked: Some(false), command: Some(Command::Theme("auto")), .. }));
        assert!(matches!(&items[2], Entry::Item { checked: Some(true), command: None, .. }), "dark is on");
    }

    /// The settings of Claude keep the window of the auto-compact; the model and the effort are picked in the chat.
    #[test]
    fn the_claude_submenu_shows_what_is_set_and_picks_another() {
        let items = claude_sub(&claude_view());
        assert!(!labels(&items).iter().any(|l| l == "Модель" || l == "Effort"), "{:?}", labels(&items));
        let Entry::Sub { items: window, .. } = &items[0] else { panic!() };
        assert!(matches!(&window[1], Entry::Item { checked: Some(true), .. }), "300000 is on");
    }

    #[test]
    fn the_claude_submenu_is_only_for_claude_and_only_with_choices() {
        let only = flat(&view()).into_iter().find_map(|x| match x {
            Entry::Sub { label, items, .. } if label == "Параметры Claude" => Some(labels(&items)),
            _ => None,
        });
        assert_eq!(only, Some(vec!["Инструменты Daimo".to_string()]), "no choices: only the checkbox of Daimo's tools");
        let mut v = claude_view();
        v.brain = "codex".into();
        assert!(!flat(&v).iter().any(|x| matches!(x, Entry::Sub { label, .. } if label == "Параметры Claude")));
    }

    fn labels(e: &[Entry]) -> Vec<String> {
        e.iter()
            .map(|x| match x {
                Entry::Setting { row, .. } => labels(std::slice::from_ref(row.as_ref())).remove(0),
                Entry::Item { label, .. } | Entry::Sub { label, .. } | Entry::Slider { label, .. } => label.clone(),
                Entry::Field { label, .. }
                | Entry::Progress { label, .. }
                | Entry::Stage { label, .. }
                | Entry::Note { label, .. } | Entry::Text { label, .. } | Entry::Doing { label, .. } | Entry::Fold { label, .. } | Entry::Choice { label, .. } => label.clone(),
                Entry::HintFooter { secondary, primary } => format!("{} | {}", secondary.0, primary.0),
                Entry::HintTabs { tabs, .. } => tabs.iter().map(|t| t.0.as_str()).collect::<Vec<_>>().join(" | "),
                Entry::Separator => "—".into(),
                Entry::Message { .. } => "message".into(),
                Entry::Command(c) => c.name.clone(),
            })
            .collect()
    }

    fn view() -> MenuView {
        MenuView {
            models: crate::local_models::standard(),
            mic_on: true,
            models_on: true,
            mode: "tutor".into(),
            modes: test_modes(&["tutor", "assistant", "coder", "welcome", "director", "demo"]),
            brain: "claude".into(),
            remote: Some("https://claude.ai/code/x".into()),
            echo_on: true,
            speaker_on: false,
            stt: "parakeet".into(),
            debug: false,
            other_built: true,
            sources: true,
            claude_found: true,
            codex_found: true,
            ..Default::default()
        }
    }

    #[test]
    fn voices_are_one_menu_split_by_where_they_run() {
        let params = flat(&view())
            .into_iter()
            .find_map(|x| match x {
                Entry::Sub { label, items, .. } if label.starts_with("Озвучка") => Some(items),
                _ => None,
            })
            .expect("no voice settings");
        let voices = params
            .into_iter()
            .find_map(|x| match x {
                Entry::Sub { label, items, .. } if label == "Голос" => Some(items),
                _ => None,
            })
            .expect("no Голос list");
        assert_eq!(labels(&voices), ["Интернет", "GPU", "CPU"]);
        let sub = |name: &str| {
            voices.iter().find_map(|x| match x {
                Entry::Sub { label, items, .. } if label == name => Some(labels(items)),
                _ => None,
            })
        };
        assert_eq!(sub("Интернет").unwrap(), ["Microsoft (интернет)"]);
        assert!(sub("CPU").unwrap().iter().any(|l| l.starts_with("Silero Байя")));
        assert!(sub("GPU").unwrap().iter().all(|l| !l.starts_with("Silero")), "GPU group has no Silero voices");
    }

    #[test]
    fn the_voicing_mode_is_always_there() {
        let has_mode = |v: &MenuView| {
            flat(v).iter().any(|x| matches!(x, Entry::Sub { label, .. } if label.starts_with("Режим озвучки")))
        };
        let mut v = view();
        assert!(has_mode(&v));
        v.phonon_available = true;
        v.phonon_on = true;
        assert!(has_mode(&v), "Phonon on: the mode is still the user's choice");
    }

    /// Zoey is in the list of the card too when this build can put her there: chosen there, she holds the one check
    /// of all the voices; chosen on the processor, the check is in the CPU list (2026-12-04).
    #[test]
    fn zoey_is_one_of_the_gpu_voices_when_the_card_can_run_her() {
        fn sub(items: Vec<Entry>, name: &str) -> Vec<Entry> {
            items
                .into_iter()
                .find_map(|x| match x {
                    Entry::Sub { label, items, .. } if label.starts_with(name) => Some(items),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("no {name}"))
        }
        let voices = |v: &MenuView, list: &str| sub(sub(sub(flat(v), "Озвучка"), "Голос"), list);
        let checked = |items: &[Entry]| -> Vec<String> {
            items
                .iter()
                .filter_map(|x| match x {
                    Entry::Item { label, checked: Some(true), .. } => Some(label.clone()),
                    _ => None,
                })
                .collect()
        };
        let mut v = view();
        v.tts = "baya".into();
        v.phonon_available = true;
        v.phonon_card_possible = true;
        v.phonon_on = true;
        v.phonon_card = true;
        assert_eq!(checked(&voices(&v, "GPU")), ["Phonon Зоя (английский)"], "chosen on the card");
        assert!(checked(&voices(&v, "CPU")).is_empty(), "one check in the whole list");
        assert!(
            voices(&v, "CPU").iter().any(|x| matches!(x, Entry::Item { label, command: Some(Command::Phonon), .. } if label.starts_with("Phonon"))),
            "the CPU row moves her to the processor"
        );
        v.phonon_card = false;
        assert_eq!(checked(&voices(&v, "CPU")), ["Phonon Зоя (английский)"], "chosen on the processor");
        assert!(
            matches!(voices(&v, "GPU").as_slice(), [Entry::Item { checked: Some(false), command: Some(Command::PhononCard), .. }]),
            "the GPU row moves her to the card"
        );
        v.phonon_on = false;
        assert!(checked(&voices(&v, "GPU")).is_empty() && checked(&voices(&v, "CPU")) == ["Silero Байя (локально)"]);
        v.phonon_card_possible = false;
        assert!(
            matches!(voices(&v, "GPU").as_slice(), [Entry::Item { enabled: false, command: None, .. }]),
            "no card for her in this build: the grey line says there is no voice yet"
        );
    }

    #[test]
    fn phonon_is_one_of_the_cpu_voices_with_one_check_in_the_list() {
        fn sub(items: Vec<Entry>, name: &str) -> Vec<Entry> {
            items
                .into_iter()
                .find_map(|x| match x {
                    Entry::Sub { label, items, .. } if label.starts_with(name) => Some(items),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("no {name}"))
        }
        let cpu = |v: &MenuView| sub(sub(sub(flat(v), "Озвучка"), "Голос"), "CPU");
        let checked = |items: &[Entry]| -> Vec<String> {
            items
                .iter()
                .filter_map(|x| match x {
                    Entry::Item { label, checked: Some(true), .. } => Some(label.clone()),
                    _ => None,
                })
                .collect()
        };
        let mut v = view();
        v.tts = "baya".into();
        v.phonon_available = true;
        v.phonon_on = false;
        assert_eq!(checked(&cpu(&v)), ["Silero Байя (локально)"]);
        assert!(labels(&cpu(&v)).iter().any(|l| l == "Phonon Зоя (английский)"), "Phonon is in the list");
        assert!(
            matches!(cpu(&v).last(), Some(Entry::Item { command: Some(Command::Phonon), .. })),
            "a click turns it on"
        );
        v.phonon_on = true;
        assert_eq!(checked(&cpu(&v)), ["Phonon Зоя (английский)"], "one check in the whole list");
        v.phonon_available = false;
        assert!(!labels(&cpu(&v)).iter().any(|l| l.starts_with("Phonon")), "no model, no item");
    }

    #[test]
    fn the_language_of_the_interface_is_chosen_from_the_menu() {
        let lang = |v: &MenuView| {
            flat(v).into_iter().find_map(|x| match x {
                Entry::Sub { label, items, .. }
                    if label.starts_with("Язык интерфейса") || label.starts_with("Interface language") =>
                {
                    Some((label, items))
                }
                _ => None,
            })
        };
        let mut v = view();
        let (label, items) = lang(&v).expect("no language item");
        assert_eq!(label, "Язык интерфейса", "the window shows the language on its segments");
        assert_eq!(labels(&items), ["Русский", "English"]);
        assert!(matches!(items[0], Entry::Item { checked: Some(true), command: None, .. }));
        assert!(matches!(items[1], Entry::Item { checked: Some(false), command: Some(Command::Language("en")), .. }));
        v.locale = "en".into();
        let (label, items) = lang(&v).expect("no language item");
        assert_eq!(label, "Interface language");
        assert_eq!(labels(&items), ["Russian", "English"]);
        assert!(matches!(items[0], Entry::Item { checked: Some(false), command: Some(Command::Language("ru")), .. }));
    }

    #[test]
    fn a_fetched_update_is_one_row_at_the_top() {
        assert!(!entries(&view()).iter().any(|x| matches!(x, Entry::Item { command: Some(Command::Update), .. })), "none before one is ready");
        let v = MenuView { update: Some("v0.1.4".into()), ..view() };
        let e = entries(&v);
        assert!(matches!(&e[0], Entry::Item { label, command: Some(Command::Update), .. } if label == "Обновить Daimo до v0.1.4"));
        assert!(Command::Update.closes_menu(), "Daimo restarts: the menu goes");
    }

    #[test]
    fn the_groups_of_the_menu_have_signs_a_newcomer_reads_at_once() {
        use trayui::model::Icon;
        let v = MenuView { modes: test_modes(&["tutor", "assistant"]), ..view() };
        let sign = |starts: &str| flat(&v).into_iter().find_map(|e| match e {
            Entry::Sub { label, icon, .. } if label.starts_with(starts) => Some(icon),
            _ => None,
        });
        assert_eq!(sign("Режим:"), Some(Some(Icon::Person)), "who Daimo is now");
        let signs: Vec<(String, Icon, String)> = settings(&v).into_iter().map(|x| (x.id, x.icon, x.label)).collect();
        assert_eq!(signs, [
            ("assistant".to_string(), Icon::Brain, "Ассистент".to_string()),
            ("ear".into(), Icon::Mic, "Микрофон".into()),
            ("mouth".into(), Icon::Headphones, "Озвучка".into()),
            ("interface".into(), Icon::Interface, "Интерфейс".into()),
            ("feedback".into(), Icon::Feedback, "Отзыв и отладка".into()),
        ], "the sections of the window: the accounts it thinks with, the microphone, the speakers, how it looks, the feedback");
        let en: Vec<String> = settings(&MenuView { locale: "en".into(), ..v.clone() }).into_iter().map(|x| x.label).collect();
        assert_eq!(en, ["Assistant", "Microphone", "Voice", "Interface", "Feedback and debugging"]);
        let chat: Vec<(String, Icon, String)> = chat_sections(&v).into_iter().map(|x| (x.id, x.icon, x.label)).collect();
        assert_eq!(chat, [
            ("assistant".to_string(), Icon::Brain, "Ассистент".to_string()),
            ("ear".into(), Icon::Mic, "Микрофон".into()),
            ("mouth".into(), Icon::Headphones, "Озвучка".into()),
            ("eye".into(), Icon::Eye, "Глаз".into()),
        ], "the sections of a chat: who it is, what it is heard with, voiced with, and what it clicks with");
    }

    /// 2026-12-14 (author, pointing at «Инструменты» and «Команды» of the main window: «перенести вообще eye voice
    /// microphone assistant вот сюда, то есть конфиг из общего юзер спейса перенести в локальные чаты»). What a talk
    /// is heard and voiced with is a chat's own (chat_config::TALK, and its mode): its rows are with the chat's tools.
    /// What belongs to the room and the devices stays in «Параметры», each row in one place only.
    #[test]
    fn the_rows_of_a_chat_are_in_the_main_window_and_those_of_the_room_in_the_settings() {
        fn keys(sections: Vec<Section>) -> Vec<String> {
            fn walk(e: &[Entry], out: &mut Vec<String>) {
                for x in e {
                    match x {
                        Entry::Setting { key, row, .. } => {
                            out.push(key.clone());
                            walk(std::slice::from_ref(row.as_ref()), out);
                        }
                        Entry::Sub { items, .. } => walk(items, out),
                        _ => {}
                    }
                }
            }
            let mut out = Vec::new();
            sections.iter().for_each(|x| walk(&x.rows, &mut out));
            out
        }
        let v = MenuView {
            modes: test_modes(&["tutor", "assistant"]), stt: "whisper".into(), models: crate::local_models::standard(),
            inputs: vec!["Headset".into()], outputs: vec!["Speakers".into()], ..claude_view()
        };
        let (chat, room) = (keys(chat_sections(&v)), keys(settings(&v)));
        let of_chat = ["mode", "language", "barge_in", "smart_turn", "turn_wait_ms", "tts", "rate_percent", "speech_chunking"];
        let of_room = ["input_device", "echo_cancel", "output_device", "volume_percent", "sound_volume", "locale"];
        for key in of_chat {
            assert!(chat.iter().any(|k| k == key) && !room.iter().any(|k| k == key), "{key} is the chat's: {chat:?} / {room:?}");
        }
        for key in of_room {
            assert!(room.iter().any(|k| k == key) && !chat.iter().any(|k| k == key), "{key} is the room's: {chat:?} / {room:?}");
        }
        // the lists of the models with their «Установить» and «Удалить» go where the choice is
        let lists = |sections: Vec<Section>, id: &str| sections.into_iter().find(|x| x.id == id).map(|x| x.rows.iter().filter(|r| matches!(r, Entry::Sub { .. })).count());
        assert_eq!(lists(chat_sections(&v), "eye"), Some(1), "the eye's models");
        assert!(lists(chat_sections(&v), "ear").is_some_and(|n| n >= 1), "the recognisers");
        assert!(settings(&v).iter().all(|x| x.id != "eye"), "the eye has nothing of the room");
        // one mode only: nothing to choose, so no section of the assistant among the chat's
        assert!(chat_sections(&MenuView { modes: test_modes(&["assistant"]), ..v }).iter().all(|x| x.id != "assistant" && !x.rows.is_empty()));
    }

    /// The mode is the first row of «Ассистент» (author, 2026-12-07): a list of the modes, and beside it a sign with no
    /// words that opens the folder of the person's own modes.
    #[test]
    fn the_mode_is_the_first_row_of_the_assistant_with_the_sign_of_its_folder() {
        for locale in ["ru", "en"] {
            let v = MenuView { locale: locale.into(), mode: "assistant".into(), modes: test_modes_in(locale, &["assistant", "tutor", "english"]), ..view() };
            let rows = section_raw(&v, "assistant");
            let Entry::Setting { key, about, control, row, buttons } = &rows[0] else { panic!("{:?}", rows[0]) };
            assert_eq!(key, "mode");
            assert!(!about.is_empty() && !about.starts_with("about."), "{about}");
            assert_eq!(*control, Some(trayui::model::Control::Dropdown), "the modes grow with the folder: a list");
            assert!(matches!(&buttons[..], [(words, Command::OpenModes)] if words.is_empty()), "{buttons:?}");
            let Entry::Sub { items, .. } = row.as_ref() else { panic!("{row:?}") };
            let got: Vec<(Option<bool>, Option<Command>)> = items.iter().map(|e| match e {
                Entry::Item { checked, command, .. } => (*checked, command.clone()),
                _ => panic!("{e:?}"),
            }).collect();
            assert_eq!(got, vec![(Some(true), None), (Some(false), Some(Command::Mode("tutor".into()))), (Some(false), Some(Command::Mode("english".into())))]);
        }
        assert_eq!(trayui::model::Act::icon(&Command::OpenModes), trayui::model::Icon::Folder);
        assert!(Command::OpenModes.closes_menu(), "the folder opens in a window of its own");
    }

    /// What goes to the author (share) is the first row of «Отзыв и отладка»: three segments with a grey line of what
    /// each sends; a click takes the path of the choice in «Мастер».
    #[test]
    fn what_goes_to_the_author_is_the_first_row_of_the_feedback() {
        for (locale, names) in [("ru", ["Всё с текстом", "Только метрики", "Ничего"]), ("en", ["Everything with text", "Metrics only", "Nothing"])] {
            let v = MenuView { locale: locale.into(), share: "numbers".into(), ..view() };
            let rows = section_raw(&v, "feedback");
            let Entry::Setting { key, about, row, .. } = &rows[0] else { panic!("{:?}", rows[0]) };
            assert_eq!(key, "share");
            assert!(!about.is_empty() && !about.starts_with("about."), "{about}");
            let Entry::Sub { items, .. } = row.as_ref() else { panic!("{row:?}") };
            let got: Vec<(String, Option<bool>, Option<Command>)> = items.iter().map(|e| match e {
                Entry::Item { label, checked, command, .. } => (label.clone(), *checked, command.clone()),
                _ => panic!("{e:?}"),
            }).collect();
            assert_eq!(got, vec![
                (names[0].to_string(), Some(false), Some(Command::Share("text"))),
                (names[1].to_string(), Some(true), None),
                (names[2].to_string(), Some(false), Some(Command::Share("off"))),
            ]);
        }
        assert!(!Command::Share("text").closes_menu());
    }

    #[test]
    fn feedback_is_one_click_from_the_top_and_opens_no_window() {
        let e = section(&view(), "feedback");
        assert!(e.iter().any(
            |x| matches!(x, Entry::Item { label, command: Some(Command::Feedback), .. } if label == "Оставить отзыв")
        ));
        assert!(Command::Feedback.closes_menu(), "the talk begins: the menu goes");
    }

    /// «Знакомство» is a mode of its own: it stands among the modes, not as an item apart.
    #[test]
    fn the_tour_is_a_mode_among_the_modes() {
        let v = MenuView { modes: test_modes(&["assistant", "welcome"]), mode: "assistant".into(), ..view() };
        let f = flat(&v);
        assert!(f.iter().any(
            |x| matches!(x, Entry::Item { label, command: Some(Command::Mode(m)), .. } if m == "welcome" && label == "Мастер")
        ));
        assert!(!f.iter().any(|x| matches!(x, Entry::Item { command: Some(Command::Welcome), .. })), "no item apart");
    }

    /// The coder (the author, 2026-12-04) is a mode like the others: in the menu, with its prompt, its reminder, its
    /// standard grammar and its words in every language, and every `{prompt.KEY}` of its prompt is a key of each locale.
    #[test]
    fn the_coder_is_a_whole_mode() {
        let v = MenuView { modes: test_modes(&["assistant", "coder"]), mode: "assistant".into(), ..view() };
        assert!(flat(&v).iter().any(|x| matches!(x, Entry::Item { command: Some(Command::Mode(m)), .. } if m == "coder")));
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let prompt = std::fs::read_to_string(root.join("voice/prompts/coder.txt")).unwrap();
        let reminder = std::fs::read_to_string(root.join("voice/prompts/coder-reminder.txt")).unwrap();
        assert!(reminder.starts_with("[Reminder, not from the user:"), "{reminder}");
        assert!(root.join("voice/grammar/coder.md").is_file(), "its standard grammar");
        let keys: Vec<&str> = [prompt.as_str(), reminder.as_str()].iter()
            .flat_map(|t| t.split("{prompt.").skip(1).filter_map(|r| r.split_once('}').map(|(k, _)| k)))
            .collect();
        for lang in trayui::locale::LANGS {
            let words: serde_json::Value =
                serde_json::from_str(&std::fs::read_to_string(root.join(format!("core/crates/trayui/locale/{lang}.json"))).unwrap()).unwrap();
            assert!(crate::commands::book(lang).contains_key("cmd.mode_coder"), "{lang}: the phrases of the coder's mode");
            for key in &keys {
                assert!(words[format!("prompt.{key}")].is_string(), "{lang}: prompt.{key} of the coder's prompt");
            }
        }
    }

    /// The coder keeps the assistant's command forms except draw. When to use an explanation is mode-specific.
    #[test]
    fn the_coder_has_every_command_of_the_assistant_but_draw() {
        let prompts = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../voice/prompts");
        let read = |f: &str| std::fs::read_to_string(prompts.join(f)).unwrap().replace("\r\n", "\n");
        let (assistant, coder) = (read("assistant.txt"), read("coder.txt"));
        let (_, commands) = assistant.split_once("\nCommands\n").unwrap();
        let commands = commands.split("\nNotes and canvas cards").next().unwrap();
        for line in commands.lines().filter(|l| !l.trim().is_empty() && !l.contains("draw")) {
            let syntax = line.split(" Explain anything complex").next().unwrap();
            assert!(coder.lines().any(|c| c == syntax), "the coder lacks: {syntax}");
        }
        assert!(!coder.contains("[[draw"), "no draw in the coder");
    }

    #[test]
    fn the_coder_finishes_the_model_before_opening_it() {
        let prompt = include_str!("../../../../voice/prompts/coder.txt");
        assert!(!prompt.contains("first create it empty"), "the overview and component cards must be filled before opening");
        assert!(prompt.contains("complete the model in the same turn"));
    }

    #[test]
    fn the_coder_explains_the_model_with_hints_on_request() {
        for prompt in [
            include_str!("../../../../voice/prompts/coder.txt"),
            include_str!("../../../../voice/prompts/coder-reminder.txt"),
        ] {
            assert!(!prompt.contains("always in steps") && !prompt.contains("show the ways on with a hint"), "model writing must not wait for hint choices");
            assert!(prompt.contains("Explain the model only when I ask"));
        }
    }

    #[test]
    fn the_coder_follows_my_lead_on_details_and_implements_when_asked() {
        let prompt = include_str!("../../../../voice/prompts/coder.txt");
        assert!(!prompt.contains("First ask with a hint whether I predict it or you write it"), "no automatic choice before expanding the model");
        assert!(!prompt.contains("only when I say «{prompt.write}» or «{prompt.fix}»"));
        assert!(prompt.contains("I may expand and edit the model myself"));
        assert!(prompt.contains("When I ask you to solve or fix"));
    }

    /// The short menu by the clock holds only what is needed at any second; «Параметры» opens the window at its
    /// first section (the author's layout, 2026-11-27).
    #[test]
    fn the_short_menu_holds_only_what_is_needed_at_any_second() {
        let e = entries(&view());
        assert_eq!(
            labels(&e),
            ["Режим: Сократ", "Открыть чат", "—", "Выключить модели (F9) · освободить память и видеокарту", "Параметры", "Выход"]
        );
        assert!(matches!(&e[4], Entry::Item { command: Some(Command::Settings("assistant")), .. }));
        assert!(Command::Settings("assistant").closes_menu(), "the window opens: the menu goes");
    }

    /// A row of the window is the very row the menu had: model_rows go into «Ухо» unchanged.
    #[test]
    fn a_row_moves_into_the_window_unchanged() {
        let v = view();
        let models = model_rows(&v.ear_models, v.confirm_delete.as_deref(), &v.locale);
        assert!(section(&v, "ear").iter().any(|x| matches!(x, Entry::Sub { items, .. } if *items == models)), "the recognition models");
        assert!(section(&v, "mouth").iter().any(|x| matches!(x, Entry::Slider { slide: Slide::Volume, .. })), "the loudness in «Рот»");
        let has = |rows: &[Entry], f: &dyn Fn(&Command) -> bool| rows.iter().any(|x| matches!(x, Entry::Sub { items, .. } if items.iter().any(|i| matches!(i, Entry::Item { command: Some(c), .. } if f(c)))));
        let ui = section(&v, "interface");
        assert!(has(&ui, &|c| matches!(c, Command::Theme(_))) && has(&ui, &|c| matches!(c, Command::Language(_))), "theme and language");
        assert!(!entries(&v).iter().any(|x| matches!(x, Entry::Item { command: Some(Command::Feedback | Command::Restart), .. })), "feedback and debugging left the menu");
    }

    #[test]
    fn only_the_selected_provider_is_checked() {
        let mut v = view();
        for (active, inactive) in [("claude", "codex"), ("codex", "claude")] {
            v.brain = active.into();
            let items = &assistants(&v);
            assert!(items
                .iter()
                .any(|item| matches!(item, Entry::Item { checked: Some(true), enabled: false, command: None, .. })));
            assert!(items.iter().any(|item| matches!(
                item, Entry::Item { checked: Some(false), command: Some(Command::Brain(brain)), .. } if *brain == inactive
            )));
        }
        let e = entries(&v);
        let Entry::Sub { items: modes, .. } = &e[0] else { panic!("the modes are a group") };
        assert!(matches!(&modes[0], Entry::Item { checked: Some(true), command: None, .. }), "tutor is on");
        assert!(matches!(&modes[1], Entry::Item { command: Some(Command::Mode(m)), .. } if m == "assistant"));
    }

    #[test]
    fn an_own_model_over_an_api_is_the_third_assistant() {
        let mut v = view();
        let items = &assistants(&v);
        assert_eq!(labels(items), ["Claude", "Codex", "Своя модель…"], "none set up yet: only the plus");
        assert!(matches!(&items[2], Entry::Item { command: Some(Command::OwnModel), .. }));
        v.api_model = "qwen3-32b".into();
        let items = &assistants(&v);
        assert_eq!(
            labels(items),
            ["Claude", "Codex", "API · qwen3-32b", "Своя модель…"],
            "set up: it is in the list, the plus below"
        );
        assert!(matches!(&items[2], Entry::Item { command: Some(Command::Brain("api")), .. }));
        v.brain = "api".into();
        assert_eq!(subtitle(&v), "API · qwen3-32b · Сократ");
        assert!(Command::OwnModel.closes_menu(), "its window opens: the menu goes");
    }

    /// «Инструменты Daimo» in the settings of Claude and of Codex: on, Daimo's tool grammar is in their prompt.
    #[test]
    fn claude_and_codex_have_the_checkbox_of_daimos_tools() {
        let mut v = claude_view();
        let on = |v: &MenuView, brain: &'static str| flat(v).into_iter().find_map(|x| match x {
            Entry::Item { label, checked, command: Some(Command::DaimoTools(b)), .. } if label == "Инструменты Daimo" && b == brain => checked,
            _ => None,
        });
        assert_eq!(on(&v, "claude"), Some(false));
        v.daimo_tools = true;
        assert_eq!(on(&v, "claude"), Some(true));
        v.brain = "codex".into();
        v.choices.codex_models = vec!["gpt-6.1-sol".into()];
        assert_eq!(on(&v, "codex"), Some(true));
        assert!(!Command::DaimoTools("codex").closes_menu(), "a choice: seen checked at once");
    }

    /// The own models: each server by its address with the models its check found, each a choice, a model without
    /// tool calling marked so, and «check again» that tries the servers once more. Two servers stand side by side.
    #[test]
    fn an_own_model_shows_the_models_that_answered_and_can_be_checked_again() {
        use crate::own_model::{Check, Checking, Probed, Server};
        let mut v = view();
        let rows = group(&v, "Свои модели");
        assert!(matches!(&rows[..], [Entry::Text { .. }]), "no server yet: one line, nothing to check");
        let local = Server { base_url: "http://localhost:1234/v1".into(), models: vec![
            Probed { id: "qwen".into(), tools: true, why: None },
            Probed { id: "gemma".into(), tools: false, why: None },
        ] };
        let cloud = Server { base_url: "https://b.example/v1".into(), models: vec![Probed { id: "flash".into(), tools: true, why: None }] };
        v.api_servers = vec![(local.clone(), true), (cloud, false)];
        (v.api_base_url, v.api_model) = ("http://localhost:1234/v1".into(), "qwen".into());
        let rows = group(&v, "Свои модели");
        let server = |rows: &[Entry], at: &str| rows.iter().find_map(|e| match e { Entry::Sub { label, items, .. } if label == at => Some(items.clone()), _ => None }).unwrap();
        let first = server(&rows, "http://localhost:1234/v1");
        assert!(first.iter().any(|e| matches!(e, Entry::Item { label, checked: Some(true), command: None, .. } if label == "qwen")), "the chosen one is checked");
        assert!(first.iter().any(|e| matches!(e, Entry::Item { label, command: Some(Command::ApiModel(_, id)), .. } if label == "gemma · только текст" && id == "gemma")), "text only, in words of the locale");
        let second = server(&rows, "https://b.example/v1");
        assert!(second.iter().any(|e| matches!(e, Entry::Item { label, command: Some(Command::ApiModel(_, id)), .. } if label == "flash" && id == "flash")), "the second server keeps its models");
        assert!(second.iter().any(|e| matches!(e, Entry::Text { label, .. } if label.contains("ключа"))), "its key is missing: it says so");
        assert!(rows.iter().any(|e| matches!(e, Entry::Item { label, command: Some(Command::OwnModelCheck), .. } if label == "Проверить снова")));
        // a check under way: the whole list of the server at once, each waiting until it answers
        v.api_checking = true;
        v.api_progress = Some(Checking { base_url: local.base_url.clone(), models: vec![("qwen".into(), Check::Tools), ("gemma".into(), Check::Text), ("phi".into(), Check::Waiting)] });
        let rows = group(&v, "Свои модели");
        let first = server(&rows, "http://localhost:1234/v1");
        assert_eq!(first.len(), 3, "{first:?}");
        assert!(matches!(&first[1], Entry::Item { label, enabled: false, action: Some((_, Command::Nothing)), .. } if label == "phi"), "waits");
        assert!(matches!(&first[0], Entry::Item { label, enabled: false, .. } if label == "gemma · только текст"), "marked as it finished");
        assert!(rows.iter().any(|e| matches!(e, Entry::Item { command: None, action: Some((_, Command::Nothing)), label, .. } if label == "Проверить снова")), "the check under way waits");
        (v.api_checking, v.api_progress) = (false, None);
        v.api_servers = vec![(Server { base_url: local.base_url.clone(), models: Vec::new() }, true)];
        let rows = group(&v, "Свои модели");
        assert!(server(&rows, "http://localhost:1234/v1").iter().any(|e| matches!(e, Entry::Text { label, .. } if label.contains("ни одной модели"))), "an address with no model that answered says so");
        assert!(!Command::OwnModelCheck.closes_menu() && !Command::ApiModel("http://x".into(), "x".into()).closes_menu() && !Command::OwnModelProgress.closes_menu(), "the list stays open and shows the check");
    }

    #[test]
    fn each_assistant_is_one_row_with_its_action_install_sign_in_or_sign_out() {
        let mut v = view();
        v.claude_found = false;
        v.codex_found = true;
        v.codex_signed_in = false;
        let items = &assistants(&v);
        assert_eq!(labels(items), ["Claude", "Codex", "Своя модель…"], "no separate rows for install or sign in");
        assert!(
            matches!(&items[0], Entry::Item { action: Some((a, Command::Install("claude"))), command: Some(Command::Install("claude")), .. } if a == "Установить"),
            "«Установить» on its button, and a click on the row itself installs"
        );
        assert!(!Command::Install("claude").closes_menu(), "the menu stays and shows the install going");
        v.brain = "claude".into();
        let i3 = &assistants(&v);
        assert!(
            matches!(&i3[0], Entry::Item { checked: Some(false), enabled: true, .. }),
            "chosen but missing: no check, a click installs"
        );
        assert!(
            trayui::model::Act::leads(&Command::Install("claude")),
            "the install icon stands where the check would"
        );
        v.installing = Some("claude");
        let i2 = &assistants(&v);
        assert!(
            matches!(&i2[0], Entry::Item { action: Some((a, _)), command: None, enabled: false, .. } if a == "(устанавливается…)")
        );
        v.installing = None;
        assert!(matches!(&items[1], Entry::Item { action: Some((a, Command::SignIn("codex"))), .. } if a == "Войти"));
        v.codex_signed_in = true;
        let items = &assistants(&v);
        assert!(matches!(&items[1], Entry::Item { action: Some((a, Command::SignOut("codex"))), .. } if a == "Выйти"));
        assert!(
            Command::SignIn("codex").closes_menu() && Command::SignOut("codex").closes_menu(),
            "a window of its own opens"
        );
    }

    fn mic(v: &MenuView) -> Vec<Entry> {
        let Some(Entry::Sub { items, .. }) = flat(v)
            .into_iter()
            .find(|x| matches!(x, Entry::Sub { label, .. } if label.starts_with("Микрофон")))
        else {
            panic!("no microphone submenu")
        };
        items
    }

    /// «Только мой голос» needs a print: without one its switch is grey with a line that says to record the voice,
    /// and «Записать мой голос» stands right beside the switch; with one it switches, and «Записать голос заново» and
    /// «Удалить отпечаток» stand beside it. No other row of the group is about the print (author, 2026-11-29).
    #[test]
    fn only_my_voice_waits_for_a_recorded_print_with_its_buttons_beside_the_switch() {
        let processing = |v: &MenuView| {
            let rows = super::ear_rows(v);
            let Some(Entry::Sub { items, .. }) = rows.into_iter().find(|x| matches!(x, Entry::Sub { label, .. } if label == "Обработка микрофона")) else { panic!() };
            items
        };
        let none = processing(&view());
        assert_eq!(none.len(), 2, "the echo and the switch: {none:?}");
        let Entry::Setting { key, about, row, buttons, .. } = &none[1] else { panic!("{:?}", none[1]) };
        assert_eq!((key.as_str(), about.as_str()), ("speaker_check", crate::locale::strings("ru").t("about.speaker_check_no_print").as_str()));
        assert!(matches!(row.as_ref(), Entry::Item { checked: Some(false), enabled: false, command: None, .. }), "{row:?}");
        assert_eq!(buttons, &[("Записать мой голос".to_string(), Command::VoicePrint(true))]);
        let some = processing(&MenuView { voice_print: true, ..view() });
        let Entry::Setting { row, buttons, .. } = &some[1] else { panic!() };
        assert!(matches!(row.as_ref(), Entry::Item { enabled: true, command: Some(Command::Net("speaker_check")), .. }));
        assert_eq!(buttons, &[("Записать голос заново".to_string(), Command::VoicePrint(true)), ("Удалить отпечаток голоса".to_string(), Command::VoicePrint(false))]);
        assert_eq!(some.len(), 2);
    }

    #[test]
    fn each_network_is_checked_as_it_is_and_switches_by_its_key() {
        let e = mic(&MenuView { voice_print: true, ..view() });
        let Some(Entry::Sub { items, .. }) =
            e.iter().find(|x| matches!(x, Entry::Sub { label, .. } if label == "Обработка микрофона"))
        else {
            panic!()
        };
        assert!(matches!(
            &items[0],
            Entry::Item { checked: Some(true), command: Some(Command::Net("echo_cancel")), .. }
        ));
        assert!(matches!(
            &items[1],
            Entry::Item { checked: Some(false), command: Some(Command::Net("speaker_check")), .. }
        ));
    }

    fn whisper_row(installed: bool, active: bool, loaded: bool) -> crate::local_models::ModelRow {
        crate::local_models::ModelRow {
            id: "whisper".into(), label: "Whisper (GPU)".into(), files_bytes: if installed { 1_610_612_736 } else { 0 },
            cache_bytes: if installed { 2_097_152 } else { 0 }, installed, active, loaded: active && loaded, installing: false, address: None,
        }
    }

    /// A model of the voice has the row a model of recognition has: its size on disk and its bin, or the arrow that
    /// fetches it, in the list of voices.
    #[test]
    fn a_voice_model_has_the_row_of_a_model() {
        let silero = crate::local_models::ModelRow { id: "silero".into(), label: "Silero v5".into(), files_bytes: 1, installed: true, ..Default::default() };
        let v = MenuView { mouth_models: vec![silero], ..view() };
        let delete = flat(&v).into_iter().any(|e| matches!(e, Entry::Item { ref label, action: Some((_, Command::ModelDelete(ref id))), .. } if id == "silero" && label.starts_with("Silero v5")));
        assert!(delete, "{:?}", labels(&flat(&v)));
        let missing = crate::local_models::ModelRow { id: "silero".into(), label: "Silero v5".into(), ..Default::default() };
        let v = MenuView { mouth_models: vec![missing], ..view() };
        assert!(flat(&v).into_iter().any(|e| matches!(e, Entry::Item { command: Some(Command::ModelInstall(ref id)), .. } if id == "silero")));
    }

    /// «Глаз» (2026-12-12): the models that find where to click, the chosen one checked, a click on another chooses it,
    /// a missing one is fetched by its row.
    #[test]
    fn the_eye_is_chosen_from_its_models_in_the_window() {
        let row = |id: &str, label: &str, installed: bool, active: bool| crate::local_models::ModelRow {
            id: id.into(), label: label.into(), files_bytes: u64::from(installed), installed, active, ..Default::default()
        };
        let v = MenuView { eye_models: vec![row("holo", "Holo", true, true), row("base", "Another", true, false), row("large", "Missing", false, false)], ..view() };
        let rows = section(&v, "eye");
        let Some(Entry::Sub { label, items, .. }) = rows.first() else { panic!("{rows:?}") };
        assert_eq!(label, "Чем Daimo находит, куда нажать: Holo");
        assert!(matches!(&items[0], Entry::Item { checked: Some(true), .. }), "{items:?}");
        assert!(matches!(&items[1], Entry::Item { checked: Some(false), command: Some(Command::ModelStart(id)), .. } if id == "base"));
        assert!(matches!(&items[2], Entry::Item { command: Some(Command::ModelInstall(id)), .. } if id == "large"));
    }

    /// A voice of the person's own server is named with its address, as its model of recognition is.
    #[test]
    fn a_server_voice_names_its_address() {
        let mut models = crate::local_models::standard();
        models.mouth.push(serde_json::from_value(serde_json::json!({"id": "piper", "label": "Piper", "engine": "wyoming", "address": "h:1", "timeout_s": 5, "voices": ["ru_RU-irina"]})).unwrap());
        let v = MenuView { models, ..view() };
        let irina = flat(&v).into_iter().find(|e| matches!(e, Entry::Item { command: Some(Command::Tts(ref id)), .. } if id == "ru_RU-irina"));
        let Some(Entry::Item { label, .. }) = irina else { panic!("{:?}", labels(&flat(&v))) };
        assert_eq!(label, "ru_RU-irina (h:1)");
    }

    fn engines(v: &MenuView) -> Vec<Entry> {
        let Some(Entry::Sub { items, .. }) = mic(v).into_iter()
            .find(|x| matches!(x, Entry::Sub { label, .. } if label.starts_with("Распознавание речи")))
        else {
            panic!("the group of recognition")
        };
        items
    }

    /// Both engines in «Микрофон» (author, 2026-12-06: «почему я не могу выбирать Parakeet, Whisper»): the heading
    /// names the chosen one, the other is one click away.
    #[test]
    fn the_heading_names_the_chosen_engine_and_the_other_starts_with_a_click() {
        let parakeet = crate::local_models::ModelRow { id: "parakeet".into(), label: "Parakeet (CPU)".into(), files_bytes: 670_000_000,
            cache_bytes: 0, installed: true, active: true, loaded: true, installing: false, address: None };
        let v = MenuView { ear_models: vec![parakeet, whisper_row(true, false, true)], ..view() };
        assert!(mic(&v).iter().any(|x| matches!(x, Entry::Sub { label, .. } if label == "Распознавание речи: Parakeet (CPU)")), "{:?}", labels(&mic(&v)));
        let items = engines(&v);
        assert!(matches!(&items[0], Entry::Item { checked: Some(true), command: None, .. }), "{items:?}");
        assert!(matches!(&items[1], Entry::Item { checked: Some(false), command: Some(Command::ModelStart(id)), .. } if id == "whisper"), "{items:?}");
    }

    #[test]
    fn each_recognition_model_is_one_row_with_its_two_sizes_and_its_delete() {
        let v = MenuView { ear_models: vec![whisper_row(true, true, true)], ..view() };
        let items = engines(&v);
        assert!(matches!(&items[..], [Entry::Item { label, checked: Some(true), command: None, action: Some((delete, Command::ModelDelete(id))), .. }]
            if label.contains("1,5 ГБ") && label.contains("кэш 2,0 МБ") && delete == "Удалить" && id == "whisper"), "{items:?}");
        let v = MenuView { ear_models: vec![whisper_row(true, true, false)], ..view() };
        assert!(matches!(&engines(&v)[0], Entry::Item { checked: Some(true), command: Some(Command::ModelStart(id)), .. } if id == "whisper"),
            "the models unloaded: a click loads it");
        let v = MenuView { ear_models: vec![whisper_row(true, false, false)], ..view() };
        assert!(matches!(&engines(&v)[0], Entry::Item { checked: Some(false), command: Some(Command::ModelStart(_)), .. }));
    }

    /// A server of the person's own has nothing on this disk: its row names its address, and there is nothing to
    /// delete or to install.
    #[test]
    fn a_server_row_names_its_address_and_has_no_delete() {
        let row = crate::local_models::ModelRow { id: "w".into(), label: "My Whisper".into(), installed: true, active: true, loaded: true,
            address: Some("127.0.0.1:10300".into()), ..Default::default() };
        let v = MenuView { ear_models: vec![row], ..view() };
        assert!(matches!(&engines(&v)[..], [Entry::Item { label, checked: Some(true), command: None, action: None, .. }]
            if label == "My Whisper (127.0.0.1:10300)"), "{:?}", engines(&v));
    }

    #[test]
    fn a_deleted_model_never_looks_chosen_and_installs_from_its_row() {
        let v = MenuView { ear_models: vec![whisper_row(false, true, false)], ..view() };
        let items = engines(&v);
        assert!(matches!(&items[0], Entry::Item { checked: Some(false), command: Some(Command::ModelInstall(id)), action: Some((words, Command::ModelInstall(_))), .. }
            if id == "whisper" && words == "(не установлена)"), "{items:?}");
        assert!(trayui::model::Act::leads(&Command::ModelInstall("whisper".into())), "the install sign stands where the check would");
        let mut row = whisper_row(false, true, false);
        row.installing = true;
        let v = MenuView { ear_models: vec![row], ..view() };
        assert!(matches!(&engines(&v)[0], Entry::Item { command: None, action: Some((_, Command::Nothing)), checked: Some(false), .. }));
    }

    #[test]
    fn a_delete_asks_first_with_the_sizes_and_refuses_a_loaded_model() {
        let v = MenuView { ear_models: vec![whisper_row(true, true, false)], confirm_delete: Some("whisper".into()), ..view() };
        let items = engines(&v);
        assert!(matches!(&items[..], [
            Entry::Item { .. }, Entry::Text { label, .. },
            Entry::Item { command: Some(Command::ModelDeleteYes(yes)), .. }, Entry::Item { command: Some(Command::ModelDeleteNo), .. },
        ] if label.contains("1,5 ГБ") && label.contains("2,0 МБ") && yes == "whisper"), "{items:?}");
        let v = MenuView { ear_models: vec![whisper_row(true, true, true)], confirm_delete: Some("whisper".into()), ..view() };
        assert!(matches!(&engines(&v)[..], [
            Entry::Item { .. }, Entry::Text { .. },
            Entry::Item { command: Some(Command::Toggle), .. }, Entry::Item { command: Some(Command::ModelDeleteNo), .. },
        ]), "a loaded model: unload first, no «да»");
        for c in [Command::ModelDelete("w".into()), Command::ModelDeleteNo, Command::ModelDeleteYes("w".into()), Command::ModelInstall("w".into())] {
            assert!(!c.closes_menu(), "{c:?}: the menu stays and shows what happens");
        }
    }

    /// «Сбросить настройки» stands in «Интерфейс» and asks first: «да», «да и папку заметок» or «нет», in the words of
    /// the locale; none of them closes the window.
    #[test]
    fn browser_extension_can_be_set_up_again_from_interface_settings() {
        let rows = section(&view(), "interface");
        assert!(rows.iter().any(|row| matches!(row, Entry::Item { label, command: Some(Command::InstallBrowserExtension), .. }
            if label == "Установить расширение для браузера")));
    }

    #[test]
    fn a_reset_of_the_settings_asks_first_in_the_interface() {
        let rows = section(&view(), "interface");
        assert!(matches!(rows.last(), Some(Entry::Item { label, command: Some(Command::ResetSettings), .. }) if label == "Сбросить настройки"), "{rows:?}");
        let v = MenuView { confirm_reset: true, locale: "en".into(), ..view() };
        let rows = section(&v, "interface");
        assert!(matches!(&rows[rows.len() - 5..], [
            Entry::Item { command: Some(Command::ResetSettings), .. },
            Entry::Text { label: ask, .. },
            Entry::Item { command: Some(Command::ResetSettingsYes(false)), .. },
            Entry::Item { command: Some(Command::ResetSettingsYes(true)), label: folder, .. },
            Entry::Item { command: Some(Command::ResetSettingsNo), .. },
        ] if ask.contains("standard") && folder.contains("notes folder")), "{rows:?}");
        for c in [Command::ResetSettings, Command::ResetSettingsYes(false), Command::ResetSettingsYes(true), Command::ResetSettingsNo] {
            assert!(!c.closes_menu(), "{c:?}: the window stays and shows what happens");
        }
    }

    /// «Обновления» in «Интерфейс»: the switch of the silent update with its grey line, then the installed versions
    /// newest first, each with its day and its line of what changed; `[[set: silent_update]]` takes the same key.
    #[test]
    fn the_updates_group_has_the_silent_switch_and_the_installed_versions() {
        let installed = |version: &str, day: Option<&str>, line: &str| crate::update::Installed { version: version.into(), day: day.map(Into::into), line: line.into() };
        let v = MenuView { silent_update: true, versions: vec![installed("0.1.12", Some("28.11.2026"), "Чаты слева"), installed("0.1.9", None, "Тихо")], ..view() };
        let group = section_raw(&v, "interface").into_iter().find_map(|e| match e {
            Entry::Sub { label, items, .. } if label == "Обновления" => Some(items),
            _ => None,
        }).expect("the group «Обновления»");
        assert!(matches!(&group[0], Entry::Setting { key, about, control: Some(Control::Switch), row, .. }
            if key == "silent_update" && about.starts_with("Новая версия ставится сама")
            && matches!(row.as_ref(), Entry::Item { label, checked: Some(true), command: Some(Command::SilentUpdate), .. } if label == "Тихое автообновление")), "{:?}", group[0]);
        let rows: Vec<(String, String)> = group[1..].iter().filter(|e| !matches!(e, Entry::Setting { key, .. } if key == "installed")).map(|e| match e {
            Entry::Setting { about, row, .. } => match row.as_ref() { Entry::Item { label, .. } => (label.clone(), about.clone()), _ => panic!() },
            _ => panic!("{e:?}"),
        }).collect();
        assert_eq!(rows, [("v0.1.12 · 28.11.2026".to_string(), "Чаты слева".to_string()), ("v0.1.9".into(), "Тихо".into())]);
        let keys = crate::settings::keys("interface", &v).unwrap();
        assert!(keys.iter().any(|k| k.key == "silent_update" && k.allowed == crate::settings::Allowed::Switch && k.now.as_deref() == Some("true")));
        assert!(!Command::SilentUpdate.closes_menu());
    }

    /// «Обновления»: «Установлена: v0.1.12» on top with a small refresh beside it, then the releases newest first. The
    /// newest is white with «Обновить» when it is newer than the installed one, its row shows the download as it goes,
    /// and «Запустить» once it is unpacked and ready; the older ones are grey, without a button, with their day and
    /// what changed.
    #[test]
    fn the_updates_group_lists_the_releases_with_the_newest_to_update() {
        let listed = |tag: &str, day: &str| crate::update::Listed { tag: tag.into(), day: day.into() };
        let releases = vec![listed("v0.1.13", "2026-11-28"), listed("v0.1.12", "2026-11-27")];
        let group = |v: &MenuView| section_raw(v, "interface").into_iter().find_map(|e| match e {
            Entry::Sub { label, items, .. } if label == "Обновления" => Some(items),
            _ => None,
        }).expect("the group «Обновления»");
        let row = |e: &Entry| match e { Entry::Setting { about, row, .. } => (about.clone(), row.as_ref().clone()), other => panic!("{other:?}") };
        let v = MenuView { version: "0.1.12".into(), releases: releases.clone(), ..view() };
        let g = group(&v);
        let (_, top) = row(&g[1]);
        assert!(matches!(&top, Entry::Item { label, action: Some((_, Command::CheckUpdate)), .. } if label == "Установлена: v0.1.12"), "{top:?}");
        let (about, newest) = row(&g[2]);
        assert!(matches!(&newest, Entry::Item { label, enabled: true, action: Some((button, Command::UpdateTo(tag))), .. }
            if label == "v0.1.13 · 28.11.2026" && button == "Обновить" && tag == "v0.1.13"), "{newest:?}");
        assert_eq!(about, crate::locale::strings("ru").get("whatsnew.0.1.13").unwrap_or_default());
        let (_, older) = row(&g[3]);
        assert!(matches!(&older, Entry::Item { label, enabled: false, action: None, command: None, .. } if label == "v0.1.12 · 27.11.2026"), "{older:?}");
        assert_eq!(g.len(), 4);
        let mb = 1024 * 1024;
        let going = crate::update::Status::Downloading { tag: "v0.1.13".into(), percent: 42, done: 63 * mb, total: 150 * mb, per_s: 5 * mb / 2 };
        let (about, _) = row(&group(&MenuView { update_now: going, ..v.clone() })[2]);
        assert_eq!(about, "Загружается 0.1.13 · 42 % · 63,0 из 150,0 МБ · 2,5 МБ/с", "the download in the row of its version");
        let ready = MenuView { update_now: crate::update::Status::Ready("v0.1.13".into()), ..v.clone() };
        assert!(matches!(row(&group(&ready)[2]).1, Entry::Item { action: Some((button, Command::Update)), .. } if button == "Запустить"));
        let latest = MenuView { version: "0.1.13".into(), ..v.clone() };
        assert!(matches!(row(&group(&latest)[2]).1, Entry::Item { enabled: true, action: None, .. }), "the installed newest: no button");
        assert!(!Command::CheckUpdate.closes_menu() && !Command::UpdateTo("v0.1.13".into()).closes_menu());
    }

    #[test]
    fn sizes_are_told_in_the_units_and_the_decimal_mark_of_the_language() {
        assert_eq!(super::size_text(1_610_612_736, "ru"), "1,5 ГБ");
        assert_eq!(super::size_text(1_610_612_736, "en"), "1.5 GB");
        assert_eq!(super::size_text(2_097_152, "ru"), "2,0 МБ");
        assert_eq!(super::size_text(3_072, "en"), "3.0 KB");
        assert_eq!(super::size_text(0, "ru"), "0 Б");
    }

    /// No item for the log: the debugging build on the author's machine opens it at its start, a tester's never does.
    #[test]
    fn the_debugging_build_opens_its_log_where_the_sources_are() {
        assert!(log_at_start(true, true));
        assert!(!log_at_start(true, false), "a tester: no window of the log");
        assert!(!log_at_start(false, true), "the plain build: none");
    }

    /// The log is the sign at the right end of the restart row: a click opens it.
    #[test]
    fn the_restart_row_opens_the_log_by_its_sign() {
        let f = flat(&view());
        assert!(f.iter().any(|x| matches!(x, Entry::Item { command: Some(Command::Restart), action: Some((_, Command::ShowLog)), .. })));
        assert_eq!(trayui::model::Act::icon(&Command::ShowLog), trayui::model::Icon::Log);
    }

    /// A tester has no sources to build the other build from: the release is the debugging build, and the restart
    /// into the other one is only where the sources are.
    #[test]
    fn without_the_sources_there_is_no_restart_into_the_other_build() {
        let v = MenuView { sources: false, debug: true, ..view() };
        assert!(!flat(&v).iter().any(|x| matches!(x, Entry::Item { command: Some(Command::Restart), .. })));
    }

    #[test]
    fn restart_is_never_greyed_for_a_missing_build_only_while_it_is_being_built() {
        let restart = |v: &MenuView| {
            flat(v)
                .into_iter()
                .find(|x| matches!(x, Entry::Item { label, .. } if label.starts_with("Перезапуск") || label.starts_with("Сборка")))
                .unwrap()
        };
        let mut v = view();
        assert!(
            matches!(restart(&v), Entry::Item { label, command: Some(Command::Restart), .. } if label == "Перезапуск в отладке")
        );
        v.debug = true;
        assert!(matches!(restart(&v), Entry::Item { label, .. } if label == "Перезапуск без отладки"));
        v.other_built = false;
        assert!(matches!(restart(&v), Entry::Item { enabled: true, command: Some(Command::Restart), .. }));
        v.building = true;
        assert!(matches!(restart(&v), Entry::Item { enabled: false, command: None, .. }));
    }

    #[test]
    fn the_english_menu_has_english_words_only_and_no_missing_key() {
        let cyrillic = |c: char| ('\u{0400}'..='\u{04FF}').contains(&c);
        let mut v = MenuView { locale: "en".into(), volume: 100, ..claude_view() };
        v.building = true;
        v.modes = test_modes_in("en", &v.modes.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>());
        fn all(e: &[Entry], out: &mut Vec<String>) {
            for x in e {
                match x {
                    Entry::Setting { about, row, .. } => {
                        out.push(about.clone());
                        all(std::slice::from_ref(row.as_ref()), out);
                    }
                    Entry::Item { label, .. } | Entry::Slider { label, .. } => out.push(label.clone()),
                    Entry::Sub { label, items, .. } => {
                        out.push(label.clone());
                        all(items, out);
                    }
                    Entry::Field { label, .. }
                    | Entry::Progress { label, .. }
                    | Entry::Stage { label, .. }
                    | Entry::Note { label, .. } | Entry::Text { label, .. } | Entry::Doing { label, .. } | Entry::Fold { label, .. } | Entry::Choice { label, .. } => out.push(label.clone()),
                    Entry::HintFooter { secondary, primary } => out.extend([secondary.0.clone(), primary.0.clone()]),
                    Entry::HintTabs { tabs, .. } => out.extend(tabs.iter().map(|t| t.0.clone())),
                    Entry::Separator | Entry::Message { .. } => {}
                    Entry::Command(c) => out.push(c.name.clone()),
                }
            }
        }
        let mut words = vec![subtitle(&v)];
        all(&entries(&v), &mut words);
        assert!(words.iter().any(|w| w == "Quit"));
        assert_eq!(subtitle(&v), "Sonnet 5.5 · medium · Socrates");
        for w in &words {
            assert!(!w.chars().any(cyrillic), "Russian left in the English menu: {w}");
            assert!(!w.starts_with("menu.") && !w.starts_with("mode.") && !w.contains("voice."), "a key shows: {w}");
        }
    }

    /// «Открыть чат» opens the main window of Daimo, with or without a conversation in the provider's app.
    #[test]
    fn open_chat_opens_the_main_window_even_without_a_remote_session() {
        let mut v = view();
        v.remote = None;
        let e = flat(&v);
        let open = e
            .iter()
            .find(|x| matches!(x, Entry::Item { label, .. } if label == "Открыть чат"))
            .unwrap();
        assert!(matches!(open, Entry::Item { enabled: true, command: Some(Command::OpenMain), .. }));
    }

    #[test]
    fn the_menu_has_no_microphone_row_and_the_last_before_quit_unloads_the_models() {
        let e = entries(&MenuView { locale: "ru".into(), models_on: true, ..view() });
        assert!(!e.iter().any(|x| matches!(x, Entry::Item { command: Some(Command::Mic), .. })), "the icon's click closes the microphone, the menu has no row for it (author, 2026-11-30)");
        assert!(!matches!(e.first(), Some(Entry::Separator)), "no separator above the first row");
        let before_quit = &e[e.len() - 3];
        assert!(matches!(before_quit, Entry::Item { label, command: Some(Command::Toggle), checked: None, .. } if label == "Выключить модели (F9) · освободить память и видеокарту"), "{before_quit:?}");
        let off = entries(&MenuView { locale: "ru".into(), models_on: false, ..view() });
        assert!(matches!(&off[off.len() - 3], Entry::Item { label, .. } if label == "Включить модели (F9)"));
        let en = entries(&MenuView { locale: "en".into(), models_on: true, ..view() });
        assert!(matches!(&en[en.len() - 3], Entry::Item { label, .. } if label == "Unload models (F9) · free RAM and GPU memory"));
        assert!(matches!(&e[e.len() - 2], Entry::Item { command: Some(Command::Settings(_)), .. }), "«Параметры» at the bottom, before «Выход»");
    }
}


#[cfg(test)]
mod open_codex_tests {
    use super::*;

    #[test]
    fn the_codex_menu_opens_the_current_thread_in_the_desktop_app() {
        let chat = "01234567-89ab-7cde-8123-456789abcdef";
        let view = MenuView { brain: "codex".into(), locale: "ru".into(), codex_thread: Some(chat.into()), ..Default::default() };
        assert!(entries(&view).iter().any(|e| matches!(e, Entry::Item { label, command: Some(Command::OpenMain), .. } if label == "Открыть чат")));
        let column = crate::main_window::chats(&view, &[]);
        let menu = crate::main_window::chat_menu(&view, &column[0].id, None);
        assert!(menu.iter().any(|e| matches!(e, Entry::Item { label, command: Some(c), .. } if label == "Открыть в Codex" && *c == Command::OpenRemote(format!("codex://threads/{chat}")))),
            "the main window keeps the way to the chat of the model that answers, in its app: the «⋯» of its row");
    }
}
