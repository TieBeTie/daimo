//! voice/config.json, the same file the Python tutor reads; only the keys this program uses, each with the Python
//! tutor's default.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::Value;

#[derive(Debug, Clone, Deserialize)]
pub struct Config {
    pub brain: String,
    pub codex: CodexConfig,
    pub model: String,
    pub effort: Option<String>,
    /// the auto-compact window: "auto" or a number of tokens (null: Claude Code's own)
    pub autocompact: Value,
    /// what the menu offers for Claude's model, effort and auto-compact window (empty: no such submenu)
    pub menu_choices: Choices,
    /// the popup menu: "auto" (as Windows), "light" or "dark", and the two palettes
    /// the language of the interface words, "ru" or "en": locale/*.json
    pub locale: String,
    /// the language Whisper is told, "auto" or one of menu_choices.languages
    pub language: String,
    pub theme: String,
    pub themes: BTreeMap<String, crate::theme::Colors>,
    pub permission_mode: String,
    pub remote_control: bool,
    /// the mode: "tutor", "assistant" or "director"
    pub prompt: String,
    /// the folders of the user's own modes (modes.rs), each holding one folder per mode; a relative one is in the
    /// state folder. The first is the one «Папка режимов» opens and the setup guide writes to.
    pub mode_dirs: Vec<String>,
    /// the compaction of the conversation when the platform decides it (`autocompact` "auto"), tokens: where a block
    /// of a mode with a negative `from` counts back from
    pub compact_auto_tokens: u64,
    /// all modes, the built-in and the user's, read by [`Config::load_modes`]
    #[serde(skip)]
    pub modes: crate::modes::Modes,
    /// the folder of notes the user chose at install: {workspace} in the prompts ("" until chosen)
    pub workspace: String,
    /// the keys «Сбросить настройки» leaves in the user's file: machine state, not settings (the notes folder, the own
    /// model's address and models, the tester's invitation); the sign-ins, chats and the master live elsewhere
    pub reset_keeps: Vec<String>,
    /// the microphone and the speakers chosen in the menu, by name (null: the default of Windows)
    pub mic_device: Option<String>,
    pub speaker_device: Option<String>,
    pub voice_ru: String,
    pub voice_ru_spare: String,
    /// the Silero voice that says the Russian sentences while the English voice is chosen
    pub voice_ru_local: String,
    pub voice_en: String,
    /// the local English model (Phonon) inside voice/, and its voice from voices/; an empty folder name turns it off
    pub phonon_model: String,
    pub phonon_voice: String,
    /// Zoey chosen on the card: Daimo puts her there while it is free (main.rs placer), else on the processor
    pub phonon_card: bool,
    /// the head of each Zoey sentence up to its first sample above this, dB below full scale, is cut: her click and the
    /// quiet after it (2026-12-04: click −40 dB, speech from −50…−30 dB)
    pub phonon_head_db: i32,
    pub rate_percent: i32,
    pub rate_step: i32,
    /// the loudness of the voice, percent of the recording: 100 as it is, 0 silent, up to 200 (config.json volume_percent)
    pub volume_percent: u32,
    pub live_port: u16,
    /// the title of the Live window: while it is in front, a phrase goes to the director
    pub live_window: String,
    /// the command that starts Live when a prompt comes and nobody listens, {prompt} in it; empty: none
    pub live_start: Vec<String>,
    pub mcp_deny: Vec<String>,
    pub packs: BTreeMap<String, Pack>,
    pub packs_on: Vec<String>,
    #[serde(default)]
    pub pack_modes: BTreeMap<String, PackMode>,
    /// the limits of the tools of a model run by Daimo (config.json `tool_harness`)
    pub tool_harness: ToolHarness,
    /// the list of the releases in «Обновления»: how many GitHub is asked for, and how long it may take (update.rs)
    pub update_releases: UpdateReleases,
    /// one recognition longer than this is stuck: reported to the journal, given up, the server restarted when it does
    /// not answer (hearing/watch.rs)
    pub stt_stuck_s: f64,
    /// «Записать мой голос»: how many phrases of the locale are repeated for the print (config.json `voice_print`)
    pub voice_print: VoicePrintCfg,
    /// the colours of the centre of the icon and the blink of recognition (config.json `tray_centre`)
    pub tray_centre: TrayCentre,
    /// the limits of the memory folder and its metric (config.json `memory`, memory.rs)
    pub memory: MemoryCfg,
    /// the conversation kept for a handoff to another model: replies, the bytes of each, bytes per token of a budget
    pub handoff_entries: usize,
    pub handoff_entry_bytes: usize,
    pub handoff_bytes_per_token: usize,
    /// the share of the budget the summary of a compact may take, and how many budgets of old replies its summarizer reads
    pub handoff_summary_share: f64,
    pub handoff_source_budgets: usize,
    /// the metric of each handoff into the journal: its bytes, the estimate and the provider's count (handoff.rs metric)
    pub handoff_metric: bool,
    /// how the models of a server are tried when an own model is added by its address and key (own_model.rs)
    pub api_probe: brain::api::ProbeCfg,
    /// the models of recognition and of the voice, each with its engine: those of the catalog beside the standard
    /// config (voice/catalog.json, local_models.rs)
    #[serde(skip)]
    pub models: crate::local_models::Models,
    /// «Инструменты Daimo» per assistant ("claude", "codex"): on, Daimo's tool grammar is in its prompt and its tool
    /// markers run; off, the model has only its own tools
    pub daimo_tools: BTreeMap<String, bool>,
    /// the tools of Daimo switched off one by one per assistant ("claude": ["run"]): left out of its prompt and refused
    pub daimo_tool_off: BTreeMap<String, Vec<String>>,
    /// the eye (the model that finds where to click) stays in memory from F9 where the chat has the tool click; false:
    /// it loads when the model looks at the screen (`eye_use`)
    pub eye_keep: bool,
    pub barge_in: bool,
    pub barge_ratio: f64,
    pub barge_min_rms: f64,
    /// the share of echo ticks that may pass the bar: it is the (1 - share) quantile of the echo, as CFAR
    pub barge_false_alarm: f64,
    /// how the echo bar is made: "quantile" at barge_false_alarm, or "mean_sigma", the mean plus barge_sigma spreads
    pub barge_bar: String,
    pub barge_sigma: f64,
    /// whether the silence of the room is measured and a voice must rise over it, or barge_min_rms is the level
    pub silence_floor: bool,
    /// whether a cut-in must reach the floor of my phrases (voice_rel_level of their median): a voice far quieter than
    /// mine, a talk with someone else in the room, does not stop the tutor
    pub barge_voice_floor: bool,
    /// phrases under the floor of my voice in a row after which I hear once to speak louder or raise the microphone
    /// (0: never)
    pub quiet_tell_after: usize,
    /// how long nobody goes on after a cut-in before the tutor says the cut question again, s
    pub resume_after_s: f64,
    /// how often the microphone is looked at while the tutor speaks, ms
    pub barge_tick_ms: Option<u64>,
    /// the rest of a cut-in, as turn::BargeCfg names them: loud ticks in a row, a held voice (share of the
    /// echo bar and seconds), the seconds of echo the bar needs and keeps, the ring of the room, the share in a gap
    pub barge_over_ticks: u32,
    pub barge_held_ratio: f64,
    pub barge_held_s: f64,
    pub barge_echo_s: f64,
    pub barge_ring_s: f64,
    pub barge_gap_ratio: f64,
    /// the windows of hearing, as listen::Windows names them
    pub hear_tail_s: f64,
    pub hear_probe_s: f64,
    pub hear_now_s: f64,
    pub hear_min_s: f64,
    pub vad_threshold: f32,
    /// the end-of-turn net (Smart Turn) called the phrase unfinished and I stay silent: it goes after this many ms
    pub turn_wait_ms: i32,
    /// the least and most of its slider
    pub turn_wait_range_ms: (i32, i32),
    /// the net decides that a phrase is finished and it goes at once; false: every phrase goes after turn_wait_ms
    pub smart_turn: bool,
    pub vad_min_speech_ms: f64,
    pub vad_min_silence_ms: f64,
    pub vad_speech_pad_ms: f64,
    pub hear_close_wait_s: f64,
    pub echo_recent_s: f64,
    pub echo_after_s: f64,
    /// how long the ring keeps the colour of a cut-in, of a voice, of a failed action, s
    pub ring_cut_in_s: f64,
    pub ring_voice_s: f64,
    pub ring_error_s: f64,
    /// the tail of a sentence heard this soon after it was sent goes with it, s
    pub join_tail_s: f64,
    /// the next phrase this soon after the tutor offered aloud to install or sign in may be its «да» or «нет», s
    pub offer_answer_s: f64,
    /// the same trouble (not signed in, limit) is said again only after this long, s
    pub trouble_again_s: f64,
    /// a ready update is applied without a question: at the next start, or sooner when nothing has gone on for
    /// update_idle_s seconds (update::apply_now)
    pub silent_update: bool,
    pub update_idle_s: f64,
    /// Daimo's voice output: off, the answers stay in the chat and are not said (the headphones of the main window)
    pub voice_out: bool,
    /// the loudness of the interface sounds: now, and the least and most
    pub sound_volume: f64,
    pub sound_volume_range: (f64, f64),
    /// what each voice command NAME does, heard by its phrases `hear.cmd.NAME` of the locales (commands.rs)
    pub voice_commands: std::collections::BTreeMap<String, VoiceAction>,
    /// the modes in which a spoken set (faster, louder…) also goes to the model as my phrase: the demo scenario
    /// takes «speak a little faster» as its cue to go on
    pub voice_commands_to_model: Vec<String>,
    /// a pack the model asks for again this soon is not connected again, s; after connecting, the model is asked
    /// again this late, s (a connector needs a few seconds to come up)
    pub pack_again_s: f64,
    pub pack_ready_s: f64,
    /// how often the open menu reads its entries again, ms
    pub menu_refresh_ms: u64,
    /// the share of the screen's height the open menu may take before it scrolls
    pub menu_max_height: f32,
    /// the window «Параметры»: when a group folds, how many fixed choices stand side by side
    pub settings_window: SettingsWindow,
    /// the main window: how many chats its column lists, how long a title may be, how many lines of a history one
    /// page holds (older pages come on scrolling up), and how long the line of a tool result may be, characters
    pub main_window: MainWindow,
    /// the loudness of the voice, percent of the recording, least and most
    pub volume_range: (i32, i32),
    /// the speeds the speaker's stretcher plays, times the recording, least and most
    pub speed_range: (f64, f64),
    pub voice_rel_level: f64,
    pub voice_level_window: usize,
    /// a piece of a phrase this long and longer whose voice print is less like mine than speaker_min is left out;
    /// while I speak the print is checked every speaker_live_ms (0: not checked)
    pub speaker_min: f32,
    pub speaker_min_s: f64,
    pub speaker_live_ms: f64,
    /// recognition on the processor: threads, and the length it cuts long phrases at, ms
    pub cpu_stt_threads: Value,
    pub cpu_stt_cut_ms: f64,
    /// the recogniser stays in memory while F9 is on, whatever the scheduler would do (preload)
    pub stt_resident: bool,
    /// a phrase that waited longer than this for its model loaded again is late, s
    pub stt_reload_late_s: f64,
    /// when Daimo's models load and leave: offload's preloading (app/src/preload.rs)
    pub preload: crate::preload::PreloadCfg,
    /// how long «Мастер» waits for the first message of the browser extension after showing its steps, s
    pub welcome_extension_wait_s: f64,
    /// how long Daimo looks for each thing when it loads the browser extension itself (extension_load.rs)
    pub extension_load_wait_s: ExtensionLoadWaits,
    /// how long the windows of Obsidian and Cursor have to run a plugin Daimo updated before the journal calls the
    /// update failed, s (plugin_update.rs)
    pub plugin_reload_wait_s: f64,
    /// how often it is checked whether Live runs, s; how often the main loop looks at the inbox and the keys, ms;
    /// how long the online voice may take to answer, s
    pub live_check_s: f64,
    pub loop_tick_ms: u64,
    pub edge_timeout_s: f64,
    /// how the speaker plays, as voice::speaker::SpeakerCfg names them
    pub speaker_attempts: u32,
    pub speaker_said_keep_s: f64,
    pub speaker_interrupt_keep_s: f64,
    pub speaker_echo_tail_s: f64,
    /// a debugging trace of the voice: holes in a sentence's sound go to core.log as «sound:» lines (voice/src/trace.rs)
    pub sound_trace: bool,
    /// the connections to the online voice kept ready, as voice::speaker::EdgeCfg names them
    pub edge_fresh_s: f64,
    pub edge_renew_s: f64,
    pub edge_expected_s: f64,
    pub edge_give_up: u32,
    pub edge_retry_s: f64,
    pub edge_recheck_ms: u64,
    /// until this many phrases are known every phrase passes, and this many levels are kept between runs
    pub voice_min_phrases: usize,
    pub voice_levels_kept: usize,
    /// the piece whose loudness is a phrase's, s
    pub voice_piece_s: f64,
    /// the silence of the room is measured over this long of it, s: a voice must rise over its level
    pub silence_s: f64,
    /// a phrase of fewer words is never the tutor's echo, and one with this share of its word pairs said is
    pub echo_min_words: usize,
    pub echo_share: f64,
    pub complaint_book: bool,
    pub complaint_every_s: f64,
    pub echo_cancel: bool,
    pub echo_lead_ms: f64,
    pub echo_offset_ms: f64,
    /// the shortest piece of an answer sent to the speech service, in characters: longer pieces mean fewer requests
    pub speech_min_len: usize,
    /// the first piece of an answer goes after this many words, 0 = at its first comma (config.json)
    pub speech_first_words: usize,
    /// the first comma cuts the first piece this many characters into the answer (config.json)
    pub speech_first_comma_min: usize,
    /// "first_then_rest": the first piece of an answer is spoken at once and the rest as one piece; "sentences": piece by piece
    pub speech_chunking: String,
    /// the pause after each mark, milliseconds at normal speed: inside a piece and between pieces
    pub pauses_ms: BTreeMap<String, u32>,
    /// when the next piece is asked for, ahead of the end of the sound (see voice::speaker::Lead)
    pub drain_lead: DrainLead,
    /// how long things are waited for (config.json `timeouts_ms`)
    pub timeouts_ms: Timeouts,
    /// how a recognized formula is matched to the formulas of the lecture's Markdown (config.json `extract_match`)
    pub extract_match: crate::extract::Match,
    /// how long a move of the view to a shown place lasts, in milliseconds (0: a jump), in notes, canvases and code
    pub scroll_ms: u32,
}

