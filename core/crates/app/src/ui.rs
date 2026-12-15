//! The keys and the icon, on a thread of their own with its own Windows message loop: a low-level keyboard hook
//! (as the `keyboard` package of the Python tutor; a hotkey would stop matching after Win+L leaves Win "held") and
//! the tray icon, redrawn at most 60 times a second and only when its frame changes.

use std::sync::OnceLock;
use std::time::Instant;

use tokio::sync::mpsc::UnboundedSender;

use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use windows_sys::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetMessageW, SetTimer, SetWindowsHookExW, TranslateMessage, KBDLLHOOKSTRUCT, MSG,
    WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP, WM_TIMER,
};

use crate::menu::{entries, MenuView};
use crate::popup;
use crate::tray::{self, Animator, State};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// F9: everything on or off
    Toggle,
    /// F6: only the microphone closed or opened, everything stays loaded
    Mic,
    /// the left click on the icon: the session decides with left_click
    Click,
    /// F10: silence
    Stop,
    /// a tap of the left Ctrl (keys.cut_in): Daimo stops speaking and listens; nothing when it is silent
    CutIn,
    /// the browser of the voice assistant and its profile (folder), chosen in «Инструменты»; empty: Windows decides
    ChooseBrowser(String, String),
    Slower,
    Faster,
    /// the menu: the loudness of the voice, percent (config.json volume_percent)
    Volume(u32),
    /// the menu: the speed of the voice, percent over the recording (config.json rate_percent)
    Rate(i32),
    /// the loudness of the interface sounds, percent
    SoundVolume(u32),
    /// the menu: the microphone by its name, None: the default of Windows (config.json mic_device)
    MicDevice(Option<String>),
    /// the menu: the speakers by their name, None: the default of Windows (config.json speaker_device)
    SpeakerDevice(Option<String>),
    /// the menu: how an answer is voiced, "first_then_rest" or "sentences" (config.json speech_chunking)
    Chunking(&'static str),
    Quit,
    /// the menu: another mode
    Mode(String),
    /// the menu: switch between Claude and Codex
    Brain(&'static str),
    SwitchBrain(&'static str, crate::handoff::Choice),
    /// the hint of a long command or turn: let it run, and do not ask about it again
    WaitWork,
    /// the hint of a long command or turn: stop it
    StopWork(Work),
    /// the hint after a failed request: send the same phrases again
    Retry,
    /// a local model of «Ухо» or «Рот» by its id (local_models.rs): start it, ask to delete it, delete it after «да», keep
    /// it, fetch it again; and the end of a fetch, whether well
    ModelStart(String),
    ModelDelete(String),
    ModelDeleteYes(String),
    ModelDeleteNo,
    ModelInstall(String),
    ModelInstalled(String, bool),
    /// the menu: a setting of Claude by its key in config.json (model, effort, autocompact) and its new value
    Claude(&'static str, String),
    /// a setting of Codex: "model" or "effort", and its value
    Codex(&'static str, String),
    /// the menu: an own model over an API set up in a window (address and key; its models are listed by a check)
    OwnModel,
    /// the own model was kept (true: its key in the Credential Manager, the address and the models that answered in
    /// the config) or could not be
    OwnModelKept(bool),
    /// the check of the own models' servers moved on: the window shows how far (own_model::Checking)
    OwnModelProgress,
    /// the menu: try the models of the own model's server again (own_model::check)
    OwnModelCheck,
    /// the menu: the own model's model by its id, one of those the check found (config.json openai.model)
    ApiModel(String, String),
    /// the menu: the theme of the popup, "auto", "light" or "dark" (config.json theme)
    Theme(&'static str),
    /// the menu: the conversation in the Claude app
    OpenRemote(String),
    /// «Открыть чат»: the main window of Daimo
    /// the folder of the person's own modes, in the file manager (the first of mode_dirs)
    OpenModes,
    OpenMain,
    /// a line typed in the text field of the main window: it goes as a spoken phrase goes
    Typed(String),
    /// a value chosen in the hint of a setting's change: it goes the way of [[set: KEY = VALUE]]
    EditSetting(&'static str, String),
    /// «Забыть» on a fact of the Memory tab: that line leaves its file, with an undo
    MemoryForget(crate::memory::FactRef),
    /// a line typed with an image staged under the field
    TypedImage(String, std::sync::Arc<trayui::attachment::Attachment>),
    /// the menu: sign in to an assistant ("claude", "codex") in a window of its own; the tutor never signs in itself
    SignIn(&'static str),
    /// the menu: sign out of an assistant, in a window of its own
    SignOut(&'static str),
    /// the menu: the log of the tutor in Notepad
    /// the menu: install an assistant in the background by its makers' script (trouble.rs)
    Install(&'static str),
    /// an install has ended, whether well: the menu and the voice tell it
    Installed(&'static str, bool),
    /// the menu: a short spoken interview of the tester for the author (feedback.rs)
    Feedback,
    Welcome,
    /// the greeting of the first start was read: nothing to do
    Dismiss,
    /// a tab of the hint shown, or the one shown closed (its cross)
    HintTab(Slot),
    HintClose(Slot),
    HintAnswer(String),
    ToolFile(std::path::PathBuf, Option<u64>),
    WelcomeChoice(crate::welcome::Progress, crate::welcome::Choice),
    InstallBrowserExtension,
    RetryWizardBrowserExtension,
    ConfirmVoiceShare(crate::welcome::Choice, bool),
    SkipWelcome,
    LeaveWelcome,
    /// a row that waits (an install going on): a click does nothing
    Nothing,
    /// a newer release was fetched in the background (update.rs): its tag
    UpdateReady(String),
    /// the menu or «да»: apply the fetched release and start again
    Update,
    /// «Откатить» in the tab «Память»: the memory file back to before its last write (memory::undo)
    MemoryUndo(std::path::PathBuf),
    /// «Обновить» beside the newest release: the same update as the automatic one, at once
    UpdateTo(String),
    /// the menu: a network on or off, by its key in config.json (echo_cancel, speaker_check)
    Net(&'static str),
    /// «Микрофон»: record my voice for «Только мой голос» (true), or delete its print (false) (voice_print.rs)
    VoicePrint(bool),
    /// «Стоп» on the card of a voice recording: it stops, the print made before stays
    VoicePrintStop,
    /// Esc pressed anywhere (the keyboard hook): it stops a voice recording under way, else nothing
    Escape,
    /// the menu: the model of recognition, by its id in config.json models.ear (config.json stt)
    Stt(String),
    /// the menu: the voice that reads the answers aloud, "microsoft" (online) or a local model (config.json tts)
    Tts(String),
    /// the menu: Zoey (Phonon) reads the answers, on the processor (config.json phonon on, phonon_card off)
    Phonon,
    /// the menu: Zoey reads the answers from the card while it is free, else from the processor (phonon_card on)
    PhononCard,
    /// the menu: the language of the interface words, "ru" or "en" (config.json locale)
    Language(&'static str),
    /// the menu: start the other build (with or without the debugging tools) in place of this one
    Restart,
    /// the sign at the right of the restart row: the log in Notepad
    ShowLog,
    /// the menu: the window «Параметры» opened at a section (menu::SECTIONS)
    Settings(&'static str),
    /// the settings of Claude or Codex: «Инструменты Daimo» on or off for that assistant (config.json daimo_tools)
    DaimoTools(&'static str),
    /// one tool of Daimo switched for an assistant: (assistant, tool)
    DaimoTool(String, String),
    /// «Память Daimo» on or off (config.json memory.daimo)
    MemoryDaimo,
    /// a connector's mode chosen on the tab of the tools: "on", "off", "auto"
    PackMode(String, &'static str),
    /// the tool click and its eye for an assistant, chosen on the tab of the tools: (assistant, "on", "off" or "auto")
    ClickMode(String, &'static str),
    /// «Интерфейс»: ask to reset the settings, reset them after «да» (true: the notes folder too), or keep them
    ResetSettings,
    ResetSettingsYes(bool),
    ResetSettingsNo,
    /// «Обновления»: the silent update on or off (config.json silent_update)
    SilentUpdate,
    /// «Обновления»: ask GitHub for a newer release now, by the loop of the background check (update::run)
    CheckUpdate,
    /// the main window: a chat of its column opened (its provider and id), going on with it; and the older part of
    /// the history of the shown chat (its key, chats::key)
    OpenChat(&'static str, String),
    /// the main window: the page «Новый чат», and a new chat of a kind ("claude", "codex", "api") chosen on it
    NewChatPage,
    NewChat(&'static str),
    /// «Говорить в этот чат»: voice and recognition go to this chat from now on (its provider and id)
    VoiceChat(&'static str, String),
    /// the picker of the model beside the field of a chat (its key, chats::key; main_window::NEW for the new chat),
    /// a model picked in it (the chat, the kind, the model: another kind makes a branch) and an effort
    ChatPicker(String),
    /// the «⋯» of a chat of the column (its key): its menu at the pointer (main_window::chat_menu)
    ChatMenu(String),
    /// a chevron of the bar of the main window: the menu of the microphone ("ear") or of the voice ("mouth") at the
    /// pointer, its devices, its sliders and the way to its section of «Параметры» (main_window::device_menu)
    DeviceMenu(&'static str),
    /// the headphones of the bar of the main window: Daimo's voice output on or off (config.json voice_out)
    VoiceOut,
    ChatModel(String, &'static str, String),
    ChatApiModel(String, String, String),
    ChatEffort(String, String),
    /// «Удалить» on a chat (its key): asked on the same button of its «⋯», then its «Да, удалить»
    DeleteChat(String),
    DeleteChatYes(String),
    /// «Скрыть чат» (its key): out of Daimo's column, the provider's file stays
    HideChat(String),
    /// «Отзыв и отладка»: what goes to the author, "text", "numbers" or "off" (the choice of «Мастер», share.txt)
    Share(&'static str),
    ChatOlder(String),
}

impl trayui::model::Act for Command {
    fn opens_window(&self) -> bool {
        matches!(self, Command::OpenMain | Command::Settings(_))
    }

    fn closes_menu(&self) -> bool {
        Command::closes_menu(self)
    }
    fn leads(&self) -> bool {
        // a program to install: its icon takes the place of the check, so a missing one never looks chosen
        matches!(self, Command::Install(_) | Command::ModelInstall(_) | Command::Nothing)
    }
    fn icon(&self) -> trayui::model::Icon {
        match self {
            Command::SignIn(_) => trayui::model::Icon::SignIn,
            Command::SignOut(_) => trayui::model::Icon::SignOut,
            Command::Install(_) | Command::ModelInstall(_) | Command::Update => trayui::model::Icon::Download,
            Command::ModelDelete(_) => trayui::model::Icon::Trash,
            Command::Nothing => trayui::model::Icon::Wait,
            Command::ShowLog => trayui::model::Icon::Log,
            Command::VoiceChat(..) => trayui::model::Icon::Mic,
            Command::DeleteChat(_) | Command::DeleteChatYes(_) => trayui::model::Icon::Trash,
            Command::HideChat(_) => trayui::model::Icon::Sidebar,
            Command::ChatPicker(_) => trayui::model::Icon::Brain,
            // a model of another kind in the picker: picking it makes a branch
            Command::ChatModel(..) | Command::ChatApiModel(..) => trayui::model::Icon::Branch,
            Command::ChatMenu(_) => trayui::model::Icon::Wait,
            Command::Settings(_) => trayui::model::Icon::Gear,

            Command::OpenRemote(_) => trayui::model::Icon::External,
            Command::OpenModes => trayui::model::Icon::Folder,
            _ => trayui::model::Icon::Plus,
        }
    }
}

impl Command {
    /// Whether a click on it closes the popup: what opens a window of its own or ends the tutor does; a choice keeps
    /// the menu open, so that it is seen checked at once.
    pub fn closes_menu(&self) -> bool {
        matches!(self, Command::OpenModes | Command::Brain(_) | Command::SwitchBrain(..) | Command::WaitWork | Command::StopWork(_) | Command::Retry | Command::OwnModel | Command::OpenRemote(_) | Command::OpenMain | Command::SignIn(_) | Command::SignOut(_) | Command::ShowLog | Command::Feedback | Command::Welcome | Command::Dismiss | Command::HintAnswer(_) | Command::WelcomeChoice(..) | Command::ConfirmVoiceShare(..) | Command::SkipWelcome | Command::LeaveWelcome | Command::Language(_) | Command::Update | Command::Quit | Command::Restart | Command::Settings(_) | Command::ChatModel(..) | Command::ChatApiModel(..) | Command::ChatEffort(..) | Command::DeleteChatYes(_) | Command::HideChat(_))
    }
}

/// "f9" -> the virtual key code of F9.
pub fn vk(name: &str) -> Option<u32> {
    // a Ctrl alone, left or right: it counts as a tap (Tap), never as a key held for a combination
    match name.to_ascii_lowercase().as_str() {
        "lctrl" => return Some(0xA2),
        "rctrl" => return Some(0xA3),
        _ => {}
    }
    let n: u32 = name.strip_prefix(['f', 'F'])?.parse().ok()?;
    (1..=24).contains(&n).then(|| 0x6F + n)
}

/// The keys that count only as a tap: a Ctrl pressed and let go with no other key between (left and right Ctrl).
fn tapped_only(vk: u32) -> bool {
    matches!(vk, 0xA2 | 0xA3)
}

/// A key pressed and let go alone: Ctrl+C is no tap, nor AltGr (the left Ctrl with the right Alt).
#[derive(Default)]
pub(crate) struct Tap {
    alone: Option<u32>,
}

impl Tap {
    /// One event of the keyboard; the key when it was a tap.
    pub(crate) fn on(&mut self, vk: u32, down: bool) -> Option<u32> {
        if down {
            match self.alone {
                Some(k) if k == vk => {}                       // a held key repeats
                None if tapped_only(vk) => self.alone = Some(vk),
                _ => self.alone = None,                        // another key between: no tap
            }
            None
        } else {
            let tap = (self.alone == Some(vk)).then_some(vk);
            if self.alone == Some(vk) || tap.is_none() {
                self.alone = None;
            }
            tap
        }
    }
}

struct Hook {
    keys: Vec<(u32, Command)>,
    tx: UnboundedSender<Command>,
}

static HOOK: OnceLock<Hook> = OnceLock::new();
static mut DOWN: [bool; 256] = [false; 256];
static mut TAP: Tap = Tap { alone: None };

unsafe extern "system" fn on_key(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    // a panic stops here instead of ending Daimo; the key goes on to the next hook either way
    popup::guarded(|| unsafe { key(code, w, l) }, || unsafe { CallNextHookEx(std::ptr::null_mut(), code, w, l) })
}

unsafe fn key(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code >= 0 {
        if let Some(h) = HOOK.get() {
            let k = unsafe { &*(l as *const KBDLLHOOKSTRUCT) };
            let vk = k.vkCode as usize & 0xFF;
            let msg = w as u32;
            // SAFETY: only the hook thread touches DOWN
            unsafe {
                let down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
                // SAFETY: only the hook thread touches TAP, as DOWN
                let tap = (*std::ptr::addr_of_mut!(TAP)).on(vk as u32, down);
                if let Some(t) = tap {
                    if let Some((_, c)) = h.keys.iter().find(|(v, _)| *v == t) {
                        let _ = h.tx.send(c.clone());
                    }
                }
                if down && tapped_only(vk as u32) {
                    DOWN[vk] = true; // its command goes on the tap, at the release
                } else if msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN {
                    if !DOWN[vk] {
                        DOWN[vk] = true; // a held key repeats; it counts once
                        if vk == 0x1B {
                            hide_hint();
                            let _ = h.tx.send(Command::Escape);
                        }
                        if let Some((_, c)) = h.keys.iter().find(|(v, _)| *v as usize == vk) {
                            let _ = h.tx.send(c.clone());
                        }
                    }
                } else if msg == WM_KEYUP || msg == WM_SYSKEYUP {
                    DOWN[vk] = false;
                }
            }
        }
    }
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, w, l) }
}

/// Starts the thread. keys: (key name, command); state: what the icon shows now, asked every frame; view: what the
/// menu shows, looked at every 3 s.
use popup::HintPlacement;
use std::sync::Mutex;
use std::time::Duration;

#[derive(Clone)]
struct HintView {
    entries: Vec<crate::menu::Entry>,
    at: HintPlacement,
    duration: Option<Duration>,
    slot: Slot,
}

/// What a hint holds, in the order of its importance: the one hint window shows the most important as its tab first.
/// A change just made (a memory, a setting) comes over a question: its card is short, a question waits for its button.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Slot {
    Memory,
    Setting,
    Question,
    Error,
    Note,
    Tools,
}

impl Slot {
    fn key(self) -> &'static str {
        match self {
            Slot::Question => "question",
            Slot::Error => "error",
            Slot::Memory => "memory",
            Slot::Setting => "setting",
            Slot::Note => "note",
            Slot::Tools => "tools",
        }
    }
}

enum HintChange {
    Show(HintView),
    /// None: every hint closes
    Hide(Option<Slot>),
}

/// The one hint window and what it holds: one view by its slot, the one shown, and when each came. With one view it
/// is that view and a small cross; with more, a line of their tabs by importance above the one shown.
#[derive(Default)]
struct Board {
    views: Vec<(HintView, std::time::Instant)>,
    active: Option<Slot>,
    /// it changed since it was last drawn
    dirty: bool,
    /// the window was drawn with something in it
    drawn: bool,
    /// the pointer is over the window: what is in front stays (the author, 2026-12-05)
    hovered: bool,
    /// the cards a hide asked for while the pointer was over the window: they go when it leaves
    held: Vec<Slot>,
    /// the most important card shown while the pointer was over the window: it comes to the front when it leaves
    waiting: Option<Slot>,
}

impl Board {
    fn show(&mut self, view: HintView, now: std::time::Instant) {
        let slot = view.slot;
        self.views.retain(|(v, _)| v.slot != slot);
        self.views.push((view, now));
        self.views.sort_by_key(|(v, _)| v.slot);
        // a more important one comes to the front; a less important one waits in its tab; under the pointer the
        // front stays and only a new state of its own card shows in place
        if !self.hovered && self.active.map_or(true, |a| slot <= a) || self.active.is_none() {
            self.active = Some(slot);
        } else if self.hovered && self.active != Some(slot) {
            self.waiting = Some(self.waiting.map_or(slot, |w| w.min(slot)));
        }
        self.dirty = true;
    }

    /// What the hints asked for, by the rule of the pointer: a hide under the pointer waits until it leaves, a card
    /// shown meanwhile is no longer one of those held.
    fn apply(&mut self, change: HintChange, now: std::time::Instant) {
        match change {
            HintChange::Show(view) => {
                self.held.retain(|s| *s != view.slot);
                self.show(view, now)
            }
            HintChange::Hide(slot) if self.hovered => {
                self.held.extend(self.views.iter().map(|(v, _)| v.slot).filter(|s| slot.is_none_or(|one| one == *s)));
            }
            HintChange::Hide(slot) => self.hide(slot),
        }
    }

    /// Where the pointer is, every frame: once it leaves the window, the hides held are done and a more important card
    /// that came meanwhile takes the front.
    fn point(&mut self, hovered: bool) {
        self.hovered = hovered;
        if hovered {
            return;
        }
        for slot in std::mem::take(&mut self.held) {
            self.hide(Some(slot));
        }
        if let Some(slot) = self.waiting.take().filter(|s| self.views.iter().any(|(v, _)| v.slot == *s)) {
            if self.active.is_none_or(|a| slot < a) {
                self.active = Some(slot);
                self.dirty = true;
            }
        }
    }

    fn hide(&mut self, slot: Option<Slot>) {
        match slot {
            None => self.views.clear(),
            Some(s) => self.views.retain(|(v, _)| v.slot != s),
        }
        if self.active.is_some_and(|a| !self.views.iter().any(|(v, _)| v.slot == a)) {
            self.active = self.views.first().map(|(v, _)| v.slot);
        }
        self.dirty = true;
    }

    fn pick(&mut self, slot: Slot) {
        if self.views.iter().any(|(v, _)| v.slot == slot) && self.active != Some(slot) {
            self.active = Some(slot);
            self.dirty = true;
        }
    }

    /// The views whose time is over leave; a question among them answers with its first button.
    fn expire(&mut self, now: std::time::Instant) -> Vec<Command> {
        let over: Vec<Slot> = self.views.iter()
            .filter(|(v, at)| v.duration.is_some_and(|d| now.duration_since(*at) >= d))
            .map(|(v, _)| v.slot)
            .collect();
        let mut answers = Vec::new();
        for slot in over {
            answers.extend(self.over(slot, now));
            self.hide(Some(slot));
        }
        answers
    }

    /// The first button of the question in `slot` when its time is over: no press, and Daimo goes on by itself
    /// (docs/command-grammar.md TIME). None when it is not a question, has no buttons or still has time.
    fn over(&self, slot: Slot, now: std::time::Instant) -> Option<Command> {
        let (view, at) = self.views.iter().find(|(v, _)| v.slot == slot && v.slot == Slot::Question)?;
        if !view.duration.is_some_and(|d| now.duration_since(*at) >= d) {
            return None;
        }
        view.entries.iter().find_map(|e| match e {
            trayui::model::Entry::Choice { command, .. } => Some(command.clone()),
            _ => None,
        })
    }

    /// The window as it is to be drawn: the view in front under a head of tabs (none for one view) with its cross; a
    /// time only when it is alone, the board keeps the times of many.
    fn compose(&self, now: std::time::Instant, locale: &str) -> Option<HintView> {
        let active = self.active?;
        let (view, at) = self.views.iter().find(|(v, _)| v.slot == active)?;
        let s = crate::locale::strings(locale);
        let tabs = if self.views.len() > 1 {
            self.views.iter().map(|(v, _)| (s.t(&format!("hint.tab.{}", v.slot.key())), v.slot == active, Command::HintTab(v.slot))).collect()
        } else {
            Vec::new()
        };
        let mut entries = vec![trayui::model::Entry::HintTabs { tabs, close: Command::HintClose(active) }];
        entries.extend(view.entries.iter().cloned());
        let duration = if self.views.len() == 1 { view.duration.map(|d| d.saturating_sub(now.duration_since(*at))) } else { None };
        Some(HintView { entries, at: view.at.clone(), duration, slot: active })
    }
}

static BOARD: Mutex<Option<Board>> = Mutex::new(None);

/// A tab of the hint chosen.
pub fn hint_tab(slot: Slot) {
    BOARD.lock().unwrap().get_or_insert_with(Board::default).pick(slot);
}

/// The view in front closed by its cross.
pub fn hint_close(slot: Slot) {
    BOARD.lock().unwrap().get_or_insert_with(Board::default).hide(Some(slot));
}

#[derive(Default)]
struct Hints {
    next: Option<HintChange>,
    current_wizard: Option<HintView>,
    /// the results not shown yet, folded into one series
    pending: Option<Series>,
    /// the series of results on the screen now: the next result updates it
    shown: Option<Series>,
    question: bool,
    /// how long a result line stays (config.json tool_harness.result_hint_s)
    result_for: Option<Duration>,
    /// the time of the card of a setting or a memory on the screen now, as its marker gave it: a change made in that
    /// card redraws it with this time
    card_for: Option<Duration>,
    /// a card with controls (a setting just changed, a memory just written), waiting for the screen to be free, and
    /// whether it is the one shown now: its controls stay while it is open, results wait behind it
    setting: Option<HintView>,
    setting_shown: bool,
    /// a memory write and the memory folder: its card is made in the language of the moment it shows
    memory: Option<(serde_json::Value, std::path::PathBuf, Duration)>,
    /// the tool running now, its name and arguments, and whether its card is on the screen; `running_done`: it
    /// ended while its card was shown, which closes unless a result takes its place
    running: Option<(String, serde_json::Value)>,
    running_shown: bool,
    running_done: bool,
    /// the connector calls one after another, the last the one going on: one card shows them as its steps
    series: Vec<(String, serde_json::Value)>,
    /// the question on the screen is the «Повторить» of a failed request
    retry: bool,
}

static HINTS: Mutex<Hints> = Mutex::new(Hints { next: None, current_wizard: None, pending: None, shown: None, question: false, result_for: None, card_for: None, setting: None, setting_shown: false, memory: None, running: None, running_shown: false, running_done: false, series: Vec::new(), retry: false });

/// A setting set: its card always shows, at once (the author, 2026-12-05), for the time its marker gave (2026-12-03:
/// the model's time, never Daimo's constant); a change made in the card on the screen keeps that card's time, and a
/// set with no time stays as long as a result line (config.json tool_harness.result_hint_s).
fn queue_setting(hints: &mut Hints, key: &str, value: &str, before: Option<&str>, after: &MenuView, show: Option<Duration>) {
    let mut view = setting_hint(key, value, before, after);
    view.duration = Some(show.or(hints.card_for.filter(|_| hints.setting_shown)).unwrap_or_else(|| result_stay(hints)));
    hints.setting = Some(view);
}

/// A memory written: its card waits for the screen, for the time its marker gave; None shows no card.
fn queue_memory(hints: &mut Hints, result: &serde_json::Value, dir: &std::path::Path, show: Option<Duration>) {
    if let Some(time) = show {
        hints.memory = Some((result.clone(), dir.to_path_buf(), time));
    }
}

/// A setting changed (by [[set]] or in its own hint): its hint shows once the screen is free, for `show` (queue_setting).
pub fn show_setting(key: &str, value: &str, before: Option<&str>, after: &MenuView, show: Option<Duration>) {
    queue_setting(&mut HINTS.lock().unwrap(), key, value, before, after, show);
}

/// A tool began: its card with three moving dots shows until it ends (doing_hint).
pub fn tool_started(name: &str, args: &serde_json::Value) {
    doing(&mut HINTS.lock().unwrap(), name, args);
}

/// The tool running ended: its result came, or the model went on (Claude and Codex give no result of their own tools).
pub fn tool_finished() {
    done(&mut HINTS.lock().unwrap());
}

fn doing(hints: &mut Hints, name: &str, args: &serde_json::Value) {
    // Claude looking up a tool it has not loaded yet is no action of its own: no card, and the series goes on
    if name == "ToolSearch" {
        return;
    }
    if connector_call(name, args).is_some() {
        hints.series.push((name.to_string(), args.clone()));
    } else {
        hints.series.clear();
    }
    hints.running = Some((name.to_string(), args.clone()));
    // a card of the tool before still on the screen closes, else it would stay when this one ends unseen
    hints.running_done = hints.running_shown || hints.running_done;
    hints.running_shown = false;
}

fn done(hints: &mut Hints) {
    if hints.running.take().is_some() && hints.running_shown {
        hints.running_done = true;
    }
    hints.running_shown = false;
}

/// The kind of action of a running tool, the part of its key «tool.doing.<kind>»: the own model's tools by their
/// names, those of Claude and Codex as doing::kind sorts them.
fn running_kind(name: &str, args: &serde_json::Value) -> &'static str {
    match name {
        "read" => "read",
        "search" => "search",
        "web_search" | "web_fetch" => "web",
        "edit" | "draw" => "edit",
        "run" => "run",
        "remember" => "memory",
        _ => crate::doing::kind(name, args).map_or("tool", |k| k.key()),
    }
}

/// The card of a running tool (interface-demo-task, «Действия и разрешения»): its sign, what is being done and where
/// («Правлю · src/a.rs»), three dots moving after it; it stays until the tool ends.
fn doing_hint(name: &str, args: &serde_json::Value, locale: &str) -> HintView {
    let s = crate::locale::strings(locale);
    let mut label = s.t(&format!("tool.doing.{}", running_kind(name, args)));
    let first = |v: &serde_json::Value| v.as_str().map(|t| t.lines().next().unwrap_or_default().trim().to_string());
    // a command by what it is for (its description) when the model wrote one: a long command line tells nothing
    let target = ["path", "file_path", "notebook_path", "description", "command", "query", "pattern", "url"].iter()
        .find_map(|k| first(&args[*k]))
        .or_else(|| first(&args["changes"][0]["path"]))
        .filter(|t| !t.is_empty());
    // a path by its file name alone; the whole path unfolds under it by a click
    let mut detail = String::new();
    if let Some(target) = target {
        // a path: with its separators, and either without spaces or from a drive (C:\Inner Firmament\…)
        let drive = target.as_bytes().get(1) == Some(&b':');
        let is_path = (drive || !target.contains(' ')) && (target.contains('/') || target.contains('\\'));
        let short = if is_path { target.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or(&target).to_string() } else { target.clone() };
        if short != target {
            detail = target.clone();
        }
        label.push_str(&format!(" · {short}"));
    }
    HintView {
        entries: vec![trayui::model::Entry::Doing { label, icon: Some(crate::main_window::icon_of(name)), detail, steps: Vec::new() }],
        at: HintPlacement::Top,
        duration: None,
        slot: Slot::Tools,
    }
}

/// A connector call: Claude names the tool mcp__<server>__<action>; Codex gives an mcpToolCall with its server, tool
/// and arguments. The service, its action, its sign and the arguments; None for any other tool.
fn connector_call<'a>(name: &str, args: &'a serde_json::Value) -> Option<(&'static str, String, trayui::model::Icon, &'a serde_json::Value)> {
    let (full, args) = match name {
        "mcpToolCall" => (format!("mcp__{}__{}", args["server"].as_str()?, args["tool"].as_str()?), &args["arguments"]),
        _ => (name.to_string(), args),
    };
    let (service, action, icon) = crate::main_window::connector_action(&full)?;
    Some((service, action.to_string(), icon, args))
}

/// What a connector call does in words: «Заполняю таблицу», or done «Заполнил таблицу» (locale connector.<action>,
/// connector.<action>.done); an action without a phrase by its own name.
pub(crate) fn connector_words(action: &str, finished: bool, locale: &str) -> String {
    let s = crate::locale::strings(locale);
    let key = format!("connector.{action}{}", if finished { ".done" } else { "" });
    s.get(&key).unwrap_or_else(|| {
        let plain = action.replace('_', " ");
        let mut c = plain.chars();
        c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
    })
}

/// The card of connectors at work (interface-demo-task, «Коннекторы», as the person chose on 1.12): one line, the
/// sign of the service at work and what it does in words, the moving dots; under it, folded, the steps of the series
/// so far, each with what it worked on (the query, the cells, the file). One call alone has nothing to unfold.
fn connector_hint(series: &[(String, serde_json::Value)], locale: &str) -> Option<HintView> {
    let (name, args) = series.last()?;
    let (_, action, icon, _) = connector_call(name, args)?;
    let label = connector_words(&action, false, locale);
    let steps = if series.len() < 2 { Vec::new() } else {
        series.iter().enumerate().filter_map(|(i, (name, args))| {
            let (_, action, _, args) = connector_call(name, args)?;
            let finished = i + 1 < series.len();
            let mut step = connector_words(&action, finished, locale);
            let context = ["query", "q", "search", "subject", "title", "name", "range", "path", "url"].iter()
                .find_map(|k| args[*k].as_str()).map(|c| crate::main_window::clip_line(c, 40));
            if let Some(c) = context.filter(|c| !c.is_empty()) {
                step.push_str(&format!(" · {c}"));
            }
            Some((step, finished))
        }).collect()
    };
    Some(HintView {
        entries: vec![trayui::model::Entry::Doing { label, icon: Some(icon), detail: String::new(), steps }],
        at: HintPlacement::Top,
        duration: None,
        slot: Slot::Tools,
    })
}

/// A memory written by the remember tool: its card shows once the screen is free, for `show` (memory_hint, queue_memory).
pub fn show_memory(result: &serde_json::Value, dir: &std::path::Path, show: Option<Duration>) {
    queue_memory(&mut HINTS.lock().unwrap(), result, dir, show);
}

/// The memory card waiting, taken (tests).
#[cfg(test)]
pub fn take_memory_card() -> Option<serde_json::Value> {
    HINTS.lock().unwrap().memory.take().map(|(result, _, _)| result)
}

/// How long a result line stays (config.json tool_harness.result_hint_s).
fn result_stay(hints: &Hints) -> Duration {
    hints.result_for.unwrap_or_else(|| Duration::from_secs_f64(crate::config::Config::default().tool_harness.result_hint_s))
}

/// The card of a memory write (interface-demo-task, «Память и настройки»): the sign of memory, «Память сохранена» or
/// «Забыто» with the fact in one line, «Откатить» (the undo of the Memory tab) and «Оставить». A rule memory already
/// held is «Уже сохранено» with its line alone: nothing was written, so there is nothing to undo. None for a failure
/// or a file left as it was with no line named.
fn memory_hint(result: &serde_json::Value, dir: &std::path::Path, stay: Duration, locale: &str) -> Option<HintView> {
    use trayui::model::{Entry, Icon};
    if result["ok"].as_bool() != Some(true) {
        return None;
    }
    let rel = result["path"].as_str()?.strip_prefix("memory/")?;
    let fact = result["fact"].as_str().unwrap_or_default().trim().trim_start_matches("- ");
    let changed = result["changed"].as_bool() == Some(true);
    if !changed && fact.is_empty() {
        return None;
    }
    let s = crate::locale::strings(locale);
    let head = s.t(match (changed, result["removed"].as_bool() == Some(true)) {
        (false, _) => "memory.known",
        (true, true) => "memory.forgotten",
        (true, false) => "memory.saved",
    });
    let label = if fact.is_empty() { head } else { format!("{head} · {fact}") };
    // one line; the whole fact unfolds under it (interface-demo-task, «Память и настройки»)
    let mut entries = vec![Entry::Fold { label, icon: Some(Icon::Memory), detail: fact.to_string() }];
    if changed {
        entries.push(Entry::Choice { label: s.t("main.memory_undo"), command: Command::MemoryUndo(dir.join(rel)) });
        entries.push(Entry::Choice { label: s.t("memory.keep"), command: Command::Dismiss });
    }
    Some(HintView {
        entries,
        at: HintPlacement::Top,
        duration: Some(stay),
        slot: Slot::Memory,
    })
}

/// The sign of a component of the settings (settings::COMPONENTS).
fn component_icon(key: &str) -> trayui::model::Icon {
    use trayui::model::Icon;
    match crate::settings::COMPONENTS.iter().find(|(_, _, keys)| keys.contains(&key)).map(|(id, _, _)| *id) {
        Some("ear") => Icon::Mic,
        Some("mouth") => Icon::Headphones,
        Some("eye") => Icon::Eye,
        Some("interface") => Icon::Interface,
        Some("feedback") => Icon::Feedback,
        _ => Icon::Gear,
    }
}

/// A value of a setting as a person reads it: on and off, a percent, the words of a choice.
fn setting_value(key: &str, value: &str, locale: &str) -> String {
    let s = crate::locale::strings(locale);
    match (key, value) {
        (_, "true") => s.t("setting.on"),
        (_, "false") => s.t("setting.off"),
        ("volume_percent" | "sound_volume", v) => format!("{v}%"),
        ("rate_percent", v) => v.parse().map_or_else(|_| v.to_string(), |n| crate::menu::Slide::Rate.text(n)),
        ("turn_wait_ms", v) => v.parse().map_or_else(|_| v.to_string(), |n| crate::menu::Slide::Setting("turn_wait_ms").text(n)),
        ("share", v) => s.t(&format!("share.{v}")),
        (_, v) => s.get(&format!("setting.{key}.{v}")).unwrap_or_else(|| v.to_string()),
    }
}

/// The card of a setting set (interface-demo-task, «Память и настройки»): the sign of its component, its name with
/// the value before and after (the value alone when it stood already), and its control to change it again right
/// there, a switch, a list or a slider by the kind of its value. Its commands go the way of [[set]]. A key outside the
/// schema, or one of words, is its name and the value set, with no control. Its time is queue_setting's.
fn setting_hint(key: &str, value: &str, before: Option<&str>, after: &MenuView) -> HintView {
    use crate::settings::Allowed;
    use trayui::model::Entry;
    let k = crate::settings::find(key, after);
    let now = k.as_ref().and_then(|k| k.now.clone()).unwrap_or_else(|| value.to_string());
    let s = crate::locale::strings(&after.locale);
    // the card's own name of the key, or the label of its row in the window: one name for one setting
    let name = s.get(&format!("setting.name.{key}")).or_else(|| s.get(&format!("menu.{key}"))).unwrap_or_else(|| key.to_string());
    let shown = setting_value(key, &now, &after.locale);
    let label = match before.filter(|b| *b != now) {
        Some(b) => format!("{name}: {} → {shown}", setting_value(key, b, &after.locale)),
        None => format!("{name}: {shown}"),
    };
    let control = k.and_then(|k| match &k.allowed {
        Allowed::Switch => {
            let on = now == "true";
            Some(Entry::Item { label: name.clone(), checked: Some(on), enabled: true, command: Some(Command::EditSetting(k.key, (!on).to_string())), action: None })
        }
        Allowed::Range(min, max) => Some(Entry::Slider {
            label: name.clone(), value: now.trim_start_matches('+').parse().unwrap_or(0), min: *min, max: *max, step: 1,
            slide: crate::menu::Slide::Setting(k.key),
        }),
        Allowed::OneOf(list) | Allowed::List(list) => Some(Entry::Sub {
            label: name.clone(),
            items: list.iter().filter(|v| *v != "back").map(|v| Entry::Item {
                label: setting_value(key, v, &after.locale), checked: Some(*v == now), enabled: true,
                command: (*v != now).then(|| Command::EditSetting(k.key, v.clone())), action: None,
            }).collect(),
            icon: None,
        }),
        Allowed::Text(_) => None,
    });
    HintView {
        entries: std::iter::once(Entry::Text { label, icon: Some(component_icon(key)) }).chain(control).collect(),
        at: HintPlacement::Top,
        duration: None,
        slot: Slot::Setting,
    }
}

/// How long a result line stays, from the config, set once at the start.
pub fn configure_results(stay: Duration) {
    HINTS.lock().unwrap().result_for = Some(stay);
}

pub fn hide_hint() {
    let mut hints = HINTS.lock().unwrap();
    hints.current_wizard = None;
    hints.pending = None;
    hints.shown = None;
    hints.question = false;
    hints.next = Some(HintChange::Hide(None));
}

pub fn suspend_hint() {
    HINTS.lock().unwrap().next = Some(HintChange::Hide(None));
}

pub fn restore_wizard_hint() {
    let mut hints = HINTS.lock().unwrap();
    if let Some(hint) = hints.current_wizard.clone() {
        hints.next = Some(HintChange::Show(hint));
    }
}

fn hint_button(label: String, command: Command) -> crate::menu::Entry {
    trayui::model::Entry::Item { label, checked: None, enabled: true, command: Some(command), action: None }
}

#[derive(Clone)]
struct ToolActivity {
    kind: String,
    ok: bool,
    /// the command was stopped by the person («Остановить») or by the end of the turn
    stopped: bool,
    path: Option<(String, std::path::PathBuf)>,
    line: Option<u64>,
    exit: Option<i64>,
    detail: Option<String>,
    /// the file of the whole output of a command (exec.rs)
    output: Option<std::path::PathBuf>,
}

impl ToolActivity {
    fn of(name: &str, result: &serde_json::Value, workspace: Option<&std::path::Path>) -> Self {
        Self {
            kind: name.into(), ok: result["ok"].as_bool().unwrap_or(false),
            stopped: result["error"].as_str() == Some("cancelled"),
            path: result["path"].as_str().zip(workspace).map(|(relative, root)| (relative.to_owned(), root.join(relative))),
            line: result["line"].as_u64(), exit: result["exit_code"].as_i64(),
            detail: result["detail"].as_str().map(str::to_owned),
            output: result["full_output"].as_str().map(std::path::PathBuf::from),
        }
    }
}

/// Results that came one after another: the line of one of them and how many more.
#[derive(Clone)]
struct Series {
    head: ToolActivity,
    more: usize,
}

impl Series {
    /// A failure stays the headline of its series: a success after it does not hide it.
    fn fold(self, newer: Series) -> Series {
        let head = if !self.head.ok && newer.head.ok { self.head } else { newer.head };
        Series { head, more: self.more + newer.more + 1 }
    }
}

/// The one event of a finished tool: written to the journal with its author and time (the feed), then shown in the
/// hint. A successful read or search stays in the journal only.
pub fn tool_activity(name: &str, result: &serde_json::Value, workspace: Option<&std::path::Path>) {
    crate::journal::result(name, result);
    // a memory written has its own card (show_memory)
    if result["ok"].as_bool() == Some(true) && matches!(name, "read" | "search" | "remember") {
        return;
    }
    record(&mut HINTS.lock().unwrap(), ToolActivity::of(name, result, workspace));
}

fn record(hints: &mut Hints, activity: ToolActivity) {
    let newer = Series { head: activity, more: 0 };
    hints.pending = Some(match hints.pending.take() {
        Some(older) => older.fold(newer),
        None => newer,
    });
}

/// «+N действия»: the count of the other results of a series, in the form its number asks for.
fn more_actions(n: usize, locale: &str) -> String {
    let words = crate::locale::strings(locale);
    // the Russian forms: 1, 21, 31 … «действие»; 2–4, 22–24 … «действия»; the rest and 11–14 «действий»
    let form = match (n % 10, n % 100) {
        (_, 11..=14) => "many",
        (1, _) => "one",
        (2..=4, _) => "few",
        _ => "many",
    };
    words.f(&format!("tool.more.{form}"), &[&n.to_string()])
}

fn take_hint(hints: &mut Hints, popup_open: bool, hint_open: bool, locale: &str) -> Option<HintChange> {
    if popup_open && !hint_open && !matches!(hints.next, Some(HintChange::Hide(_))) {
        return None;
    }
    if let Some(change) = hints.next.take() {
        hints.shown = None;
        return Some(change);
    }
    if !hint_open {
        hints.setting_shown = false;
    }
    // a card of a change (a memory written, a setting set) goes to the board at once, whatever is on the screen: the
    // board puts it in front (Slot) and a change made in its own controls redraws it in place. Only the menu open
    // holds it.
    if !popup_open {
        let memory = hints.memory.take().and_then(|(result, dir, time)| memory_hint(&result, &dir, time, locale));
        if let Some(view) = memory.or_else(|| hints.setting.take()) {
            hints.setting_shown = true;
            hints.shown = None;
            hints.card_for = view.duration;
            return Some(HintChange::Show(view));
        }
    }
    if hints.setting_shown && hint_open {
        return None;
    }
    // a tool that ended closes its card, unless its result takes the place
    if std::mem::take(&mut hints.running_done) && hints.pending.is_none() && hint_open {
        return Some(HintChange::Hide(Some(Slot::Tools)));
    }
    // a tool running shows its card while no result and no question is on the screen
    if hints.pending.is_none() {
        if let Some((name, args)) = &hints.running {
            if hints.running_shown || popup_open || (hint_open && (hints.shown.is_some() || hints.question)) {
                return None;
            }
            let view = connector_hint(&hints.series, locale).unwrap_or_else(|| doing_hint(name, args, locale));
            hints.running_shown = true;
            hints.shown = None;
            return Some(HintChange::Show(view));
        }
    }
    let pending = hints.pending.take()?;
    if hints.question && hint_open {
        hints.pending = Some(pending);
        return None;
    }
    hints.question = false;
    let series = match hints.shown.take() {
        Some(shown) if hint_open => shown.fold(pending),
        _ => pending,
    };
    hints.shown = Some(series.clone());
    let stay = result_stay(hints);
    Some(HintChange::Show(HintView { entries: vec![series_entry(&series, locale)], at: HintPlacement::Top, duration: Some(stay), slot: Slot::Tools }))
}

/// The line of one tool result and what a click on it opens: the same for the hint and the chat of the main window
/// (code.md: one event for both).
pub fn tool_line(name: &str, result: &serde_json::Value, workspace: Option<&std::path::Path>, locale: &str) -> (String, Option<Command>) {
    activity_line(ToolActivity::of(name, result, workspace), locale)
}

fn activity_line(activity: ToolActivity, locale: &str) -> (String, Option<Command>) {
    let words = crate::locale::strings(locale);
    let key = match (activity.ok, activity.kind.as_str()) {
        (false, _) if activity.stopped => "tool.stopped",
        (false, _) => "tool.failed",
        (true, "read") => "tool.read",
        (true, "search") => "tool.search",
        (true, "web_search") => "tool.web_search",
        (true, "web_fetch") => "tool.web_fetch",
        (true, "edit") => "tool.edit",
        (true, "goto") => "tool.goto",
        (true, "mode") => "tool.mode",
        (true, "set") => "tool.setting",
        _ => "tool.done",
    };
    let mut label = words.t(key);
    let target = if let Some((path, absolute)) = activity.path {
        let location = activity.line.map_or(path.clone(), |line| format!("{path}:{line}"));
        label.push_str(&format!(" · {location}"));
        Some(Command::ToolFile(absolute, activity.line))
    } else {
        if let Some(exit) = activity.exit { label.push_str(&format!(" · {}", words.f("tool.exit", &[&exit.to_string()]))); }
        if let Some(detail) = activity.detail {
            label.push_str(&format!(" · {detail}"));
        }
        activity.output.map(|output| Command::ToolFile(output, None))
    };
    (label, target)
}

/// The line of a series: what was done, where, and how many more; a click opens the place or the whole output.
fn series_entry(series: &Series, locale: &str) -> crate::menu::Entry {
    let (mut label, target) = activity_line(series.head.clone(), locale);
    if series.more > 0 {
        label.push_str(&format!(" · {}", more_actions(series.more, locale)));
    }
    match target {
        Some(command) => hint_button(label, command),
        None => trayui::model::Entry::Text { label, icon: Some(crate::main_window::icon_of(&series.head.kind)) },
    }
}


fn hint_entries(text: &str, buttons: Vec<String>, in_welcome: bool, locale: &str) -> (Vec<crate::menu::Entry>, bool) {
    use trayui::model::Entry;
    let mut entries = vec![Entry::Text { label: markdown_text(text), icon: None }];
    let declared_choices = !buttons.is_empty();
    for label in buttons.into_iter().filter(|label| !in_welcome || !crate::commands::hear(locale).wizard_navigation(label)) {
        entries.push(Entry::Choice { label: label.clone(), command: Command::HintAnswer(label) });
    }
    let repair = in_welcome && declared_choices && entries.len() == 1;
    if in_welcome {
        let words = crate::locale::strings(locale);
        entries.push(Entry::HintFooter {
            secondary: (words.t("hint.skip"), Command::SkipWelcome),
            primary: (words.t("hint.assistant"), Command::LeaveWelcome),
        });
    }
    (entries, repair)
}

/// The card of «Мастер» for `progress`; `note` (the steps of a setup) stands above its question.
pub fn welcome_hint(progress: crate::welcome::Progress, uploads: bool, locale: &str, error: bool, note: Option<&str>, retry_extension: bool) {
    use crate::welcome::{Choice, Step};
    use trayui::model::Entry;
    let words = crate::locale::strings(locale);
    let key = match (progress.step, progress.checking, uploads) {
        (Step::Share, _, true) => "welcome.share_upload".into(),
        (Step::Share, _, false) => "welcome.share_local".into(),
        (Step::Microphone, true, _) => "welcome.microphone_check".into(),
        (_, true, _) => "welcome.check".into(),
        (step, false, _) => format!("welcome.step.{}", step.key()),
    };
    let question = match note {
        Some(note) => format!("{note}\n\n{}", words.t(&key)),
        None => words.t(&key),
    };
    let label = if error { format!("{}\n\n{question}", words.t("welcome.save_error")) } else { question };
    let mut entries = vec![Entry::Text { label, icon: None }];
    let choices: &[(Choice, &str)] = if progress.step == Step::Share {
        &[(Choice::Text, "welcome.text"), (Choice::Numbers, "welcome.numbers"), (Choice::No, "welcome.no")]
    } else {
        &[(Choice::Yes, "welcome.yes"), (Choice::No, "welcome.no")]
    };
    if retry_extension && progress.step == Step::Browser {
        entries.push(Entry::Choice { label: words.t("extension.retry"), command: Command::RetryWizardBrowserExtension });
    }
    entries.extend(choices.iter().map(|&(choice, key)| Entry::Choice {
        label: words.t(key),
        command: Command::WelcomeChoice(progress, choice),
    }));
    entries.push(Entry::HintFooter {
        secondary: (words.t("hint.skip"), Command::WelcomeChoice(progress, Choice::Skip)),
        primary: (words.t("hint.assistant"), Command::LeaveWelcome),
    });
    let view = HintView { entries, at: HintPlacement::Top, duration: None, slot: Slot::Question };
    let mut hints = HINTS.lock().unwrap();
    hints.current_wizard = Some(view.clone());
    hints.question = true;
    hints.next = Some(HintChange::Show(view));
}

pub fn confirm_voice_share(choice: crate::welcome::Choice, uploads: bool, locale: &str, error: bool) {
    use crate::welcome::Choice;
    use trayui::model::Entry;
    let words = crate::locale::strings(locale);
    let context = words.t(if uploads { "welcome.share_upload" } else { "welcome.share_local" });
    let requested = words.t(match choice {
        Choice::Text => "welcome.text",
        Choice::Numbers => "welcome.numbers",
        _ => "welcome.nothing",
    });
    let label = if error {
        format!("{}\n\n{context}\n\n{requested}", words.t("welcome.save_error"))
    } else {
        format!("{context}\n\n{requested}")
    };
    let entries = vec![
        Entry::Text { label, icon: None },
        Entry::Choice { label: words.t("welcome.yes"), command: Command::ConfirmVoiceShare(choice, true) },
        Entry::Choice { label: words.t("welcome.no"), command: Command::ConfirmVoiceShare(choice, false) },
    ];
    let mut hints = HINTS.lock().unwrap();
    hints.question = true;
    hints.next = Some(HintChange::Show(HintView { entries, at: HintPlacement::Top, duration: None, slot: Slot::Question }));
}

/// Why the choice of the chat is shown: the person asked, the switch failed, the summary could not be made, or the
/// model of the conversation is at its limit (its name).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChoiceWhy {
    Asked,
    Failed,
    CompactFailed,
    Limit(&'static str),
}

/// `summarise`: whether a new summary may be made by the model of the conversation (not after its limit or a failed
/// attempt); without it the compact option stays only when a compact was made before.
pub fn choose_brain(brain: &'static str, previous: bool, has_history: bool, compact: bool, summarise: bool, why: ChoiceWhy, locale: &str) {
    let entries = brain_choice_entries(brain, previous, has_history, compact, summarise, why, locale);
    show_question(entries);
}

pub fn browser_extension_hint(text: String, retry: Option<String>, success: bool) {
    let mut entries = vec![crate::menu::Entry::Text { label: text, icon: None }];
    if let Some(label) = retry {
        entries.push(crate::menu::Entry::Choice { label, command: Command::InstallBrowserExtension });
    }
    let mut hints = HINTS.lock().unwrap();
    hints.question = entries.len() > 1;
    let slot = if entries.len() > 1 { Slot::Error } else { Slot::Note };
    hints.next = Some(HintChange::Show(HintView {
        entries, at: HintPlacement::Top, duration: success.then(|| Duration::from_secs(6)), slot,
    }));
}

fn show_question(entries: Vec<crate::menu::Entry>) {
    ask(&mut HINTS.lock().unwrap(), entries, false);
}

/// A question in the hint; `retry`: it is the «Повторить» of a failed request, which an answer coming closes.
fn ask(hints: &mut Hints, entries: Vec<crate::menu::Entry>, retry: bool) {
    hints.question = true;
    hints.retry = retry;
    let slot = if retry { Slot::Error } else { Slot::Question };
    hints.next = Some(HintChange::Show(HintView { entries, at: HintPlacement::Top, duration: None, slot }));
}

/// The answer of a turn began to come: a «Повторить» still on the screen is no longer true, it closes.
pub fn answer_came() {
    answered(&mut HINTS.lock().unwrap());
}

fn answered(hints: &mut Hints) {
    if std::mem::take(&mut hints.retry) {
        hints.question = false;
        hints.next = Some(HintChange::Hide(Some(Slot::Error)));
    }
}

fn brain_name(brain: &str) -> &'static str {
    match brain { "claude" => "Claude", "codex" => "Codex", _ => "" }
}

fn brain_choice_entries(brain: &'static str, previous: bool, has_history: bool, compact: bool, summarise: bool, why: ChoiceWhy, locale: &str) -> Vec<crate::menu::Entry> {
    use crate::handoff::Choice;
    use trayui::model::Entry;
    let words = crate::locale::strings(locale);
    let name = brain_name(brain);
    let heading = match why {
        ChoiceWhy::Failed => words.t("switch.failed"),
        ChoiceWhy::CompactFailed => words.t("switch.compact_failed"),
        ChoiceWhy::Limit(from) => words.f("switch.limit", &[from, name]),
        ChoiceWhy::Asked if name.is_empty() => words.t("switch.own"),
        ChoiceWhy::Asked => words.f("switch.title", &[name]),
    };
    let mut entries = vec![Entry::Text { label: heading, icon: None }];
    if previous {
        entries.push(Entry::Choice { label: words.t("switch.continue"), command: Command::SwitchBrain(brain, Choice::Continue) });
    }
    if has_history && (compact || summarise) {
        entries.push(Entry::Choice {
            label: words.t(if compact { "switch.compact" } else { "switch.make_compact" }),
            command: Command::SwitchBrain(brain, Choice::Compact),
        });
    }
    entries.push(Entry::Choice { label: words.t(if has_history { "switch.recent" } else { "switch.new" }), command: Command::SwitchBrain(brain, Choice::Recent) });
    entries
}

/// What a long piece of work can be stopped by: a command Daimo runs (exec.rs, by its id), or the whole turn of the
/// model (a tool of Claude or Codex, a switch waiting for the turn).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Work {
    Command(u64),
    Turn,
}

/// The long work the hint asks about: once for each.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LongWork {
    /// a command Daimo runs, and how long it runs
    Command { id: u64, seconds: u64 },
    /// a tool of the model itself, counted in its turn
    Tool { seq: u64, seconds: u64 },
    /// another model was chosen while the turn runs: it opens after the turn
    Switch(&'static str),
}

impl LongWork {
    /// Whether it is the same work as another: the seconds grow, the work stays.
    pub fn same(&self, other: &LongWork) -> bool {
        match (self, other) {
            (LongWork::Command { id: a, .. }, LongWork::Command { id: b, .. }) => a == b,
            (LongWork::Tool { seq: a, .. }, LongWork::Tool { seq: b, .. }) => a == b,
            (LongWork::Switch(a), LongWork::Switch(b)) => a == b,
            _ => false,
        }
    }
}

fn long_work_entries(work: LongWork, locale: &str) -> Vec<crate::menu::Entry> {
    use trayui::model::Entry;
    let words = crate::locale::strings(locale);
    let (heading, stop) = match work {
        LongWork::Command { id, seconds } => (words.f("work.command", &[&seconds.to_string()]), Work::Command(id)),
        LongWork::Tool { seconds, .. } => (words.f("work.tool", &[&seconds.to_string()]), Work::Turn),
        LongWork::Switch(brain) => {
            let name = if brain_name(brain).is_empty() { words.t("work.own") } else { brain_name(brain).to_string() };
            (words.f("work.switch", &[&name]), Work::Turn)
        }
    };
    vec![
        Entry::Text { label: heading, icon: None },
        Entry::Choice { label: words.t("work.wait"), command: Command::WaitWork },
        Entry::Choice { label: words.t("work.stop"), command: Command::StopWork(stop) },
    ]
}

/// A command or a turn runs long: «Дождаться» or «Остановить» in the hint, over whatever result line is there.
pub fn long_work(work: LongWork, locale: &str) {
    show_question(long_work_entries(work, locale));
}

fn retry_entries(reason: &str, other: Option<&'static str>, locale: &str) -> Vec<crate::menu::Entry> {
    use trayui::model::Entry;
    let words = crate::locale::strings(locale);
    let reason = reason.split_whitespace().collect::<Vec<_>>().join(" ");
    let label = if reason.is_empty() {
        words.t("retry.title")
    } else {
        let mut detail: String = reason.chars().take(300).collect();
        if detail.len() < reason.len() {
            detail.push('…');
        }
        words.f("retry.reason", &[&detail])
    };
    let mut entries = vec![
        Entry::Text { label, icon: None },
        Entry::Choice { label: words.t("retry.again"), command: Command::Retry },
    ];
    if let Some(brain) = other {
        entries.push(Entry::Choice { label: words.f("retry.switch", &[brain_name(brain)]), command: Command::Brain(brain) });
    }
    entries
}

/// The card of a voice recording (voice_print.rs): the phrase to repeat, and «Стоп».
fn voice_print_entries(card: &str, locale: &str) -> Vec<crate::menu::Entry> {
    use trayui::model::Entry;
    vec![
        Entry::Text { label: card.to_string(), icon: None },
        Entry::Choice { label: crate::locale::strings(locale).t("voice_print.stop"), command: Command::VoicePrintStop },
    ]
}

/// «Записать мой голос»: the phrase to repeat now as a question that stays until it is answered, stopped or done.
pub fn voice_print(card: &str, locale: &str) {
    show_question(voice_print_entries(card, locale));
}

/// A request failed: send it again, or go on in the other model when it is ready.
pub fn retry(reason: &str, other: Option<&'static str>, locale: &str) {
    ask(&mut HINTS.lock().unwrap(), retry_entries(reason, other, locale), true);
}

pub fn offer_hint(hint: speech::Hint, in_welcome: bool, locale: &str) -> Result<bool, String> {
    let at = match hint.frame.as_deref() {
        None | Some("top") => HintPlacement::Top,
        Some("bottom") => HintPlacement::Bottom,
        Some("left") => HintPlacement::Left,
        Some("right") => HintPlacement::Right,
        Some("center" | "centre" | "full") => HintPlacement::Center,
        Some(frame) => {
            let f = crate::places::pixel_frame(frame).ok_or_else(|| format!("invalid hint frame: {frame}"))?;
            HintPlacement::Frame { x: f.x, y: f.y, width: f.width, height: f.height }
        }
    };
    let question = in_welcome || !hint.buttons.is_empty();
    let (entries, repair) = hint_entries(&hint.text, hint.buttons, in_welcome, locale);
    let duration = if in_welcome { None } else { hint.duration };
    let mut hints = HINTS.lock().unwrap();
    let view = HintView { entries, at, duration, slot: if question { Slot::Question } else { Slot::Note } };
    hints.question = question;
    hints.current_wizard = in_welcome.then(|| view.clone());
    hints.next = Some(HintChange::Show(view));
    Ok(repair)
}

pub fn markdown_text(markdown: &str) -> String {
    use pulldown_cmark::{Event, Parser, Tag, TagEnd};
    let mut plain = String::new();
    for event in Parser::new(markdown) {
        match event {
            Event::Text(text) | Event::Code(text) => plain.push_str(&text),
            Event::Start(Tag::Item) => plain.push_str("• "),
            Event::HardBreak | Event::End(TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::Item) => {
                if !plain.ends_with('\n') { plain.push('\n'); }
            }
            Event::SoftBreak => plain.push(' '),
            _ => {}
        }
    }
    plain.trim().to_string()
}

fn hello_entries(locale: &str) -> Vec<crate::menu::Entry> {
    let s = crate::locale::strings(locale);
    vec![
        trayui::model::Entry::Text { label: s.t("hello.where"), icon: Some(trayui::model::Icon::Clock) },
        hint_button(s.t("hello.ok"), Command::Dismiss),
    ]
}

/// The short note of a new version by the clock: the change of version («v0.1.6 → v0.1.9») and one short line of what
/// changed in each version between them (locale whatsnew.<version>); it goes by itself after a few seconds (config
/// updated_note_s). `from` None: a version older than the note, told as «обновлён до».
pub fn updated_entries(locale: &str, from: Option<&str>, to: &str) -> Vec<crate::menu::Entry> {
    let s = crate::locale::strings(locale);
    let v = |x: &str| format!("v{}", x.trim_start_matches('v'));
    let head = match from {
        Some(f) => format!("{} → {}", v(f), v(to)),
        None => s.f("updated.note", &[&v(to)]),
    };
    let mut e = vec![trayui::model::Entry::Note { label: head, icon: trayui::model::Icon::Download }];
    let num = |x: &str| -> Option<Vec<u64>> { x.trim_start_matches('v').split('.').map(|p| p.parse().ok()).collect() };
    let (lo, hi) = (from.and_then(num), num(to));
    let mut lines: Vec<(Vec<u64>, String)> = s
        .with_prefix("whatsnew.")
        .into_iter()
        .filter_map(|(ver, line)| num(&ver).map(|n| (n, line)))
        .filter(|(n, _)| lo.as_ref().is_none_or(|l| n > l) && hi.as_ref().is_some_and(|h| n <= h))
        .collect();
    lines.sort();
    // with no version to count from only the newest line: the older ones were seen long ago
    if from.is_none() {
        lines = lines.into_iter().rev().take(1).collect();
    }
    for (_, line) in lines {
        e.push(trayui::model::Entry::Note { label: line, icon: trayui::model::Icon::Path });
    }
    e.push(trayui::model::Entry::Item { label: s.t("updated.ok"), checked: None, enabled: true, command: Some(Command::Dismiss), action: None });
    e
}

/// Set to open the menu by the clock from outside the thread of the icon (the session, when what it says is fixed
/// in the menu); the thread opens it at its next tick.
pub static OPEN_MENU: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Opens the menu by the clock with the group of the models unfolded: no model to think with, or one to sign in to.
static LOCALE_CHANGED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn apply_language() {
    LOCALE_CHANGED.store(true, std::sync::atomic::Ordering::SeqCst);
}

/// The window «Параметры» is asked for, at this section (menu::SECTIONS): the thread of the icon opens it.
static OPEN_SETTINGS: std::sync::Mutex<Option<&'static str>> = std::sync::Mutex::new(None);

/// A menu of the main window asked for by a click: the picker of a chat's model (its key), the «⋯» of a chat (its
/// key), the chevron of the microphone ("ear") or of the voice ("mouth"). One kind of request, one way of opening:
/// beside the click, read again while it is open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Asked {
    Picker(String),
    ChatMenu(String),
    Devices(&'static str),
}

impl Asked {
    /// Its rows as the view is now.
    pub fn rows(&self, v: &MenuView) -> Vec<crate::menu::Entry> {
        match self {
            Asked::Picker(key) => crate::main_window::picker(v, key),
            Asked::ChatMenu(key) => crate::main_window::chat_menu(v, key, DELETE_ASKED.lock().unwrap().as_deref()),
            Asked::Devices(section) => crate::main_window::device_menu(v, section),
        }
    }

    /// The line at its top: what it is about.
    pub fn title(&self, v: &MenuView) -> String {
        let s = crate::locale::strings(&v.locale);
        match self {
            Asked::Picker(_) => s.t("main.picker.title"),
            Asked::ChatMenu(key) => v.chat_list.iter().find(|c| &c.key() == key).map(|c| c.title.clone()).filter(|t| !t.is_empty())
                .unwrap_or_else(|| s.t("chat.untitled")),
            Asked::Devices(section) => s.t(&format!("settings.{section}")),
        }
    }
}

static ASKED: std::sync::Mutex<Option<Asked>> = std::sync::Mutex::new(None);

/// The chat whose «Удалить» was pressed in the «⋯» open now: that row asks «Да, удалить» in its place. It belongs to
/// the menu, so it lives on the thread of the icon: a «⋯» opened again forgets it, and «да» answers it.
static DELETE_ASKED: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// Opens a menu of the main window beside the pointer (the thread of the icon opens it).
pub fn ask_menu(asked: Asked) {
    *ASKED.lock().unwrap() = Some(asked);
    wake();
}

fn asked_menu() -> Option<Asked> {
    ASKED.lock().unwrap().take()
}

/// The thread of the icon, so that another thread asking for a window wakes it at once.
static UI_THREAD: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// A window was asked for from any thread: the thread of the icon wakes and opens it now, not at its next tick. Before
/// the thread runs nothing is posted, and the tick opens it then.
fn wake() {
    let id = UI_THREAD.load(std::sync::atomic::Ordering::SeqCst);
    if id != 0 {
        // SAFETY: a message with no window and no pointers, to a thread of this process
        unsafe { windows_sys::Win32::UI::WindowsAndMessaging::PostThreadMessageW(id, windows_sys::Win32::UI::WindowsAndMessaging::WM_NULL, 0, 0) };
    }
}

/// Whether a command of a window only opens another window or changes the menu open: the thread of the icon does it at
/// once itself, so that the settings and the main window open at any time, with the models loaded or not and whatever
/// the session is busy with (author, 2026-11-29), and «Удалить» asks on its own button (author, 2026-12-05). The rest
/// goes to the session.
pub fn opens_here(c: &Command) -> bool {
    match c {
        Command::DeleteChat(key) => {
            *DELETE_ASKED.lock().unwrap() = Some(key.clone());
            true
        }
        Command::DeleteChatYes(_) => {
            *DELETE_ASKED.lock().unwrap() = None;
            false
        }
        Command::Settings(section) => {
            open_settings(section);
            true
        }
        Command::OpenMain => {
            open_main();
            true
        }
        Command::ChatPicker(key) => {
            ask_menu(Asked::Picker(key.clone()));
            true
        }
        Command::ChatMenu(key) => {
            *DELETE_ASKED.lock().unwrap() = None;
            ask_menu(Asked::ChatMenu(key.clone()));
            true
        }
        Command::DeviceMenu(section) => {
            ask_menu(Asked::Devices(section));
            true
        }
        _ => false,
    }
}

/// The main window is asked for: the thread of the icon opens it.
static OPEN_MAIN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Opens the main window of Daimo, or brings it to the front.
pub fn open_main() {
    OPEN_MAIN.store(true, std::sync::atomic::Ordering::SeqCst);
    wake();
}

/// Opens the window «Параметры» at a section, or brings it to the front there.
pub fn open_settings(section: &'static str) {
    *OPEN_SETTINGS.lock().unwrap() = Some(section);
    wake();
}

/// The language was changed: the window shows «Интерфейс» in the new words.
pub fn open_language() {
    apply_language();
    open_settings("interface");
}

/// The microphone is missing or wrong: «Ухо» of the window.
pub fn open_mic() {
    open_settings("ear");
}

/// No model to think with, or one to sign in to: «Ассистент» of the window.
pub fn open_models() {
    open_settings("assistant");
}

pub fn spawn(
    keys: Vec<(String, Command)>,
    tx: UnboundedSender<Command>,
    mic: crate::session::Microphone,
    state: impl Fn() -> State + Send + 'static,
    view: impl Fn() -> MenuView + Send + 'static,
    hello: bool,
    // a new version started for the first time: its version and how long its note stays
    updated: Option<(Option<String>, String, std::time::Duration)>,
) -> std::io::Result<()> {
    std::thread::Builder::new().name("ui".into()).spawn(move || {
        popup::trace_windows(|line| crate::log::say_log("window", line));
        let keys = keys.iter().filter_map(|(n, c)| Some((vk(n)?, c.clone()))).collect();
        let _ = HOOK.set(Hook { keys, tx: tx.clone() });
        // the menus and the windows of this thread send here first: what only opens a window opens at the next tick
        // without waiting for the session, the rest goes on to it (opens_here)
        let session = tx;
        let (tx, mut from_windows) = tokio::sync::mpsc::unbounded_channel::<Command>();
        unsafe {
            SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), std::ptr::null_mut(), 0);
        }
        let state = std::rc::Rc::new(state);
        let view = std::rc::Rc::new(view);
        let mut anim = Animator::default();
        let (key, _) = anim.step(state(), 0.0);
        let icon_size = unsafe {
            use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSMICON};
            GetSystemMetrics(SM_CXSMICON).max(16) as u32
        };
        let render = |key: &tray::Key| Icon::from_rgba(tray::draw_sized(key, icon_size), icon_size, icon_size);
        let icon = TrayIconBuilder::new()
            .with_icon(render(&key).unwrap())
            .with_tooltip("Daimo")
            .build();
        let icon = match icon {
            Ok(i) => Some(i),
            Err(e) => {
                crate::log::say_log("tray", &format!("no icon: {e}"));
                None
            }
        };
        unsafe {
            SetTimer(std::ptr::null_mut(), 0, (1000.0 / tray::MAX_FPS) as u32, None);
        }
        let mut lang = view().locale;
        // the time of the hints: it stands still while the pointer is over the hint, as the hint's own (PopupClock)
        let mut clock = popup::PopupClock::new(std::time::Instant::now());
        if hello && icon.is_some() {
            let v = view();
            let palette = crate::theme::palette_for(&v.theme, &v.themes, popup::system_dark());
            popup::show_hint(hello_entries(&v.locale), palette, tx.clone(), HintPlacement::Bottom, None, v.max_height);
        } else if let (Some((from, version, stay)), true) = (updated, icon.is_some()) {
            // a new version: a short note in the same window, gone by itself
            let v = view();
            let palette = crate::theme::palette_for(&v.theme, &v.themes, popup::system_dark());
            let live = state.clone();
            let e = updated_entries(&v.locale, from.as_deref(), &version);
            let again = e.clone();
            popup::close_after(stay);
            popup::show_titled(
                e,
                palette,
                tx.clone(),
                Box::new(move || live()),
                String::new(),
                v.locale.clone(),
                Box::new(move || (again.clone(), String::new())),
                std::time::Duration::from_secs(3600),
                v.max_height,
                Some(Box::new(|| "Daimo".to_string())),
            );
        }
        let (mut shown, mut title, mut last, mut moving, mut skip) = (key, String::new(), Instant::now(), true, 0);
        // SAFETY: the id of this thread, asked of Windows
        UI_THREAD.store(unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() }, std::sync::atomic::Ordering::SeqCst);
        let mut tray_left_pressed = false;
        // what the windows sent and what the other threads asked for, served after every message: a window opens
        // right after the click that asked for it, not at the next tick of the thread timer
        let mut serve = |lang: &mut String| {
            while let Ok(c) = from_windows.try_recv() {
                if matches!(c, Command::Click) {
                    dispatch_click(&session, || mic.toggle_loaded());
                } else if !opens_here(&c) {
                    let _ = session.send(c);
                }
            }
            // the right click opens our own popup, drawn in the theme; the native menu is not used
            while let Ok(e) = TrayIconEvent::receiver().try_recv() {
                if let TrayIconEvent::Click { button: MouseButton::Left, button_state, .. } = e {
                    // the left click closes or opens only the microphone (left_click)
                    let accepted = tray_left_released(&mut tray_left_pressed, button_state);
                    crate::log::say_log("tray", &format!("left button {button_state:?}, click accepted={accepted}"));
                    if accepted {
                        dispatch_click(&session, || mic.toggle_loaded());
                    }
                }
                if let TrayIconEvent::Click { button: MouseButton::Right, button_state: MouseButtonState::Up, .. } = e {
                    crate::log::say_log("window", "tray menu requested by right click");
                    OPEN_MENU.store(true, std::sync::atomic::Ordering::SeqCst);
                }
            }
            // the main window: its tabs from the journal and the same rows, read again while it is open
            if OPEN_MAIN.swap(false, std::sync::atomic::Ordering::SeqCst) {
                crate::log::say_log("window", "chat open request received");
                let v = view();
                let palette = crate::theme::palette_for(&v.theme, &v.themes, popup::system_dark());
                let fresh = view.clone();
                let refresh = Box::new(move || crate::main_window::window(&fresh(), &crate::journal::of_kinds(&crate::main_window::FEED)));
                let window = crate::main_window::window(&v, &crate::journal::of_kinds(&crate::main_window::FEED));
                let every = std::time::Duration::from_millis(v.refresh_ms);
                popup::show_main(window, "chat", palette, tx.clone(), refresh, every, v.window.collapse_after, v.locale.clone(), Box::new(|sent: trayui::attachment::Submission| match sent.image {
                    Some((_, image)) => Command::TypedImage(sent.text, image),
                    None => Command::Typed(sent.text),
                }));
                popup::finish_window_handoff(popup::main_open());
            }
            // the window «Параметры»: its sections from the same rows as the menu, read again while it is open
            let section = OPEN_SETTINGS.lock().unwrap().take();
            if let Some(section) = section {
                crate::log::say_log("window", "settings open request received");
                let v = view();
                // «Обновления» lists the releases of GitHub: asked once in the background as the window opens
                crate::update::load_list();
                let palette = crate::theme::palette_for(&v.theme, &v.themes, popup::system_dark());
                let fresh = view.clone();
                let refresh = Box::new(move || {
                    let v = fresh();
                    (crate::menu::settings(&v), crate::locale::strings(&v.locale).t("settings.title"))
                });
                let title = crate::locale::strings(&v.locale).t("settings.title");
                let every = std::time::Duration::from_millis(v.refresh_ms);
                popup::show_settings(crate::menu::settings(&v), section, title, palette, tx.clone(), refresh, every, v.window.collapse_after);
                popup::finish_window_handoff(popup::settings_open());
            }
            // the menus of the main window, each beside the click that asked for it (popup::anchor) and read again
            // while it is open: the picker of a chat's model, the «⋯» of a chat, a chevron of the bar
            if let Some(asked) = asked_menu() {
                let v = view();
                let palette = crate::theme::palette_for(&v.theme, &v.themes, popup::system_dark());
                let (live, fresh, again) = (state.clone(), view.clone(), asked.clone());
                let refresh = Box::new(move || (again.rows(&fresh()), String::new()));
                let every = std::time::Duration::from_millis(v.refresh_ms);
                popup::beside_pointer();
                if matches!(asked, Asked::ChatMenu(_)) {
                    popup::show_context(asked.rows(&v), palette, tx.clone(), refresh, every, v.max_height);
                } else {
                    let title = asked.title(&v);
                    popup::show_titled(asked.rows(&v), palette, tx.clone(), Box::new(move || live()), String::new(), v.locale.clone(), refresh, every, v.max_height, Some(Box::new(move || title.clone())));
                }
            }
            // the right click, or the session asking (a trouble the menu fixes, no brain): the popup opens
            if OPEN_MENU.swap(false, std::sync::atomic::Ordering::SeqCst) {
                let v = view();
                *lang = v.locale.clone();
                if popup::hint_is_open() {
                    restore_wizard_hint();
                }
                let palette = crate::theme::palette_for(&v.theme, &v.themes, popup::system_dark());
                let live = state.clone();
                let fresh = view.clone();
                let refresh = Box::new(move || {
                    let v = fresh();
                    (entries(&v), crate::menu::subtitle(&v))
                });
                let every = std::time::Duration::from_millis(v.refresh_ms);
                popup::show(entries(&v), palette, tx.clone(), Box::new(move || live()), crate::menu::subtitle(&v), v.locale.clone(), refresh, every, v.max_height);
            }
        };
        let mut msg: MSG = unsafe { std::mem::zeroed() };
        while unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) } > 0 {
            // the thread timer has no window; the popup's own timer belongs to its window procedure
            let frame = msg.message == WM_TIMER && msg.hwnd.is_null();
            if !frame {
                unsafe {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            serve(&mut lang);
            if !frame {
                continue;
            }
            let hint = {
                let mut hints = HINTS.lock().unwrap();
                take_hint(&mut hints, popup::is_open(), popup::hint_is_open(), &lang)
            };
            // every hint goes through the one board: its tabs by importance, the one in front drawn
            let drawn = {
                let hovered = popup::hint_hovered();
                let now = clock.sample(std::time::Instant::now(), hovered);
                let mut board = BOARD.lock().unwrap();
                let board = board.get_or_insert_with(Board::default);
                board.point(hovered);
                // the window closed by itself (its time, a button of it, a click away): what was in front is done
                let mut answers = Vec::new();
                if board.drawn && !popup::hint_is_open() {
                    board.drawn = false;
                    let front = board.active;
                    answers.extend(front.and_then(|f| board.over(f, now)));
                    board.hide(front);
                }
                if let Some(change) = hint {
                    board.apply(change, now);
                }
                answers.extend(board.expire(now));
                for answer in answers {
                    // the time of a question is over: its first button, as if pressed
                    let _ = tx.send(answer);
                }
                if std::mem::take(&mut board.dirty) {
                    let view = board.compose(now, &lang);
                    board.drawn = view.is_some();
                    Some(view)
                } else {
                    None
                }
            };
            match drawn {
                Some(None) => popup::close_hint(),
                Some(Some(h)) => {
                    let v = view();
                    let palette = crate::theme::palette_for(&v.theme, &v.themes, popup::system_dark());
                    popup::show_hint(h.entries, palette, tx.clone(), h.at, h.duration, v.max_height);
                }
                None => {}
            }
            if LOCALE_CHANGED.swap(false, std::sync::atomic::Ordering::SeqCst) {
                lang = view().locale;
            }
            // at rest the state is looked at half as often
            skip = (skip + 1) % 2;
            if !moving && skip == 1 {
                continue;
            }
            let s = state();
            let now = Instant::now();
            let (k, m) = anim.step(s, now.duration_since(last).as_secs_f32());
            (last, moving) = (now, m);
            if let Some(icon) = &icon {
                if k != shown {
                    if let Ok(i) = render(&k) {
                        let _ = icon.set_icon(Some(i));
                    }
                    shown = k;
                }
                let t = tray::describe(&s, &lang);
                if t != title {
                    let _ = icon.set_tooltip(Some(&t));
                    title = t;
                }
            }
        }
    })?;
    Ok(())
}

/// What the left click on the icon does: with the models loaded only the microphone closes or opens, the models
/// stay (2026-11-26, no word «пауза»); with them unloaded by F9 it loads them, as F9 does.
pub fn left_click(models_on: bool) -> Command {
    if models_on { Command::Mic } else { Command::Toggle }
}

fn dispatch_click(tx: &UnboundedSender<Command>, toggle_loaded_mic: impl FnOnce() -> bool) {
    if !toggle_loaded_mic() {
        let _ = tx.send(Command::Click);
    }
}

fn tray_left_released(pressed: &mut bool, state: MouseButtonState) -> bool {
    match state {
        MouseButtonState::Down => { *pressed = true; false }
        MouseButtonState::Up => std::mem::take(pressed),
    }
}

#[cfg(test)]
mod menu_close_tests {
    use super::Command;

    #[test]
    fn a_tray_click_mutes_capture_while_the_session_is_busy() {
        let (tx, mut pending) = tokio::sync::mpsc::unbounded_channel();
        let capture = std::cell::Cell::new(true);
        super::dispatch_click(&tx, || { capture.set(false); true });
        assert!(!capture.get(), "capture must close before the session consumes its queue");
        assert!(pending.try_recv().is_err(), "the session must not toggle it a second time");
    }

    #[test]
    fn a_tray_press_can_only_toggle_the_microphone_once() {
        use super::{tray_left_released, MouseButtonState::{Down, Up}};
        let mut pressed = false;
        assert!(!tray_left_released(&mut pressed, Up));
        assert!(!tray_left_released(&mut pressed, Down));
        assert!(tray_left_released(&mut pressed, Up));
        assert!(!tray_left_released(&mut pressed, Up));
        assert!(!tray_left_released(&mut pressed, Down));
        assert!(tray_left_released(&mut pressed, Up));
    }

    #[test]
    fn only_what_opens_a_window_or_ends_the_tutor_closes_the_menu() {
        for c in [Command::OwnModel, Command::OpenRemote("u".into()), Command::Quit, Command::Restart] {
            assert!(c.closes_menu(), "{c:?} opens a window or ends: the menu goes");
        }
        for c in [Command::Volume(50), Command::Theme("dark"), Command::Toggle, Command::OpenChat("claude", "x".into())] {
            assert!(!c.closes_menu(), "{c:?} is a choice: the menu stays open to see it checked");
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn setting_change_hints_use_applied_values_and_controls_from_the_schema() {
        use super::{setting_hint, Command, MenuView};
        use trayui::model::{Entry, Icon};

        let after = MenuView { locale: "en".into(), echo_on: true, volume: 70,
            volume_range: (0, 200), share: "numbers".into(), ..Default::default() };
        assert!(matches!(&setting_hint("echo_cancel", "true", Some("true"), &after).entries[0], Entry::Text { label, .. } if label.ends_with(": On")), "it stood already: the value alone");
        assert!(matches!(&setting_hint("unlisted", "new", None, &after).entries[..], [Entry::Text { label, .. }] if label == "unlisted: new"), "outside the schema: its name and value");

        let hint = setting_hint("echo_cancel", "true", Some("false"), &after);
        assert_eq!(hint.duration, None, "its time is the marker's (queue_setting)");
        assert!(matches!(&hint.entries[..], [
            Entry::Text { label, icon: Some(Icon::Mic) },
            Entry::Item { checked: Some(true), command: Some(Command::EditSetting("echo_cancel", value)), .. }
        ] if label.contains("Off → On") && value == "false"));

        let hint = setting_hint("volume_percent", "70", Some("40"), &after);
        assert!(matches!(&hint.entries[..], [
            Entry::Text { label, icon: Some(Icon::Headphones) },
            Entry::Slider { value: 70, min: 0, max: 200, slide, .. }
        ] if label.contains("40% → 70%")
             && slide.command(62) == Command::EditSetting("volume_percent", "62".into())));

        let hint = setting_hint("share", "numbers", Some("off"), &after);
        assert!(matches!(&hint.entries[..], [
            Entry::Text { label, icon: Some(Icon::Feedback) },
            Entry::Sub { items, .. }
        ] if label.contains("Nothing → Metrics only") && items.iter().any(|item| matches!(item,
            Entry::Item { command: Some(Command::EditSetting("share", value)), .. } if value == "text"))));
    }

    /// The author (2026-12-03): the time of a card is the model's, never Daimo's constant. A setting changed and a
    /// memory written show their card for the time its marker gave (`[[set 4s: …]]`, `[[remember 4s: …]]`); a memory
    /// none without one, a setting (2026-12-05: every set shows) a result line's; a change made in the card on the
    /// screen redraws it with its time; a result line keeps its own.
    #[test]
    fn a_card_stays_the_time_its_marker_gave() {
        use super::{queue_memory, queue_setting, record, take_hint, HintChange, Hints, MenuView, ToolActivity};
        use std::time::Duration;
        let four = Some(Duration::from_secs(4));
        let shown = |change: Option<HintChange>| match change {
            Some(HintChange::Show(view)) => view.duration,
            _ => panic!("no card shown"),
        };
        let after = MenuView { locale: "en".into(), share: "numbers".into(), ..Default::default() };
        let mut hints = Hints::default();
        queue_setting(&mut hints, "share", "", Some("off"), &after, four);
        assert_eq!(shown(take_hint(&mut hints, false, false, "en")), four, "[[set 4s: …]]");
        let later = MenuView { locale: "en".into(), share: "text".into(), ..Default::default() };
        queue_setting(&mut hints, "share", "", Some("numbers"), &later, None);
        assert_eq!(shown(take_hint(&mut hints, false, true, "en")), four, "the person's change in the card on the screen redraws it");
        let mut hints = Hints { result_for: Some(Duration::from_secs(5)), ..Hints::default() };
        queue_setting(&mut hints, "share", "", Some("off"), &after, None);
        assert_eq!(shown(take_hint(&mut hints, false, false, "en")), Some(Duration::from_secs(5)), "[[set: …]] without a time: a result line's");
        let wrote = serde_json::json!({"ok": true, "path": "memory/habits.md", "changed": true, "fact": "- tea at nine", "removed": false});
        let mut hints = Hints::default();
        queue_memory(&mut hints, &wrote, "C:/state/memory".as_ref(), four);
        assert_eq!(shown(take_hint(&mut hints, false, false, "en")), four, "[[remember 4s: …]]");
        let mut hints = Hints::default();
        queue_memory(&mut hints, &wrote, "C:/state/memory".as_ref(), None);
        assert!(take_hint(&mut hints, false, false, "en").is_none(), "[[remember: …]] without a time: no card");
        let mut both = Hints::default();
        queue_memory(&mut both, &wrote, "C:/state/memory".as_ref(), four);
        queue_setting(&mut both, "share", "", Some("off"), &after, four);
        assert!(matches!(take_hint(&mut both, false, false, "en"), Some(HintChange::Show(v)) if v.slot == super::Slot::Memory));
        assert!(matches!(take_hint(&mut both, false, false, "en"), Some(HintChange::Show(v)) if v.slot == super::Slot::Setting));
        let line = Duration::from_secs(3);
        let mut hints = Hints { result_for: Some(line), ..Hints::default() };
        record(&mut hints, ToolActivity::of("edit", &serde_json::json!({"ok": true, "path": "a.rs", "line": 2}), None));
        assert_eq!(shown(take_hint(&mut hints, false, false, "en")), Some(line), "a result line as before");
    }

    #[test]
    fn setting_change_hint_waits_for_consent_and_stays_visible_over_tool_results() {
        use super::{record, setting_hint, take_hint, HintChange, Hints, MenuView, ToolActivity};

        let after = MenuView { locale: "en".into(), share: "numbers".into(), ..Default::default() };
        let mut hints = Hints { question: true, ..Hints::default() };
        hints.setting = Some(setting_hint("share", "numbers", Some("off"), &after));
        assert!(take_hint(&mut hints, true, true, "en").is_none(), "consent remains visible");
        assert!(matches!(take_hint(&mut hints, false, false, "en"), Some(HintChange::Show(_))));
        record(&mut hints, ToolActivity::of("read", &serde_json::json!({"ok": true}), None));
        assert!(take_hint(&mut hints, true, true, "en").is_none(), "the controls remain visible");
        assert!(matches!(take_hint(&mut hints, false, false, "en"), Some(HintChange::Show(_))));
    }

    /// While a tool runs, its card says what is being done and where, with its sign and three moving dots
    /// (interface-demo-task, «Действия и разрешения»); its result replaces it, and a result that shows nothing (a read)
    /// closes it.
    /// One hint window: one view alone with its cross and no tabs; more by importance as tabs, the most important in
    /// A question whose time is over answers itself with its first button (docs/command-grammar.md TIME): «Далее»
    /// plays its step without a press. Closed before its time, or without buttons, it answers nothing.
    #[test]
    fn a_question_whose_time_is_over_presses_its_first_button() {
        use super::{Board, HintView, Slot, Command};
        use super::HintPlacement;
        use trayui::model::Entry;
        use std::time::{Duration, Instant};
        let question = HintView {
            entries: vec![
                Entry::Text { label: "Поворот".into(), icon: None },
                Entry::Choice { label: "Далее".into(), command: Command::HintAnswer("Далее".into()) },
                Entry::Choice { label: "Почему?".into(), command: Command::HintAnswer("Почему?".into()) },
            ],
            at: HintPlacement::Top, duration: Some(Duration::from_secs(3)), slot: Slot::Question,
        };
        let t0 = Instant::now();
        let mut b = Board::default();
        b.show(question.clone(), t0);
        assert!(b.expire(t0 + Duration::from_secs(2)).is_empty(), "its time is not over");
        assert!(b.over(Slot::Question, t0 + Duration::from_secs(2)).is_none(), "closed early: no answer");
        assert!(matches!(b.over(Slot::Question, t0 + Duration::from_secs(3)), Some(Command::HintAnswer(l)) if l == "Далее"));
        assert!(matches!(b.expire(t0 + Duration::from_secs(4)).as_slice(), [Command::HintAnswer(l)] if l == "Далее"));
        assert!(b.views.is_empty());
        b.show(HintView { entries: vec![Entry::Text { label: "Готово".into(), icon: None }], ..question }, t0);
        assert!(b.expire(t0 + Duration::from_secs(4)).is_empty(), "a note without buttons answers nothing");
    }

    /// front; a less important one waits in its tab; closing the front shows the next; a time over takes its view away.
    #[test]
    fn the_hints_are_tabs_by_importance_in_one_window() {
        use super::{Board, HintView, Slot, Command};
        use super::HintPlacement;
        use trayui::model::Entry;
        use std::time::{Duration, Instant};
        let view = |slot, words: &str, duration| HintView { entries: vec![Entry::Text { label: words.into(), icon: None }], at: HintPlacement::Top, duration, slot };
        let t0 = Instant::now();
        let mut b = Board::default();
        b.show(view(Slot::Tools, "Читаю · a.md", None), t0);
        let one = b.compose(t0, "ru").unwrap();
        assert!(matches!(&one.entries[0], Entry::HintTabs { tabs, close: Command::HintClose(Slot::Tools) } if tabs.is_empty()), "alone: only the cross");
        b.show(view(Slot::Question, "Делать так?", None), t0);
        b.show(view(Slot::Setting, "Громкость 80", Some(Duration::from_secs(3))), t0);
        let many = b.compose(t0, "ru").unwrap();
        let Entry::HintTabs { tabs, .. } = &many.entries[0] else { panic!() };
        assert_eq!(tabs.iter().map(|t| (t.0.as_str(), t.1)).collect::<Vec<_>>(), [("Настройка", true), ("Вопрос", false), ("Действия", false)]);
        assert!(many.duration.is_none(), "the board keeps the times of many");
        b.pick(Slot::Tools);
        assert_eq!(b.compose(t0, "ru").unwrap().slot, Slot::Tools);
        b.hide(Some(Slot::Tools));
        assert_eq!(b.active, Some(Slot::Setting), "closing the front shows the most important left");
        b.expire(t0 + Duration::from_secs(4));
        assert_eq!(b.views.len(), 1, "the setting's time is over");
        assert_eq!(b.active, Some(Slot::Question));
        b.hide(None);
        assert!(b.compose(t0, "ru").is_none());
    }

    #[test]
    fn a_running_tool_shows_until_its_result() {
        use super::{doing, done, record, take_hint, HintChange, Hints, ToolActivity};
        use trayui::model::{Entry, Icon};
        let mut hints = Hints::default();
        doing(&mut hints, "edit", &serde_json::json!({"path": "src/a.rs", "old": "x", "new": "y"}));
        match take_hint(&mut hints, false, false, "ru") {
            Some(HintChange::Show(v)) => {
                assert!(v.duration.is_none(), "it stays while the tool runs");
                assert!(matches!(&v.entries[..], [Entry::Doing { label, icon: Some(Icon::Pencil), detail, .. }] if label == "Правлю · a.rs" && detail == "src/a.rs"), "{:?}", v.entries);
            }
            other => panic!("{:?}", other.is_some()),
        }
        done(&mut hints);
        record(&mut hints, ToolActivity::of("edit", &serde_json::json!({"ok": true}), None));
        assert!(matches!(take_hint(&mut hints, false, true, "ru"), Some(HintChange::Show(v)) if !matches!(v.entries[0], Entry::Doing { .. })), "the result replaces it");
        doing(&mut hints, "Read", &serde_json::json!({"file_path": "C:/notes/b.md"}));
        assert!(matches!(take_hint(&mut hints, false, false, "en"), Some(HintChange::Show(v)) if matches!(&v.entries[0], Entry::Doing { label, detail, .. } if label == "Reading · b.md" && detail == "C:/notes/b.md")), "a path by its file name, the whole path folded");
        // the next tool starts while this card is shown and ends before it shows: the card does not stay
        doing(&mut hints, "Grep", &serde_json::json!({"pattern": "x"}));
        done(&mut hints);
        assert!(matches!(take_hint(&mut hints, false, true, "en"), Some(HintChange::Hide(_))), "no card left behind");
        doing(&mut hints, "Read", &serde_json::json!({"file_path": "C:/notes/b.md"}));
        take_hint(&mut hints, false, false, "en");
        done(&mut hints);
        assert!(matches!(take_hint(&mut hints, false, true, "en"), Some(HintChange::Hide(_))), "a read shows no result: its card closes");
        assert!(take_hint(&mut hints, false, false, "en").is_none());
    }

    /// Connector calls one after another are one card (the person's choice of 1.12): folded, the sign of the service
    /// at work and what it does in words, without its name; unfolded, the steps so far. A tool search shows nothing
    /// and breaks no series; another tool starts a new one.
    #[test]
    fn a_series_of_connector_calls_is_one_card_with_its_steps() {
        use super::{doing, done, take_hint, HintChange, Hints};
        use trayui::model::{Entry, Icon};
        let mut hints = Hints::default();
        let card = |hints: &mut Hints| (0..3).find_map(|_| match take_hint(hints, false, true, "ru") {
            Some(HintChange::Show(v)) => v.entries.into_iter().next(),
            _ => None,
        });
        doing(&mut hints, "mcp__claude_ai_Google_Drive__create_file", &serde_json::json!({"title": "Профдеятельность"}));
        assert_eq!(card(&mut hints), Some(Entry::Doing { label: "Создаю файл".into(), icon: Some(Icon::Drive), detail: String::new(), steps: vec![] }));
        done(&mut hints);
        doing(&mut hints, "ToolSearch", &serde_json::json!({"query": "sheets"}));
        assert_eq!(card(&mut hints), None, "a tool search shows no card");
        doing(&mut hints, "mcp__claude_ai_Google_Sheets__update_values", &serde_json::json!({"range": "B2:I9", "values": [[1]]}));
        assert_eq!(card(&mut hints), Some(Entry::Doing { label: "Заполняю таблицу".into(), icon: Some(Icon::Sheets), detail: String::new(),
            steps: vec![("Создал файл · Профдеятельность".into(), true), ("Заполняю таблицу · B2:I9".into(), false)] }));
        done(&mut hints);
        doing(&mut hints, "Bash", &serde_json::json!({"command": "ls"}));
        done(&mut hints);
        doing(&mut hints, "mcpToolCall", &serde_json::json!({"server": "codex_apps", "tool": "gmail__search_emails", "arguments": {"query": "отчёт"}}));
        assert!(matches!(card(&mut hints), Some(Entry::Doing { label, icon: Some(Icon::Gmail), steps, .. }) if label == "Ищу письма" && steps.is_empty()));
    }

    #[test]
    fn a_dotted_gmail_tool_from_codex_shows_the_gmail_icon() {
        use trayui::model::{Entry, Icon};
        let calls = vec![("mcpToolCall".to_string(), serde_json::json!({
            "server": "codex_apps", "tool": "gmail.search_emails", "arguments": {"query": "project update"}
        }))];
        let hint = super::connector_hint(&calls, "en").expect("Codex's Gmail call is a connector");
        assert!(matches!(hint.entries.as_slice(), [Entry::Doing { icon: Some(Icon::Gmail), .. }]));
    }

    /// «Повторить» closes when the answer comes after all (interface-demo-task, item 10: the answer came, the error
    /// stayed); any other question stays.
    #[test]
    fn a_retry_closes_when_the_answer_comes() {
        use super::{answered, ask, retry_entries, take_hint, HintChange, Hints};
        let mut hints = Hints::default();
        ask(&mut hints, retry_entries("HTTP 500", None, "en"), true);
        assert!(matches!(take_hint(&mut hints, false, false, "en"), Some(HintChange::Show(_))));
        answered(&mut hints);
        assert!(matches!(take_hint(&mut hints, false, true, "en"), Some(HintChange::Hide(_))));
        assert!(!hints.question);
        ask(&mut hints, retry_entries("x", None, "en"), false);
        let _ = take_hint(&mut hints, false, false, "en");
        answered(&mut hints);
        assert!(take_hint(&mut hints, false, true, "en").is_none(), "another question is not the retry's");
    }

    /// A memory write is a compact card (interface-demo-task, «Память и настройки»): the sign of memory, «Память
    /// сохранена» with the fact in one line, «Откатить» the same undo as the Memory tab's, «Оставить» closing it; it
    /// stays as long as a result line, longer while hovered. A removal says «Забыто». Nothing for an unchanged file or
    /// a failure.
    /// The demo (2026-12-05): a question card answered itself with its first button while the pointer was on it, since
    /// the board counted its time by the wall clock. The board counts on the clock of the hint, which stands still under
    /// the pointer: nothing closes or answers while it is there, and the rest of the time runs after it leaves.
    #[test]
    fn a_hovered_card_neither_closes_nor_answers_until_the_pointer_leaves() {
        use super::{Board, Command, HintPlacement, HintView, Slot};
        use std::time::{Duration, Instant};
        use trayui::model::Entry;
        let start = Instant::now();
        let at = |second| start + Duration::from_secs(second);
        let mut clock = trayui::popup::PopupClock::new(start);
        let mut board = Board::default();
        let next = Command::HintAnswer("Next".into());
        let question = HintView { entries: vec![Entry::Choice { label: "Next".into(), command: next.clone() }], at: HintPlacement::Top, duration: Some(Duration::from_secs(4)), slot: Slot::Question };
        board.show(question, clock.sample(at(0), false));
        assert!(board.expire(clock.sample(at(1), true)).is_empty());
        assert!(board.expire(clock.sample(at(10), false)).is_empty(), "the pointer was on it from 1 s to 10 s: no first button");
        assert_eq!(board.views.len(), 1, "and the card stays");
        assert_eq!(board.compose(clock.sample(at(11), false), "en").unwrap().duration, Some(Duration::from_secs(2)), "two of its four seconds left");
        assert_eq!(board.expire(clock.sample(at(13), false)), vec![next], "its time runs out after the pointer left");
        assert!(board.views.is_empty());
    }

    /// The attention demo (2026-12-05, core.log 17:21:58): «Speak a little faster» gave `[[set 3s: rate_percent = 20]]`
    /// while the rate stood at +20 % from the take before, and no card showed. The author, the same day: every change
    /// of a setting shows its card, by one way, at once, whatever is on the screen. Its value as it is now, the time its
    /// marker gave or a result line's, a key outside the schema by its name and value, and no waiting behind a question.
    #[test]
    fn every_set_shows_its_card_at_once() {
        use super::{queue_setting, take_hint, HintChange, HintView, Hints, MenuView, Slot};
        use std::time::Duration;
        use trayui::model::Entry;
        let (three, line) = (Some(Duration::from_secs(3)), Duration::from_secs(5));
        let rate = MenuView { locale: "en".into(), rate: 20, rate_range: (-50, 100), ..Default::default() };
        let card = |change: Option<HintChange>| -> HintView { match change { Some(HintChange::Show(v)) => v, _ => panic!("no card shown") } };
        let label = |v: &HintView| match &v.entries[0] { Entry::Text { label, .. } => label.clone(), other => panic!("{other:?}") };
        let fresh = || Hints { result_for: Some(line), ..Hints::default() };

        let mut hints = fresh();
        queue_setting(&mut hints, "rate_percent", "20", Some("20"), &rate, three);
        let same = card(take_hint(&mut hints, false, false, "en"));
        assert_eq!((same.slot, same.duration), (Slot::Setting, three), "the value it had already");
        assert!(label(&same).contains("+20"), "{}", label(&same));

        let mut hints = fresh();
        queue_setting(&mut hints, "rate_percent", "20", Some("0"), &rate, None);
        assert_eq!(card(take_hint(&mut hints, false, false, "en")).duration, Some(line), "no time: a result line's");

        let mut hints = Hints { question: true, ..fresh() };
        queue_setting(&mut hints, "rate_percent", "20", Some("0"), &rate, three);
        assert_eq!(card(take_hint(&mut hints, false, true, "en")).slot, Slot::Setting, "a question on the screen: no waiting");

        let mut hints = fresh();
        queue_setting(&mut hints, "draw_model", "gpt-image", None, &rate, three);
        assert!(label(&card(take_hint(&mut hints, false, false, "en"))).contains("gpt-image"), "a key outside the schema");

        let mut hints = fresh();
        queue_setting(&mut hints, "glossary", "RoPE, Wan", None, &rate, three);
        assert!(label(&card(take_hint(&mut hints, false, false, "en"))).contains("RoPE, Wan"), "a key of words has no control, still a card");
    }

    /// Every key [[set]] may change has a name a person reads on its card, in each language of the interface: the
    /// card's own (setting.name.KEY) or the label of its row in the window (menu.KEY), never the key itself.
    #[test]
    fn every_key_of_the_settings_has_a_name_on_its_card() {
        for locale in ["ru", "en"] {
            let after = super::MenuView { locale: locale.into(), ..Default::default() };
            for (_, _, keys) in crate::settings::COMPONENTS {
                for key in keys {
                    let card = super::setting_hint(key, "1", None, &after);
                    let trayui::model::Entry::Text { label, .. } = &card.entries[0] else { panic!() };
                    assert!(!label.starts_with(&format!("{key}:")), "{locale}: {key} has no name: {label}");
                }
            }
        }
    }

    /// The loudness of the sounds set by voice goes the one way of a set, and its card reads in percent like the voice's.
    #[test]
    fn the_card_of_the_sounds_loudness_reads_in_percent() {
        let after = super::MenuView { locale: "ru".into(), sounds: 40, ..Default::default() };
        let card = super::setting_hint("sound_volume", "40", None, &after);
        let trayui::model::Entry::Text { label, .. } = &card.entries[0] else { panic!() };
        assert_eq!(label, "Громкость звуков: 40%");
    }

    /// A change just made comes to the front of the one hint window, over a question waiting for its button, and the
    /// question is in front again when the card's time is over: the card is seen, the question is not lost.
    #[test]
    fn a_setting_card_comes_over_a_question_and_gives_it_back() {
        use super::{Board, Command, HintPlacement, HintView, Slot};
        use std::time::{Duration, Instant};
        use trayui::model::Entry;
        let t0 = Instant::now();
        let mut board = Board::default();
        let question = HintView { entries: vec![Entry::Choice { label: "Why?".into(), command: Command::HintAnswer("Why?".into()) }], at: HintPlacement::Top, duration: None, slot: Slot::Question };
        board.show(question, t0);
        board.show(HintView { entries: vec![Entry::Text { label: "Speech rate: +20%".into(), icon: None }], at: HintPlacement::Top, duration: Some(Duration::from_secs(3)), slot: Slot::Setting }, t0);
        assert_eq!(board.active, Some(Slot::Setting));
        assert!(board.expire(t0 + Duration::from_secs(4)).is_empty(), "the question is not answered by the card's time");
        assert_eq!(board.active, Some(Slot::Question));
    }

    /// The author (2026-12-05): the pointer on any hint holds it. Speaking closed a hovered hint (hide_hint on a phrase),
    /// and another card took its place. Under the pointer the card in front neither closes nor gives its place: a hide
    /// waits until the pointer leaves, another card waits in its tab, a new state of the same card (its own slider)
    /// shows in place.
    #[test]
    fn a_hovered_hint_is_neither_closed_nor_covered() {
        use super::{Board, Command, HintChange, HintPlacement, HintView, Slot};
        use std::time::Instant;
        use trayui::model::Entry;
        let t0 = Instant::now();
        let view = |slot, words: &str| HintView { entries: vec![Entry::Text { label: words.into(), icon: None }], at: HintPlacement::Top, duration: None, slot };
        let mut board = Board::default();
        board.apply(HintChange::Show(view(Slot::Note, "Scores become weights")), t0);
        board.point(true);
        board.apply(HintChange::Hide(None), t0);
        assert_eq!(board.active, Some(Slot::Note), "a phrase said under the pointer leaves it");
        board.apply(HintChange::Show(view(Slot::Setting, "Speech rate: +20%")), t0);
        assert_eq!(board.active, Some(Slot::Note), "another card waits in its tab");
        assert_eq!(board.views.len(), 2);
        board.apply(HintChange::Show(view(Slot::Note, "Scores become weights that mix values")), t0);
        assert!(matches!(&board.compose(t0, "en").unwrap().entries[1], Entry::Text { label, .. } if label.ends_with("mix values")), "its own new state in place");
        board.point(false);
        assert_eq!(board.views.len(), 2, "the hide asked before them does not take the cards shown after it");
        assert_eq!(board.active, Some(Slot::Setting), "the pointer gone, the card that waited comes to the front");
        board.point(true);
        board.apply(HintChange::Hide(None), t0);
        assert_eq!(board.views.len(), 2);
        board.point(false);
        assert!(board.views.is_empty(), "the pointer gone, the hide held is done");
        // the cross of the card is pressed under the pointer: that closes at once
        board.apply(HintChange::Show(view(Slot::Note, "x")), t0);
        board.point(true);
        board.hide(Some(Slot::Note));
        assert!(board.views.is_empty());
        let _ = Command::Dismiss;
    }

    #[test]
    fn a_memory_write_is_a_card_with_its_fact_undo_and_keep() {
        use super::{memory_hint, Command};
        use trayui::model::{Entry, Icon};
        let dir = std::path::Path::new("C:/state/memory");
        let stay = std::time::Duration::from_secs(3);
        let wrote = serde_json::json!({"ok": true, "path": "memory/habits.md", "changed": true, "fact": "- tea at nine", "removed": false});
        let hint = memory_hint(&wrote, dir, stay, "ru").expect("a card");
        assert_eq!(hint.duration, Some(stay));
        match &hint.entries[..] {
            [Entry::Fold { label, icon: Some(Icon::Memory), detail }, Entry::Choice { label: undo, command: Command::MemoryUndo(file) }, Entry::Choice { label: keep, command: Command::Dismiss }] => {
                assert!(label.starts_with("Память сохранена") && label.contains("tea at nine"), "{label}");
                assert_eq!(detail, "tea at nine", "the whole fact unfolds");
                assert_eq!((undo.as_str(), keep.as_str()), ("Откатить", "Оставить"));
                assert_eq!(file, &dir.join("habits.md"));
            }
            other => panic!("{other:?}"),
        }
        let known = serde_json::json!({"ok": true, "path": "memory/habits.md", "changed": false, "fact": "- tea at nine"});
        let card = memory_hint(&known, dir, stay, "en").expect("confirm an existing preference");
        assert!(matches!(card.entries.as_slice(), [Entry::Fold { label, .. }] if label.contains("Already remembered") && label.contains("tea at nine")));
        let removed = serde_json::json!({"ok": true, "path": "memory/habits.md", "changed": true, "fact": "- tea at nine", "removed": true});
        assert!(matches!(&memory_hint(&removed, dir, stay, "en").unwrap().entries[0], Entry::Fold { label, .. } if label.starts_with("Forgotten")));
        assert!(memory_hint(&serde_json::json!({"ok": true, "path": "memory/habits.md", "changed": false}), dir, stay, "en").is_none());
        assert!(memory_hint(&serde_json::json!({"ok": false}), dir, stay, "en").is_none());
    }

    /// The slider of an open setting hint moves the setting: its hint shows the new value in place, not after it closes.
    #[test]
    fn a_change_made_in_the_open_setting_hint_redraws_it_in_place() {
        use super::{setting_hint, take_hint, HintChange, Hints, MenuView};

        let mut hints = Hints::default();
        hints.setting = Some(setting_hint("volume_percent", "70", Some("40"), &MenuView { locale: "en".into(), volume: 70, ..Default::default() }));
        assert!(matches!(take_hint(&mut hints, false, false, "en"), Some(HintChange::Show(_))));
        hints.setting = Some(setting_hint("volume_percent", "62", Some("70"), &MenuView { locale: "en".into(), volume: 62, ..Default::default() }));
        assert!(matches!(take_hint(&mut hints, false, true, "en"), Some(HintChange::Show(_))), "redrawn while open");
    }

    /// The settings, the main window, the picker and the menu of a chat open from the thread of the icon itself: the
    /// session never stands between the click and the window, models loaded or not (author, 2026-11-29). The rest
    /// goes to the session.
    #[test]
    fn a_window_opens_from_the_thread_of_the_icon_without_the_session() {
        use super::Command;
        assert!(super::opens_here(&Command::Settings("ear")));
        assert_eq!(super::OPEN_SETTINGS.lock().unwrap().take(), Some("ear"));
        assert!(super::opens_here(&Command::OpenMain));
        assert!(super::OPEN_MAIN.swap(false, std::sync::atomic::Ordering::SeqCst));
        assert!(super::opens_here(&Command::ChatMenu("codex:x".into())));
        assert_eq!(super::asked_menu(), Some(super::Asked::ChatMenu("codex:x".into())));
        assert!(super::opens_here(&Command::ChatPicker("new".into())));
        assert_eq!(super::asked_menu(), Some(super::Asked::Picker("new".into())));
        assert!(super::opens_here(&Command::DeviceMenu("mouth")), "a chevron of the bar opens its menu at once");
        assert_eq!(super::asked_menu(), Some(super::Asked::Devices("mouth")));
        for c in [Command::Toggle, Command::Click, Command::VoiceOut, Command::NewChat("claude"), Command::Typed("x".into())] {
            assert!(!super::opens_here(&c), "{c:?} goes to the session");
        }

        // «Удалить» in the «⋯» of a chat asks on its own button (author, 2026-12-05): the first click stays in the
        // menu, never reaches the session (which showed the question above the page of the chat), and turns that row
        // into «Да, удалить»; the second goes to the session and deletes. A menu opened again asks again, the question
        // of another chat's menu never carries over. (One test with the requests above: they share one static.)
        let d = tempfile::tempdir().unwrap();
        let listed = |id: &str| crate::chats::Listed { provider: "codex", id: id.into(), title: id.into(), model: "m".into(), modified: std::time::SystemTime::now(), file: d.path().join(id), effort: String::new(), api_address: None, parent: None };
        let v = crate::menu::MenuView { locale: "ru".into(), brain: "claude".into(), chat_id: "now".into(), chat_list: vec![listed("x1"), listed("x2")], ..Default::default() };
        let last = |key: &str| match super::Asked::ChatMenu(key.into()).rows(&v).pop() {
            Some(trayui::model::Entry::Item { label, command: Some(c), .. }) => (label, c),
            other => panic!("{other:?}"),
        };
        assert_eq!(last("codex:x1"), ("Удалить чат".into(), Command::DeleteChat("codex:x1".into())));
        assert!(super::opens_here(&Command::DeleteChat("codex:x1".into())), "the first click stays in the menu");
        assert_eq!(last("codex:x1"), ("Да, удалить чат Codex и его подзадачи".into(), Command::DeleteChatYes("codex:x1".into())));
        assert_eq!(last("codex:x2").0, "Удалить чат", "another chat's button");
        assert!(super::opens_here(&Command::ChatMenu("codex:x1".into())), "the menu opened again");
        assert_eq!(super::asked_menu(), Some(super::Asked::ChatMenu("codex:x1".into())));
        assert_eq!(last("codex:x1").0, "Удалить чат", "asks again");
        assert!(super::opens_here(&Command::DeleteChat("codex:x1".into())));
        assert!(!super::opens_here(&Command::DeleteChatYes("codex:x1".into())), "«да» goes to the session");
        assert_eq!(last("codex:x1").0, "Удалить чат", "and the question is answered");
    }

    #[test]
    fn the_left_click_closes_the_microphone_and_loads_the_models_only_when_they_are_off() {
        use super::Command;
        assert!(matches!(super::left_click(true), Command::Mic));
        assert!(matches!(super::left_click(false), Command::Toggle));
    }

    #[test]
    fn a_new_version_shows_the_change_of_version_and_a_short_line_for_each_version_between() {
        let label = |e: &crate::menu::Entry| match e {
            trayui::model::Entry::Note { label, .. } => label.clone(),
            _ => String::new(),
        };
        let e = super::updated_entries("ru", Some("0.1.6"), "0.1.9");
        assert_eq!(label(&e[0]), "v0.1.6 → v0.1.9", "the change of version");
        assert!(e.iter().any(|x| label(x) == crate::locale::strings("ru").t("whatsnew.0.1.9")), "the line of 0.1.9");
        assert!(matches!(e.last(), Some(trayui::model::Entry::Item { command: Some(super::Command::Dismiss), label, .. }) if label == "ОК"), "«ОК» closes it at once");
        let standard: serde_json::Value = serde_json::from_str(crate::config::STANDARD).unwrap();
        assert_eq!(standard["updated_note_s"], 5, "five seconds, the ring counts them down");
        let same = super::updated_entries("ru", Some("0.1.9"), "0.1.10");
        assert!(!same.iter().any(|x| label(x) == crate::locale::strings("ru").t("whatsnew.0.1.9")), "a version already had is not told again");
        let unknown = super::updated_entries("en", None, "0.1.9");
        assert!(label(&unknown[0]).contains("updated") && label(&unknown[0]).contains("v0.1.9"), "from a version older than the note: «updated to»");
    }

    #[test]
    fn the_first_start_says_where_the_icon_is_without_an_f9_hint() {
        for lang in ["ru", "en"] {
            let e = super::hello_entries(lang);
            let words = crate::locale::strings(lang).t("hello.where");
            assert!(matches!(&e[..], [
                trayui::model::Entry::Text { label, icon: Some(trayui::model::Icon::Clock) },
                trayui::model::Entry::Item { command: Some(super::Command::Dismiss), .. },
            ] if label == &words && !label.contains("F9")));
            assert!(words.contains('^'), "{lang}");
        }
    }

    #[test]
    fn markdown_hints_keep_words_lists_and_breaks_without_punctuation_for_formatting() {
        assert_eq!(super::markdown_text("**Проверка**\n\n- Прочтите `файл`\n- Скажите «да»"),
            "Проверка\n• Прочтите файл\n• Скажите «да»");
    }

    use super::vk;

    #[test]
    fn function_keys() {
        assert_eq!(vk("f9"), Some(0x78));
        assert_eq!(vk("F1"), Some(0x70));
        assert_eq!(vk("f10"), Some(0x79));
        assert_eq!(vk("space"), None);
    }

    /// A Ctrl alone cuts Daimo in (2026-12-01, the left one by default): pressed and let go with no other key between.
    /// Ctrl+C is no tap, nor AltGr, which Windows sends as the left Ctrl together with the right Alt.
    #[test]
    fn a_ctrl_alone_is_a_tap_and_ctrl_with_another_key_is_not() {
        assert_eq!((vk("lctrl"), vk("rctrl")), (Some(0xA2), Some(0xA3)));
        let taps = |events: &[(u32, bool)]| {
            let mut t = super::Tap::default();
            events.iter().filter_map(|&(k, down)| t.on(k, down)).collect::<Vec<_>>()
        };
        assert_eq!(taps(&[(0xA2, true), (0xA2, false)]), [0xA2], "tapped");
        assert_eq!(taps(&[(0xA2, true), (0xA2, true), (0xA2, false)]), [0xA2], "a held key repeats, still one tap");
        assert!(taps(&[(0xA2, true), (0x43, true), (0x43, false), (0xA2, false)]).is_empty(), "Ctrl+C");
        assert!(taps(&[(0xA2, true), (0xA5, true), (0xA5, false), (0xA2, false)]).is_empty(), "AltGr");
        let standard: serde_json::Value = serde_json::from_str(crate::config::STANDARD).unwrap();
        assert_eq!(standard["keys"]["cut_in"], "lctrl", "the left Ctrl by default, in the config");
    }
}


#[cfg(test)]
mod choice_hint_tests {
    use super::{hint_entries, Command};
    use trayui::model::Entry;

    /// The tests of the wizard's card share the global hint state (`HINTS`): one at a time, or a parallel run sees the
    /// card of another test (the question test failed once in a full run, 2026-11-29).
    static WIZARD: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn chat_choices_distinguish_existing_context_and_a_missing_compact() {
        use crate::handoff::Choice;
        let entries = super::brain_choice_entries("claude", true, true, false, true, super::ChoiceWhy::Asked, "ru");
        assert!(matches!(&entries[..], [
            Entry::Text { .. },
            Entry::Choice { command: Command::SwitchBrain("claude", Choice::Continue), .. },
            Entry::Choice { command: Command::SwitchBrain("claude", Choice::Compact), label },
            Entry::Choice { command: Command::SwitchBrain("claude", Choice::Recent), .. },
        ] if label == "Сформировать компакт и открыть новый чат"));
        let entries = super::brain_choice_entries("claude", false, false, false, true, super::ChoiceWhy::Asked, "en");
        assert!(matches!(&entries[..], [
            Entry::Text { .. },
            Entry::Choice { command: Command::SwitchBrain("claude", Choice::Recent), label },
        ] if label == "New chat"));
    }

    #[test]
    fn after_a_failed_compact_or_a_limit_only_choices_that_need_no_new_summary_stay() {
        use crate::handoff::Choice;
        use super::ChoiceWhy;
        let entries = super::brain_choice_entries("codex", true, true, false, false, ChoiceWhy::CompactFailed, "ru");
        assert!(matches!(&entries[..], [
            Entry::Text { label, .. },
            Entry::Choice { command: Command::SwitchBrain("codex", Choice::Continue), .. },
            Entry::Choice { command: Command::SwitchBrain("codex", Choice::Recent), .. },
        ] if label == &crate::locale::strings("ru").t("switch.compact_failed")), "no second attempt at the summary");
        let entries = super::brain_choice_entries("codex", false, true, true, false, ChoiceWhy::Limit("Claude"), "en");
        assert!(matches!(&entries[..], [
            Entry::Text { label, .. },
            Entry::Choice { command: Command::SwitchBrain("codex", Choice::Compact), label: compact },
            Entry::Choice { command: Command::SwitchBrain("codex", Choice::Recent), .. },
        ] if label.contains("Claude") && label.contains("Codex") && compact == "New chat with the compact"), "a compact made before stays");
    }

    #[test]
    fn a_long_command_offers_to_wait_or_to_stop_it() {
        use super::{LongWork, Work};
        let entries = super::long_work_entries(LongWork::Command { id: 4, seconds: 20 }, "ru");
        assert!(matches!(&entries[..], [
            Entry::Text { label, .. },
            Entry::Choice { command: Command::WaitWork, label: wait },
            Entry::Choice { command: Command::StopWork(Work::Command(4)), label: stop },
        ] if label.contains("20") && wait == "Дождаться" && stop == "Остановить"));
        let entries = super::long_work_entries(LongWork::Switch("codex"), "en");
        assert!(matches!(&entries[..], [
            Entry::Text { label, .. }, Entry::Choice { command: Command::WaitWork, .. },
            Entry::Choice { command: Command::StopWork(Work::Turn), .. },
        ] if label.contains("Codex")), "a switch waits for the turn, or the turn stops");
    }

    #[test]
    fn a_failed_request_offers_to_send_it_again_or_to_go_on_elsewhere() {
        let entries = super::retry_entries("HTTP 505: protocol unsupported", Some("codex"), "ru");
        assert!(matches!(&entries[..], [
            Entry::Text { label: reason, .. }, Entry::Choice { command: Command::Retry, .. },
            Entry::Choice { command: Command::Brain("codex"), label },
        ] if label.contains("Codex") && reason.contains("HTTP 505") && reason.contains("protocol unsupported")));
        let entries = super::retry_entries("connection timed out", None, "en");
        assert!(matches!(&entries[..], [Entry::Text { label, .. }, Entry::Choice { command: Command::Retry, .. }]
            if label.contains("connection timed out")));
    }

    /// The card of «Записать мой голос» is the phrase to repeat with «Стоп» under it, in the words of the locale; Esc
    /// stops the same way.
    #[test]
    fn the_card_of_a_voice_recording_has_a_stop_button() {
        for (locale, stop) in [("ru", "Стоп"), ("en", "Stop")] {
            let entries = super::voice_print_entries("Повторите (1 из 4): фраза", locale);
            assert!(matches!(&entries[..], [Entry::Text { label, .. }, Entry::Choice { label: words, command: Command::VoicePrintStop }]
                if label.starts_with("Повторите") && words == stop), "{entries:?}");
        }
        assert!(!Command::VoicePrintStop.closes_menu() && !Command::Escape.closes_menu());
    }

    #[test]
    fn an_activity_does_not_replace_an_open_question() {
        let mut hints = super::Hints { question: true, ..Default::default() };
        super::record(&mut hints, result("run", serde_json::json!({"ok":false,"exit_code":7})));
        assert!(super::take_hint(&mut hints, true, true, "ru").is_none());
        let Some(super::HintChange::Show(view)) = super::take_hint(&mut hints, false, false, "ru") else {
            panic!("a completed tool should be visible when there is room");
        };
        assert!(matches!(&view.entries[..], [Entry::Text { label, .. }] if label.contains('7') && label.contains("Не выполнено")));
    }

    fn shown_label(change: Option<super::HintChange>) -> (String, Option<Command>) {
        let Some(super::HintChange::Show(view)) = change else { panic!("a result line was expected") };
        match &view.entries[..] {
            [Entry::Text { label, .. }] => (label.clone(), None),
            [Entry::Item { label, command, .. }] => (label.clone(), command.clone()),
            other => panic!("one line was expected: {}", other.len()),
        }
    }

    fn result(name: &str, value: serde_json::Value) -> super::ToolActivity {
        super::ToolActivity::of(name, &value, None)
    }

    #[test]
    fn results_in_a_row_fold_into_one_line_with_the_count() {
        let mut hints = super::Hints::default();
        super::record(&mut hints, result("edit", serde_json::json!({"ok":true,"path":"a.rs","line":2})));
        super::record(&mut hints, result("run", serde_json::json!({"ok":true,"exit_code":0})));
        let (label, _) = shown_label(super::take_hint(&mut hints, false, false, "ru"));
        assert!(label.starts_with("Команда выполнена") && label.ends_with("+1 действие"), "{label}");
        super::record(&mut hints, result("goto", serde_json::json!({"ok":true})));
        let (label, _) = shown_label(super::take_hint(&mut hints, false, true, "ru"));
        assert!(label.starts_with("Переход выполнен") && label.ends_with("+2 действия"), "the same hint, updated: {label}");
        super::record(&mut hints, result("goto", serde_json::json!({"ok":true})));
        let (label, _) = shown_label(super::take_hint(&mut hints, false, false, "ru"));
        assert!(!label.contains('+'), "the hint closed by itself: a new series begins: {label}");
    }

    #[test]
    fn a_failure_stays_the_headline_of_its_series() {
        let mut hints = super::Hints::default();
        super::record(&mut hints, result("run", serde_json::json!({"ok":false,"exit_code":7})));
        super::record(&mut hints, result("goto", serde_json::json!({"ok":true})));
        let (label, _) = shown_label(super::take_hint(&mut hints, false, false, "en"));
        assert!(label.starts_with("Failed") && label.contains("exit 7") && label.ends_with("+1 action"), "{label}");
    }

    #[test]
    fn a_command_line_opens_its_whole_output_and_a_stopped_one_says_so() {
        let mut hints = super::Hints::default();
        super::record(&mut hints, result("run", serde_json::json!({"ok":true,"exit_code":0,"full_output":"C:/out/1.txt"})));
        let (_, command) = shown_label(super::take_hint(&mut hints, false, false, "ru"));
        assert_eq!(command, Some(Command::ToolFile("C:/out/1.txt".into(), None)));
        super::record(&mut hints, result("run", serde_json::json!({"ok":false,"exit_code":null,"error":"cancelled"})));
        let (label, _) = shown_label(super::take_hint(&mut hints, false, false, "ru"));
        assert!(label.starts_with("Остановлено"), "{label}");
    }

    #[test]
    fn the_count_of_actions_is_said_in_the_right_form() {
        let ru: Vec<String> = [1, 2, 5, 11, 21, 22, 112].iter().map(|&n| super::more_actions(n, "ru")).collect();
        assert_eq!(ru, ["+1 действие", "+2 действия", "+5 действий", "+11 действий", "+21 действие", "+22 действия", "+112 действий"]);
        assert_eq!((super::more_actions(1, "en"), super::more_actions(3, "en")), ("+1 action".into(), "+3 actions".into()));
    }

    #[test]
    fn the_wizard_shows_typed_choices_and_the_two_navigation_buttons() {
        let _one = WIZARD.lock().unwrap_or_else(|e| e.into_inner());
        use crate::welcome::{Choice, Progress};
        let progress = Progress::default();
        super::welcome_hint(progress, true, "ru", false, None, false);
        let mut hints = super::HINTS.lock().unwrap();
        let Some(super::HintChange::Show(view)) = hints.next.take() else { panic!("wizard popup missing") };
        assert!(matches!(&view.entries[..], [
            Entry::Text { label, .. },
            Entry::Choice { command: Command::WelcomeChoice(state, Choice::Text), .. },
            Entry::Choice { command: Command::WelcomeChoice(_, Choice::Numbers), .. },
            Entry::Choice { command: Command::WelcomeChoice(_, Choice::No), .. },
            Entry::HintFooter { secondary, primary },
        ] if label.contains("отправлять разработчику") && *state == progress
            && secondary.1 == Command::WelcomeChoice(progress, Choice::Skip)
            && primary.1 == Command::LeaveWelcome));
        hints.current_wizard = None;
    }

    /// The setup of the browser extension: the card of the check carries the three steps above its question.
    #[test]
    fn the_card_of_a_check_carries_the_steps_of_the_setup() {
        let _one = WIZARD.lock().unwrap_or_else(|e| e.into_inner());
        use crate::welcome::{Progress, Step};
        let progress = Progress { step: Step::Browser, checking: true, paused: false };
        super::welcome_hint(progress, true, "ru", false, Some(r"1. Developer mode. 2. Load unpacked. 3. C:\Daimo\browser-extension"), true);
        let mut hints = super::HINTS.lock().unwrap();
        let Some(super::HintChange::Show(view)) = hints.next.take() else { panic!("wizard popup missing") };
        assert!(matches!(&view.entries[0], Entry::Text { label, .. } if label.starts_with("1. Developer mode") && label.contains("browser-extension") && label.ends_with("Получилось?")));
        assert!(view.entries.iter().any(|entry| matches!(entry, Entry::Choice { command: Command::RetryWizardBrowserExtension, .. })));
        hints.current_wizard = None;
    }

    /// A tester heard «что можно отправлять?» five times, each cut by a false cut-in, and never answered (0.1.9). Since
    /// 0.1.11 the question of «Мастер» is a card that stays until a button: hidden for a moment, it comes back the same.
    #[test]
    fn the_question_of_the_wizard_stays_pending_through_a_cut_in() {
        let _one = WIZARD.lock().unwrap_or_else(|e| e.into_inner());
        use crate::welcome::Progress;
        let progress = Progress::default();
        super::welcome_hint(progress, true, "ru", false, None, false);
        let shown = match super::HINTS.lock().unwrap().next.take() {
            Some(super::HintChange::Show(view)) => view,
            _ => panic!("wizard popup missing"),
        };
        assert!(shown.duration.is_none(), "no time limit: it waits for the answer");
        super::suspend_hint();
        super::restore_wizard_hint();
        let mut hints = super::HINTS.lock().unwrap();
        let Some(super::HintChange::Show(again)) = hints.next.take() else { panic!("the question did not come back") };
        assert!(matches!((&again.entries[0], &shown.entries[0]), (Entry::Text { label: a, .. }, Entry::Text { label: b, .. }) if a == b));
        hints.current_wizard = None;
    }

    #[test]
    fn both_languages_show_only_the_new_release_note_for_a_one_version_update() {
        for (locale, expected) in [
            ("ru", "Мастер запоминает шаг и сохраняет выбор о журналах."),
            ("en", "Setup saves your progress and your journal choice."),
        ] {
            assert!(matches!(&super::updated_entries(locale, Some("0.1.10"), "0.1.11")[..], [
                Entry::Note { .. }, Entry::Note { label, .. }, Entry::Item { .. }
            ] if label == expected));
        }
    }

    #[test]
    fn model_answers_are_independent_of_the_wizard_footer() {
        let (entries, repair) = hint_entries("Что отправлять?", vec![
            "Текст и метрики".into(), "Только метрики".into(), "Ничего".into(), "Далее".into(), "Skip".into(),
        ], true, "ru");
        assert!(!repair);
        assert!(matches!(&entries[..], [
            Entry::Text { .. },
            Entry::Choice { command: Command::HintAnswer(first), .. },
            Entry::Choice { command: Command::HintAnswer(second), .. },
            Entry::Choice { command: Command::HintAnswer(third), .. },
            Entry::HintFooter { secondary, primary },
        ] if first == "Текст и метрики" && second == "Только метрики" && third == "Ничего"
            && secondary == &("Пропустить".into(), Command::SkipWelcome)
            && primary == &("Перейти к ассистенту".into(), Command::LeaveWelcome)));
    }

    #[test]
    fn the_old_malformed_answer_requests_a_repair_while_the_footer_stays_available() {
        let (entries, repair) = hint_entries("Текст и метрики / Только метрики / Ничего", vec![
            "Далее".into(), "Пропустить".into(),
        ], true, "ru");
        assert!(repair);
        assert!(matches!(&entries[..], [Entry::Text { .. }, Entry::HintFooter { .. }]));

        let (open_ended, repair) = hint_entries("Как к тебе обращаться?", vec![], true, "ru");
        assert!(!repair);
        assert!(matches!(&open_ended[..], [Entry::Text { .. }, Entry::HintFooter { .. }]));
        let (english, _) = hint_entries("What should I call you?", vec![], true, "en");
        assert!(matches!(&english[..], [Entry::Text { .. }, Entry::HintFooter { secondary, primary }]
            if secondary.0 == "Skip" && primary.0 == "Go to the assistant"));
    }
}