/// A test's folder of a standard config gets the catalog beside it, which the config reads its models from.
#[cfg(test)]
pub fn with_catalog(dir: &Path) {
    std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../voice").join(crate::local_models::CATALOG), dir.join(crate::local_models::CATALOG)).unwrap();
}

/// The standard config as built in: what a key missing from the user's file falls back to, so that no setting has a
/// number of its own in the code.
pub const STANDARD: &str = include_str!(concat!(env!("OUT_DIR"), "/default-config.json"));

impl Default for Config {
    fn default() -> Self {
        serde_json::from_str(STANDARD).expect("voice/config.json, the standard config, names every key")
    }
}

impl Config {
    /// A voice command NAME heard in MODE goes to the model as well: a set, in a mode of `voice_commands_to_model`.
    pub fn voice_command_to_model(&self, name: &str, mode: &str) -> bool {
        matches!(self.voice_commands.get(name), Some(VoiceAction::Set { .. })) && self.voice_commands_to_model.iter().any(|m| m == mode)
    }
}

/// config.json `voice_commands`: what a voice command does. `{"set": KEY, "by": N}` moves a range setting of
/// `[[set]]` by N within its range (settings::step), `{"mode": NAME}` switches the mode, `{"do": …}` is one of
/// Daimo's own acts.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum VoiceAction {
    Set { set: String, by: i32 },
    Mode { mode: String },
    Do {
        #[serde(rename = "do")]
        act: VoiceAct,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VoiceAct {
    /// the voice stops, the turn of the model too
    Stop,
    /// the spoken feedback interview (feedback.rs)
    Feedback,
    /// the mode «Мастер» (welcome.rs)
    Welcome,
    /// the complaint book checks now
    Complain,
}

/// config.json drain_lead: the synthesis time of the last `window` pieces, the longest ("guarded") or the median, as
/// the offloading profiles of wan-dit-lab; `default_ms` before any measurement, `spare_ms` on top.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct DrainLead {
    pub profile: String,
    pub window: usize,
    pub default_ms: f64,
    pub spare_ms: f64,
}


/// config.json `timeouts_ms`: `ready` a window confirming a shown place, `speech_hold` the most the sentence of that
/// place waits for it (the window may still confirm until `ready`), `live_connect` reaching Live, `quiet_turn` an
/// answer that is not spoken, `interrupt` the model stopping when asked, `reader_drain` the last events of a stopped
/// model.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Timeouts {
    pub ready: u64,
    pub speech_hold: u64,
    /// a program that took the command (its plugin said «opening») opening it, however slowly it starts
    pub opening: u64,
    pub live_connect: u64,
    pub quiet_turn: u64,
    pub interrupt: u64,
    pub reader_drain: u64,
}

/// config.json `tool_harness`: a command running `long_command_s` gets «Дождаться» and «Остановить», a result line stays
/// `result_hint_s`; `read_lines`, `line_chars`, `file_bytes` bound a read, `matches` and `search_context` a search
/// (lines around each match, as the grep of Pi), `output_bytes` the kept output of a command, `tool_rounds` the rounds of tool
/// calls in one turn of an own model, `poll_ms` how often a running command is looked at, `drain_ms` the most its pipes
/// are waited for once it ended.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ToolHarness {
    #[serde(default)]
    pub research: brain::api::ResearchLimits,
    #[serde(default)]
    pub web: crate::web_tools::Limits,
    pub long_command_s: f64,
    pub result_hint_s: f64,
    pub read_lines: usize,
    pub line_chars: usize,
    pub file_bytes: u64,
    pub matches: usize,
    pub search_context: usize,
    pub output_bytes: usize,
    pub tool_rounds: usize,
    pub poll_ms: u64,
    pub drain_ms: u64,
    /// the shared limits of `run`: the commands that need the person's yes, how long one may run, the characters of
    /// its output the model gets
    pub run_ask: Vec<String>,
    pub run_timeout_s: f64,
    pub output_chars: usize,
    /// the words of a target of `click` (eye.rs) that pays, sends, deletes or confirms: such a click needs the yes
    pub click_ask: Vec<String>,
    /// when the screen is looked at after a click (screenshot.rs)
    pub click_settle: crate::screenshot::Settle,
}

/// config.json `update_releases`: `per_page` releases asked of GitHub, waited for `timeout_s`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct UpdateReleases {
    pub per_page: u64,
    pub timeout_s: f64,
}

/// config.json `voice_print`: `phrases` of the locale (voice_print.phrase.N) are repeated for a print of the voice.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct VoicePrintCfg {
    pub phrases: usize,
}

/// config.json `tray_centre`: the centre of the icon green while the voice is recorded, dark green while recognition
/// has the audio (a blink of `blink_s` when it comes on while the voice is recorded), blue while the model works on the
/// message, purple while Daimo speaks.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct TrayCentre {
    pub recording: String,
    pub recognising: String,
    pub thinking: String,
    pub speaking: String,
    pub blink_s: f32,
}

impl TrayCentre {
    pub fn centre(&self) -> crate::tray::Centre {
        crate::tray::Centre {
            recording: self.recording.clone(),
            recognising: self.recognising.clone(),
            thinking: self.thinking.clone(),
            speaking: self.speaking.clone(),
            blink_s: self.blink_s,
        }
    }
}

/// config.json `memory` (docs/daimo-memory-research.md): `index_bytes` of MEMORY.md and `file_bytes` of a memory file
/// (and of the rules of a mode) in the prompt and after a write; `grammar_growth_bytes` the most an edit may grow the
/// grammar of a standard mode; `metric` writes the tokens of memory per turn and the recall hits to the journal, a
/// read counting as a hit when the next reply has `hit_words` of its words of `hit_word_chars` letters or more;
/// `secret_patterns` the regular expressions a line written to memory may not match.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct MemoryCfg {
    /// «Память Daimo»: the model keeps memory in Daimo's (remember, cards, undo), else in its own
    pub daimo: bool,
    pub index_bytes: usize,
    pub file_bytes: usize,
    pub grammar_growth_bytes: usize,
    pub metric: bool,
    pub hit_words: usize,
    pub hit_word_chars: usize,
    pub secret_patterns: Vec<String>,
}

/// config.json `settings_window`: a group of the window «Параметры» with more rows than `collapse_after` folds into a
/// header that opens; a fixed choice of up to `segments_max` values is drawn as segments side by side, a longer one
/// drops down as a list.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct SettingsWindow {
    pub collapse_after: usize,
    pub segments_max: usize,
}

/// config.json `extension_load_wait_s`: how long Daimo looks for the blank tab and the page of extensions after asking
/// for it, for «Load unpacked» after the switch of developer mode, for the dialog of choosing a folder after the press, s.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ExtensionLoadWaits {
    pub page: f64,
    pub button: f64,
    pub dialog: f64,
}

/// The column and the history of the main window (config.json main_window).
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct MainWindow {
    pub chats: usize,
    pub title: usize,
    pub history_page: usize,
    pub tool_line: usize,
    /// the lines an opened chip shows before «ещё N» (the windows, the rules of a reminder)
    pub chip_rows: usize,
}

impl Default for MainWindow {
    /// The standard config's, read once.
    fn default() -> Self {
        static STANDARD_MAIN: std::sync::OnceLock<MainWindow> = std::sync::OnceLock::new();
        STANDARD_MAIN.get_or_init(|| Config::default().main_window).clone()
    }
}

impl Default for SettingsWindow {
    /// The standard config's, read once: a view of the menu without a config of its own takes it.
    fn default() -> Self {
        static STANDARD_WINDOW: std::sync::OnceLock<SettingsWindow> = std::sync::OnceLock::new();
        STANDARD_WINDOW.get_or_init(|| Config::default().settings_window).clone()
    }
}

/// The options of the Claude submenu of the tray icon, from config.json.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Choices {
    pub models: Vec<Choice>,
    pub efforts: Vec<Choice>,
    /// "auto" or a number of tokens, as text
    pub autocompact: Vec<Choice>,
    /// the models and efforts of Codex to offer (menu_choices.codex_models, codex_efforts)
    pub codex_models: Vec<Choice>,
    pub codex_efforts: Vec<Choice>,
    /// the languages of recognition, "auto" and the codes of Whisper (menu_choices.languages)
    pub languages: Vec<String>,
}


impl Config {
    /// The models the brain of the moment may switch to: Claude's or Codex's of the menu.
    pub fn models_of_brain(&self) -> Vec<Choice> {
        if self.brain == "codex" { self.menu_choices.codex_models.clone() } else { self.menu_choices.models.clone() }
    }
}

/// One option: what goes into the setting (`id`) and what the menu shows (`label`). In the config either
/// {"id": "claude-sonnet-5-5", "label": "Sonnet 5.5"} or a bare string, which is both.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(from = "RawChoice")]
pub struct Choice {
    pub id: String,
    pub label: String,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum RawChoice {
    Id(String),
    Full { id: String, label: Option<String> },
}

impl From<RawChoice> for Choice {
    fn from(r: RawChoice) -> Self {
        match r {
            RawChoice::Id(id) => Choice { label: id.clone(), id },
            RawChoice::Full { label, id } => Choice { label: label.unwrap_or_else(|| id.clone()), id },
        }
    }
}

impl From<&str> for Choice {
    fn from(id: &str) -> Self {
        Choice { id: id.into(), label: id.into() }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct CodexConfig {
    pub model: Option<String>,
    pub effort: Option<String>,
    pub sandbox: String,
    pub cwd: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PackMode {
    On,
    Off,
    #[default]
    Auto,
}

impl PackMode {
    pub const ALL: [Self; 3] = [Self::On, Self::Off, Self::Auto];

    pub fn id(self) -> &'static str {
        match self { Self::On => "on", Self::Off => "off", Self::Auto => "auto" }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|mode| mode.id() == value)
    }
}

/// One connector and the bindings managed by Daimo in each provider.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Pack {
    pub label: Option<String>,
    /// how the tutor names it aloud: «Подключаю почту»
    pub say: Option<String>,
    pub description: Option<String>,
    pub aliases: Vec<String>,
    pub mcp: Option<Value>,
    pub connector: Option<String>,
    pub codex_server: Option<String>,
    pub codex_plugin: Option<String>,
}

impl Pack {
    pub fn supports(&self, brain: &str) -> bool {
        match brain {
            "claude" => self.connector.is_some() || self.mcp.is_some(),
            "codex" => self.codex_server.is_some() || self.codex_plugin.is_some(),
            "api" => self.mcp.as_ref().is_some_and(|mcp| {
                mcp["command"].as_str().is_some_and(|command| !command.is_empty())
                    && mcp["type"].as_str().is_none_or(|kind| kind == "stdio")
            }),
            _ => false,
        }
    }
}

impl Config {
    /// What the tool `run` may do.
    /// `keep`: the folder the whole outputs are kept in (None: not kept).
    pub fn exec(&self, keep: Option<&Path>) -> crate::exec::ExecCfg {
        crate::exec::ExecCfg {
            ask: self.tool_harness.run_ask.clone(), timeout_s: self.tool_harness.run_timeout_s, max_chars: self.tool_harness.output_chars,
            full_bytes: self.tool_harness.output_bytes, keep: keep.map(Path::to_path_buf),
            poll_ms: self.tool_harness.poll_ms, drain_ms: self.tool_harness.drain_ms,
        }
    }

    /// The words of the user's language that the prompts name as `{prompt.KEY}`: the `prompt.*` keys of the locale.
    pub fn prompt_words(&self) -> Vec<(String, String)> {
        crate::locale::strings(&self.locale).with_prefix("prompt.")
    }

    /// Whether Daimo's tools are on for the assistant that answers now. «Инструменты Daimo» (`daimo_tools`) is a switch
    /// for Claude and Codex, which have tools of their own. The own model over the API (`api`) has none: on always.
    pub fn daimo_tools_on(&self) -> bool {
        self.brain == "api" || self.daimo_tools.get(&self.brain).copied().unwrap_or(false)
    }

    /// The tools of Daimo MODE keeps whatever the switches (`tools` of its mode.json): its scenario calls them.
    fn mode_tools(&self, mode: &str) -> &[String] {
        self.modes.get(mode).map(|m| m.file.tools.as_slice()).unwrap_or_default()
    }

    /// Daimo's tools for MODE: on by the switch of the assistant, or because the mode keeps some.
    pub fn daimo_tools_on_in(&self, mode: &str) -> bool {
        self.daimo_tools_on() || !self.mode_tools(mode).is_empty()
    }

    /// The tools switched off for the assistant, less those MODE keeps.
    pub fn daimo_tools_off_in(&self, mode: &str) -> Vec<String> {
        let kept = self.mode_tools(mode);
        self.daimo_tools_off().into_iter().filter(|t| !kept.contains(t)).collect()
    }

    /// The use of the eye in MODE, as the tool click of the chat stands: off without it (the eye never loads), on
    /// where the chat keeps the eye in memory (`eye_keep`), else auto (it loads when the model looks at the screen).
    pub fn eye_use(&self, mode: &str) -> PackMode {
        if !self.daimo_tools_on_in(mode) || self.daimo_tools_off_in(mode).iter().any(|t| t == "click") {
            PackMode::Off
        } else if self.eye_keep {
            PackMode::On
        } else {
            PackMode::Auto
        }
    }

    /// The tools of Daimo switched off on their own for the assistant that answers now; none for the own model.
    pub fn daimo_tools_off(&self) -> Vec<String> {
        if self.brain == "api" {
            return Vec::new();
        }
        self.daimo_tool_off.get(&self.brain).cloned().unwrap_or_default()
    }

    /// The limits of the conversation kept for a handoff (handoff.rs).
    pub fn handoff(&self) -> crate::handoff::Limits {
        crate::handoff::Limits {
            entry_bytes: self.handoff_entry_bytes,
            entries: self.handoff_entries,
            bytes_per_token: self.handoff_bytes_per_token,
            summary_share: self.handoff_summary_share,
            source_budgets: self.handoff_source_budgets,
        }
    }

    /// The folders of the user's modes: a relative one of `mode_dirs` in `state`.
    pub fn mode_dirs_in(&self, state: &Path) -> Vec<PathBuf> {
        self.mode_dirs.iter().map(|d| state.join(d)).collect()
    }

    /// Reads all modes: the built-in of `voice/prompts`, the user's own of `mode_dirs`, then those installed from the
    /// catalog in `voice/modes`, an own one covering the catalog's of its id (a broken one is left out and named in
    /// `modes.errors`). An error only when a built-in mode is broken.
    pub fn load_modes(&mut self, voice: &Path, state: &Path) -> Result<(), String> {
        let mut dirs = self.mode_dirs_in(state);
        let catalog = voice.join("modes");
        if !dirs.contains(&catalog) {
            dirs.push(catalog);
        }
        self.modes = crate::modes::Modes::load(&voice.join("prompts"), &dirs)?;
        Ok(())
    }

    /// The tokens of the conversation at which it is compacted: `autocompact`, or `compact_auto_tokens` when the
    /// platform decides.
    pub fn compact_tokens(&self) -> u64 {
        self.autocompact.as_u64().unwrap_or(self.compact_auto_tokens)
    }

    /// The colours of the popup now; `system_dark` is what Windows is set to.
    pub fn palette(&self, system_dark: bool) -> crate::theme::Palette {
        crate::theme::palette_for(&self.theme, &self.themes, system_dark)
    }

    /// "auto", "light" or "dark"; false for anything else.
    pub fn set_theme(&mut self, theme: &str) -> bool {
        let known = matches!(theme, "auto" | "light" | "dark");
        if known {
            self.theme = theme.into();
        }
        known
    }

    /// Changes one of Claude's settings by its name in config.json; false for any other name.
    pub fn set_claude(&mut self, key: &str, value: &str) -> bool {
        match key {
            "model" => self.model = value.into(),
            "effort" => self.effort = Some(value.into()),
            "autocompact" => self.autocompact = value.parse::<u64>().map(Value::from).unwrap_or_else(|_| value.into()),
            _ => return false,
        }
        true
    }

    /// The value of --autocompact, if the config sets one.
    pub fn autocompact_arg(&self) -> Option<String> {
        match &self.autocompact {
            Value::Number(n) => Some(n.to_string()),
            Value::String(t) => Some(t.clone()),
            _ => None,
        }
    }

    /// The model and effort of the config as Claude Code's own project settings, for a `claude --resume` typed by hand.
    pub fn project_settings(&self) -> Value {
        let mut v = serde_json::json!({ "model": self.model });
        if let Some(e) = &self.effort {
            v["effortLevel"] = Value::from(e.clone());
        }
        if !self.autocompact.is_null() {
            v["autoCompactWindow"] = self.autocompact.clone();
        }
        v
    }

    /// Writes them to `<dir>/.claude/settings.json`, keeping the other keys of that file.
    pub fn write_project_settings(&self, dir: &Path) -> std::io::Result<()> {
        let file = dir.join(".claude").join("settings.json");
        let mut old: Value =
            std::fs::read_to_string(&file).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_else(|| Value::from(serde_json::Map::new()));
        if let (Some(o), Value::Object(new)) = (old.as_object_mut(), self.project_settings()) {
            o.extend(new);
        }
        std::fs::create_dir_all(dir.join(".claude"))?;
        std::fs::write(&file, serde_json::to_string_pretty(&old)? + "\n")
    }

    /// The settings of a cut-in over the tutor; `voice_min` is how like mine its voice must be (barge_speaker_min).
    pub fn barge(&self, voice_min: f32) -> turn::BargeCfg {
        turn::BargeCfg {
            ratio: self.barge_ratio,
            min_rms: self.barge_min_rms,
            false_alarm: self.barge_false_alarm,
            bar: if self.barge_bar == "quantile" { turn::Bar::Quantile } else { turn::Bar::MeanSigma { sigma: self.barge_sigma } },
            voice_min,
            tick_ms: self.barge_tick_ms.filter(|ms| *ms > 0).unwrap_or(audio::spans::WINDOW as u64 * 1000 / u64::from(audio::mic::RATE)),
            over_ticks: self.barge_over_ticks,
            held_ratio: self.barge_held_ratio,
            held_s: self.barge_held_s,
            echo_s: self.barge_echo_s,
            ring_s: self.barge_ring_s,
            gap_ratio: self.barge_gap_ratio,
        }
    }

    /// How the speaker plays (rate_percent, speaker_*).
    pub fn speaker(&self) -> voice::speaker::SpeakerCfg {
        voice::speaker::SpeakerCfg {
            rate_percent: self.rate_percent,
            attempts: self.speaker_attempts,
            said_keep_s: self.speaker_said_keep_s,
            interrupt_keep_s: self.speaker_interrupt_keep_s,
            echo_tail_s: self.speaker_echo_tail_s,
            sound_trace: self.sound_trace,
        }
    }

    /// How the connections to the online voice are kept (edge_*).
    pub fn edge(&self) -> voice::speaker::EdgeCfg {
        use std::time::Duration;
        voice::speaker::EdgeCfg {
            timeout: Duration::from_secs_f64(self.edge_timeout_s),
            fresh: Duration::from_secs_f64(self.edge_fresh_s),
            renew: Duration::from_secs_f64(self.edge_renew_s),
            expected: Duration::from_secs_f64(self.edge_expected_s),
            give_up: self.edge_give_up,
            retry_after: Duration::from_secs_f64(self.edge_retry_s),
            recheck: Duration::from_millis(self.edge_recheck_ms),
        }
    }

    /// What mode.json of MODE says by `flag`; false for a mode that is not there.
    pub fn mode_is(&self, mode: &str, flag: fn(&crate::modes::ModeFile) -> bool) -> bool {
        self.modes.get(mode).is_some_and(|m| flag(&m.file))
    }

    /// The mode a phrase goes to while the Live window is in front, if there is one.
    pub fn live_mode(&self) -> Option<String> {
        self.modes.live().map(|m| m.id.clone())
    }

    /// The modes that may be picked: the built-in ones, then the user's.
    pub fn shown_modes(&self) -> Vec<String> {
        self.modes.ids()
    }

    /// How long the ring keeps a colour (ring_*).
    pub fn ring_times(&self) -> crate::session::RingTimes {
        crate::session::RingTimes { cut_in_s: self.ring_cut_in_s, voice_s: self.ring_voice_s, error_s: self.ring_error_s }
    }

    /// The speed of the voice, percent over the recording, least and most: as far as the stretcher plays.
    /// The range of the slider of the interface sounds, percent (config.json sound_volume_range).
    pub fn sound_percent_range(&self) -> (i32, i32) {
        ((self.sound_volume_range.0 * 100.0).round() as i32, (self.sound_volume_range.1 * 100.0).round() as i32)
    }

    pub fn rate_range(&self) -> (i32, i32) {
        let percent = |speed: f64| ((speed - 1.0) * 100.0).round() as i32;
        (percent(self.speed_range.0), percent(self.speed_range.1))
    }

    /// The windows of hearing (hear_*, vad_*, echo_*).
    pub fn windows(&self) -> crate::listen::Windows {
        crate::listen::Windows {
            tail_s: self.hear_tail_s,
            probe_s: self.hear_probe_s,
            now_s: self.hear_now_s,
            min_s: self.hear_min_s,
            vad: audio::spans::VadOptions {
                threshold: self.vad_threshold,
                min_speech_ms: self.vad_min_speech_ms,
                min_silence_ms: self.vad_min_silence_ms,
                speech_pad_ms: self.vad_speech_pad_ms,
            },
            close_wait_s: self.hear_close_wait_s,
            echo_recent_s: self.echo_recent_s,
            echo_after_s: self.echo_after_s,
            echo: turn::EchoMatch { min_words: self.echo_min_words, share: self.echo_share },
            voice_piece_s: self.voice_piece_s,
            silence_s: self.silence_s,
            silence_floor: self.silence_floor,
            barge_voice_floor: self.barge_voice_floor,
            quiet_tell_after: self.quiet_tell_after,
        }
    }

    /// Whether a phrase is loud enough to be mine (voice_rel_level, voice_level_window, voice_min_phrases,
    /// voice_levels_kept).
    pub fn floor(&self) -> turn::FloorCfg {
        turn::FloorCfg {
            rel: self.voice_rel_level,
            window: self.voice_level_window,
            min_phrases: self.voice_min_phrases,
            kept: self.voice_levels_kept,
        }
    }

    /// The standard config at `path` with the user's own keys over it ([`use_user_file`]).
    pub fn load(path: &Path) -> Result<Self, String> {
        Self::load_pair(path, &user_of(path))
    }

    pub fn load_pair(standard: &Path, user: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(standard).map_err(|e| format!("{}: {e}", standard.display()))?;
        let mut v: Value = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", standard.display()))?;
        if let Some(over) = read_user(standard, user) {
            merge(&mut v, over);
        }
        // the person's own models, over those of the catalog
        let own = v.as_object_mut().and_then(|o| o.remove("models")).unwrap_or_default();
        let own: crate::local_models::Models = serde_json::from_value(serde_json::json!({"ear": own.get("ear").cloned().unwrap_or(serde_json::json!([])), "mouth": own.get("mouth").cloned().unwrap_or(serde_json::json!([])), "eye": own.get("eye").cloned().unwrap_or(serde_json::json!([]))}))
            .map_err(|e| format!("{} models: {e}", user.display()))?;
        let mut cfg: Self = serde_json::from_value(v).map_err(|e| format!("{} + {}: {e}", standard.display(), user.display()))?;
        cfg.models = crate::local_models::Catalog::read(standard.parent().unwrap_or(Path::new(".")))?.models.with_own(own);
        Ok(cfg)
    }

    /// Legacy enabled entries stay on. Legacy unlisted entries were available on demand.
    pub fn pack_mode(&self, key: &str) -> PackMode {
        self.pack_modes.get(key).copied().unwrap_or_else(|| {
            if self.packs_on.iter().any(|k| k == key) { PackMode::On } else { PackMode::Auto }
        })
    }

    pub fn pack_active(&self, key: &str, active_auto: &std::collections::BTreeSet<String>) -> bool {
        match self.pack_mode(key) {
            PackMode::On => true,
            PackMode::Off => false,
            PackMode::Auto => active_auto.contains(key),
        }
    }

    pub fn packs_prompt(&self, active_auto: &std::collections::BTreeSet<String>, structured_tools: bool) -> String {
        let lines: Vec<String> = self
            .packs
            .iter()
            .filter(|(key, pack)| self.pack_mode(key) != PackMode::Off && pack.supports(&self.brain)
                && (self.brain != "api" || structured_tools))
            .map(|(k, p)| {
                let on = if self.pack_active(k, active_auto) { " (connected now)" } else { "" };
                format!("- {k}: {}{on}", p.description.as_deref().unwrap_or(k))
            })
            .collect();
        if lines.is_empty() { return String::new(); }
        format!("\n\nIf a listed connection is needed and is not connected now, reply with just [[connect: name]]. \
            Daimo connects it for this request and disconnects it when the request finishes. Names:\n{}", lines.join("\n"))
    }

    /// --disallowedTools for the connectors that are off, --mcp-config for the servers that are on (written to
    /// `servers_file`); and whether every connector is off, so that none is even connected.
    pub fn pack_args(&self, servers_file: &Path, active_auto: &std::collections::BTreeSet<String>) -> Result<(Vec<String>, bool), std::io::Error> {
        let mut deny = self.mcp_deny.clone();
        let mut servers = serde_json::Map::new();
        let mut connector_on = false;
        for (k, p) in &self.packs {
            let on = self.pack_active(k, active_auto);
            if let (Some(mcp), true) = (&p.mcp, on) {
                let mut srv = mcp.clone();
                let name = srv.get("name").and_then(Value::as_str).unwrap_or(k).to_string();
                if let Some(o) = srv.as_object_mut() {
                    o.remove("name");
                }
                servers.insert(name, srv);
            }
            if let Some(c) = &p.connector {
                if on {
                    connector_on = true;
                } else {
                    deny.push(c.clone());
                }
            }
        }
        let mut args = Vec::new();
        if !deny.is_empty() {
            args.push("--disallowedTools".into());
            args.extend(deny);
        }
        if !servers.is_empty() {
            std::fs::write(servers_file, serde_json::json!({ "mcpServers": servers }).to_string())?;
            args.extend(["--mcp-config".into(), servers_file.display().to_string()]);
        }
        Ok((args, !connector_on))
    }

    /// Process-local overrides. Codex keeps the user's connection definitions, credentials and plugin approvals.
    pub fn codex_pack_overrides(&self, active_auto: &std::collections::BTreeSet<String>) -> Vec<String> {
        let mut bindings = BTreeMap::new();
        for (key, pack) in &self.packs {
            let on = self.pack_active(key, active_auto);
            for (group, name) in [("mcp_servers", &pack.codex_server), ("plugins", &pack.codex_plugin)] {
                if let Some(name) = name {
                    // A plugin can cover several packs. Only use one binding for tools that share a mode.
                    let enabled = bindings.entry((group, name)).or_insert(false);
                    *enabled |= on;
                }
            }
        }
        bindings.into_iter().map(|((group, name), on)| {
            format!("{group}.{}.enabled={on}", serde_json::json!(name))
        }).collect()
    }
}

/// Where the user's own keys are kept, set once at start (main.rs). Unset, as in tests, the standard file is also
/// the user's: one file, read and written as before.
static USER_FILE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

pub fn use_user_file(path: PathBuf) {
    let _ = USER_FILE.set(path);
}

pub(crate) fn user_of(standard: &Path) -> PathBuf {
    USER_FILE.get().cloned().unwrap_or_else(|| standard.to_path_buf())
}

/// %APPDATA%\Daimo\config.json (in Tutor for an installation made up to 0.1.45): what this user changed, the standard config stays as it came with the program.
pub fn user_file() -> PathBuf {
    spawn::names::folder_in(&std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| home().join(".config"))).join("config.json")
}

/// The keys whose empty text in the user's file means «not set»: the receiver of the journals ships in every build,
/// and an older version wrote them empty into the user's file.
const UNSET_WHEN_EMPTY: [&str; 2] = ["logs_url", "invite"];

/// Objects are merged key by key, all else (a number, a text, a list) is replaced by the user's value. A user value
/// that is not a group where the standard has a group is left out: it would stop the config from parsing at start.
fn merge(base: &mut Value, over: Value) {
    match (base, over) {
        (Value::Object(b), Value::Object(o)) => {
            for (k, v) in o {
                if UNSET_WHEN_EMPTY.contains(&k.as_str()) && v.as_str().is_some_and(|t| t.trim().is_empty()) {
                    continue;
                }
                match b.get_mut(&k) {
                    Some(old) => merge(old, v),
                    None => {
                        b.insert(k, v);
                    }
                }
            }
        }
        (Value::Object(_), o) => crate::log::say_log("config",&format!("a user value of the wrong shape over a group left out: {o}")),
        (b, o) => *b = o,
    }
}

fn read_json(path: &Path) -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

/// The user's keys, when the user's file is not the standard one itself.
fn read_user(standard: &Path, user: &Path) -> Option<Value> {
    (user != standard).then(|| read_json(user)).flatten()
}

/// The whole config: the standard one with the user's keys over it.
pub fn read(standard: &Path) -> Option<Value> {
    read_pair(standard, &user_of(standard))
}

pub fn read_pair(standard: &Path, user: &Path) -> Option<Value> {
    let mut v = read_json(standard)?;
    if let Some(over) = read_user(standard, user) {
        merge(&mut v, over);
    }
    Some(v)
}

/// Changes one key and leaves the rest as it is, as the Python tutor writes it: two spaces, letters as they are.
/// Written to the user's file only, made when it is not there yet.
pub fn set_key(path: &Path, key: &str, value: Value) -> bool {
    set_key_pair(path, &user_of(path), key, value)
}

/// A setting inside a group of the config ("codex" → "model"): written to the user file, the user's other keys of the
/// group kept, the standard ones merged in when read.
pub fn set_in(path: &Path, group: &str, key: &str, value: Value) -> bool {
    set_in_pair(path, &user_of(path), group, key, value)
}

pub fn set_in_pair(standard: &Path, user: &Path, group: &str, key: &str, value: Value) -> bool {
    set_group(standard, user, group, [(key, value)])
}

pub(crate) fn set_group(standard: &Path, user: &Path, group: &str, keys: impl IntoIterator<Item = (impl AsRef<str>, Value)>) -> bool {
    let mut g = read_json(user).map(|v| v[group].clone()).filter(Value::is_object).unwrap_or_else(|| Value::Object(Default::default()));
    for (key, value) in keys {
        g[key.as_ref()] = value;
    }
    set_key_pair(standard, user, group, g)
}

pub fn set_key_pair(standard: &Path, user: &Path, key: &str, value: Value) -> bool {
    // a plain value over a standard group would make the file unreadable at the next start (settings::value_for)
    if read_json(standard).is_some_and(|v| v[key].is_object()) && !value.is_object() {
        crate::log::say_log("config", &format!("{key}: a plain value over a group refused"));
        return false;
    }
    let mut v = if user == standard {
        let Some(v) = read_json(standard) else { return false };
        v
    } else {
        read_json(user).unwrap_or_else(|| Value::Object(Default::default()))
    };
    v[key] = value;
    if let Some(dir) = user.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    serde_json::to_string_pretty(&v).is_ok_and(|out| std::fs::write(user, out + "\n").is_ok())
}

/// «Сбросить настройки»: the user's own keys go, so that the standard ones apply, all but `keep`. Never the standard
/// file itself: with one file for both nothing is removed (false).
pub fn reset(standard: &Path, keep: &[String]) -> bool {
    reset_pair(standard, &user_of(standard), keep)
}

pub fn reset_pair(standard: &Path, user: &Path, keep: &[String]) -> bool {
    if user == standard {
        return false;
    }
    let Some(Value::Object(mut v)) = read_json(user) else { return !user.exists() };
    v.retain(|key, _| keep.contains(key));
    serde_json::to_string_pretty(&Value::Object(v)).is_ok_and(|out| std::fs::write(user, out + "\n").is_ok())
}

/// Whether config.json has this key at the top level (a typo of the model must not write a new one).
pub fn has_key(path: &Path, key: &str) -> bool {
    get(path, key).is_some()
}

/// A value the model wrote as text: a JSON value if it is one (true, 70, "x"), else the text itself.
pub fn parse_value(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|_| Value::String(text.to_string()))
}

fn get(path: &Path, key: &str) -> Option<Value> {
    read(path)?.get(key).cloned()
}

pub fn get_f64(path: &Path, key: &str) -> Option<f64> {
    get(path, key)?.as_f64()
}

pub fn get_bool(path: &Path, key: &str) -> Option<bool> {
    get(path, key)?.as_bool()
}

pub fn get_str(path: &Path, key: &str) -> Option<String> {
    get(path, key)?.as_str().map(String::from)
}

/// Where the tutor's files are: the folder `voice` next to `core`, found from the program's own place, or
/// TUTOR_VOICE_DIR.
pub fn voice_dir() -> Option<PathBuf> {
    if let Ok(d) = std::env::var("TUTOR_VOICE_DIR") {
        return Some(PathBuf::from(d));
    }
    let exe = std::env::current_exe().ok()?;
    exe.ancestors().map(|a| a.join("voice")).find(|v| v.join("config.json").is_file())
}

/// The conversation, the system prompt file, levels, compiled networks (crate::state).
pub fn state_dir() -> PathBuf {
    crate::state::state_dir()
}

/// An empty folder the model runs in: no CLAUDE.md, no memory, no secrets next to it.
pub fn claude_cwd() -> PathBuf {
    home().join(".tutor-voice-cwd")
}

/// ~/.claude: where Claude Code keeps its conversations.
pub fn claude_home() -> PathBuf {
    home().join(".claude")
}

/// ~/.codex (CODEX_HOME when set): where Codex keeps its conversations and the list of its models.
pub fn codex_home() -> PathBuf {
    std::env::var_os("CODEX_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".codex"))
}

pub(crate) fn home() -> PathBuf {
    std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_default()
}

/// Where a library or a small model is: in the folder of a user it lies next to the program (daimo-dist puts it
/// there), on the author's machine in voice\.venv, where Python packages brought it. The first that is there.
pub fn first_there(shipped: PathBuf, dev: PathBuf) -> PathBuf {
    if shipped.exists() {
        shipped
    } else {
        dev
    }
}

/// The folder of the running program (bin\ in the folder of a user).
pub fn exe_dir() -> PathBuf {
    std::env::current_exe().ok().and_then(|e| e.parent().map(PathBuf::from)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    /// A tester's model wrote `[[set: memory = on]]`: the user file held "memory": "on" over the standard group
    /// «memory», the config no longer parsed and Daimo did not start at all (2026-11-29). A user value whose shape
    /// differs from the standard group is left out, the program starts with the standard group.
    /// Whatever writes the user config (the model, the window, the core) cannot put a plain value where the standard
    /// has a group: the file would stop parsing at the next start.
    #[test]
    fn a_plain_value_is_never_written_over_a_standard_group() {
        let dir = tempfile::tempdir().unwrap();
        let (standard, user) = (dir.path().join("standard.json"), dir.path().join("user.json"));
        std::fs::write(&standard, r#"{"memory": {"index_lines": 200}, "share": "numbers"}"#).unwrap();
        assert!(!set_key_pair(&standard, &user, "memory", Value::String("on".into())), "refused");
        assert!(read_json(&user).is_none_or(|u| u.get("memory").is_none()), "nothing written");
        assert!(set_key_pair(&standard, &user, "memory", serde_json::json!({"index_lines": 100})));
        assert!(set_key_pair(&standard, &user, "share", Value::String("text".into())));
    }

    #[test]
    fn a_user_text_over_a_standard_group_does_not_stop_the_start() {
        let d = tempfile::tempdir().unwrap();
        let standard = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../voice/config.json");
        let user = d.path().join("config.json");
        std::fs::write(&user, r#"{"memory": "on", "rate_percent": 90}"#).unwrap();
        let loaded = super::Config::load_pair(&standard, &user);
        assert!(loaded.is_ok(), "Daimo starts: {:?}", loaded.err());
        let mut base = serde_json::json!({"memory": {"index_bytes": 1536}, "rate_percent": 100});
        super::merge(&mut base, serde_json::json!({"memory": "on", "rate_percent": 90}));
        assert_eq!(base, serde_json::json!({"memory": {"index_bytes": 1536}, "rate_percent": 90}), "the group stays, a plain key is the user's");
    }

    #[test]
    fn the_state_stays_where_it_was_and_a_new_user_gets_the_windows_place() {
        let d = tempfile::tempdir().unwrap();
        let (home, local) = (d.path().join("home"), d.path().join("local"));
        assert_eq!(crate::state::state_in(&home, Some(&local)), local.join("Daimo"), "a new user: %LOCALAPPDATA%\\Daimo");
        std::fs::create_dir_all(local.join("Tutor")).unwrap();
        assert_eq!(crate::state::state_in(&home, Some(&local)), local.join("Tutor"), "installed up to 0.1.45: the talks stay where they are");
        std::fs::create_dir_all(home.join(".tutor-mcp")).unwrap();
        assert_eq!(crate::state::state_in(&home, Some(&local)), home.join(".tutor-mcp"), "the author's talks stay where they are");
        assert_eq!(crate::state::state_in(&d.path().join("x"), None), d.path().join("x").join(".tutor-mcp"), "no LOCALAPPDATA");
    }

    #[test]
    fn a_library_shipped_beside_the_program_wins_over_the_python_one() {
        let d = tempfile::tempdir().unwrap();
        let (shipped, dev) = (d.path().join("bin/libLiteRt.dll"), d.path().join("voice/.venv/libLiteRt.dll"));
        assert_eq!(super::first_there(shipped.clone(), dev.clone()), dev, "nothing shipped: the author's");
        std::fs::create_dir_all(shipped.parent().unwrap()).unwrap();
        std::fs::write(&shipped, b"").unwrap();
        assert_eq!(super::first_there(shipped.clone(), dev), shipped);
    }

    #[test]
    fn selects_codex_without_using_claude_model_or_session() {
        let cfg = over(r#"{"brain":"codex","model":"sonnet","codex":{"model":"gpt-6.1-sol","effort":"medium"}}"#);
        assert_eq!(cfg.brain, "codex");
        assert_eq!(cfg.codex.model.as_deref(), Some("gpt-6.1-sol"));
        assert_eq!(super::Config::default().brain, "claude");
    }

    #[test]
    fn the_shortest_piece_to_speak_comes_from_the_config() {
        let cfg = over(r#"{"speech_min_len": 40}"#);
        assert_eq!(cfg.speech_min_len, 40);
    }
    #[test]
    fn the_palette_follows_the_chosen_theme_or_the_system() {
        let c = over(r##"{"theme": "auto", "themes": {"light": {"bg": "#ffffff"}, "dark": {"bg": "#101010"}}}"##);
        assert_eq!(c.palette(true).bg, crate::theme::Rgb(0x10, 0x10, 0x10), "auto on a dark Windows");
        assert_eq!(c.palette(false).bg, crate::theme::Rgb(255, 255, 255), "auto on a light Windows");
        let mut c = c;
        assert!(c.set_theme("dark"));
        assert_eq!(c.palette(false).bg, crate::theme::Rgb(0x10, 0x10, 0x10), "a fixed theme ignores Windows");
        assert!(!c.set_theme("blue"), "only auto, light and dark");
        assert_eq!(super::Config::default().theme, "auto");
    }

    #[test]
    fn autocompact_comes_from_the_config() {
        let c = over(r#"{"autocompact": 300000}"#);
        assert_eq!(c.autocompact_arg().as_deref(), Some("300000"));
        assert_eq!(c.project_settings()["autoCompactWindow"], 300000);
        let c = over(r#"{"autocompact": "auto"}"#);
        assert_eq!(c.autocompact_arg().as_deref(), Some("auto"));
        let none = over(r#"{"autocompact": null}"#);
        assert_eq!(none.autocompact_arg(), None);
        assert!(none.project_settings().get("autoCompactWindow").is_none());
    }

    #[test]
    fn a_claude_setting_is_changed_by_its_name() {
        let mut c = super::Config::default();
        assert!(c.set_claude("model", "opus"));
        assert!(c.set_claude("effort", "high"));
        assert!(c.set_claude("autocompact", "300000"));
        assert_eq!((c.model.as_str(), c.effort.as_deref()), ("opus", Some("high")));
        assert_eq!(c.autocompact, 300000, "a number of tokens stays a number");
        assert!(c.set_claude("autocompact", "auto"));
        assert_eq!(c.autocompact, "auto");
        assert!(!c.set_claude("voice", "x"), "an unknown name changes nothing");
    }

    #[test]
    fn the_choices_of_the_menu_come_from_the_config() {
        let c = over(r#"{"menu_choices": {"models": [{"id": "claude-sonnet-5-5", "label": "Sonnet 5.5"}, "opus"], "efforts": ["medium"], "autocompact": ["auto", "300000"]}}"#);
        let pairs = |v: &[super::Choice]| v.iter().map(|c| (c.id.clone(), c.label.clone())).collect::<Vec<_>>();
        assert_eq!(
            pairs(&c.menu_choices.models),
            [("claude-sonnet-5-5".to_string(), "Sonnet 5.5".to_string()), ("opus".to_string(), "opus".to_string())],
            "a bare string is its own label"
        );
        assert_eq!(pairs(&c.menu_choices.autocompact)[1], ("300000".to_string(), "300000".to_string()));
        assert!(over(r#"{"menu_choices": {"models": []}}"#).menu_choices.models.is_empty(), "none: no submenu");
    }

    #[test]
    fn project_settings_come_from_the_config() {
        let c = over(r#"{"model": "haiku", "effort": "low"}"#);
        let v = c.project_settings();
        assert_eq!(v["model"], "haiku");
        assert_eq!(v["effortLevel"], "low");
    }

    #[test]
    fn project_settings_are_written_where_a_manual_resume_reads_them() {
        let d = tempfile::tempdir().unwrap();
        let c = over(r#"{"model": "sonnet", "effort": "medium"}"#);
        c.write_project_settings(d.path()).unwrap();
        let text = std::fs::read_to_string(d.path().join(".claude").join("settings.json")).unwrap();
        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!((v["model"].as_str(), v["effortLevel"].as_str()), (Some("sonnet"), Some("medium")));
    }

    #[test]
    fn project_settings_keep_what_else_is_in_the_file() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join(".claude")).unwrap();
        std::fs::write(d.path().join(".claude").join("settings.json"), r#"{"model":"opus","theme":"dark"}"#).unwrap();
        over(r#"{"model": "sonnet"}"#).write_project_settings(d.path()).unwrap();
        let text = std::fs::read_to_string(d.path().join(".claude").join("settings.json")).unwrap();
        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!((v["model"].as_str(), v["theme"].as_str()), (Some("sonnet"), Some("dark")));
    }

    use super::*;

    fn cfg() -> Config {
        // the packs of the test alone, not merged with the standard ones
        let mut c = over(r#"{"model": "sonnet", "prompt": "tutor", "unknown_key": 1}"#);
        c.mcp_deny = vec!["mcp__claude_ai_Tutor".into()];
        c.packs = serde_json::from_str(r#"{"gmail": {"description": "mail", "connector": "mcp__claude_ai_Gmail"},
                          "premiere": {"description": "video", "mcp": {"name": "premiere-pro", "type": "stdio", "command": "node"}}}"#).unwrap();
        c.packs_on = vec![];
        c
    }

    #[test]
    fn packs_off_deny_their_connectors_and_turn_all_connectors_off() {
        let d = tempfile::tempdir().unwrap();
        let (args, off) = cfg().pack_args(&d.path().join("p.json"), &Default::default()).unwrap();
        assert_eq!(args, ["--disallowedTools", "mcp__claude_ai_Tutor", "mcp__claude_ai_Gmail"]);
        assert!(off);
    }

    #[test]
    fn a_pack_on_brings_its_server_or_its_connector() {
        let d = tempfile::tempdir().unwrap();
        let mut c = cfg();
        c.packs_on = vec!["gmail".into(), "premiere".into()];
        let file = d.path().join("p.json");
        let (args, off) = c.pack_args(&file, &Default::default()).unwrap();
        assert!(!off, "a connector pack is on");
        assert_eq!(args[..2], ["--disallowedTools", "mcp__claude_ai_Tutor"]);
        assert_eq!(args[2], "--mcp-config");
        let written: Value = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
        assert_eq!(written["mcpServers"]["premiere-pro"]["command"], "node");
        assert!(written["mcpServers"]["premiere-pro"].get("name").is_none());
    }

    #[test]
    fn connector_modes_override_legacy_state_and_auto_starts_disconnected() {
        let mut c = cfg();
        c.packs_on = vec!["gmail".into()];
        let mut raw = read_json(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../voice/config.json")).unwrap();
        raw["packs_on"] = serde_json::json!(["gmail"]);
        raw["pack_modes"] = serde_json::json!({"gmail": "off", "premiere": "on", "drive": "auto"});
        raw["packs"]["premiere"] = serde_json::json!({"mcp": c.packs["premiere"].mcp});
        let c: Config = serde_json::from_value(raw).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("mcp.json");
        let (args, disabled) = c.pack_args(&file, &Default::default()).unwrap();
        assert!(disabled, "explicit off overrides a legacy on entry");
        assert!(args.iter().any(|arg| arg.starts_with("mcp__claude_ai_Google_Drive")));
        assert_eq!(read_json(&file).unwrap()["mcpServers"]["premiere-pro"]["command"], "node");
        assert!(!c.packs_prompt(&Default::default(), true).contains("- gmail:"), "off is not offered to the model");
        assert!(c.packs_prompt(&Default::default(), true).contains("- drive:"), "auto is offered on demand");
        assert!(!c.packs_prompt(&Default::default(), true).contains("- drive: Google Drive (connected now)"));
        let asked: std::collections::BTreeSet<String> = ["drive".to_string()].into();
        let (args, _) = c.pack_args(&file, &asked).unwrap();
        assert!(!args.iter().any(|arg| arg.starts_with("mcp__claude_ai_Google_Drive")), "auto is connected for the request that asked");
        assert!(c.packs_prompt(&asked, true).lines().any(|l| l.starts_with("- drive:") && l.ends_with("(connected now)")));
    }

    // ------------------------------------------------------------ the standard config and the user's own

    fn pair(standard: &str, user: Option<&str>) -> (tempfile::TempDir, PathBuf, PathBuf) {
        let d = tempfile::tempdir().unwrap();
        let (s, u) = (d.path().join("config.json"), d.path().join("user").join("config.json"));
        std::fs::write(&s, standard).unwrap();
        with_catalog(d.path());
        if let Some(text) = user {
            std::fs::create_dir_all(u.parent().unwrap()).unwrap();
            std::fs::write(&u, text).unwrap();
        }
        (d, s, u)
    }

    #[test]
    fn the_users_keys_lie_over_the_standard_ones_key_by_key() {
        let (_d, s, u) = pair(
            r#"{"model": "sonnet", "rate_percent": 65, "packs_on": ["gmail"], "claude": {"effort": "medium", "x": 1}}"#,
            Some(r#"{"model": "opus", "packs_on": [], "claude": {"effort": "high"}}"#),
        );
        let v = read_pair(&s, &u).unwrap();
        assert_eq!(v["model"], "opus", "the user's choice");
        assert_eq!(v["rate_percent"], 65, "untouched: the standard value");
        assert_eq!(v["packs_on"], serde_json::json!([]), "a list is replaced whole: an empty choice stays empty");
        assert_eq!(v["claude"], serde_json::json!({"effort": "high", "x": 1}), "an object is merged by its keys");
    }

    #[test]
    fn with_no_user_file_the_standard_one_is_read_as_it_is() {
        let (_d, s, u) = pair(r#"{"model": "sonnet"}"#, None);
        assert_eq!(read_pair(&s, &u).unwrap(), serde_json::json!({"model": "sonnet"}));
        assert_eq!(read_pair(&u, &u), None, "no standard file: nothing to start from");
    }

    #[test]
    fn a_setting_is_written_to_the_user_file_only() {
        let (_d, s, u) = pair(r#"{"model": "sonnet", "rate_percent": 65}"#, None);
        let before = std::fs::read_to_string(&s).unwrap();
        assert!(set_key_pair(&s, &u, "rate_percent", 55.into()));
        assert_eq!(std::fs::read_to_string(&s).unwrap(), before, "the standard file is never written");
        let written: Value = serde_json::from_str(&std::fs::read_to_string(&u).unwrap()).unwrap();
        assert_eq!(written, serde_json::json!({"rate_percent": 55}), "only what the user changed");
        assert!(set_key_pair(&s, &u, "model", "opus".into()));
        assert_eq!(read_pair(&s, &u).unwrap(), serde_json::json!({"model": "opus", "rate_percent": 55}));
    }

    /// «Сбросить настройки»: the user's keys go and the standard values apply, the machine state the standard config
    /// names in reset_keeps stays (the notes folder too, unless it is reset as well); the standard file is never touched.
    #[test]
    fn a_reset_removes_the_users_settings_and_keeps_the_machine_state() {
        let user = r#"{"model": "opus", "rate_percent": 10, "workspace": "D:/Notes", "openai": {"base_url": "http://x"}, "locale": "en"}"#;
        let (_d, s, u) = pair(r#"{"model": "sonnet", "rate_percent": 65, "workspace": "", "openai": {}, "locale": "ru"}"#, Some(user));
        let before = std::fs::read_to_string(&s).unwrap();
        let keep: Vec<String> = Config::default().reset_keeps;
        assert!(keep.contains(&"workspace".to_string()) && keep.contains(&"openai".to_string()), "{keep:?}");
        assert!(reset_pair(&s, &u, &keep));
        assert_eq!(std::fs::read_to_string(&s).unwrap(), before, "the standard file is never written");
        let v = read_pair(&s, &u).unwrap();
        assert_eq!((v["model"].as_str(), v["rate_percent"].as_i64(), v["locale"].as_str()), (Some("sonnet"), Some(65), Some("ru")), "standard again");
        assert_eq!((v["workspace"].as_str(), v["openai"]["base_url"].as_str()), (Some("D:/Notes"), Some("http://x")), "machine state kept");
        let without_folder: Vec<String> = keep.iter().filter(|k| k.as_str() != "workspace").cloned().collect();
        assert!(reset_pair(&s, &u, &without_folder));
        assert_eq!(read_pair(&s, &u).unwrap()["workspace"], "", "the folder too, when the person chose it");
        assert!(!reset_pair(&s, &s, &keep), "one file for both: nothing of the standard is removed");
        assert_eq!(std::fs::read_to_string(&s).unwrap(), before);
        let (_e, s2, u2) = pair(r#"{"model": "sonnet"}"#, None);
        assert!(reset_pair(&s2, &u2, &keep) && !u2.exists(), "no user file: nothing to reset, none made");
    }

    #[test]
    fn a_setting_inside_a_group_keeps_the_rest_of_the_group() {
        let (_d, s, u) = pair(r#"{"codex": {"model": "gpt-6.1-sol", "effort": "high", "sandbox": "x"}}"#, Some(r#"{"codex": {"cwd": "C:/t"}}"#));
        assert!(set_in_pair(&s, &u, "codex", "model", "gpt-6.2-sol".into()));
        let written: Value = serde_json::from_str(&std::fs::read_to_string(&u).unwrap()).unwrap();
        assert_eq!(written, serde_json::json!({"codex": {"cwd": "C:/t", "model": "gpt-6.2-sol"}}), "the user's own keys stay");
        assert_eq!(
            read_pair(&s, &u).unwrap()["codex"],
            serde_json::json!({"model": "gpt-6.2-sol", "effort": "high", "sandbox": "x", "cwd": "C:/t"})
        );
    }

    /// The person's own models (their config.json `models`) join those of the catalog: a new id is added, the id of a
    /// catalog row is replaced by theirs, and a broken own row stops the start with its reason.
    #[test]
    fn the_own_models_join_the_catalog() {
        let own = r#"{"models": {"ear": [{"id": "mine", "label": "Mine", "engine": "wyoming", "address": "h:1", "timeout_s": 5}],
            "mouth": [{"id": "silero", "label": "My Silero", "engine": "silero", "files": "models/silero-v5-ru", "voices": ["baya"]}]}}"#;
        let (_d, s, u) = pair(STANDARD, Some(own));
        let c = Config::load_pair(&s, &u).unwrap();
        let ids = |rows: &[crate::local_models::LocalModel]| rows.iter().map(|m| m.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(&c.models.ear), ["parakeet", "whisper", "mine"]);
        assert_eq!(ids(&c.models.mouth), ["microsoft", "silero"]);
        assert_eq!(c.models.mouth[1].label, "My Silero");
        let (_d, s, u) = pair(STANDARD, Some(r#"{"models": {"ear": [{"id": "x", "label": "X", "engine": "wyoming"}]}}"#));
        assert!(Config::load_pair(&s, &u).unwrap_err().contains("address"));
    }

    #[test]
    fn the_whole_config_loads_from_both_files() {
        let (_d, s, u) = pair(STANDARD, Some(r#"{"model": "opus"}"#));
        let c = Config::load_pair(&s, &u).unwrap();
        assert_eq!((c.model.as_str(), c.rate_percent), ("opus", Config::default().rate_percent));
    }

    /// The receiver ships in the standard config: an empty value in the user's file does not blank it.
    #[test]
    fn an_empty_receiver_in_the_user_file_is_not_set() {
        let d = tempfile::tempdir().unwrap();
        let (standard, user) = (d.path().join("standard.json"), d.path().join("user.json"));
        std::fs::write(&standard, r#"{"logs_url": "https://example.org/r", "invite": "code", "workspace": "C:/notes"}"#).unwrap();
        std::fs::write(&user, r#"{"logs_url": "", "invite": " ", "workspace": ""}"#).unwrap();
        let v = read_pair(&standard, &user).unwrap();
        assert_eq!((v["logs_url"].as_str(), v["invite"].as_str()), (Some("https://example.org/r"), Some("code")));
        assert_eq!(v["workspace"], "", "other keys keep the user's empty value");
    }

    #[test]
    fn the_times_and_shares_of_a_cut_in_come_from_the_config() {
        let c = over(r#"{"barge_tick_ms": 50, "barge_over_ticks": 3, "barge_held_ratio": 1.5, "barge_held_s": 0.6,
                "barge_echo_s": 4.0, "barge_ring_s": 0.3, "barge_gap_ratio": 0.7}"#);
        let b = c.barge(0.2);
        assert_eq!((b.tick_ms, b.over_ticks, b.voice_min), (50, 3, 0.2));
        assert_eq!((b.held_ratio, b.held_s, b.echo_s, b.ring_s, b.gap_ratio), (1.5, 0.6, 4.0, 0.3, 0.7));
    }

    /// A tester's file written by 0.1.11 knows no silent_update: after the merge with the standard config it is on,
    /// and neither a reset of the settings nor the next merge turns it off.
    #[test]
    fn the_silent_update_is_on_for_a_tester_of_0_1_11() {
        let old = r#"{"workspace": "D:/Notes", "locale": "ru", "share": "numbers", "welcome": "done", "brain": "codex",
            "model": "sonnet", "rate_percent": 30, "volume_percent": 100, "theme": "dark", "prompt": "assistant",
            "stt": "whisper", "echo_cancel": true, "invite": "release-code", "update_every_s": 21600,
            "codex": {"model": "gpt-6.1"}, "openai": {"base_url": "http://localhost:1234/v1"}}"#;
        let (_d, s, u) = pair(STANDARD, Some(old));
        assert!(Config::load_pair(&s, &u).unwrap().silent_update);
        assert_eq!(read_pair(&s, &u).unwrap()["silent_update"], true);
        let keep: Vec<String> = Config::load_pair(&s, &u).unwrap().reset_keeps;
        assert!(reset_pair(&s, &u, &keep));
        assert!(Config::load_pair(&s, &u).unwrap().silent_update, "a reset keeps the standard value");
        assert!(over("{}").update_idle_s > 0.0);
    }

    /// The standard config with some keys of a test over it, as a user's file lies over it.
    fn over(json: &str) -> Config {
        let mut v: Value = serde_json::from_str(STANDARD).unwrap();
        merge(&mut v, serde_json::from_str(json).unwrap());
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn the_defaults_are_the_standard_config_not_numbers_in_the_code() {
        let standard: Value = serde_json::from_str(STANDARD).unwrap();
        let d = Config::default();
        assert_eq!(d.barge_held_s, standard["barge_held_s"].as_f64().unwrap());
        assert_eq!(d.model, standard["model"].as_str().unwrap());
        assert_eq!(d.timeouts_ms.ready, standard["timeouts_ms"]["ready"].as_u64().unwrap());
        assert!(serde_json::from_str::<Config>(r#"{"model": "opus"}"#).is_err(), "a key missing from the standard config is an error, not a hidden number");
        assert_eq!(over(r#"{"model": "opus"}"#).model, "opus");
    }

    #[test]
    fn the_standard_config_names_no_folder_of_the_author_and_no_pack_turned_on() {
        for author in ["Inner Firmament", "ramaf", ":\\\\Users\\\\", ":/Users/"] {
            assert!(!STANDARD.contains(author), "{author} is the author's own: it belongs in the author's file");
        }
        assert!(Config::default().packs_on.is_empty(), "a new user has no connector to turn on yet");
    }

    /// One build for everyone (author, 2026-12-06): Parakeet recognises and stays loaded while F9 is on, as on the
    /// author's machine.
    #[test]
    fn the_standard_config_recognises_with_parakeet_kept_loaded() {
        let standard: serde_json::Value = serde_json::from_str(STANDARD).unwrap();
        assert_eq!(standard["stt"], "parakeet");
        assert!(Config::default().stt_resident);
    }

    /// «Инструменты Daimo» is off for Claude and for Codex until the person turns it on: they work with their own tools.
    #[test]
    fn daimo_tools_are_off_by_default_for_claude_and_codex() {
        let d = Config::default();
        for brain in ["claude", "codex"] {
            assert_eq!(d.daimo_tools.get(brain), Some(&false), "the standard config names {brain} and keeps it off");
            assert!(!Config { brain: brain.into(), ..Config::default() }.daimo_tools_on(), "{brain}");
        }
    }

    /// The eye (Holo) follows the tool `click` of the chat: off where the model has no click (its switch off, or
    /// Daimo's tools off for the assistant), on where the chat keeps it in memory (`eye_keep`), else loaded when the
    /// model looks at the screen. A mode that keeps click has the eye whatever the switches.
    #[test]
    fn the_eye_is_off_auto_or_on_as_the_click_of_the_chat_is() {
        let tools: BTreeMap<String, bool> = [("claude".to_string(), true)].into();
        let cfg = |off: &[&str], keep: bool| Config {
            brain: "claude".into(),
            daimo_tools: tools.clone(),
            daimo_tool_off: [("claude".to_string(), off.iter().map(|t| t.to_string()).collect())].into(),
            eye_keep: keep,
            ..Config::default()
        };
        assert_eq!(cfg(&[], false).eye_use("assistant"), PackMode::Auto);
        assert_eq!(cfg(&[], true).eye_use("assistant"), PackMode::On);
        assert_eq!(cfg(&["click"], true).eye_use("assistant"), PackMode::Off, "no click: nothing to keep");
        assert_eq!(cfg(&["run"], false).eye_use("assistant"), PackMode::Auto);
        let none = Config { brain: "claude".into(), eye_keep: true, ..Config::default() };
        assert_eq!(none.eye_use("assistant"), PackMode::Off, "Daimo's tools are off for the assistant");
        assert_eq!(Config { brain: "api".into(), ..Config::default() }.eye_use("assistant"), PackMode::Auto, "the own model has them all");
        assert!(!Config::default().eye_keep, "the standard config loads the eye when the model looks");
    }

    /// Daimo's tools are switched off one by one per assistant (`daimo_tool_off`): the ones of the assistant that
    /// answers now, none for the own model, which has no tools of its own.
    #[test]
    fn the_tools_switched_off_one_by_one_are_those_of_the_assistant_that_answers() {
        let off = std::collections::BTreeMap::from([("claude".to_string(), vec!["run".to_string(), "search".to_string()])]);
        let cfg = |brain: &str| Config { brain: brain.into(), daimo_tool_off: off.clone(), ..Config::default() };
        assert_eq!(cfg("claude").daimo_tools_off(), ["run", "search"]);
        assert!(cfg("codex").daimo_tools_off().is_empty());
        assert!(cfg("api").daimo_tools_off().is_empty(), "the own model keeps all of them");
        assert!(Config::default().daimo_tool_off.is_empty(), "the standard config switches none off");
    }

    /// Her words of 2026-12-06 (08:12): «run read для демо ставим». The demo launches its check with [[run]] and reads
    /// its note with [[read]]; a switch made for everyday talk must not break the take, so the demo keeps them.
    #[test]
    fn the_demo_keeps_run_and_read_whatever_the_switches() {
        let voice = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../voice");
        let modes = crate::modes::Modes::load(&voice.join("prompts"), &[voice.join("modes")]).unwrap();
        let off = std::collections::BTreeMap::from([("codex".to_string(), vec!["read".to_string(), "run".to_string(), "search".to_string()])]);
        let c = Config { brain: "codex".into(), daimo_tool_off: off, modes: modes.clone(), ..Config::default() };
        assert_eq!(c.daimo_tools_off_in("assistant"), ["read", "run", "search"]);
        assert_eq!(c.daimo_tools_off_in("demo"), ["search"]);
        let none = Config { brain: "claude".into(), modes, ..Config::default() };
        assert!(none.daimo_tools_on_in("demo") && !none.daimo_tools_on_in("assistant"), "the demo has Daimo's tools even when they are off");
    }

    /// The demo (2026-12-03): its reminder carries the whole scenario, about 9 thousand tokens, and came with every
    /// message, so Claude compacted again and again; on 2026-12-06 one edit brought it back 3 times in 9 phrases
    /// («веса напоминания поменьше»). A block of any mode now comes back no sooner than after four times its own
    /// length of conversation.
    #[test]
    fn no_block_comes_back_sooner_than_four_times_its_length() {
        let voice = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../voice");
        let modes = crate::modes::Modes::load(&voice.join("prompts"), &[voice.join("modes")]).unwrap();
        let per_token = Config::default().handoff_bytes_per_token as u64;
        for mode in &modes.list {
            for b in &mode.file.blocks {
                let tokens = mode.block(b).unwrap().len() as u64 / per_token;
                let every = b.every.unwrap_or(u64::MAX);
                assert!(every >= 4 * tokens, "{} {}: every {every} tokens, the block is {tokens}", mode.id, b.file);
            }
        }
    }

    #[test]
    fn the_release_prompts_name_no_folder_of_the_author() {
        let prompts = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../voice/prompts");
        // Socrates (the tutor mode) goes to testers too (2026-11-24)
        for file in ["assistant.txt", "assistant-reminder.txt", "tutor.txt", "tutor-reminder.txt", "coder.txt", "coder-reminder.txt"] {
            let text = std::fs::read_to_string(prompts.join(file)).unwrap();
            for author in ["Inner Firmament", "wan-dit-lab", "ramaf"] {
                assert!(!text.contains(author), "{file} names {author}: it belongs in the author's prompt-assistant.md");
            }
        }
        // the director steers Live of wan-dit-lab, which lies in the folder the person chose: {workspace}, no drive
        for file in ["../modes/director/prompt.txt", "../modes/director/reminder.txt"] {
            let text = std::fs::read_to_string(prompts.join(file)).unwrap();
            for author in ["Inner Firmament", "ramaf", ":\\", ":/"] {
                assert!(!text.contains(author), "{file} names {author}: the folder comes from {{workspace}}");
            }
        }
    }

    #[test]
    fn every_standard_sound_is_ours_and_is_there() {
        let voice = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../voice");
        let v: Value = serde_json::from_str(STANDARD).unwrap();
        for (event, file) in v["sounds"].as_object().unwrap() {
            let file = file.as_str().unwrap();
            assert!(!file.starts_with("ss2/"), "{event}: the sounds of a game are not ours to give");
            assert!(voice.join("sounds").join(format!("{file}.wav")).is_file(), "{event}: {file}.wav is missing");
        }
    }

    /// After the installation Daimo stands in «Мастер»: the setup of this computer comes first.
    #[test]
    fn a_new_user_begins_in_the_master() {
        assert_eq!(Config::default().prompt, "welcome");
    }

    #[test]
    fn a_new_user_hears_the_voice_half_as_fast_again_and_the_sounds_at_half() {
        // 2026-11-24, the author: speed +50 %, voice 100 %, sounds 50 % for every new user
        let d = Config::default();
        assert_eq!((d.rate_percent, d.volume_percent, d.sound_volume), (50, 100, 0.5));
    }

    #[test]
    fn the_ranges_of_the_voice_come_from_the_config() {
        let c = over(r#"{"speed_range": [0.75, 2.5], "volume_range": [10, 150]}"#);
        assert_eq!(c.rate_range(), (-25, 150), "percent over the recording, from the speeds the stretcher plays");
        assert_eq!(c.volume_range, (10, 150));
    }

    #[test]
    fn the_windows_of_hearing_come_from_the_config() {
        let c = over(r#"{"hear_tail_s": 1.0, "hear_probe_s": 0.6, "hear_now_s": 0.1, "hear_min_s": 0.2, "vad_threshold": 0.4,
                "vad_min_speech_ms": 90, "vad_min_silence_ms": 80, "vad_speech_pad_ms": 10, "hear_close_wait_s": 9,
                "echo_recent_s": 20, "echo_after_s": 2.0}"#);
        let w = c.windows();
        assert_eq!((w.tail_s, w.probe_s, w.now_s, w.min_s), (1.0, 0.6, 0.1, 0.2));
        assert_eq!((w.vad.threshold, w.vad.min_speech_ms, w.vad.min_silence_ms, w.vad.speech_pad_ms), (0.4, 90.0, 80.0, 10.0));
        assert_eq!((w.close_wait_s, w.echo_recent_s, w.echo_after_s), (9.0, 20.0, 2.0));
    }

    /// «Глаз» by default is Holo-3.1-0.8B, a row of the catalog: 87.9% on ScreenSpot-v2.
    #[test]
    fn the_standard_eye_is_holo_of_the_catalog() {
        let voice = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../voice");
        let v: Value = serde_json::from_str(&std::fs::read_to_string(voice.join("config.json")).unwrap()).unwrap();
        assert_eq!(v["eye"], "holo-3.1-0.8b");
        let c = Config::load(&voice.join("config.json")).unwrap();
        assert!(c.models.eye_model("holo-3.1-0.8b").is_some());
    }

    #[test]
    fn the_standard_config_names_every_time_of_a_cut_in() {
        let standard = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../voice/config.json");
        let v: Value = serde_json::from_str(&std::fs::read_to_string(standard).unwrap()).unwrap();
        for key in ["barge_false_alarm", "barge_bar", "barge_sigma", "silence_floor", "barge_over_ticks", "barge_held_ratio", "barge_held_s", "barge_echo_s", "barge_ring_s", "barge_gap_ratio",
                    "hear_tail_s", "hear_probe_s", "hear_now_s", "hear_min_s", "vad_threshold", "vad_min_speech_ms", "vad_min_silence_ms",
                    "vad_speech_pad_ms", "hear_close_wait_s", "echo_recent_s", "echo_after_s", "ring_cut_in_s", "ring_voice_s",
                    "ring_error_s", "join_tail_s", "offer_answer_s", "trouble_again_s", "sound_volume_range", "voice_commands", "voice_commands_to_model", "pack_again_s", "pack_ready_s", "volume_range",
                    "speed_range", "voice_min_phrases", "voice_levels_kept", "voice_piece_s", "echo_min_words", "echo_share", "silence_s", "speaker_min", "speaker_min_s", "speaker_live_ms", "turn_wait_ms", "turn_wait_range_ms", "smart_turn", "cpu_stt_threads",
                    "cpu_stt_cut_ms", "stt_resident", "tool_harness", "handoff_entry_bytes", "handoff_entries", "handoff_bytes_per_token", "handoff_summary_share", "handoff_source_budgets", "handoff_metric", "api_probe", "daimo_tools", "daimo_tool_off", "stt_reload_late_s", "preload", "whisper_warmup_s", "welcome_extension_wait_s", "extension_load_wait_s", "plugin_reload_wait_s", "live_check_s", "loop_tick_ms", "edge_timeout_s", "edge_fresh_s",
                    "edge_renew_s", "edge_expected_s", "edge_give_up", "edge_retry_s", "edge_recheck_ms", "speaker_attempts",
                    "speaker_said_keep_s", "speaker_interrupt_keep_s", "speaker_echo_tail_s", "sound_trace"] {
            assert!(v.get(key).is_some(), "{key} is in voice/config.json, not only a fallback in the code");
        }
    }

    /// The trace of the voice's holes (2026-12-05) is a debugging switch: off as shipped, on by the key she sets.
    #[test]
    fn the_sound_trace_is_off_unless_asked() {
        assert!(!super::Config::default().speaker().sound_trace);
        let on = over(r#"{"sound_trace": true}"#);
        assert!(on.speaker().sound_trace);
    }

    /// The window «Параметры» folds a group past `collapse_after` rows and draws up to `segments_max` fixed choices
    /// side by side: two numbers of the config, none in the code.
    #[test]
    fn the_settings_window_takes_its_folding_and_its_segments_from_the_config() {
        let c = over(r#"{"settings_window": {"collapse_after": 2, "segments_max": 4}}"#);
        assert_eq!(c.settings_window, SettingsWindow { collapse_after: 2, segments_max: 4 });
        let standard: Value = serde_json::from_str(STANDARD).unwrap();
        assert!(standard["settings_window"]["collapse_after"].as_u64().is_some() && standard["settings_window"]["segments_max"].as_u64().is_some());
        assert_eq!(SettingsWindow::default(), Config::default().settings_window, "a view without a config takes the standard one");
    }

    #[test]
    fn the_limits_of_the_tools_come_from_the_config() {
        let c = over(r#"{"daimo_tools": {"codex": true}, "tool_harness": {"output_chars": 50, "run_timeout_s": 9, "run_ask": ["Remove-Item"], "long_command_s": 7, "result_hint_s": 2, "read_lines": 5,
                "line_chars": 9, "file_bytes": 1000, "matches": 4, "search_context": 2, "output_bytes": 600, "tool_rounds": 3,
                "poll_ms": 5, "drain_ms": 70}, "handoff_entry_bytes": 100, "handoff_entries": 4, "handoff_bytes_per_token": 2}"#);
        assert_eq!(c.tool_harness.tool_rounds, 3, "the tool rounds of one turn of an own model");
        assert!(c.daimo_tools.get("codex").copied().unwrap_or(false) && !c.daimo_tools.get("claude").copied().unwrap_or(false), "«Инструменты Daimo» per assistant");
        let probe = over(r#"{"api_probe": {"prompt": "Hi", "tool_prompt": "Call ping", "tool_name": "ping", "max_tokens": 5, "concurrency": 3, "timeout_s": 9}}"#).api_probe;
        assert_eq!((probe.prompt.as_str(), probe.max_tokens, probe.concurrency, probe.timeout_s), ("Hi", 5, 3, 9.0), "how the models of a server are tried");
        assert!(!Config::default().handoff_metric, "the metric of a handoff is off unless asked");
        let h = c.handoff();
        assert_eq!((h.entry_bytes, h.entries, h.bytes_per_token), (100, 4, 2), "the kept replies of a conversation for a handoff");
        assert_eq!((c.tool_harness.long_command_s, c.tool_harness.result_hint_s), (7.0, 2.0));
        assert_eq!((c.tool_harness.read_lines, c.tool_harness.line_chars, c.tool_harness.file_bytes), (5, 9, 1000));
        assert_eq!((c.tool_harness.matches, c.tool_harness.search_context), (4, 2));
        let exec = c.exec(Some(Path::new("out")));
        assert_eq!((exec.max_chars, exec.full_bytes, exec.keep.as_deref()), (50, 600, Some(Path::new("out"))));
        assert_eq!((exec.poll_ms, exec.drain_ms), (5, 70), "how often a running command is looked at, how long its pipes are drained");
        assert_eq!((exec.timeout_s, exec.ask.as_slice()), (9.0, ["Remove-Item".to_string()].as_slice()), "the shared limits of run");
        let standard: Value = serde_json::from_str(STANDARD).unwrap();
        for gone in ["exec_ask", "exec_timeout_s", "exec_output_chars", "shell_proven"] {
            assert!(standard.get(gone).is_none(), "{gone} went into tool_harness and daimo_tools");
        }
        assert!(c.exec(None).keep.is_none());
    }

    /// The limits of the memory (docs/daimo-memory-research.md) are a component of the config, beside tool_harness:
    /// the bytes of the index and of a file in the prompt, the growth of a standard mode's grammar, the metric.
    #[test]
    fn the_limits_of_the_memory_come_from_the_config() {
        let c = over(r#"{"memory": {"index_bytes": 10, "file_bytes": 20, "grammar_growth_bytes": 3, "metric": true, "hit_words": 2, "hit_word_chars": 5, "secret_patterns": ["sk-"]}}"#);
        assert_eq!((c.memory.index_bytes, c.memory.file_bytes, c.memory.grammar_growth_bytes), (10, 20, 3));
        assert_eq!((c.memory.metric, c.memory.hit_words, c.memory.hit_word_chars), (true, 2, 5));
        assert_eq!(c.memory.secret_patterns, ["sk-"]);
        let standard = Config::default().memory;
        assert_eq!((standard.index_bytes, standard.file_bytes, standard.grammar_growth_bytes), (1536, 4096, 0), "the research's numbers");
        assert!(!standard.metric, "the metric of the memory is off unless asked");
    }

    /// The colours of the centre of the icon and the blink of recognition are the config's (tray_centre).
    #[test]
    fn the_centre_of_the_icon_comes_from_the_config() {
        let c = over(r##"{"tray_centre": {"recording": "#010101", "recognising": "#020202", "thinking": "#030303", "speaking": "#040404", "blink_s": 0.5}}"##);
        let centre = c.tray_centre.centre();
        assert_eq!((centre.recording.as_str(), centre.recognising.as_str(), centre.thinking.as_str(), centre.speaking.as_str(), centre.blink_s), ("#010101", "#020202", "#030303", "#040404", 0.5));
        assert_eq!(Config::default().tray_centre.centre(), crate::tray::Centre::default(), "the code falls back to the standard config's colours");
    }

    /// Every `{prompt.KEY}` of the prompts has its phrase in each locale, and filling leaves no place empty.
    #[test]
    fn the_words_of_the_prompts_come_from_the_locale() {
        let prompts = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../voice/prompts");
        let place = regex::Regex::new(r"\{prompt\.[a-z_]+\}").unwrap();
        let mut named = 0;
        for name in ["assistant.txt", "assistant-reminder.txt", "tutor.txt", "tutor-reminder.txt", "../modes/director/prompt.txt", "../modes/director/reminder.txt", "welcome.txt", "memory.txt"] {
            let text = std::fs::read_to_string(prompts.join(name)).unwrap();
            named += place.find_iter(&text).count();
            for locale in ["ru", "en"] {
                let c = over(&format!(r#"{{"locale": "{locale}"}}"#));
                let filled = brain::prompt::fill(&text, "D:/Vault", &c.prompt_words());
                let left: Vec<&str> = place.find_iter(&filled).map(|m| m.as_str()).collect();
                assert!(left.is_empty(), "{name} in {locale}: no phrase for {left:?}");
            }
        }
        assert!(named > 0, "the prompts name the words of the user's language");
        let ru = over(r#"{"locale": "ru"}"#).prompt_words();
        assert!(ru.iter().any(|(key, phrase)| key == "started" && phrase == "запустил"), "{ru:?}");
    }

    #[test]
    fn the_prompt_names_the_packs() {
        let mut c = cfg();
        c.packs_on = vec!["gmail".into()];
        let p = c.packs_prompt(&Default::default(), true);
        assert!(p.contains("- gmail: mail (connected now)\n- premiere: video"));
    }
}
